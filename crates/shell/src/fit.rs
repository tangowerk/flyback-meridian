//! Tables on a screen with few letters in a line: what matters least goes first, names lose letters in their middle, so that their endings can still be
//! read. Only for a person in front of it: through a pipe and over SSH goes everything.

use crate::{text, work::Ctx};
use alloc::{format, string::String, vec, vec::Vec};
use core::iter::repeat_n;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Left,
    /// Numbers.
    Right,
    /// Goes where there isn't room for all, the highest number first.
    Extra(u8),
    /// The same for numbers.
    Number(u8),
    /// Loses letters in the middle.
    Name,
    /// Loses its end.
    Words,
}

use Column::{Extra, Name, Number, Right, Words};

/// With `…` in the middle if it is too long: the end of a name tells as much as its beginning.
pub fn middle(name: &str, most: usize) -> String {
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

/// With `…` at its end if it is too long.
pub fn end(text: &str, most: usize) -> String {
    if text.chars().count() <= most { text.into() } else { text.chars().take(most.saturating_sub(1)).chain(['…']).collect() }
}

/// How wide each column may be with so many spaces between them, 0: it isn't shown. `longest`: what each would like to have. Before a name gets less
/// than `enough` letters others go.
pub fn widths(columns: &[Column], longest: &[usize], gap: usize, room: usize, enough: usize) -> Vec<usize> {
    let mut all = longest.to_vec();
    let bends = |c: &Column| matches!(c, Name | Words);
    let left = loop {
        let shown = all.iter().filter(|w| **w > 0).count();
        let of = |bent: bool| columns.iter().zip(&all).filter(move |(c, _)| bends(c) == bent).map(|(_, w)| *w);
        let left = room.saturating_sub(of(false).sum::<usize>() + gap * shown.saturating_sub(1));
        let extra = columns.iter().enumerate().filter_map(|(i, c)| if let Extra(n) | Number(n) = c { Some((*n, i)) } else { None }).filter(|(_, i)| all[*i] > 0).max();
        match extra {
            Some((_, i)) if left < of(true).map(|w| w.min(enough)).sum() => all[i] = 0,
            _ => break left,
        }
    };
    let words: usize = columns.iter().zip(&all).filter(|(c, _)| **c == Words).map(|(_, w)| *w).sum();
    let mut left = left;
    for (c, w) in columns.iter().zip(&mut all).filter(|(c, _)| bends(c)) {
        // Words take what the name doesn't need.
        *w = (*w).min(if *c == Name { left.saturating_sub(words).max(enough.min(left)) } else { left });
        left -= *w;
    }
    all
}

/// One line of it.
pub fn row(columns: &[Column], widths: &[usize], gap: usize, cells: &[String]) -> String {
    let mut line = String::new();
    for ((c, width), cell) in columns.iter().zip(widths).zip(cells).filter(|((_, w), _)| **w > 0) {
        if !line.is_empty() {
            line.extend(repeat_n(' ', gap));
        }
        line += &match c {
            Right | Number(_) => format!("{cell:>width$}"),
            Name => format!("{:width$}", middle(cell, *width)),
            Words => end(cell, *width),
            _ => format!("{cell:width$}"),
        };
    }
    line.truncate(line.trim_end().len());
    line
}

/// `full`: the lines as they are, for whoever has room for them or is no person. Else they become these `cells`.
pub fn table(ctx: &Ctx, full: Vec<String>, columns: &[Column], enough: usize, cells: impl Fn(usize) -> Vec<String>) -> Vec<String> {
    let Some(room) = ctx.width().filter(|room| full.iter().any(|l| l.chars().count() > *room)) else { return full };
    let rows: Vec<_> = (0..full.len()).map(cells).collect();
    let mut longest = vec![0; columns.len()];
    for cells in &rows {
        longest.iter_mut().zip(cells).for_each(|(w, cell)| *w = cell.chars().count().max(*w));
    }
    let widths = widths(columns, &longest, 2, room, enough);
    rows.iter().map(|cells| row(columns, &widths, 2, cells)).collect()
}

/// Words that all count go on below each other, so many letters to the right; what has no space is cut where the line ends.
pub fn hanging(ctx: &Ctx, line: String, indent: usize) -> Vec<String> {
    let Some(room) = ctx.width().filter(|room| line.chars().count() > *room) else { return vec![line] };
    let indent = indent.min(room / 2);
    let letters: Vec<char> = line.chars().collect();
    let (mut all, mut from) = (Vec::new(), 0);
    while from < letters.len() {
        let front = if all.is_empty() { 0 } else { indent };
        let end = from + room - front;
        // The space right behind the line counts, too. Not one of the first column, or nothing would be gained.
        let space = if end < letters.len() { (from + 1..=end).rev().find(|i| letters[*i] == ' ').filter(|i| !all.is_empty() || *i > indent) } else { Some(letters.len()) };
        let stop = space.unwrap_or(end);
        all.push(format!("{:front$}{}", "", letters[from..stop].iter().collect::<String>().trim_end()));
        from = stop + space.is_some() as usize;
    }
    all
}

/// A line of `tar -tv` and the like, which come one by one: on a narrow screen without the time of day. `time` is the local one.
pub fn member(ctx: &Ctx, size: &str, time: u64, name: &str) -> String {
    let room = ctx.width().unwrap_or(usize::MAX);
    let clock = if room < 60 { String::new() } else { format!(" {}", text::clock(time)) };
    let front = format!("{size:>6}  {}{clock}  ", text::date(time));
    let name = middle(name, room.saturating_sub(front.len()).max(6));
    front + &name
}

#[cfg(test)]
mod tests {
    use super::*;
    use Column::Left;

    #[test]
    fn names() {
        assert_eq!((middle("short.txt", 20), middle("Giana Sisters v1.d64", 15), middle("abc", 2)), ("short.txt".into(), "Giana Sis…1.d64".into(), "ab".into()));
        assert_eq!((end("all of it", 9), end("all of it", 5)), ("all of it".into(), "all …".into()));
        for most in 0..30 {
            assert!(middle("Große Überfälle der 80er.d64", most).chars().count() <= most, "{most}");
            assert!(end("Große Überfälle", most).chars().count() <= most.max(1));
        }
    }

    #[test]
    fn who_goes_first() {
        // As `ls -l` has it: name, size, day, time.
        let of = |name, room| widths(&[Name, Left, Extra(1), Extra(2)], &[name, 6, 10, 5], 2, room, 20);
        assert_eq!(of(10, 40), [10, 6, 10, 5]);
        assert_eq!(of(14, 40), [14, 6, 10, 0]);
        assert_eq!(of(60, 40), [20, 6, 10, 0]);
        assert_eq!(of(60, 80), [53, 6, 10, 5]);
        assert_eq!(of(60, 24), [16, 6, 0, 0]);
        // Words behind a name have what it leaves, and it doesn't take more than it needs.
        let of = |name, words| widths(&[Name, Words], &[name, words], 2, 40, 16);
        assert_eq!((of(10, 60), of(60, 10), of(60, 60), of(5, 5)), (vec![10, 28], vec![28, 10], vec![16, 22], vec![5, 5]));
        // No room at all is no crash.
        for room in 0..12 {
            widths(&[Right, Name, Extra(1), Words], &[9, 9, 9, 9], 2, room, 20);
        }
    }

    #[test]
    fn hangs() {
        let ctx = |columns| Ctx { columns, shown: true, ..Ctx::default() };
        assert_eq!(hanging(&ctx(20), "option floppy fast  # or normal".into(), 2), ["option floppy fast", "  # or normal"]);
        assert_eq!(hanging(&ctx(12), "1  0123456789012345".into(), 3), ["1  012345678", "   9012345"]);
        assert_eq!(hanging(&ctx(40), "short".into(), 3), ["short"]);
        assert_eq!(hanging(&Ctx { shown: false, ..ctx(4) }, "much longer".into(), 1), ["much longer"]);
        for columns in 1..30 {
            assert!(hanging(&ctx(columns), "names    9.9.9.9 192.168.1.1 somethingverylongwithoutanyspaces".into(), 9).iter().all(|l| l.chars().count() <= columns));
        }
    }
}
