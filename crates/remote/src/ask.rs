//! What a terminal can do. It is asked once, when it comes. The answers are data from outside: nothing of them is kept or shown, they only decide
//! between ways to draw.

use alloc::vec::Vec;

/// Its name; whether it has kept a colour of 24 bits; whether it shows at once what belongs together. The last one is answered by every terminal since the
/// VT100, in order: what hasn't come before it doesn't come. Nobody is asked for pictures, as the name says it: tmux would take that question for the title
/// of its window.
pub const QUESTIONS: &str = "\x1b[>0q\x1b[48;2;1;2;3m\x1bP$qm\x1b\\\x1b[0m\x1b[?2026$p\x1b[c";

/// Terminals that leave alone what they don't know. Others get no questions, as they may write them on the screen.
const KINDS: [&str; 12] = ["xterm", "kitty", "tmux", "screen", "foot", "alacritty", "ghostty", "wezterm", "contour", "konsole", "rxvt", "vte"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Powers {
    /// All colours. Otherwise there are 256.
    pub true_colours: bool,
    /// Pictures that stand in the text as letters do.
    pub pictures: bool,
    /// Drawing can be held back until it is whole.
    pub together: bool,
}

/// `term`: the name that ssh has sent, `$TERM`.
pub fn may_be_asked(term: &str) -> bool {
    KINDS.iter().any(|k| term.starts_with(k)) || term.contains("256color")
}

/// The answer after which none follows.
pub fn is_last(answer: &[u8]) -> bool {
    answer.starts_with(b"\x1b[?") && answer.ends_with(b"c")
}

fn holds(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w == part)
}

/// Whether it has pictures that stand in the text: kitty since 0.28.
fn has_placeholders(name: &[u8]) -> bool {
    let Some(version) = name.strip_prefix(b"kitty(") else { return name.starts_with(b"ghostty") };
    let mut numbers = version.split(|b| !b.is_ascii_digit()).map(|n| n.iter().take(6).fold(0u32, |all, b| all * 10 + (b - b'0') as u32));
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0)) >= (0, 28)
}

/// `None`: it gets what every terminal can show.
pub fn read(term: &str, answers: &[Vec<u8>]) -> Option<Powers> {
    if !answers.iter().any(|a| is_last(a)) {
        return None;
    }
    let any = |is: &dyn Fn(&[u8]) -> bool| answers.iter().any(|a| is(a));
    let name = answers.iter().find_map(|a| a.strip_prefix(b"\x1bP>|"));
    let true_colours = any(&|a| a.starts_with(b"\x1bP1$r") && (holds(a, b"1:2:3") || holds(a, b"1;2;3")));
    if !true_colours && !term.contains("256color") {
        return None;
    }
    Some(Powers {
        true_colours,
        pictures: true_colours && name.is_some_and(has_placeholders),
        together: any(&|a| a == b"\x1b[?2026;1$y" || a == b"\x1b[?2026;2$y"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(term: &str, answers: &[&str]) -> Option<Powers> {
        read(term, &answers.iter().map(|a| a.as_bytes().into()).collect::<Vec<_>>())
    }

    #[test]
    fn what_terminals_say() {
        let colour = "\x1bP1$r0;48:2:1:2:3m\x1b\\";
        let kitty = ["\x1bP>|kitty(0.46.0)\x1b\\", colour, "\x1b[?2026;2$y", "\x1b[?62;52;c"];
        assert_eq!(read_all("xterm-kitty", &kitty), Some(Powers { true_colours: true, pictures: true, together: true }));
        // Without the last one nothing counts.
        assert_eq!(read_all("xterm-kitty", &kitty[..3]), None);
        let old = ["\x1bP>|kitty(0.27.1)\x1b\\", colour, "\x1b[?62;c"];
        assert_eq!(read_all("xterm-kitty", &old), Some(Powers { true_colours: true, pictures: false, together: false }));
        // It knows pictures, but not those in the text.
        let other = ["\x1bP>|WezTerm 20240203\x1b\\", "\x1bP1$r48;2;1;2;3m\x1b\\", "\x1b[?65;4c"];
        assert!(read_all("xterm-256color", &other).is_some_and(|p| p.true_colours && !p.pictures));
        assert_eq!(read_all("tmux-256color", &["\x1bP>|tmux 3.5a\x1b\\", "\x1b[?1;2;4c"]), Some(Powers { true_colours: false, pictures: false, together: false }));
        // One with 8 colours.
        assert_eq!(read_all("xterm", &["\x1bP0$r\x1b\\", "\x1b[?6c"]), None);
        assert_eq!(read_all("xterm-256color", &["\x1bP>|kitty(99999999999999999999999.9)\x1b\\", "\x1b[?c"]).map(|p| p.pictures), Some(false));
    }

    #[test]
    fn who_is_asked() {
        assert!(["xterm", "xterm-256color", "xterm-kitty", "tmux-256color", "foot", "alacritty", "st-256color"].iter().all(|t| may_be_asked(t)));
        assert!(["", "dumb", "linux", "vt100", "vt220", "ansi", "cons25"].iter().all(|t| !may_be_asked(t)));
    }
}
