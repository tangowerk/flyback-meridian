//! A folder of the card with what an app can open in it: songs, pictures. The kernel reads it, the page shows it like the games.

use crate::games::{Row, Rows};
use crate::view::{ACCENT, LETTER, Text, View, WHITE};
use alloc::{borrow::{Cow, ToOwned}, string::String, vec::Vec};
use luneo_beam_games::{Name, State, System};

/// Something in the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// As it is on the card.
    pub name: String,
    pub is_folder: bool,
}

pub struct Folder {
    pub system: System,
    /// `/music/old`; the first one is `/`.
    pub path: String,
    pub state: State,
    /// In the order of the page.
    items: Vec<Item>,
    /// Marked until somebody moves the mark.
    begin: usize,
    /// Another one with every folder.
    number: u32,
}

/// Names an item until another folder is there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ItemId {
    folder: u32,
    item: usize,
}

impl Default for Folder {
    fn default() -> Self {
        Self::new()
    }
}

impl Folder {
    pub const fn new() -> Self {
        Self { system: System::ALL[0], path: String::new(), state: State::New, items: Vec::new(), begin: 0, number: 0 }
    }

    /// Another folder, or the same one again: nothing is known of it yet.
    pub fn read(&mut self, system: System, path: String) {
        (self.system, self.path, self.state, self.begin) = (system, path, State::Reading, 0);
        (self.items, self.number) = (Vec::new(), self.number.wrapping_add(1));
    }

    /// `marked`: the name of the item where the mark is at first.
    pub fn fill(&mut self, items: Vec<Item>, marked: &str) {
        self.begin = items.iter().position(|i| i.name == marked).unwrap_or(0);
        (self.items, self.state) = (items, State::Ready);
    }

    pub fn fail(&mut self) {
        self.state = State::Failed;
    }

    pub fn item(&self, i: usize) -> Option<&Item> {
        self.items.get(i)
    }

    pub fn is_top(&self) -> bool {
        self.path.trim_matches('/').is_empty()
    }

    /// The name without its ending, and the ending.
    fn parts(item: &Item) -> (&str, &str) {
        item.name.rsplit_once('.').filter(|(stem, _)| !item.is_folder && !stem.is_empty()).unwrap_or((&item.name, ""))
    }
}

/// In letters that the font has.
fn plain(text: &str) -> Cow<'static, str> {
    Cow::Owned(Name::new(text).as_str().to_owned())
}

impl Rows for Folder {
    type Id = ItemId;

    fn len(&self) -> usize {
        self.items.len()
    }

    fn id(&self, i: usize) -> Option<ItemId> {
        (i < self.items.len()).then_some(ItemId { folder: self.number, item: i })
    }

    fn place(&self, id: ItemId) -> Option<usize> {
        (id.folder == self.number && id.item < self.items.len()).then_some(id.item)
    }

    fn begin(&self) -> usize {
        self.begin
    }

    /// The next one from there on, all around: folders come before files, so they aren't all in one order.
    fn letter(&self, letter: u8, from: usize) -> usize {
        let is = |i: &usize| {
            let first = self.items[*i].name.chars().next().unwrap_or(' ');
            Name::new(first.encode_utf8(&mut [0; 4])).as_str().bytes().next().is_some_and(|b| b.eq_ignore_ascii_case(&letter))
        };
        let n = self.items.len();
        (1..=n).map(|i| (from + i) % n).find(is).unwrap_or(from)
    }

    fn row(&self, i: usize) -> Option<Row<'_>> {
        let item = self.items.get(i)?;
        let (stem, ending) = Self::parts(item);
        let mut value = Text::new();
        // Never fails: what doesn't fit is cut off.
        let _ = match item.is_folder {
            true => core::fmt::write(&mut value, format_args!("folder")),
            false => ending.chars().try_for_each(|c| core::fmt::write(&mut value, format_args!("{}", c.to_ascii_uppercase()))),
        };
        Some(Row { title: plain(stem), value, strong: item.is_folder, folder: plain(&self.path), system: "", is_text: false })
    }

    fn head(&self, _: usize) -> (&'static str, &'static str) {
        (self.system.about().title, "")
    }

    fn nothing(&self, v: &mut View, x: i32, mut y: i32) {
        let mut write = |lines: &[&str]| {
            for line in lines {
                v.text(x, y, WHITE, format_args!("{line}"));
                y += 10;
            }
        };
        match self.state {
            State::New | State::Reading => write(&["Reading the card..."]),
            State::Failed => write(&["This folder can't be", "read."]),
            State::Ready => {
                write(&["Nothing for it in this", "folder. It opens:", ""]);
                for endings in self.system.endings().chunks(4) {
                    let mut end = x + 2 * LETTER;
                    for ending in endings {
                        end = v.text(end, y, ACCENT, format_args!("{}", ending.name)) + LETTER;
                    }
                    y += 10;
                }
            }
        }
    }

    fn hint(&self) -> (bool, &'static str) {
        match self.state {
            State::Reading => (true, "Reading the card..."),
            _ if self.items.is_empty() => (false, "0 again  B back"),
            _ if self.is_top() => (false, "A open  B back  0 new"),
            _ => (false, "A open  B folder up"),
        }
    }
}
