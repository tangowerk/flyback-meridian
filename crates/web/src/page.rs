//! The words of a page, without all that only a browser wants, and whether a robot may have it.

use alloc::{string::String, vec::Vec};

/// Nothing between these is for a reader.
const SILENT: [&str; 11] = ["script", "style", "head", "nav", "svg", "noscript", "template", "footer", "form", "iframe", "aside"];
/// These begin a line.
const BLOCKS: &str = " p div br li tr h1 h2 h3 h4 h5 h6 table ul ol dl dt dd section article main header blockquote pre hr figure figcaption ";
const TITLE: usize = 120;

fn find(text: &str, from: usize, what: &str) -> Option<usize> {
    let (all, what) = (&text.as_bytes()[from..], what.as_bytes());
    all.windows(what.len()).position(|w| w.eq_ignore_ascii_case(what)).map(|at| from + at)
}

/// What stands for a letter: `amp`, `#228`, `#xe4`.
fn letter(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = number.strip_prefix(['x', 'X']).map_or_else(|| number.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?;
        return char::from_u32(code).filter(|c| !c.is_control());
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" | "rsquo" | "lsquo" => '\'',
        "nbsp" | "ensp" | "emsp" | "thinsp" => ' ',
        "ndash" | "mdash" | "minus" => '-',
        "auml" => 'ä',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "Auml" => 'Ä',
        "Ouml" => 'Ö',
        "Uuml" => 'Ü',
        "szlig" => 'ß',
        "eacute" => 'é',
        "egrave" => 'è',
        "copy" => '©',
        "euro" => '€',
        "hellip" => '…',
        _ => return None,
    })
}

fn letters(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest.bytes().take(10).position(|b| b == b';');
        match end.and_then(|end| Some((letter(&rest[..end])?, end))) {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
}

fn trimmed(text: &str) -> String {
    let lines = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
    lines.filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Its title, and its text line by line. Text without tags stays what it is.
pub fn words(html: &str) -> (String, String) {
    let part = |name: &str| {
        let open = find(html, 0, &alloc::format!("<{name}"))?;
        let from = open + html[open..].find('>')? + 1;
        let end = find(html, from, &alloc::format!("</{name}"))?;
        Some(&html[from..end])
    };
    let mut title = String::new();
    letters(part("title").unwrap_or_default(), &mut title);
    let title = crate::plain(&trimmed(&title), TITLE);
    // All else is what stands around it on every page.
    let html = ["main", "article"].iter().find_map(|name| part(name).filter(|p| p.len() > 500)).unwrap_or(html);
    let (mut out, mut at) = (String::new(), 0);
    while let Some(open) = html[at..].find('<').map(|i| at + i) {
        letters(&html[at..open], &mut out);
        let rest = &html[open + 1..];
        if rest.starts_with("!--") {
            at = html[open..].find("-->").map_or(html.len(), |i| open + i + 3);
            continue;
        }
        // 3 < 4
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!' || c == '?') {
            out.push('<');
            at = open + 1;
            continue;
        }
        let Some(end) = rest.find('>').map(|i| open + 1 + i) else { break };
        let name: String = rest.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).take(12).collect::<String>().to_ascii_lowercase();
        at = end + 1;
        if !rest.starts_with('/') && SILENT.contains(&name.as_str()) && !html[..end].ends_with('/') {
            at = find(html, at, &alloc::format!("</{name}")).map_or(html.len(), |i| html[i..].find('>').map_or(html.len(), |j| i + j + 1));
        }
        match name.as_str() {
            "td" | "th" => out.push(' '),
            name if BLOCKS.contains(&alloc::format!(" {name} ")) => out.push('\n'),
            _ => (),
        }
    }
    if at < html.len() && !html[at..].contains('<') {
        letters(&html[at..], &mut out);
    }
    (title, trimmed(&out))
}

