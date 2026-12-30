//! Several devices under one name: in columns if there is room, else each with its name on a line and all else on the next one.

use crate::WIDE;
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
    /// With the speed of USB 2. True: behind a hub.
    Usb2(bool),
    /// Slower: keyboards and the like, which nobody buys for their speed.
    Usb(bool),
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
            Self::Usb2(false) => "USB 2",
            Self::Usb2(true) => "USB 2 hub",
            Self::Usb(false) => "USB",
            Self::Usb(true) => "USB hub",
            Self::Receiver => "2.4 GHz",
            Self::Bluetooth => "Bluetooth",
            Self::None => "",
        }
    }

    /// For 40 columns.
    fn short(self) -> &'static str {
        match self {
            Self::Usb2(_) => "USB 2",
            Self::Usb(_) => "USB",
            Self::Receiver => "2.4G",
            Self::Bluetooth => "BT",
            other => other.text(),
        }
    }
}

/// One device.
#[derive(Clone, Debug)]
pub struct Row {
    pub link: Link,
    /// Maker and product.
    pub name: String,
    /// One below the other with those of the other devices.
    pub cells: Vec<String>,
    /// What it does, or why it doesn't.
    pub words: String,
    /// What Beam uses it for.
    pub marks: Vec<&'static str>,
    /// All there is room for beside its name if there are many. Of one that can't be used it takes the place of the name.
    pub short: String,
    pub good: bool,
}

impl Row {
    /// For the log: whatever is known, always in the same order.
    pub fn log(&self) -> String {
        let cells = self.cells.iter().map(String::as_str).chain([self.words.as_str()]).chain(self.marks.iter().copied());
        let all: Vec<&str> = [self.link.text(), &self.name].into_iter().chain(cells).filter(|t| !t.is_empty()).collect();
        all.join(" | ")
    }

    /// The shell puts a mark behind what is wrong.
    fn width(&self, width: usize) -> usize {
        if self.good { width } else { width.saturating_sub(2) }
    }

    fn marks(&self) -> String {
        self.marks.join(" ")
    }
}

fn len(text: &str) -> usize {
    text.chars().count()
}

/// Cut off with an ellipsis if it is longer.
fn cut(text: &str, width: usize) -> String {
    if len(text) <= width {
        return text.into();
    }
    let kept: String = text.chars().take(width.saturating_sub(1)).collect();
    format!("{}\u{2026}", kept.trim_end())
}

/// Lines that are parted between two words; a word that is longer than a line is cut.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if len(line) + 1 + len(word) <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(cut(word, width)),
        }
    }
    lines
}

/// The texts of all devices, each with one or more lines, no more than `most` together as far as possible: then the last one says how many are missing.
pub fn section(rows: &[Row], width: usize, most: usize) -> Vec<String> {
    // Of what has no name the words are all there is.
    let rows = &rows.iter().cloned().map(|r| if r.name.is_empty() { Row { name: r.words, words: String::new(), ..r } } else { r }).collect::<Vec<_>>()[..];
    let lines = |texts: &[String]| texts.iter().map(|t| t.lines().count()).sum::<usize>();
    let mut texts = if width >= WIDE { columns(rows, width) } else { pairs(rows, width) };
    if lines(&texts) > most {
        texts = rows.iter().map(|row| single(row, width)).collect();
    }
    // The narrowest modes have no room for anything as it should be.
    for (text, row) in texts.iter_mut().zip(rows).filter(|(t, r)| t.lines().any(|l| len(l) > r.width(width))) {
        *text = text.lines().map(|l| cut(l, row.width(width))).collect::<Vec<_>>().join("\n");
    }
    let most = most.max(LEAST);
    if texts.len() > most {
        texts.truncate(most - 1);
        texts.push(format!("and {} more", rows.len() + 1 - most));
    }
    texts
}

fn link(text: &str, width: usize) -> String {
    if text.is_empty() { String::new() } else { format!("{text:<width$}") }
}

