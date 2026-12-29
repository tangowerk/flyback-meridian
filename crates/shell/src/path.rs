//! Paths: `World` only knows whole ones.

use alloc::{format, string::String, vec::Vec};

pub const HOME: &str = "/home";

/// Upper and lower case are the same.
pub fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

pub fn same(a: &str, b: &str) -> bool {
    a.chars().map(low).eq(b.chars().map(low))
}

/// What of `text` is behind `start`, if it starts with it.
pub fn behind<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let mut rest = text.chars();
    start.chars().all(|c| rest.next().is_some_and(|t| low(t) == low(c))).then_some(rest.as_str())
}

/// The whole path of what was typed in `folder`.
pub fn whole(folder: &str, typed: &str) -> String {
    let (start, rest) = match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => (HOME, rest),
        _ if typed.starts_with('/') => ("", typed),
        _ => (folder, typed),
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in start.split('/').chain(rest.split('/')) {
        match part {
            "" | "." => (),
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

pub fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

pub fn parent(path: &str) -> &str {
    match path.rfind('/') {
        None | Some(0) => "/",
        Some(i) => &path[..i],
    }
}

pub fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether it is the folder itself or something in it, and then what.
pub fn inside<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    if folder == "/" {
        return Some(path.trim_start_matches('/'));
    }
    match behind(path, folder)? {
        "" => Some(""),
        rest => rest.strip_prefix('/'),
    }
}

/// As the prompt shows a folder.
pub fn shown(path: &str) -> String {
    match inside(path, HOME) {
        Some("") => "~".into(),
        Some(rest) => format!("~/{rest}"),
        None => path.into(),
    }
}

/// The shortest way to type it in `folder`.
pub fn typed(folder: &str, path: &str) -> String {
    match inside(path, folder) {
        Some("") => ".".into(),
        Some(rest) if !rest.starts_with('~') => rest.into(),
        _ => shown(path),
    }
}

/// Listed only if somebody asks for it.
pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

pub fn is_pattern(name: &str) -> bool {
    name.contains(['*', '?'])
}

/// `*`: anything, `?`: one letter.
pub fn fits(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().map(low).collect(), name.chars().map(low).collect());
    let (mut i, mut k, mut star) = (0, 0, None);
    while k < n.len() {
        match p.get(i) {
            Some('*') => {
                star = Some((i, k));
                i += 1;
            }
            Some(&c) if c == '?' || c == n[k] => (i, k) = (i + 1, k + 1),
            _ => match star {
                Some((s, from)) => {
                    star = Some((s, from + 1));
                    (i, k) = (s + 1, from + 1);
                }
                None => return false,
            },
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(whole("/games/c64", "../x/./y/"), "/games/x/y");
        assert_eq!(whole("/games", "~/a"), "/home/a");
        assert_eq!(whole("/games", "~a"), "/games/~a");
        assert_eq!(whole("/games", "../../.."), "/");
        assert_eq!((parent("/a"), parent("/a/b"), name("/a/b")), ("/", "/a", "b"));
        assert_eq!((inside("/Games/x", "/games"), inside("/gamesx", "/games"), inside("/a", "/")), (Some("x"), None, Some("a")));
        assert_eq!((typed("/games", "/games/a"), typed("/games", "/home/a"), typed("/", "/home")), ("a".into(), "~/a".into(), "home".into()));
        assert_eq!((shown("/home"), shown("/")), ("~".into(), "/".into()));
    }

    #[test]
    fn patterns() {
        assert!(fits("*.D64", "a.b.d64") && fits("?a*", "xa") && fits("*", "") && fits("Ü*", "über"));
        assert!(!fits("*.d64", "a.d64x") && !fits("a?", "a"));
    }
}
