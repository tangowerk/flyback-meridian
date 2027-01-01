//! What an app says about itself: nobody has looked at it before.

use flyback_package::{COLOURS, GIVE, SMALL, WORDS, about::{self, About, Error, Uses, is_free}};

const LEAST: &str = "name: notes\ntitle: Notes\nversion: 1\nauthor: Somebody\nlicence: MIT\n";

fn with(more: &str) -> String {
    format!("{LEAST}{more}\n")
}

#[test]
fn says_all_of_it() {
    let text = with("source: https://example.org\nendings: txt md\noption: letters = small *normal large\noption: sound = on off\nuses: internet files\r");
    let a = About::read(&text).unwrap();
    assert_eq!((a.name, a.title, a.version, a.author, a.licence, a.source), ("notes", "Notes", "1", "Somebody", "MIT", "https://example.org"));
    assert_eq!(a.endings, ["txt", "md"]);
    assert_eq!(a.options.iter().map(|o| (o.name, o.values.len(), o.standard)).collect::<Vec<_>>(), [("letters", 3, 1), ("sound", 2, 0)]);
    assert_eq!((a.uses, a.unknown), (Uses { files: true, internet: true, ..Uses::default() }, None));
    assert_eq!((a.words, a.opens.len(), a.needs()), (false, 0, 0));
    let a = About::read(LEAST).unwrap();
    assert!(a.source.is_empty() && a.endings.is_empty() && a.options.is_empty() && a.uses == Uses::default());
}

#[test]
fn words_and_links() {
    for (lines, words, opens, needs) in [("words: yes", true, &[][..], WORDS), ("words: no", false, &[], 0), ("opens: http https", true, &["http", "https"], WORDS), ("opens: a1\nwords: no\nmemory: 32", true, &["a1"], WORDS | SMALL), ("uses: give internet", false, &[], GIVE), ("uses: colours", false, &[], COLOURS)] {
        let text = with(lines);
        let a = About::read(&text).unwrap();
        assert_eq!((a.words, &a.opens[..], a.needs(), a.unknown), (words, opens, needs, None), "{lines}");
    }
}

#[test]
fn whatever_is_missing_or_there_twice() {
    for key in ["name", "title", "version", "author", "licence"] {
        let text: String = LEAST.lines().filter(|l| !l.starts_with(key)).map(|l| format!("{l}\n")).collect();
        assert_eq!(About::read(&text), Err(Error::Missing(key)));
    }
    for (line, what) in [("name: other", "name"), ("endings: a\nendings: b", "endings"), ("uses: files\nuses: files", "uses"), ("opens: a\nopens: b", "opens"), ("words: no\nwords: yes", "words"), ("option: a = b c\noption: a = d e", "a")] {
        assert_eq!(About::read(&with(line)), Err(Error::Twice(what)), "{line}");
    }
    // Another Flyback may know it, the packer asks.
    assert_eq!(About::read(&with("colour: red\nshape: round")).unwrap().unknown, Some("colour: red"));
    assert_eq!(About::read(&with("uses: files camera")), Err(Error::Newer("camera")));
    assert_eq!(About::read(&with(&"#".repeat(about::MOST))), Err(Error::TooLong));
}