fn columns(rows: &[Row], width: usize) -> Vec<String> {
    // Those that can't be used say why, which is longer than any column.
    let good = || rows.iter().filter(|r| r.good);
    let count = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..count).map(|i| rows.iter().filter_map(|r| r.cells.get(i)).map(|c| len(c)).max().unwrap_or(0)).collect();
    let end = |row: &Row| {
        let marks = row.marks();
        if row.words.is_empty() || marks.is_empty() { format!("{}{marks}", row.words) } else { format!("{}, {marks}", row.words) }
    };
    let cells: usize = widths.iter().filter(|w| **w > 0).map(|w| w + GAP).sum();
    let ends = good().map(|r| len(&end(r))).max().filter(|w| *w > 0).map_or(0, |w| w + GAP);
    let room = width.saturating_sub(LINK + cells + ends).max(LEAST_NAME);
    let name = rows.iter().map(|r| len(&r.name)).max().unwrap_or(0).min(room);
    rows.iter().map(|row| {
        let mut line = format!("{}{:<name$}", link(row.link.text(), LINK), cut(&row.name, name));
        for (cell, width) in row.cells.iter().zip(&widths).filter(|(c, w)| **w > 0 && (row.good || !c.is_empty())) {
            // Numbers end below each other, words begin there.
            let is_number = cell.starts_with(|c: char| c.is_ascii_digit());
            line += &if is_number { format!("  {cell:>width$}") } else { format!("  {cell:<width$}") };
        }
        let end = end(row);
        let width = row.width(width);
        if end.is_empty() || len(&line) + GAP + len(&end) <= width {
            return format!("{line}  {end}").trim_end().into();
        }
        let rest = wrap(&end, width - LINK);
        rest.into_iter().fold(line.trim_end().into(), |all: String, l| format!("{all}\n{:LINK$}{l}", ""))
    }).collect()
}

/// Name, and what is as important as that, on the first line.
fn headed(row: &Row, width: usize, end: &str) -> String {
    let room = row.width(width).saturating_sub(SHORT_LINK + if end.is_empty() { 0 } else { len(end) + 1 });
    let name = cut(&row.name, room);
    let link = link(row.link.short(), SHORT_LINK);
    if end.is_empty() { format!("{link}{name}") } else { format!("{link}{name:<room$} {end}") }
}

fn pairs(rows: &[Row], width: usize) -> Vec<String> {
    rows.iter().map(|row| {
        let head = headed(row, width, &row.marks());
        let mut pieces: Vec<String> = row.cells.iter().filter(|c| !c.is_empty()).cloned().collect();
        pieces.extend(row.words.split(", ").filter(|w| !w.is_empty()).map(String::from));
        if pieces.is_empty() {
            return head;
        }
        crate::fit(&pieces, row.width(width).saturating_sub(SHORT_LINK)).lines().fold(head, |all, l| format!("{all}\n{:SHORT_LINK$}{l}", ""))
    }).collect()
}

