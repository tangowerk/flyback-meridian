//! Flyback's manual as the device has it. There is one source: the pages of `site/manual`, those of `docs/` that its `contents.toml` names, and their order. `site/manual.py`
//! makes the website of them, this here makes text: without pictures, without places where links lead, and only as this version is. The marks for that:
//!
//! - `{next}` stands behind what the last release hasn't yet. The device always has it, so nothing of the mark is left.
//! - `{old}...{/old}` is only right until the next release. The website shows it, the device doesn't. So does a note with the title "Next release".

use std::{collections::BTreeMap, fs, path::Path};

/// A page as `man` knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// `amiga-500`
    pub name: String,
    /// `Amiga 500`
    pub title: String,
    /// The chapter of the manual that it is in.
    pub part: String,
    /// What it is about, in a few words.
    pub about: String,
    /// Each title begins with `#`, one below another with `##`. Lists, tables, blocks of code and what stands between backticks or stars are as in Markdown.
    pub text: String,
}

/// As the website has it.
pub fn slug(name: &str) -> String {
    let words = name.to_lowercase();
    words.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-")
}

/// Of `contents.toml` only what that file uses: tables, and names with a text or a list of texts, each in one line.
#[derive(Default)]
struct Contents {
    parts: Vec<(String, Vec<String>)>,
    docs: BTreeMap<String, String>,
    about: BTreeMap<String, String>,
}

fn texts(line: &str) -> Vec<String> {
    line.split('"').skip(1).step_by(2).map(String::from).collect()
}

fn contents(text: &str) -> Contents {
    let mut all = Contents::default();
    let mut table = "";
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if line.starts_with('[') {
            table = line.trim_matches(['[', ']']);
            if table == "part" {
                all.parts.push(Default::default());
            }
            continue;
        }
        let words = texts(line);
        match (table, all.parts.last_mut()) {
            ("part", Some(part)) if line.starts_with("name") => part.0 = words[0].clone(),
            ("part", Some(part)) => part.1 = words,
            ("docs", _) => _ = all.docs.insert(words[0].clone(), words[1].clone()),
            ("about", _) => _ = all.about.insert(words[0].clone(), words[1].clone()),
            _ => (),
        }
    }
    all
}

/// Title and depth of a line that is one.
fn title(line: &str) -> Option<(usize, &str)> {
    let rest = line.trim_start_matches('#');
    let deep = line.len() - rest.len();
    (deep > 0 && rest.starts_with(' ')).then(|| (deep, rest.trim()))
}

/// Without titles that only look like some, in code.
fn titles(text: &str) -> Vec<(usize, usize, &str)> {
    let (mut all, mut is_code) = (Vec::new(), false);
    for (n, line) in text.lines().enumerate() {
        is_code ^= line.starts_with("```");
        if let Some((deep, words)) = title(line).filter(|_| !is_code) {
            all.push((n, deep, words));
        }
    }
    all
}

/// A page of `docs/` without its title, or what stands below one of its titles.
fn part_of(text: &str, at: &str) -> String {
    let all = titles(text);
    let (from, to) = match at {
        "" => (1, usize::MAX),
        _ => {
            let i = all.iter().position(|t| slug(&t.2.replace(['`', '\'', '’'], "")) == at).unwrap_or_else(|| panic!("no title {at}"));
            (all[i].0 + 1, all[i + 1..].iter().find(|t| t.1 <= all[i].1).map_or(usize::MAX, |t| t.0))
        }
    };
    text.lines().take(to).skip(from).map(|l| format!("{l}\n")).collect()
}

/// `{code docs:FILE.md#part}`: the first block of code there.
fn sample(docs: &Path, line: &str) -> Option<String> {
    let (file, at) = line.strip_prefix("{code docs:")?.strip_suffix('}')?.split_once('#')?;
    let part = part_of(&read(&docs.join(file)), at);
    let mut inside = 0;
    let code = part.lines().filter(|l| {
        let was = inside;
        inside += usize::from(l.starts_with("```"));
        was == 1 || was == 0 && inside == 1
    });
    Some(code.map(|l| format!("{l}\n")).collect())
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

/// Leaves out what is between these marks.
fn without(text: &str, from: &str, to: &str) -> String {
    let (mut all, mut rest) = (String::new(), text);
    while let Some((before, behind)) = rest.split_once(from) {
        let (_, after) = behind.split_once(to).unwrap_or_else(|| panic!("{from} without {to}: {behind:.60}"));
        all += before;
        rest = after;
    }
    all + rest
}

/// `[words](place)` are the words, and how somebody gets there from here, if that is possible.
fn without_links(line: &str) -> String {
    let (mut all, mut rest) = (String::new(), line);
    while let Some((before, behind)) = rest.split_once("](") {
        let Some((place, after)) = behind.split_once(')') else { break };
        let (start, words) = before.rsplit_once('[').unwrap_or((before, ""));
        all += start;
        all += words;
        let page = place.split('#').next().unwrap_or_default();
        if !page.is_empty() && page.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            all += &format!(" (`man {page}`)");
        } else if let Some(address) = place.strip_prefix("https://").filter(|_| !place.contains("tangowerk")) {
            all += &format!(" ({})", address.trim_end_matches('/'));
        }
        rest = after;
    }
    all + rest
}

