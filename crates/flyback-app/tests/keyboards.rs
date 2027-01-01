//! Every key of every keyboard, against what a desktop has on it: keys.txt, from xkeyboard-config (tools/keyboards/table.py).

use flyback_app::{Key, Keys, Layout, Typing};

const SHIFT: u8 = 0xE1;
const ALT_GR: u8 = 0xE6;
const SPACE: u8 = 0x2C;

/// What comes of this key, and whether it waited for another one.
fn typed(layout: Layout, with: Option<u8>, usage: u8) -> (Option<char>, bool) {
    let mut typing = Typing::new(layout);
    let mut held = Keys::default();
    with.iter().for_each(|k| held.set(*k, true));
    typing.follow(&held, 0);
    held.set(usage, true);
    let mut keys = typing.follow(&held, 1);
    let dead = keys.is_empty();
    let mut space = Keys::default();
    typing.follow(&space, 2);
    space.set(SPACE, true);
    let more = typing.follow(&space, 3);
    // An accent and a space are the accent. Without one it is only the space.
    if more != [Key::Char(' ')] {
        keys = more;
    }
    match keys[..] {
        [] => (None, false),
        [Key::Char(c)] => (Some(c), dead),
        _ => panic!("{keys:?}"),
    }
}

#[test]
fn every_key() {
    let mut seen = [0; Layout::ALL.len()];
    for line in include_str!("keys.txt").lines().filter(|l| !l.starts_with('#')) {
        let words: Vec<&str> = line.split(' ').collect();
        let layout = *Layout::ALL.iter().find(|l| l.name().eq_ignore_ascii_case(words[0])).unwrap();
        let usage = u8::from_str_radix(words[1], 16).unwrap();
        seen[layout as usize] += 1;
        for (word, with) in words[2..].iter().zip([None, Some(SHIFT), Some(ALT_GR)]) {
            let (ours, waits) = typed(layout, with, usage);
            if with == Some(ALT_GR) {
                let theirs = word.chars().next().filter(|c| word.chars().count() == 1 && (*c == '€' || (*c as u32) < 0x100));
                match layout {
                    // The right Alt is another left one there.
                    Layout::Us => continue,
                    // It has fewer, but nothing else.
                    Layout::German if ours.is_none() => continue,
                    _ => assert_eq!((ours, waits), (theirs, false), "{line}"),
                }
                continue;
            }
            // The key that no US keyboard has: a PC's BIOS sees a backslash there.
            if layout == Layout::Us && usage == 0x64 {
                continue;
            }
            let theirs = match *word {
                "none" => (None, false),
                "dead_acute" => (Some('´'), true),
                "dead_grave" => (Some('`'), true),
                "dead_circumflex" => (Some('^'), true),
                "dead_diaeresis" => (Some('¨'), true),
                c => (c.chars().next(), false),
            };
            assert_eq!((ours, waits), theirs, "{line}");
        }
    }
    assert_eq!(seen, [49; 6]);
}