#[test]
fn what_no_line_can_be() {
    for name in ["", "Notes", "9lives", "notebooks", "a b", "../ssh", "a.b", "ä"] {
        let text = LEAST.replace("name: notes", &format!("name: {name}"));
        assert!(matches!(About::read(&text), Err(Error::Line(_))), "{name}");
    }
    // Not to be seen, in another order than it seems, in letters that look like others, or as if it were Flyback's own words.
    for title in ["", "a\tb", "a\u{202e}b", "a\u{200b}", "\u{feff}a", "a\u{0}", "a\u{1b}[31m", "a\u{ad}b", "a\u{a0}b", "Bе\u{430}m", "a      b", "x\" may do all. \"y", &"x".repeat(41), &"ä".repeat(21)] {
        let text = LEAST.replace("title: Notes", &format!("title: {title}"));
        assert!(matches!(About::read(&text), Err(Error::Line(_))), "{title:?}");
    }
    assert!(About::read(&LEAST.replace("title: Notes", &format!("title: {}", "ä".repeat(20)))).is_ok());
    for line in [
        "nothing", "endings:", "endings: TXT", "endings: a a", "endings: a b c d e f g h i", "endings: ninechars", "option: a", "option: a = b", "option: = b c", "option: a = b b", "option: a = *b *c", "option: A = b c",
        "option: a = b -c", "option: a = b *", "option: a b = c d", "option: a = 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17", "option: a = b seventeen-letters", "source: https://exämple.org", "source: a\u{7f}", "words:", "words: maybe", "opens:", "opens: HTTP", "opens: http:", "opens: http://", "opens: a b c d e", "opens: a a",
        "opens: 9p", "opens: ninechars-less", "opens: thirteenchars",
    ] {
        assert!(matches!(About::read(&with(line)), Err(Error::Line(_))), "{line}");
    }
    let many: String = (0..9).map(|i| format!("option: a{i} = b c\n")).collect();
    assert!(matches!(About::read(&with(&many)), Err(Error::Line(_))));
}

#[test]
fn names_of_beam_are_taken() {
    let ours = ["radio", "player", "c64"];
    for name in ["usb", "SSH", "system", "net", "home", "radio", "rad1o", "RADI0", "p1ayer", "piayer", "con", "com1", "lpt9"] {
        assert!(!is_free(name, ours), "{name}");
    }
    assert!(["notes", "radios", "com", "comet", "c65"].into_iter().all(|n| is_free(n, ours)));
}

/// Any damage: no panic, and what comes through still keeps to all limits.
#[test]
fn damaged_ones() {
    let good = with("source: https://example.org\nendings: txt md\nopens: http https\nwords: yes\noption: letters = small *normal large\nuses: internet files").into_bytes();
    let bits = [0, b' ', b'\n', b'\r', b':', b'=', b'*', b'#', b'-', b'a', b'Z', b'9', 0x7f, 0x80, 0xc3, 0xe2, 0xff];
    let (mut seed, mut through) = (1u64, 0);
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        (seed >> 33) as usize % n
    };
    for _ in 0..200_000 {
        let mut text = good.clone();
        for _ in 0..=next(4) {
            let (at, bit) = (next(text.len()), bits[next(bits.len())]);
            match next(4) {
                0 => text[at] = bit,
                1 => text.insert(at, bit),
                2 => drop(text.remove(at)),
                _ => {
                    let end = (at + next(40)).min(text.len());
                    let piece = text[at..end].to_vec();
                    let to = next(text.len());
                    text.splice(to..to, piece);
                }
            }
        }
        let Ok(text) = str::from_utf8(&text) else { continue };
        let Ok(a) = About::read(text) else { continue };
        through += 1;
        let seen = |t: &str, most| !t.is_empty() && t.len() <= most && !t.chars().any(|c| c.is_control() || c == '"');
        assert!(a.name.len() <= about::MOST_NAME && a.name.bytes().all(|b| b.is_ascii_alphanumeric()) && seen(a.title, about::MOST_TITLE) && seen(a.version, about::MOST_VERSION), "{text}");
        assert!(seen(a.author, about::MOST_WORDS) && seen(a.licence, about::MOST_WORDS) && a.source.len() <= about::MOST_SOURCE, "{text}");
        assert!(a.opens.len() <= about::MOST_LINKS && a.opens.iter().all(|s| s.len() <= about::MOST_SCHEME && a.words) && a.endings.len() <= about::MOST_ENDINGS && a.options.len() <= about::MOST_OPTIONS, "{text}");
        assert!(a.options.iter().all(|o| (2..=about::MOST_VALUES).contains(&o.values.len()) && o.standard < o.values.len()), "{text}");
    }
    assert!(through > 1000, "{through}");
}
