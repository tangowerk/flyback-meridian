//! CSDb, the database of the C64 scene. Its search answers with a page for people; about one release its web service says everything in XML, whose form isn't
//! written down anywhere: what is missing here is empty. It wants to be asked by people, one thing after the other. So nobody but a person's key asks it.

use crate::{Detail, File, Found, List, MOST, MOST_FILES, Place, line, name_of, stripped, text, year};
use alloc::{format, string::{String, ToString}, vec::Vec};
use luneo_beam_classic::text::decode;
use luneo_beam_web::{Url, encode};

pub const HOST: &str = "csdb.dk";
pub const MOST_LIST: usize = 1 << 20;
pub const MOST_DETAIL: usize = 1 << 20;
/// Its name of old, which still leads there.
const OLD: &str = "noname.c64.org";
/// Of its XML.
const DEEPEST: usize = 16;
const NODES: usize = 20_000;

/// `None`: there is no word in it.
pub fn search(words: &str) -> Option<String> {
    let words = words.split_whitespace().take(12).collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then(|| format!("https://{HOST}/search/?seinsel=releases&search={}", encode(&words)))
}

pub fn is_id(id: &str) -> bool {
    (1..=9).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

pub fn item(id: &str) -> String {
    format!("https://{HOST}/webservice/?type=release&id={id}&depth=2")
}

pub fn page(id: &str) -> String {
    format!("{HOST}/release/?id={id}")
}

/// Whether this is its, by whatever name.
pub fn is_its(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    [HOST, OLD].iter().any(|h| host.strip_suffix(h).is_some_and(|before| before.is_empty() || before.ends_with('.')))
}

/// The number in the address of a release.
pub fn release(address: &str) -> Option<&str> {
    let rest = address.split_once("/release/?")?.1;
    let id = rest.split(['&', '#']).find_map(|p| p.strip_prefix("id="))?;
    Some(id).filter(|id| is_id(id))
}

/// The value of an attribute in a tag.
fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.match_indices(name).find(|(i, _)| tag[..*i].ends_with(|c: char| c.is_whitespace()) && tag[i + name.len()..].trim_start().starts_with('='))?.0;
    let rest = tag[at + name.len()..].trim_start()[1..].trim_start();
    match rest.chars().next()? {
        sign @ ('"' | '\'') => rest[1..].split(sign).next(),
        _ => rest.split(|c: char| c.is_whitespace() || c == '>').next(),
    }
}

/// What a search has found: a list, or only one release, and then its page is there instead: its number.
pub fn list(page: &[u8]) -> Result<List, String> {
    let page = decode(page);
    let lower = page.to_ascii_lowercase();
    let whole = |from: usize| lower[from..].find('>').map_or(page.len(), |n| from + n);
    let is_one = |from: usize| lower[from..whole(from)].contains("og:url");
    if let Some(id) = lower.match_indices("<meta").map(|m| m.0).find(|m| is_one(*m)).and_then(|m| release(value(&page[m..whole(m)], "content")?)) {
        return Ok(List { found: Vec::from([Found { title: format!("release {id}"), place: Place::Item(id.into()), ..Found::default() }]), all: None });
    }
    // The first list is the one of what was found. Whatever else has links stands around it.
    let Some(from) = lower.find("<ol") else { return Ok(List::default()) };
    let to = lower[from..].find("</ol").map_or(page.len(), |n| from + n);
    let mut all = List::default();
    let mut at = from;
    let starts: Vec<usize> = lower[from..to].match_indices("<li").map(|m| from + m.0).take(MOST).chain([to]).collect();
    for next in starts {
        if let Some(found) = one(&page[at..next], &lower[at..next]) {
            all.found.push(found);
        }
        at = next;
    }
    Ok(all)
}

/// `<a href="/release/?id=1">Title</a> (C64 Demo) by <a ...>Group</a>`. A small picture may lead there, too.
fn one(item: &str, lower: &str) -> Option<Found> {
    let mut links = lower.match_indices("<a ").filter_map(|(i, _)| {
        let end = i + lower[i..].find('>')?;
        let close = end + lower[end..].find("</a")?;
        let id = release(value(&item[i..end], "href")?)?;
        let title = stripped(&item[end + 1..close]);
        (!title.is_empty()).then_some((id, title, close))
    });
    let (id, title, close) = links.next()?;
    let rest = stripped(&item[close..]);
    let (kind, rest) = match rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
        Some((kind, rest)) => (kind.trim(), rest.trim()),
        None => ("", rest.as_str()),
    };
    Some(Found { title, by: rest.strip_prefix("by ").unwrap_or(rest).trim().into(), year: year(rest), kind: kind.into(), place: Place::Item(id.into()), ..Found::default() })
}

#[derive(Default)]
struct Node<'a> {
    name: &'a str,
    /// Up to the first thing in it, as it stands there.
    text: &'a str,
    all: Vec<Node<'a>>,
}

