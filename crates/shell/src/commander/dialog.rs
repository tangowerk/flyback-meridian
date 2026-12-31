//! A box over the panes: some words, perhaps a line to type or a list to choose from, and buttons. All of it can be done with the arrows and
//! Enter, so with a controller, too.

use super::Act;
use alloc::{format, string::String, vec::Vec};
use luneo_beam_tty::Key;

/// What happens when it is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    /// Nothing: it only says something.
    Nothing,
    Copy,
    Move,
    Rename,
    Folder,
    Pack,
    Delete,
    /// The folders had something in them.
    DeleteAll,
    Mark(bool),
    GoTo,
    /// The entry of a list.
    Do,
    /// The answer goes to the job that asked.
    Job,
    Jobs,
    Leave,
}

#[derive(Clone, Debug, Default)]
pub struct Field {
    pub text: Vec<char>,
    pub cursor: usize,
    /// Nobody has typed yet: the first letter replaces all of it.
    pub fresh: bool,
}

/// No name is longer, and no path.
const LONGEST: usize = 1000;

impl Field {
    pub fn with(text: &str) -> Self {
        let text: Vec<char> = text.chars().collect();
        Self { cursor: text.len(), text, fresh: true }
    }

    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    /// False: that is nothing for it.
    fn key(&mut self, key: Key) -> bool {
        let fresh = core::mem::take(&mut self.fresh);
        match key {
            Key::Char(c) if !c.is_control() => {
                if fresh {
                    (self.text, self.cursor) = (Vec::new(), 0);
                }
                if self.text.len() < LONGEST {
                    self.text.insert(self.cursor, c);
                    self.cursor += 1;
                }
            }
            Key::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.cursor);
            }
            Key::Delete if self.cursor < self.text.len() => _ = self.text.remove(self.cursor),
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(self.text.len()),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.text.len(),
            Key::Backspace | Key::Delete => (),
            _ => {
                self.fresh = fresh;
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub name: String,
    /// At the right edge: a key, or how much room there is.
    pub note: String,
    pub act: Act,
}

#[derive(Clone, Debug)]
pub struct Dialog {
    pub title: String,
    pub words: Vec<String>,
    pub field: Option<Field>,
    pub list: Vec<Choice>,
    pub buttons: Vec<String>,
    /// The button or the entry of the list.
    pub at: usize,
    pub top: usize,
    pub then: Then,
    /// It wasn't asked for: keys that were meant for something else don't answer it.
    pub since: Option<u64>,
}

pub enum Said {
    Nothing,
    /// The button or the entry of the list.
    Yes(usize),
    No,
}

impl Dialog {
    pub fn new(title: &str, words: impl Into<String>, buttons: &[&str], then: Then) -> Self {
        let words = words.into();
        Self {
            title: title.into(),
            words: if words.is_empty() { Vec::new() } else { words.lines().map(String::from).collect() },
            field: None,
            list: Vec::new(),
            buttons: buttons.iter().map(|b| String::from(*b)).collect(),
            at: 0,
            top: 0,
            then,
            since: None,
        }
    }

    pub fn typed(title: &str, words: impl Into<String>, text: &str, button: &str, then: Then) -> Self {
        Self { field: Some(Field::with(text)), ..Self::new(title, words, &[button, "Cancel"], then) }
    }

    pub fn list(title: &str, list: Vec<Choice>) -> Self {
        Self { list, ..Self::new(title, "", &[], Then::Do) }
    }

    fn choices(&self) -> usize {
        if self.list.is_empty() { self.buttons.len() } else { self.list.len() }
    }

    pub fn step(&mut self, by: isize) {
        let n = self.choices() as isize;
        if n > 0 {
            // Round and round, but a page stops at the end.
            let at = self.at as isize + by;
            self.at = if by.abs() > 1 { at.clamp(0, n - 1) } else { at.rem_euclid(n) } as usize;
        }
    }

