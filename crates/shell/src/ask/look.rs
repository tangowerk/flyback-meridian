//! What Stan may look up: how a command is used, and the chapters of the manual.

use super::Book;
use crate::{help, path, text};
use alloc::{format, string::String, vec::Vec};

/// Bytes for one thing, and for all of a question.
const EACH: usize = 6000;
const ALL: usize = 14_000;
const THINGS: usize = 4;

/// `help cp, manual usb-disks eject`: what is found for each.
pub fn up(wanted: &str, books: &[Book]) -> String {
    let mut all = String::new();
    for thing in wanted.split([',', ';', '\n']).map(str::trim).filter(|t| !t.is_empty()).take(THINGS) {
        let (kind, rest) = thing.split_once(' ').unwrap_or(("help", thing));
        let found = match kind.to_ascii_lowercase().as_str() {
            "manual" => chapter(rest.trim(), books).or_else(|| about(rest.trim())),
            "help" => about(rest.trim()).or_else(|| chapter(rest.trim(), books)),
            _ => about(kind).or_else(|| chapter(thing, books)),
        };
        let mut found = found.unwrap_or_else(|| "there is nothing about it".into());
        found.truncate(found.floor_char_boundary(EACH));
        all += &format!("[{thing}]\n{found}\n");
        if all.len() > ALL {
            all.truncate(all.floor_char_boundary(ALL));
            break;
        }
    }
    all
}

fn about(name: &str) -> Option<String> {
    let lines = help::known(name.split(' ').next()?, 200)?;
    Some(lines.iter().map(|l| text::flat(l) + "\n").collect())
}

/// Of a long one only the parts that have to do with the words.
fn chapter(wanted: &str, books: &[Book]) -> Option<String> {
    let mut words = wanted.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| w.len() > 1);
    let name = words.next()?;
    let words: Vec<String> = words.map(str::to_lowercase).collect();
    let book = books.iter().find(|b| path::same(b.0, name)).or_else(|| books.iter().find(|b| path::behind(b.0, name).is_some())).or_else(|| books.iter().find(|b| b.0.contains(&name.to_lowercase())))?;
    let text = plain(book.1);
    if text.len() <= EACH {
        return Some(text);
    }
    let parts: Vec<&str> = text.split("\n# ").collect();
    let count = |part: &str| {
        let low = part.to_lowercase();
        let title = low.lines().next().unwrap_or_default();
        words.iter().map(|w| low.matches(w.as_str()).count().min(5) + 10 * usize::from(title.contains(w.as_str()))).sum::<usize>()
    };
    let mut order: Vec<(usize, &str)> = parts.into_iter().map(|p| (count(p), p)).collect();
    // Those with the same number stay as they are.
    order.sort_by_key(|(n, _)| core::cmp::Reverse(*n));
    let mut all = String::new();
    for (_, part) in order {
        if all.len() + part.len() > EACH && !all.is_empty() {
            break;
        }
        all += &format!("# {}\n", part.trim_start_matches("# "));
    }
    Some(all)
}

/// Without what only a browser shows. Every title begins with one `#`.
fn plain(text: &str) -> String {
    let mut all = String::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with("![") || line.starts_with('<') || line.starts_with("---") {
            continue;
        }
        match line.trim_start_matches('#') {
            title if title.len() < line.len() && title.starts_with(' ') => all += &format!("#{title}"),
            _ => all += line,
        }
        all.push('\n');
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOKS: [Book; 3] = [("usb-disks", "# USB disks\n![a](b.png)\n<p>\nThey are in /usb.\n"), ("disks", "# Disks\nF9."), ("shell", LONG)];
    const LONG: &str = concat!("# The shell\n\nbegins\n", "\n## Copying\nwith cp\n", "\n## Nothing\n");

    #[test]
    fn what_is_found() {
        let found = up("help cp, manual usb-disks; manual Disks\nLOOK nonsense thing, wifi", &BOOKS);
        assert!(found.contains("[help cp]\ncp [") && found.contains("# USB disks\nThey are in /usb.") && found.contains("[manual Disks]\n# Disks\nF9."), "{found}");
        assert!(found.contains("nothing about it") && !found.contains(".png"), "{found}");
        assert!(up("manual usb", &BOOKS).contains("/usb") && up("usb-disks", &BOOKS).contains("/usb"));
        assert_eq!(up("", &BOOKS), "");
        assert!(up(&"help ls,".repeat(1000), &BOOKS).len() < ALL + 100);
    }

    #[test]
    fn of_a_long_one_the_part_that_matters() {
        let long: &'static str = String::leak(format!("# The shell\nstart\n{}\n## Copying\nwith cp\n## Other\n{}", "x ".repeat(4000), "y ".repeat(4000)));
        let found = up("manual shell copying", &[("shell", long)]);
        assert!(found.contains("# Copying\nwith cp") && found.len() <= EACH + 100, "{}", found.len());
    }
}
