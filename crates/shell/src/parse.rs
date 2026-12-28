//! A line in its pieces, for whoever finishes words on it, and names in quotes. What a line means is in `syntax`.

use alloc::{format, string::String, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Word,
    /// A command comes behind it.
    Pipe,
    /// A file comes behind it.
    Into,
}

/// Places are counted in characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub mark: Mark,
    pub text: String,
    pub start: usize,
    pub end: usize,
}

/// A word that a command gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    /// Was in quotes: neither an option nor a pattern.
    pub quoted: bool,
}

/// Behind these stands a command, if they stand where one is.
const BEFORE: &[&str] = &["if", "then", "elif", "else", "while", "until", "do", "{", "!"];

pub fn tokens(line: &str) -> Vec<Token> {
    let chars: Vec<char> = line.chars().collect();
    let mut all: Vec<Token> = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let start = i;
        let mark = match c {
            c if c.is_whitespace() => {
                i += 1;
                continue;
            }
            '|' | ';' | '&' | '(' | ')' => Mark::Pipe,
            '>' | '<' => Mark::Into,
            _ => Mark::Word,
        };
        if mark != Mark::Word {
            i += 1;
            all.push(Token { mark, text: String::new(), start, end: i });
            continue;
        }
        let (mut text, mut quote) = (String::new(), None);
        while let Some(&c) = chars.get(i) {
            match (quote, c) {
                (Some(q), c) if q == c => quote = None,
                (Some('"') | None, '\\') if chars.get(i + 1).is_some_and(|n| quote.is_none() || "\"$`\\".contains(*n)) => {
                    i += 1;
                    text.push(chars[i]);
                }
                (Some(_), c) => text.push(c),
                (None, '"') => quote = Some(c),
                // In the middle of a word it is an apostrophe.
                (None, '\'') if i == start => quote = Some(c),
                (None, c) if c.is_whitespace() || "|;&()<>".contains(c) => break,
                (None, c) => text.push(c),
            }
            i += 1;
        }
        let first = all.last().is_none_or(|t| t.mark == Mark::Pipe);
        let mark = if first && BEFORE.contains(&text.as_str()) && chars.get(i).is_some() { Mark::Pipe } else { Mark::Word };
        all.push(Token { mark, text, start, end: i });
    }
    all
}

/// So that a line takes it as one word. `open`: the word goes on, its quotes stay open.
pub fn quote(word: &str, open: bool) -> String {
    let plain = !word.is_empty() && !word.starts_with(['-', '#']) && !word.contains(|c: char| c.is_whitespace() || "|<>=\"'{}[]()&;*?$`\\!".contains(c));
    if plain {
        return word.into();
    }
    // Behind a ' nothing is special, but it can't have one in it.
    if word.contains(['"', '$', '`', '\\']) && !word.contains('\'') {
        return if open { format!("'{word}") } else { format!("'{word}'") };
    }
    let mut out = String::from("\"");
    for c in word.chars() {
        if "\"$`\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    if !open {
        out.push('"');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::{self, Command, Piece};

    #[test]
    fn quoting_comes_back() {
        for word in ["a", "a b", "a\"b", "-r", "'x", "a=b", "x;y", "Pirate's", "*", "$x", "a (1).d64", "it's $5 \"now\"", "a\\b", "R&B", "#1", "[x]"] {
            let line = format!("cat {}", quote(word, false));
            let list = syntax::parse(&line, false).unwrap();
            let Command::Simple { words, .. } = &list[0].first.stages[0].command else { panic!() };
            let text: String = words[1].iter().map(|p| if let Piece::Text { text, .. } = p { text.as_str() } else { panic!("{line}") }).collect();
            assert_eq!((words.len(), text.as_str()), (2, word), "{line}");
            assert_eq!(tokens(&line)[1].text, word, "{line}");
        }
    }
}