/// A page as the device shows it.
fn plain(docs: &Path, text: &str) -> String {
    let text = without(text, "{old}", "{/old}").replace(" {next}", "").replace("{next}", "");
    let least = titles(&text).iter().map(|t| t.1).min().unwrap_or(1);
    let (mut all, mut is_code, mut is_left_out) = (String::new(), false, false);
    for line in text.lines() {
        if line.starts_with("```") {
            is_code = !is_code;
            all += "```\n";
            continue;
        }
        if is_code {
            all += &format!("{line}\n");
            continue;
        }
        if let Some(code) = sample(docs, line) {
            all += &code.lines().map(|l| if l.starts_with("```") { "```\n".into() } else { format!("{l}\n") }).collect::<String>();
            continue;
        }
        // A note goes until something stands at the left again.
        is_left_out &= line.is_empty() || line.starts_with("    ");
        if is_left_out || line.starts_with("![") || line.starts_with('<') {
            continue;
        }
        if let Some(note) = line.strip_prefix("!!! ") {
            let words = texts(note);
            is_left_out = words.first().is_some_and(|w| w == "Next release");
            if !is_left_out {
                let kind = note.split(' ').next().unwrap_or_default();
                let kind = kind[..1].to_uppercase() + &kind[1..];
                all += &format!("\n**{}**\n", words.first().unwrap_or(&kind));
            }
            continue;
        }
        let line = without_links(line.strip_prefix("    ").filter(|l| !l.trim_start().starts_with(['-', '|'])).unwrap_or(line)).replace("&nbsp;", " ");
        match title(&line) {
            Some((deep, words)) => all += &format!("\n{} {}\n\n", "#".repeat(deep + 1 - least), words.replace('`', "")),
            None => all += &format!("{}\n", line.trim_end()),
        }
    }
    // One empty line is enough anywhere.
    while all.contains("\n\n\n") {
        all = all.replace("\n\n\n", "\n\n");
    }
    all.trim().to_string() + "\n"
}

/// All pages in the order of the manual. `root`: the folder that has `site` and `docs` in it.
pub fn pages(root: &Path) -> Vec<Page> {
    let (folder, docs) = (root.join("site/manual"), root.join("docs"));
    let contents = contents(&read(&folder.join("contents.toml")));
    let mut all = Vec::new();
    for (part, chapters) in &contents.parts {
        for chapter in chapters {
            let name = slug(chapter);
            let own = folder.join(format!("{name}.md"));
            let text = match contents.docs.get(chapter) {
                Some(place) => {
                    let (file, at) = place.split_once('#').unwrap_or((place, ""));
                    part_of(&read(&docs.join(file)), at)
                }
                None if own.exists() => read(&own),
                // It isn't written yet.
                None => continue,
            };
            let about = contents.about.get(chapter).unwrap_or_else(|| panic!("contents.toml has no [about] for {chapter}")).clone();
            all.push(Page { name, title: chapter.clone(), part: part.clone(), about, text: plain(&docs, &text) });
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Page> {
        pages(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
    }

    #[test]
    fn as_this_version_is() {
        let all = all();
        assert!(all.len() > 50, "{}", all.len());
        for page in &all {
            let Page { name, text, about, .. } = page;
            for mark in ["{next}", "{old}", "{/old}", "{code", "!!!", "](", "![", "Until then", "before that `", "Next release", "next release", "\n\n\n"] {
                assert!(!text.contains(mark), "{name}: {mark}");
            }
            assert!(!about.is_empty() && about.chars().count() <= 44 && text.matches("```").count() % 2 == 0, "{name}: {about}");
        }
        // Each page that one leads to is there.
        for page in &all {
            for to in page.text.split("(`man ").skip(1).filter_map(|t| t.split('`').next()) {
                assert!(all.iter().any(|p| p.name == to), "{}: {to}", page.name);
            }
        }
        let amiga = all.iter().find(|p| p.name == "amiga-500").unwrap();
        assert!(amiga.text.contains("`mkdisk -s 20M -n Work work.hdf`.") && amiga.text.contains("\n# A hard disk\n") && amiga.part == "Machines", "{}", amiga.text);
        assert!(all.iter().any(|p| p.name == "app-reference" && p.text.contains("\n# ")));
    }

    #[test]
    fn what_is_left_of_it() {
        let docs = Path::new("/nowhere");
        let text = "A [page](there) {next}{old}, before that `x`{/old}.\n{old}\n### Gone\n{/old}\n![a](b)\n!!! note \"Next release\"\n    Not yet.\n\n### B `c`\n\n!!! warning\n    Hot.\n\n#### D\n```sh\n# [no](title)\n```\n";
        assert_eq!(plain(docs, text), "A page (`man there`).\n\n# B c\n\n**Warning**\nHot.\n\n## D\n\n```\n# [no](title)\n```\n");
        assert_eq!(part_of("# T\na\n## It's `b`\nc\n### d\ne\n## f\ng\n", "its-b"), "c\n### d\ne\n");
        assert_eq!(part_of("# T\na\n## b\n", ""), "a\n## b\n");
    }
}
