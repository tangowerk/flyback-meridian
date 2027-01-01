//! Several devices under one name: in columns if there is room, else each with its name on a line and all else on the next one.
//!
//! Loops over strings instead of chains of iterators, of which each is code of its own: the kernel's size is what this costs.

use crate::{WIDE, add, flow, len, size, words};
use alloc::{format, string::String, vec::Vec};

/// Of the first column, with the space behind it.
const LINK: usize = 10;
const SHORT_LINK: usize = 7;
/// Between two of the others.
const GAP: usize = 2;
/// So many lines a section has in any case, or the home would be missing beside the card.
const LEAST: usize = 3;
/// A name is never cut to less.
const LEAST_NAME: usize = 8;

/// How a device is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Sd,
    Usb3,
    /// The older lines of a socket, also for what is slower than they are.
    Usb2,
    /// By radio to a receiver at a socket.
    Receiver,
    Bluetooth,
    None,
}

impl Link {
    pub fn text(self) -> &'static str {
        match self {
            Self::Sd => "SD",
            Self::Usb3 => "USB 3",
            Self::Usb2 => "USB 2",
            Self::Receiver => "2.4 GHz",
            Self::Bluetooth => "Bluetooth",
            Self::None => "",
        }
    }

    /// For 40 columns.
    fn short(self) -> &'static str {
        match self {
            Self::Receiver => "2.4G",
            Self::Bluetooth => "BT",
            other => other.text(),
        }
    }
}

/// What Flyback uses a device for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub boot: bool,
    pub home: bool,
    pub locked: bool,
}

impl Marks {
    fn text(self, between: &str) -> String {
        let mut text = String::new();
        for (is, mark) in [(self.boot, "boot"), (self.home, "home"), (self.locked, "read only")] {
            add(&mut text, between, if is { mark } else { "" });
        }
        text
    }
}

/// One device.
#[derive(Clone, Debug)]
pub struct Row {
    link: Link,
    /// Maker and product.
    name: String,
    /// One below the other with those of the other devices.
    cells: [String; 3],
    /// What it does, or why it doesn't.
    words: String,
    marks: Marks,
    /// All there is room for beside its name if there are many. Of one that can't be used it takes the place of the name.
    short: String,
    pub good: bool,
}

impl Row {
    /// `kind`: of the file system.
    pub fn disk(link: Link, name: String, bytes: u64, kind: &str, free: Option<u64>, marks: Marks) -> Self {
        let whole = if bytes > 0 { size(bytes) } else { String::new() };
        let free = if let Some(free) = free { size(free) + " free" } else { String::new() };
        Self { link, name, short: whole.clone(), cells: [whole, kind.into(), free], words: String::new(), marks, good: true }
    }

    /// Storage that can't be used.
    pub fn refused(link: Link, name: String, bytes: u64, kind: &str, why: &str) -> Self {
        let mut row = Self::disk(link, name, bytes, kind, None, Marks::default());
        row.short = kind.into();
        add(&mut row.short, " ", why);
        row.words = why.into();
        row.good = false;
        row
    }

    /// For hands. `short`: the word that is kept if there are many.
    pub fn hand(link: Link, name: String, words: String, short: &str) -> Self {
        Self { link, name, cells: Default::default(), words, marks: Marks::default(), short: short.into(), good: true }
    }

    /// For the log: whatever is known, always in the same order.
    pub fn log(&self) -> String {
        let mut line = String::from(self.link.text());
        let [size, kind, free] = &self.cells;
        for part in [&self.name, size, kind, free, &self.words, &self.marks.text(" | ")] {
            add(&mut line, " | ", part);
        }
        line
    }

    /// The shell puts a mark behind what is wrong.
    fn width(&self, width: usize) -> usize {
        if self.good { width } else { width.saturating_sub(2) }
    }

    /// Behind the columns.
    fn end(&self) -> String {
        let mut end = self.words.clone();
        add(&mut end, ", ", &self.marks.text(" "));
        end
    }
}

/// Cut off with an ellipsis if it is longer.
pub fn cut(text: &str, width: usize) -> String {
    if len(text) <= width {
        return text.into();
    }
    let mut kept = String::new();
    for c in text.chars().take(width.saturating_sub(1)) {
        kept.push(c);
    }
    kept.truncate(kept.trim_ascii_end().len());
    kept.push('\u{2026}');
    kept
}

/// Text and spaces up to a width.
fn pad(line: &mut String, text: &str, width: usize, right: bool) {
    let spaces = width.saturating_sub(len(text));
    if !right {
        line.push_str(text);
    }
    for _ in 0..spaces {
        line.push(' ');
    }
    if right {
        line.push_str(text);
    }
}

fn lines(text: &str) -> usize {
    1 + text.bytes().filter(|b| *b == b'\n').count()
}