    pub fn key(&mut self, key: Key) -> Said {
        if let Some(field) = &mut self.field
            && field.key(key)
        {
            self.at = 0;
            return Said::Nothing;
        }
        match key {
            Key::Enter => return if self.choices() == 0 { Said::No } else { Said::Yes(self.at) },
            Key::Escape | Key::F(10) => return Said::No,
            Key::F(9) if !self.list.is_empty() => return Said::No,
            Key::Up => self.step(-1),
            Key::Down | Key::Tab => self.step(1),
            Key::Left if self.list.is_empty() => self.step(-1),
            Key::Right if self.list.is_empty() => self.step(1),
            Key::PageUp | Key::Left => self.step(-8),
            Key::PageDown | Key::Right => self.step(8),
            Key::Home => self.at = 0,
            Key::End => self.at = self.choices().saturating_sub(1),
            // By its first letter.
            Key::Char(c) => {
                let starts = |name: &String| name.chars().next().is_some_and(|n| crate::path::low(n) == crate::path::low(c));
                if self.list.is_empty() {
                    if let Some(at) = self.buttons.iter().position(starts) {
                        return Said::Yes(at);
                    }
                } else if let Some(at) = (1..=self.list.len()).map(|n| (self.at + n) % self.list.len()).find(|i| starts(&self.list[*i].name)) {
                    self.at = at;
                }
            }
            _ => (),
        }
        Said::Nothing
    }
}

/// In lines of so many letters. A word that is longer goes on in the next one.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut now = String::new();
    for word in text.split(' ') {
        let (have, more) = (now.chars().count(), word.chars().count());
        if have > 0 && have + 1 + more > width {
            all.push(core::mem::take(&mut now));
        } else if have > 0 {
            now.push(' ');
        }
        for c in word.chars() {
            if now.chars().count() == width.max(1) {
                all.push(core::mem::take(&mut now));
            }
            now.push(c);
        }
    }
    all.push(now);
    all
}

/// With `…` in the middle if it is too long: the end of a name tells as much as its beginning.
pub fn cut(name: &str, most: usize) -> String {
    let n = name.chars().count();
    if n <= most {
        return name.into();
    }
    if most < 3 {
        return name.chars().take(most).collect();
    }
    let tail = (most - 1) * 2 / 5;
    let end: String = name.chars().skip(n - tail).collect();
    format!("{}…{end}", name.chars().take(most - 1 - tail).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn long_names_keep_their_end() {
        assert_eq!((cut("short.txt", 20), cut("Giana Sisters v1.d64", 15), cut("abc", 2)), ("short.txt".into(), "Giana Sis…1.d64".into(), "ab".into()));
        assert_eq!(cut("Überraschungsei äöü", 12).chars().count(), 12);
    }

    #[test]
    fn words_in_lines() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
        assert_eq!(wrap("", 5), [""]);
        assert!(wrap("a  b", 0).iter().all(|l| l.chars().count() <= 1));
    }

    #[test]
    fn typing() {
        let mut d = Dialog::typed("Name", "", "old.txt", "Rename", Then::Rename);
        d.key(Key::Home);
        d.key(Key::Char('x'));
        assert_eq!(d.field.as_ref().unwrap().text(), "xold.txt");
        let mut d = Dialog::typed("Name", "", "old.txt", "Rename", Then::Rename);
        for key in [Key::Char('n'), Key::Char('o'), Key::Backspace] {
            d.key(key);
        }
        assert_eq!(d.field.as_ref().unwrap().text(), "n");
        assert!(matches!(d.key(Key::Enter), Said::Yes(0)));
        d.key(Key::Tab);
        assert!(matches!(d.key(Key::Enter), Said::Yes(1)) && matches!(d.key(Key::Escape), Said::No));
        let mut d = Dialog::new("Sure?", "one\ntwo", &["Yes", "No"], Then::Nothing);
        assert_eq!((d.words.clone(), matches!(d.key(Key::Char('n')), Said::Yes(1))), (vec!["one".into(), "two".into()], true));
        d.step(-1);
        assert_eq!(d.at, 1);
    }
}
