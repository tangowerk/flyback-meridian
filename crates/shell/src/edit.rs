//! The line that is being typed, and those from before.

use crate::path;
use alloc::{string::String, vec::Vec};

/// Also a small script that is pasted.
const LONGEST: usize = 4000;
const REMEMBERED: usize = 200;

#[derive(Clone, Debug, Default)]
pub struct Editor {
    line: Vec<char>,
    pub cursor: usize,
    history: Vec<String>,
    /// Which older line is shown, and what was typed before.
    older: Option<(usize, String)>,
}

impl Editor {
    pub fn text(&self) -> String {
        self.line.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.line.is_empty()
    }

    pub fn at_end(&self) -> bool {
        self.cursor == self.line.len()
    }

    pub fn set(&mut self, text: &str, cursor: usize) {
        self.line = text.chars().take(LONGEST).collect();
        self.cursor = cursor.min(self.line.len());
        self.older = None;
    }

    pub fn show(&mut self, text: &str) {
        self.set(text, usize::MAX);
    }

    pub fn insert(&mut self, c: char) {
        if self.line.len() < LONGEST && !c.is_control() {
            self.line.insert(self.cursor, c);
            self.cursor += 1;
        }
        self.older = None;
    }

    /// For so many letters more.
    pub fn room(&self) -> usize {
        LONGEST.saturating_sub(self.line.len())
    }

    /// Where the cursor is, breaks and all. False: it would be too long, and nothing of it is there.
    pub fn paste(&mut self, text: &str) -> bool {
        let new = text.chars().count();
        let fits = new <= self.room();
        if fits {
            self.line.splice(self.cursor..self.cursor, text.chars());
            self.cursor += new;
            self.older = None;
        }
        fits
    }

    pub fn left(&mut self, word: bool) {
        self.cursor = if word { self.word_left() } else { self.cursor.saturating_sub(1) };
    }

    pub fn right(&mut self, word: bool) {
        self.cursor = if word { self.word_right() } else { (self.cursor + 1).min(self.line.len()) };
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.line.len();
    }

    /// Takes away what is between the cursor and where it would go.
    pub fn delete(&mut self, go: impl Fn(&mut Self)) {
        let from = self.cursor;
        go(self);
        let to = self.cursor;
        self.cursor = from.min(to);
        self.line.drain(from.min(to)..from.max(to));
        self.older = None;
    }

    fn word_left(&self) -> usize {
        let mut i = self.cursor;
        while i > 0 && !self.line[i - 1].is_alphanumeric() {
            i -= 1;
        }
        while i > 0 && self.line[i - 1].is_alphanumeric() {
            i -= 1;
        }
        i
    }

    fn word_right(&self) -> usize {
        let rest = &self.line[self.cursor..];
        let word = rest.iter().take_while(|c| c.is_alphanumeric()).count();
        self.cursor + word + rest[word..].iter().take_while(|c| !c.is_alphanumeric()).count()
    }

    pub fn remember(&mut self, line: &str) {
        self.history.retain(|h| h != line);
        self.history.push(line.into());
        if self.history.len() > REMEMBERED {
            self.history.remove(0);
        }
        self.older = None;
    }

    pub fn forget(&mut self) {
        self.history.clear();
        self.older = None;
    }

    /// Forgets the newest line that begins like this, and says which one that was.
    pub fn hide(&mut self, beginning: &str) -> Option<String> {
        self.older = None;
        self.history.iter().rposition(|h| h.starts_with(beginning)).map(|i| self.history.remove(i))
    }

    /// Lines from an earlier time, oldest first.
    pub fn recall(&mut self, lines: Vec<String>) {
        let newer = core::mem::take(&mut self.history);
        for line in lines.into_iter().chain(newer) {
            self.remember(&line);
        }
    }

    /// Newest first.
    pub fn history(&self) -> impl Iterator<Item = &str> {
        self.history.iter().rev().map(String::as_str)
    }

    /// To an older line that starts with what was typed.
    pub fn older(&mut self) {
        let (from, typed) = self.older.clone().unwrap_or_else(|| (self.history.len(), self.text()));
        if let Some(i) = self.history[..from].iter().rposition(|h| path::behind(h, &typed).is_some()) {
            self.show(&self.history[i].clone());
            self.older = Some((i, typed));
        }
    }

    pub fn newer(&mut self) {
        let Some((from, typed)) = self.older.clone() else { return };
        match self.history[from + 1..].iter().position(|h| path::behind(h, &typed).is_some()) {
            Some(i) => {
                self.show(&self.history[from + 1 + i].clone());
                self.older = Some((from + 1 + i, typed));
            }
            None => self.show(&typed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        let mut e = Editor::default();
        e.show("cp /games/Über.d64 ~");
        e.left(true);
        assert_eq!(e.cursor, 15);
        e.delete(|e| e.left(true));
        assert_eq!((e.text().as_str(), e.cursor), ("cp /games/d64 ~", 10));
        e.home();
        e.right(true);
        assert_eq!(e.cursor, 4);
        e.delete(Editor::end);
        assert_eq!(e.text(), "cp /");
        e.delete(Editor::home);
        e.delete(|e| e.left(false));
        assert!(e.is_empty());
    }

    #[test]
    fn older_lines() {
        let mut e = Editor::default();
        for line in ["ls", "cd x", "ls games", "cd x"] {
            e.remember(line);
        }
        e.show("l");
        e.older();
        assert_eq!(e.text(), "ls games");
        e.older();
        e.older();
        assert_eq!(e.text(), "ls");
        e.newer();
        e.newer();
        assert_eq!(e.text(), "l");
        e.show("");
        e.older();
        assert_eq!(e.text(), "cd x");
        assert_eq!(e.history().count(), 3);
    }
}