/// The texts of all devices and whether all is well with each, no more lines than `most` together as far as possible: then the last one says how many are missing.
pub fn section(rows: &mut [Row], width: usize, most: usize) -> Vec<(String, bool)> {
    for row in &mut *rows {
        // Of what has no name the words are all there is.
        if row.name.is_empty() {
            row.name = core::mem::take(&mut row.words);
            row.short.clear();
        }
    }
    let mut texts = Vec::new();
    for single in [false, true] {
        texts.clear();
        if width >= WIDE {
            columns(rows, width, single, &mut texts);
        } else {
            for row in &*rows {
                texts.push((if single { short(row, width) } else { pair(row, width) }, row.good));
            }
        }
        let mut all = 0;
        for (text, _) in &texts {
            all += lines(text);
        }
        if all <= most {
            break;
        }
    }
    let most = most.max(LEAST);
    if texts.len() > most {
        texts.truncate(most - 1);
        texts.push((format!("and {} more", rows.len() + 1 - most), true));
    }
    texts
}

/// `single`: a line for each, whatever is lost by that.
fn columns(rows: &[Row], width: usize, single: bool, texts: &mut Vec<(String, bool)>) {
    let (mut name, mut widths, mut ends) = (0, [0; 3], 0);
    for row in rows {
        name = name.max(len(&row.name));
        for (width, cell) in widths.iter_mut().zip(&row.cells) {
            *width = len(cell).max(*width);
        }
        // Those that can't be used say why, which is longer than any column.
        if row.good {
            ends = ends.max(len(&row.end()));
        }
    }
    let mut used = LINK;
    for part in [widths[0], widths[1], widths[2], ends] {
        used += if part > 0 { part + GAP } else { 0 };
    }
    let name = name.min(width.saturating_sub(used).max(LEAST_NAME));
    for row in rows {
        let mut line = String::new();
        if row.link != Link::None {
            pad(&mut line, row.link.text(), LINK, false);
        }
        pad(&mut line, &cut(&row.name, name), name, false);
        for (cell, width) in row.cells.iter().zip(widths) {
            if width > 0 && (row.good || !cell.is_empty()) {
                // Numbers end below each other, words begin there.
                line.push_str("  ");
                pad(&mut line, cell, width, cell.as_bytes().first().is_some_and(u8::is_ascii_digit));
            }
        }
        let (end, width) = (row.end(), row.width(width));
        if end.is_empty() || len(&line) + GAP + len(&end) <= width {
            line.push_str("  ");
            line.push_str(&end);
        } else if !single {
            line.truncate(line.trim_ascii_end().len());
            crate::next(&mut line, LINK);
            words(&mut line, &end, width, LINK);
        }
        line.truncate(line.trim_ascii_end().len());
        texts.push((line, row.good));
    }
}

/// Name, and what is as important as that, on the first line.
fn headed(row: &Row, width: usize, end: &str) -> String {
    let mut line = String::new();
    if row.link != Link::None {
        pad(&mut line, row.link.short(), SHORT_LINK, false);
    }
    let room = row.width(width).saturating_sub(len(&line) + if end.is_empty() { 0 } else { len(end) + 1 });
    let name = cut(&row.name, room);
    if end.is_empty() {
        line.push_str(&name);
    } else {
        pad(&mut line, &name, room, false);
        add(&mut line, " ", end);
    }
    // The narrowest modes have no room for anything as it should be.
    cut(&line, row.width(width))
}

fn pair(row: &Row, width: usize) -> String {
    let mut line = headed(row, width, &row.marks.text(" "));
    let mut rest = String::new();
    for part in [&row.cells[0], &row.cells[1], &row.cells[2], &row.words] {
        add(&mut rest, ", ", part);
    }
    if !rest.is_empty() {
        crate::next(&mut line, SHORT_LINK);
        flow(&mut line, &rest, row.width(width), SHORT_LINK);
    }
    line
}