/// Of a long text what has to do with the question: its beginning, and the lines with most of these words, in their order.
pub fn about(text: &str, words: &[String], most: usize) -> String {
    if text.len() <= most {
        return text.into();
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut order: Vec<(usize, usize)> = lines.iter().enumerate().map(|(i, line)| {
        let line = line.to_lowercase();
        (words.iter().filter(|w| line.contains(w.as_str())).count(), i)
    }).collect();
    order.sort_by_key(|o| (core::cmp::Reverse(if o.1 < 3 { usize::MAX } else { o.0 }), o.1));
    let (mut room, mut taken) = (most, Vec::new());
    for (_, i) in order {
        // One line may be a whole book.
        let line = &lines[i][..lines[i].floor_char_boundary(most / 3)];
        if line.len() < room {
            room -= line.len() + 1;
            taken.push((i, line));
        }
    }
    taken.sort_by_key(|t| t.0);
    taken.iter().map(|t| t.1).collect::<Vec<_>>().join("\n")
}

/// `robots.txt`: whether somebody called `name` may have this path. The longest rule that fits counts.
pub fn allows(robots: &str, name: &str, path: &str) -> bool {
    let (mut ours, mut any) = (Vec::new(), Vec::new());
    let (mut for_us, mut for_any, mut in_rules, mut named) = (false, false, false, false);
    for line in robots.lines().take(5000) {
        let Some((key, value)) = line.split('#').next().unwrap_or_default().split_once(':') else { continue };
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
        match key.as_str() {
            "user-agent" => {
                if core::mem::take(&mut in_rules) {
                    (for_us, for_any) = (false, false);
                }
                for_any |= value == "*";
                for_us |= value.eq_ignore_ascii_case(name);
                named |= for_us;
            }
            "allow" | "disallow" => {
                in_rules = true;
                let rule = (value, key == "allow");
                if !value.is_empty() {
                    ours.extend(for_us.then_some(rule));
                    any.extend(for_any.then_some(rule));
                }
            }
            _ => (),
        }
    }
    let rules = if named { ours } else { any };
    rules.iter().filter(|r| fits(r.0, path)).max_by_key(|r| (r.0.len(), r.1)).is_none_or(|r| r.1)
}

/// `*` stands for anything, `$` for the end.
fn fits(rule: &str, path: &str) -> bool {
    let (rule, whole) = rule.strip_suffix('$').map_or((rule, false), |r| (r, true));
    let mut parts = rule.split('*');
    let Some(mut rest) = path.strip_prefix(parts.next().unwrap_or_default()) else { return false };
    let mut last = None;
    for part in parts {
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
        last = Some(part);
    }
    !whole || rest.is_empty() || last.is_some_and(|l| rest.ends_with(l))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::ToString};

    #[test]
    fn a_page() {
        let html = "<!DOCTYPE html><html><head><title>Tubes &amp;\n more</title><style>p{a>b}</style></head><body><nav><a href='/'>Home</a></nav><!-- <p>hidden --><h1>How they gl&ouml;w</h1><p>A <b>tube</b> is&nbsp;warm; 3 < 4 &#228;&#x41; &nope; &</p><SCRIPT>if (a < b) { x('</p>') }</SCRIPT><ul><li>one<li>two</ul><table><tr><td>a<td>b</table><footer>us</footer>end";
        let (title, text) = words(html);
        assert_eq!((title.as_str(), text.as_str()), ("Tubes & more", "How they glöw\nA tube is warm; 3 < 4 äA &nope; &\none\ntwo\na b\nend"));
        assert_eq!(words("only\n\n text ").1, "only\ntext");
        let long = format!("<div>around</div><article><p>{}</p></article>", "inside ".repeat(100));
        assert!(!words(&long).1.contains("around"));
        for bad in ["<", "<p", "<!--", "<script>", "&#x1b;[2J", "<title>", "</", "<main><article>", "&#99999999999;", "ä<ü>ö</", "<title>ä"] {
            assert!(!words(bad).1.contains('\u{1b}'), "{bad}");
        }
    }

    #[test]
    fn what_matters() {
        let text: String = (0..500).map(|i| if i == 400 { "the magic word\n".to_string() } else { format!("line {i} of all\n") }).collect();
        let some = about(&text, &["magic".into()], 500);
        assert!(some.len() <= 500 && some.starts_with("line 0") && some.contains("\nthe magic word"), "{some}");
        assert!(about(&"ä".repeat(5000), &[], 1000).len() <= 1000);
    }

    #[test]
    fn robots() {
        let text = "User-agent: bad\nDisallow: /\n\nUser-agent: *\nUser-agent: other\nDisallow: /private # not for you\nAllow: /private/open\nDisallow: /*.pdf$\nDisallow:\n";
        for (path, may) in [("/", true), ("/private/x", false), ("/private/open/x", true), ("/a.pdf", false), ("/a.pdf?x", true)] {
            assert_eq!(allows(text, "flyback", path), may, "{path}");
        }
        assert!(!allows("User-agent: *\nAllow: /\nUser-agent: Flyback\nDisallow: /", "flyback", "/x") && allows("User-agent: *\nDisallow: /\nUser-agent: flyback\nDisallow:", "flyback", "/x"));
        assert!(allows("", "flyback", "/") && allows("<html>", "flyback", "/") && !allows("User-agent: *\nDisallow: /", "flyback", "/"));
    }
}