impl<'a> Node<'a> {
    fn get(&self, name: &str) -> Option<&Node<'a>> {
        self.all.iter().find(|n| n.name == name)
    }

    fn each<'b>(&'b self, name: &'b str) -> impl Iterator<Item = &'b Node<'a>> {
        self.all.iter().filter(move |n| n.name == name)
    }

    fn words(&self, name: &str) -> String {
        self.get(name).map(|n| line(&plain(n.text))).unwrap_or_default()
    }
}

/// Letters by their names, and sections that have none.
fn plain(text: &str) -> String {
    let text = text.trim();
    match text.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")) {
        Some(text) => text.into(),
        None => luneo_beam_classic::mime::strip(text),
    }
}

/// `None`: damaged, or too much of it.
fn tree(xml: &str) -> Option<Node<'_>> {
    let mut open: Vec<(Node, usize)> = Vec::from([(Node::default(), 0)]);
    let (mut at, mut n) = (0, 0);
    while let Some(i) = xml[at..].find('<').map(|i| at + i) {
        let rest = &xml[i..];
        let skip = |end: &str| rest.find(end).map(|n| i + n + end.len());
        if rest.starts_with("<!--") {
            at = skip("-->")?;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            at = skip("]]>")?;
            continue;
        }
        let end = skip(">")?;
        let tag = &xml[i + 1..end - 1];
        if tag.starts_with(['?', '!']) {
            at = end;
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            let (mut node, from) = open.pop()?;
            if node.name != name.trim() || open.is_empty() {
                return None;
            }
            if node.all.is_empty() {
                node.text = &xml[from..i];
            }
            open.last_mut()?.0.all.push(node);
        } else {
            n += 1;
            let is_empty = tag.ends_with('/');
            let name = tag.trim_end_matches('/').split_whitespace().next()?;
            let node = Node { name, ..Node::default() };
            if n > NODES || open.len() > DEEPEST {
                return None;
            }
            if is_empty { open.last_mut()?.0.all.push(node) } else { open.push((node, end)) }
        }
        at = end;
    }
    let (root, _) = open.pop()?;
    open.is_empty().then_some(root)
}

pub fn detail(id: &str, answer: &[u8]) -> Result<Detail, String> {
    let xml = decode(answer);
    let root = tree(&xml).ok_or("its answer can't be read")?;
    let all = root.get("CSDbData").unwrap_or(&root);
    let release = all.get("Release").ok_or_else(|| format!("there is no release {id}"))?;
    let handles = |node: &Node| -> Vec<String> { node.each("Group").map(|g| g.words("Name")).chain(node.each("Handle").map(|h| if h.all.is_empty() { line(&plain(h.text)) } else { h.words("Handle") })).filter(|n| !n.is_empty()).take(8).collect() };
    let mut lines: Vec<String> = Vec::new();
    if let Some(event) = release.get("ReleasedAt").and_then(|r| r.get("Event")).map(|e| e.words("Name")).filter(|n| !n.is_empty()) {
        lines.push(format!("Shown at {event}"));
    }
    for credit in release.get("Credits").iter().flat_map(|c| c.each("Credit")).take(40) {
        let (what, who) = (credit.words("CreditType"), handles(credit).join(", "));
        if !who.is_empty() {
            lines.push(if what.is_empty() { who } else { format!("{what}: {who}") });
        }
    }
    if let Some(comment) = release.get("Comment").or(release.get("Summary")).filter(|c| c.all.is_empty()) {
        lines.push(text(&plain(comment.text)));
    }
    let title = release.words("Name");
    let mut detail = Detail {
        about: Found {
            title: if title.is_empty() { format!("release {id}") } else { title },
            by: line(&release.get("ReleasedBy").map(handles).unwrap_or_default().join(", ")),
            year: year(&release.words("ReleaseYear")),
            kind: release.words("Type"),
            place: Place::Item(id.into()),
            ..Found::default()
        },
        text: lines.join("\n"),
        ..Detail::default()
    };
    for link in release.get("DownloadLinks").iter().flat_map(|l| l.each("DownloadLink")).take(MOST_FILES) {
        let address = link.get("Link").map(|l| plain(l.text).trim().replace(' ', "%20")).unwrap_or_default();
        let status = link.words("Status");
        if !status.is_empty() && !status.eq_ignore_ascii_case("ok") {
            detail.shut += 1;
            continue;
        }
        // Its own files come encrypted, too.
        let address = match address.strip_prefix("http://").filter(|a| a.split('/').next() == Some(HOST)) {
            Some(rest) => format!("https://{rest}"),
            None => address,
        };
        let is_ftp = address.len() < 2000 && address.starts_with("ftp://") && !address.chars().any(char::is_control);
        if !is_ftp && (Url::parse(&address).is_err() || !address.contains("://")) {
            continue;
        }
        let name = name_of(&address);
        detail.files.push(File { name: if name.is_empty() { address.to_string() } else { name }, address, ..File::default() });
    }
    Ok(detail)
}