fn short(row: &Row, width: usize) -> String {
    if !row.good && !row.words.is_empty() {
        // Why is more important than who.
        return headed(&Row { name: row.short.clone(), ..row.clone() }, width, "");
    }
    let mut end = row.short.clone();
    add(&mut end, " ", &row.marks.text(" "));
    headed(row, width, &end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const GB: u64 = 1_000_000_000;
    const BOOT: Marks = Marks { boot: true, home: false, locked: false };
    const HOME: Marks = Marks { boot: false, home: true, locked: false };

    fn refused(name: &str, kind: &str, why: &str) -> Row {
        Row::refused(Link::Usb2, name.into(), 16 * GB, kind, why)
    }

    fn hand(link: Link, name: &str, words: &str, short: &str) -> Row {
        Row::hand(link, name.into(), words.into(), short)
    }

    fn disks() -> Vec<Row> {
        vec![
            Row::disk(Link::Sd, "SanDisk SC64G".into(), 64 * GB, "FAT32", Some(51 * GB), BOOT),
            Row::disk(Link::Usb3, "Samsung PSSD T7".into(), 2000 * GB, "exFAT", Some(1200 * GB), HOME),
            refused("Kingston DataTraveler 3.0", "NTFS", "can't be read yet"),
        ]
    }

    fn hands() -> Vec<Row> {
        vec![
            hand(Link::Usb2, "Apple Magic Keyboard", "keyboard (German)", "keyboard"),
            hand(Link::Receiver, "Logitech USB Receiver", "keyboard (German), mouse", "keyboard"),
            hand(Link::Bluetooth, "Xbox Wireless Controller", "paired, not connected", "paired"),
        ]
    }

    fn texts(mut rows: Vec<Row>, width: usize, most: usize) -> Vec<String> {
        section(&mut rows, width, most).into_iter().map(|t| t.0).collect()
    }

    #[test]
    fn in_columns() {
        assert_eq!(texts(disks(), 71, 20), [
            "SD        SanDisk SC64G              64 GB  FAT32   51 GB free  boot",
            "USB 3     Samsung PSSD T7             2 TB  exFAT  1.2 TB free  home",
            "USB 2     Kingston DataTraveler 3.0  16 GB  NTFS   can't be read yet",
        ]);
        assert_eq!(texts(hands(), 71, 20), [
            "USB 2     Apple Magic Keyboard      keyboard (German)",
            "2.4 GHz   Logitech USB Receiver     keyboard (German), mouse",
            "Bluetooth Xbox Wireless Controller  paired, not connected",
        ]);
    }

    #[test]
    fn in_pairs() {
        assert_eq!(texts(disks(), 31, 20), [
            "SD     SanDisk SC64G       boot\n       64 GB, FAT32, 51 GB free",
            "USB 3  Samsung PSSD T7     home\n       2 TB, exFAT, 1.2 TB free",
            "USB 2  Kingston DataTraveler\u{2026}\n       16 GB, NTFS,\n       can't be read yet",
        ]);
        assert_eq!(texts(hands(), 31, 20)[2], "BT     Xbox Wireless Controller\n       paired, not connected");
        let pad = hand(Link::Usb2, "Pad", "gamepad, player 1, XInput", "player 1");
        assert_eq!(texts(vec![pad], 31, 20), ["USB 2  Pad\n       gamepad player 1 XInput"]);
    }

    #[test]
    fn many_have_a_line_each() {
        assert_eq!(texts(disks(), 31, 5), ["SD     SanDisk SC64G 64 GB boot", "USB 3  Samsung PSSD\u{2026}  2 TB home", "USB 2  NTFS can't be read yet"]);
        let many: Vec<Row> = disks().into_iter().cycle().take(9).collect();
        let few = texts(many.clone(), 31, 4);
        assert_eq!((few.len(), few[3].as_str()), (4, "and 6 more"));
        assert_eq!(texts(many.clone(), 71, 9).len(), 9);
        assert_eq!(texts(many.clone(), 71, 0).len(), LEAST);
    }

    #[test]
    fn nothing_is_too_wide() {
        let mut rows = disks();
        rows.extend(hands());
        rows.push(Row::disk(Link::Usb2, "A maker with a very long name and a product with an even longer one".into(), 999 * GB, "FAT32", Some(999 * GB), Marks { boot: true, home: true, locked: true }));
        rows.push(refused("\u{e4}\u{f6}\u{fc} and more of these than there is room for", "", "nothing on it that is known here, and more words than anybody wants to read on a line"));
        rows.push(Row { link: Link::None, ..refused("", "", "a_word_that_is_so_long_that_no_line_has_room_for_it_wherever_it_may_begin_and_so_on") });
        for width in 15..=100 {
            for most in [1, 5, 10, 40] {
                for (text, good) in section(&mut rows.clone(), width, most) {
                    for line in text.lines() {
                        assert!(len(line) <= width, "{width}: {line:?}");
                    }
                    let last = text.lines().last().unwrap();
                    assert!(good || len(last) + 2 <= width, "{width}: no room for the mark behind {last:?}");
                }
            }
        }
    }

    #[test]
    fn without_a_name() {
        let none = || vec![Row::refused(Link::None, String::new(), 0, "", "no keyboard"), Row::refused(Link::Sd, String::new(), 0, "", "no card")];
        assert_eq!(texts(none(), 71, 9), ["no keyboard", "SD        no card"]);
        assert_eq!(texts(none(), 31, 9), ["no keyboard", "SD     no card"]);
    }

    #[test]
    fn the_log_has_all() {
        assert_eq!(disks()[1].log(), "USB 3 | Samsung PSSD T7 | 2 TB | exFAT | 1.2 TB free | home");
        assert_eq!(disks()[2].log(), "USB 2 | Kingston DataTraveler 3.0 | 16 GB | NTFS | can't be read yet");
        assert_eq!(hand(Link::None, "", "no keyboard", "").log(), "no keyboard");
    }
}