fn single(row: &Row, width: usize) -> String {
    if width >= WIDE {
        return columns(core::slice::from_ref(row), width).swap_remove(0).lines().next().unwrap_or_default().into();
    }
    if !row.good && !row.words.is_empty() {
        // Why is more important than who.
        return format!("{}{}", link(row.link.short(), SHORT_LINK), row.short);
    }
    let marks = row.marks();
    let end = if row.short.is_empty() || marks.is_empty() { format!("{}{marks}", row.short) } else { format!("{} {marks}", row.short) };
    headed(row, width, &end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::ToString, vec};

    fn disk(link: Link, name: &str, cells: [&str; 3], marks: &[&'static str]) -> Row {
        Row { link, name: name.into(), cells: cells.map(String::from).into(), words: String::new(), marks: marks.into(), short: cells[0].into(), good: true }
    }

    fn refused(name: &str, kind: &str, why: &str) -> Row {
        Row { words: why.into(), good: false, short: format!("{kind} {why}"), ..disk(Link::Usb2(false), name, ["16 GB", kind, ""], &[]) }
    }

    fn hand(link: Link, name: &str, words: &str, short: &str) -> Row {
        Row { link, name: name.into(), cells: vec![], words: words.into(), marks: vec![], short: short.into(), good: true }
    }

    fn disks() -> Vec<Row> {
        vec![
            disk(Link::Sd, "SanDisk SC64G", ["64 GB", "FAT32", "51 GB free"], &["boot"]),
            disk(Link::Usb3, "Samsung PSSD T7", ["2 TB", "exFAT", "1.2 TB free"], &["home"]),
            refused("Kingston DataTraveler 3.0", "NTFS", "can't be read yet"),
        ]
    }

    fn hands() -> Vec<Row> {
        vec![
            hand(Link::Usb(false), "Apple Magic Keyboard", "keyboard (German)", "keyboard"),
            hand(Link::Receiver, "Logitech USB Receiver", "keyboard (German), mouse", "keyboard"),
            hand(Link::Bluetooth, "Xbox Wireless Controller", "paired, not connected", "paired"),
        ]
    }

    #[test]
    fn in_columns() {
        assert_eq!(section(&disks(), 71, 20), [
            "SD        SanDisk SC64G              64 GB  FAT32   51 GB free  boot",
            "USB 3     Samsung PSSD T7             2 TB  exFAT  1.2 TB free  home",
            "USB 2     Kingston DataTraveler 3.0  16 GB  NTFS   can't be read yet",
        ]);
        assert_eq!(section(&hands(), 71, 20), [
            "USB       Apple Magic Keyboard      keyboard (German)",
            "2.4 GHz   Logitech USB Receiver     keyboard (German), mouse",
            "Bluetooth Xbox Wireless Controller  paired, not connected",
        ]);
    }

    #[test]
    fn in_pairs() {
        assert_eq!(section(&disks(), 31, 20), [
            "SD     SanDisk SC64G       boot\n       64 GB, FAT32, 51 GB free",
            "USB 3  Samsung PSSD T7     home\n       2 TB, exFAT, 1.2 TB free",
            "USB 2  Kingston DataTraveler\u{2026}\n       16 GB, NTFS,\n       can't be read yet",
        ]);
        assert_eq!(section(&hands(), 31, 20)[2], "BT     Xbox Wireless Controller\n       paired, not connected");
        let pad = hand(Link::Usb(false), "Pad", "gamepad, player 1, XInput", "player 1");
        assert_eq!(section(&[pad], 31, 20), ["USB    Pad\n       gamepad player 1 XInput"]);
    }

    #[test]
    fn many_have_a_line_each() {
        assert_eq!(section(&disks(), 31, 5), ["SD     SanDisk SC64G 64 GB boot", "USB 3  Samsung PSSD\u{2026}  2 TB home", "USB 2  NTFS can't be read yet"].map(|l| l.to_string()));
        let many: Vec<Row> = disks().into_iter().cycle().take(9).collect();
        let texts = section(&many, 31, 4);
        assert_eq!((texts.len(), texts[3].as_str()), (4, "and 6 more"));
        assert_eq!(section(&many, 71, 9).len(), 9);
        assert_eq!(section(&many, 71, 0).len(), LEAST);
    }

    #[test]
    fn nothing_is_too_wide() {
        let mut rows = disks();
        rows.extend(hands());
        rows.push(disk(Link::Usb2(true), "A maker with a very long name and a product with an even longer one", ["999 GB", "FAT32", "999 GB free"], &["boot", "home"]));
        rows.push(refused("\u{e4}\u{f6}\u{fc} and more of these than there is room for", "", "nothing on it that is known here, and more words than anybody wants to read on a line"));
        rows.push(Row { name: String::new(), link: Link::None, ..refused("", "", "a_word_that_is_so_long_that_no_line_has_room_for_it_wherever_it_may_begin_and_so_on") });
        for width in 15..=100 {
            for most in [1, 5, 10, 40] {
                for (text, row) in section(&rows, width, most).iter().zip(&rows) {
                    for line in text.lines() {
                        assert!(len(line) <= width, "{width}: {line:?}");
                    }
                    let last = text.lines().last().unwrap();
                    assert!(row.good || text.starts_with("and ") || len(last) + 2 <= width, "{width}: no room for the mark behind {last:?}");
                }
            }
        }
    }

    #[test]
    fn without_a_name() {
        let none = [Row { good: false, ..hand(Link::None, "", "no keyboard", "") }, Row { good: false, ..disk(Link::Sd, "", ["", "", ""], &[]) }];
        let none = none.map(|r| if r.link == Link::Sd { Row { words: "no card".into(), ..r } } else { r });
        assert_eq!(section(&none, 71, 9), ["no keyboard", "SD        no card"]);
        assert_eq!(section(&none, 31, 9), ["no keyboard", "SD     no card"]);
    }

    #[test]
    fn the_log_has_all() {
        assert_eq!(disks()[1].log(), "USB 3 | Samsung PSSD T7 | 2 TB | exFAT | 1.2 TB free | home");
        assert_eq!(disks()[2].log(), "USB 2 | Kingston DataTraveler 3.0 | 16 GB | NTFS | can't be read yet");
        assert_eq!(Row { link: Link::None, ..hand(Link::None, "", "no keyboard", "") }.log(), "no keyboard");
    }
}
