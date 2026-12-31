//! Texts that were made for 70 or 80 letters in a line, on a screen that has fewer.

use alloc::{string::String, vec::Vec};

/// Such lines of a text were full when somebody wrote them, by and large.
const FULL: usize = 58;
/// Only for screens that are narrower than that.
const WIDE: usize = 72;

fn len(text: &str) -> usize {
    text.chars().count()
}

/// Spaces and quote signs in front.
fn stem(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '>']).len()]
}

/// Drawn with letters: there its places count, not its words.
pub fn is_drawn(line: &str) -> bool {
    let line = line.trim();
    let (all, words) = line.chars().fold((0, 0), |(a, w), c| (a + 1, w + (c.is_alphanumeric() || c == ' ') as usize));
    all > 3 && words * 10 < all * 7
}

fn is_table(line: &str) -> bool {
    line.trim().contains("   ")
}

/// Breaks between words. What goes on in the next line has the same in front.
pub fn wrap(line: &str, width: usize, mut out: impl FnMut(String)) {
    wrap_to(line, width, &mut out);
}

/// Only once in the kernel, whoever takes the lines.
fn wrap_to(line: &str, width: usize, out: &mut dyn FnMut(String)) {
    let width = width.max(4);
    if len(line) <= width {
        return out(line.into());
    }
    if is_drawn(line) {
        return out(line.chars().take(width).collect());
    }
    let front = stem(line);
    // Too much of it leaves no room for words.
    let (front, rest) = if len(front) > width / 3 { ("", line.trim_start()) } else { line.split_at(front.len()) };
    let (mut now, mut n) = (String::from(front), len(front));
    let begin = n;
    for word in rest.split(' ') {
        let mut word = word;
        let mut size = len(word);
        if n > begin && n + 1 + size > width {
            out(core::mem::replace(&mut now, front.into()).trim_end().into());
            n = begin;
        } else if n > begin {
            now.push(' ');
            n += 1;
        }
        // Addresses may be longer than any line.
        while n + size > width {
            let at = word.char_indices().nth(width - n).map_or(word.len(), |(i, _)| i);
            now += &word[..at];
            out(core::mem::replace(&mut now, front.into()));
            word = &word[at..];
            (size, n) = (size - (width - n), begin);
        }
        now += word;
        n += size;
    }
    if n > begin {
        out(now);
    }
}

/// The lines of a text. Paragraphs flow anew if they don't fit.
pub fn flow<'a>(lines: impl IntoIterator<Item = &'a str>, width: usize) -> Vec<String> {
    flow_all(&mut lines.into_iter(), width)
}

fn flow_all(lines: &mut dyn Iterator<Item = &str>, width: usize) -> Vec<String> {
    let (mut all, mut open): (Vec<String>, Option<String>) = (Vec::new(), None);
    // How long the last line was that went into the open one.
    let mut last = 0;
    for line in lines {
        let line = line.trim_end();
        if let Some(before) = &mut open {
            let (front, rest) = (stem(line), &line[stem(line).len()..]);
            let word = rest.split(' ').next().unwrap_or_default();
            let goes_on = width < WIDE && !rest.is_empty() && front == stem(before) && last + 1 + len(word) > FULL && rest.starts_with(|c: char| c.is_alphanumeric() || "\"'(`".contains(c)) && !is_drawn(line) && !is_table(line);
            if goes_on {
                before.push(' ');
                before.push_str(rest);
                last = len(line);
                continue;
            }
        }
        if let Some(before) = open.take() {
            wrap(&before, width, |l| all.push(l));
        }
        if is_drawn(line) || is_table(line) {
            wrap(line, width, |l| all.push(l));
        } else {
            last = len(line);
            open = Some(line.into());
        }
    }
    if let Some(before) = open {
        wrap(&before, width, |l| all.push(l));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs() {
        let text = "This is a paragraph that somebody has written for a terminal with\neighty columns, and that goes on in the next line.\n\nShort\nlines\n";
        assert_eq!(flow(text.lines(), 40), ["This is a paragraph that somebody has", "written for a terminal with eighty", "columns, and that goes on in the next", "line.", "", "Short", "lines"]);
        assert_eq!(flow(text.lines(), 80).len(), 5);
        let quoted = "> somebody said something that was long enough to be broken into\n> two lines\n>> and\nno";
        assert_eq!(flow(quoted.lines(), 30), ["> somebody said something that", "> was long enough to be broken", "> into two lines", ">> and", "no"]);
        assert_eq!(flow(["  /\\_/\\ ------------------------ /\\"], 10), ["  /\\_/\\ --"]);
        assert_eq!(flow(["gopher://host.example/1/a/very/long/way"], 20), ["gopher://host.exampl", "e/1/a/very/long/way"]);
        // Counted once: with every cut anew this one word would hold everything up for seconds.
        assert_eq!(flow(["x".repeat(4 << 20).as_str()], 40).len(), (4 << 20) / 40 + 1);
        for width in 0..30 {
            assert!(flow(["                             x yyyyyyyyyyyyyyyyyyyyyy  z", "äöü äöüäöüäöüäöü"], width).iter().all(|l| len(l) <= width.max(4)));
        }
    }
}
