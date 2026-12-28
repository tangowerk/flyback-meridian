//! A typed line in its pieces. `{`, `}` and `;` are kept for the language that is to come: outside quotes they are refused, so that no
//! line of today means something else then.

use alloc::{format, string::String, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Word,
    Pipe,
    Into,
    Append,
    Assign,
}

/// Places are counted in characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub mark: Mark,
    pub text: String,
    pub quoted: bool,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    /// Was in quotes: neither an option nor a pattern.
    pub quoted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Nothing,
    /// `a | b > file`; true: `>>`.
    Pipe { stages: Vec<Vec<Word>>, into: Option<(String, bool)> },
    /// `name = value`
    Assign { name: String, value: String },
}

pub fn tokens(line: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = line.chars().collect();
    let mut all: Vec<Token> = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let start = i;
        let next = chars.get(i + 1).copied();
        let mark = match c {
            c if c.is_whitespace() => {
                i += 1;
                continue;
            }
            '|' => Mark::Pipe,
            '>' if next == Some('>') => Mark::Append,
            '>' => Mark::Into,
            '=' if all.len() == 1 && all[0].mark == Mark::Word && next != Some('=') => Mark::Assign,
            _ => Mark::Word,
        };
        if mark != Mark::Word {
            i += if mark == Mark::Append { 2 } else { 1 };
            all.push(Token { mark, text: String::new(), quoted: false, start, end: i });
            continue;
        }
        let (mut text, mut quote, mut quoted) = (String::new(), None, false);
        while let Some(&c) = chars.get(i) {
            match (quote, c) {
                (Some(q), c) if q == c => quote = None,
                (Some(_), c) => text.push(c),
                // In the middle of a word it is an apostrophe.
                (None, '"') | (None, '\'') if c == '"' || i == start => (quote, quoted) = (Some(c), true),
                (None, '{' | '}' | ';') => return Err(format!("{c} is kept for later: put it in quotes")),
                (None, '|' | '>') => break,
                (None, '=') if all.is_empty() && i > start => break,
                (None, c) if c.is_whitespace() => break,
                (None, c) => text.push(c),
            }
            i += 1;
        }
        all.push(Token { mark: Mark::Word, text, quoted, start, end: i });
    }
    Ok(all)
}

pub fn parse(line: &str) -> Result<Said, String> {
    let all = tokens(line)?;
    if all.is_empty() {
        return Ok(Said::Nothing);
    }
    if let [name, Token { mark: Mark::Assign, .. }, value @ ..] = &all[..] {
        if value.is_empty() || value.iter().any(|t| t.mark != Mark::Word) {
            return Err(format!("{} = what?", name.text));
        }
        let words: Vec<&str> = value.iter().map(|t| t.text.as_str()).collect();
        return Ok(Said::Assign { name: name.text.clone(), value: words.join(" ") });
    }
    let (mut stages, mut into) = (Vec::from([Vec::new()]), None);
    let mut tokens = all.into_iter();
    while let Some(t) = tokens.next() {
        match t.mark {
            _ if into.is_some() => return Err("after > comes one file, and nothing behind it".into()),
            Mark::Word => stages.last_mut().unwrap().push(Word { text: t.text, quoted: t.quoted }),
            Mark::Pipe => stages.push(Vec::new()),
            Mark::Into | Mark::Append => match tokens.next() {
                Some(f) if f.mark == Mark::Word => into = Some((f.text, t.mark == Mark::Append)),
                _ => return Err("> into which file?".into()),
            },
            Mark::Assign => return Err("= belongs behind one name".into()),
        }
    }
    if stages.iter().any(Vec::is_empty) {
        return Err(if stages.len() > 1 { "a command is missing beside |".into() } else { "a command is missing before >".into() });
    }
    Ok(Said::Pipe { stages, into })
}

/// So that a line takes it as one word. `open`: the word goes on, its quotes stay open.
pub fn quote(word: &str, open: bool) -> String {
    let plain = !word.is_empty() && !word.starts_with(['\'', '-']) && !word.contains(|c: char| c.is_whitespace() || "|>=\"{};*?".contains(c));
    let mark = if word.contains('"') { '\'' } else { '"' };
    match (plain, open) {
        (true, _) => word.into(),
        (_, true) => format!("{mark}{word}"),
        _ => format!("{mark}{word}{mark}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn stages(line: &str) -> Vec<Vec<String>> {
        let Said::Pipe { stages, .. } = parse(line).unwrap() else { panic!("{line}") };
        stages.into_iter().map(|s| s.into_iter().map(|w| w.text).collect()).collect()
    }

    #[test]
    fn words() {
        assert_eq!(stages("ls  \"My Games\"/x|grep 'a|b'"), vec![vec!["ls", "My Games/x"], vec!["grep", "a|b"]]);
        assert_eq!(stages("cat Pirate's.txt"), vec![vec!["cat", "Pirate's.txt"]]);
        assert_eq!(stages("cat \"My Ga"), vec![vec!["cat", "My Ga"]]);
        assert_eq!(stages("echo a = b"), vec![vec!["echo", "a", "=", "b"]]);
        assert_eq!(parse("  ").unwrap(), Said::Nothing);
        for line in ["ls |", "| ls", "ls || wc", "ls >", "> a", "ls > a b", "if x { ls }", "a; b", "a =", "a = b | c"] {
            assert!(parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn values_and_files() {
        for line in ["/c64/video/border = 2", "/c64/video/border=2", "/c64/video/border =2"] {
            assert_eq!(parse(line).unwrap(), Said::Assign { name: "/c64/video/border".into(), value: "2".into() });
        }
        let Said::Pipe { into, .. } = parse("echo hi>>\"a b\"").unwrap() else { panic!() };
        assert_eq!(into, Some(("a b".into(), true)));
    }

    #[test]
    fn quoting_comes_back() {
        for word in ["a", "a b", "a\"b", "-r", "'x", "a=b", "x;y", "Pirate's", "*"] {
            let line = format!("cat {}", quote(word, false));
            assert_eq!(stages(&line), vec![vec!["cat", word]], "{line}");
        }
    }
}
