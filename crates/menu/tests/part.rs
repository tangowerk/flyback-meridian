//! The menu's part of autoexec.sh: what gets there, and that nothing of the user's is ever touched.

use flyback_menu::{
    Knob, Settings,
    part::{BEGIN, END, LARGEST, Left, Update, differing, is_alone, is_old, update},
};
use flyback_proto::{Mode, Place};

fn set(s: &mut Settings, all: &[(&str, i32)]) {
    all.iter().for_each(|(name, value)| (Knob::of(name).unwrap().set)(s, *value));
}

fn with(all: &[(&str, i32)]) -> Settings {
    let mut s = Settings::default();
    set(&mut s, all);
    s
}

fn keys(all: &[&str]) -> Vec<String> {
    all.iter().map(|k| k.to_string()).collect()
}

fn text(done: Update) -> String {
    String::from_utf8(done.text.expect("nothing to write")).unwrap()
}

/// The lines of the part without those that are always there.
fn part(file: &str) -> Vec<&str> {
    file.lines().skip_while(|l| *l != BEGIN).skip(1).take_while(|l| *l != END).filter(|l| !l.starts_with("# ")).collect()
}

/// A file with these lines in the part, and these below it.
fn file(inside: &str, below: &str) -> String {
    format!("{BEGIN}\n{inside}{END}\n{below}")
}

#[test]
fn a_new_part_comes_first() {
    let s = with(&[("volume", 65), ("keyboard", 2)]);
    let new = update(None, &s, &keys(&["volume"])).unwrap();
    assert!(new.is_new && new.against.is_empty());
    // All that is another way, not only what was changed just now.
    let alone = text(new);
    assert_eq!(part(&alone), ["volume 65", "keyboard US"]);
    assert!(alone.starts_with(BEGIN) && alone.ends_with(&format!("{END}\n")) && is_alone(alone.as_bytes()));
    assert!(alone.lines().all(|l| l.len() <= 80), "{alone}");
    for (old, before) in [
        ("# mine\nalias ll='ls -l'\nrun ringlet", ""), ("\n\n", ""), ("#!/bin/sh\necho hi\n", "#!/bin/sh\n"), ("#!/bin/sh\r\necho hi\r\n", "#!/bin/sh\r\n"), ("\u{FEFF}echo hi\n", "\u{FEFF}"), ("\u{FEFF}#!/bin/sh\necho hi\n", "\u{FEFF}#!/bin/sh\n"), ("echo a\r\necho b", ""),
    ] {
        let new = text(update(Some(old.as_bytes()), &s, &keys(&["volume"])).unwrap());
        let end = if old.contains("\r\n") { "\r\n" } else { "\n" };
        assert!(new.starts_with(&format!("{before}{BEGIN}{end}")), "{new:?}");
        let (_, after) = new.split_once(&format!("{END}{end}")).unwrap();
        assert_eq!(format!("{before}{after}"), old);
        assert_eq!(new.matches('\n').count() - old.matches('\n').count(), 6, "{new:?}");
        assert!(end == "\n" || !new.replace("\r\n", "").contains('\n'), "{new:?}");
    }
    // A first line that doesn't end.
    assert!(text(update(Some(b"#!/bin/sh"), &s, &keys(&["volume"])).unwrap()).starts_with(&format!("#!/bin/sh\n{BEGIN}\n")));
    // Nothing is written for nothing.
    for (s, k) in [(Settings::default(), keys(&["volume"])), (s, keys(&[]))] {
        assert_eq!(update(None, &s, &k).unwrap(), Update { text: None, is_new: false, against: vec![] });
        assert_eq!(update(Some(b"echo hi\n"), &s, &k).unwrap().text, None);
    }
}

/// What 0.3.0 has written no longer works: it is written as it is typed now, and nothing else with it.
#[test]
fn what_an_older_one_has_written() {
    let old = file("volume 65\nmode start 576i50  # start it so\ngeometry 288p50 x 2\n", "mode start 288p50\n");
    let new = old.replacen("mode start", "mode -s", 1);
    assert!(is_old(old.as_bytes()) && !is_old(new.as_bytes()));
    let s = with(&[("volume", 65)]);
    assert_eq!(text(update(Some(old.as_bytes()), &s, &[]).unwrap()), new);
    assert_eq!(update(Some(new.as_bytes()), &s, &[]).unwrap().text, None);
    // With the next change, too, and a mode that was chosen since then counts.
    let mut s = with(&[("volume", 40)]);
    s.start = Some("480i60");
    assert_eq!(text(update(Some(old.as_bytes()), &s, &keys(&["volume"])).unwrap()), new.replace("volume 65", "volume 40"));
    assert_eq!(text(update(Some(old.as_bytes()), &s, &keys(&["mode start"])).unwrap()), new.replacen("mode -s 576i50", "mode -s 480i60", 1));
    // Alone it still runs without a note, lines of other systems stay so, and those of the user are theirs.
    assert!(is_alone(file("mode start 576i50\n", "").as_bytes()));
    assert!(text(update(Some(old.replace('\n', "\r\n").as_bytes()), &with(&[]), &[]).unwrap()).contains("\r\nmode -s 576i50  # start it so\r\n"));
    for none in ["mode start 288p50\n", &file("volume 3\n", "mode start 288p50\n"), &old.replace(END, "")] {
        assert!(!is_old(none.as_bytes()), "{none}");
    }
}

#[test]
fn only_the_line_of_what_was_changed_changes() {
    let old = format!("#!/bin/sh\n\necho first\n{}", file("# quiet, please\nvolume 65  # for the night\n  echo 'mine' ; volume 3\nkeyboard French\nmystery\nä\n", "volume\nrun ringlet"));
    let now = with(&[("volume", 40), ("keyboard", 2), ("drive-sound", 1)]);
    let new = update(Some(old.as_bytes()), &now, &keys(&["volume"])).unwrap();
    assert!(!new.is_new);
    // Another line in the part was written by hand and hasn't run yet: it stays, too.
    assert_eq!(text(new), old.replace("volume 65  #", "volume 40  #"));
    // The same once more, and it is as it should be.
    let same = old.replace("volume 65  #", "volume 40  #");
    assert_eq!(update(Some(same.as_bytes()), &now, &keys(&["volume"])).unwrap().text, None);
    // A new line has its place in the order of `set -p`, or comes last.
    let new = text(update(Some(old.as_bytes()), &with(&[("volume", 65), ("letters", 2), ("status", 0)]), &keys(&["letters", "status"])).unwrap());
    assert!(new.contains("letters large\nkeyboard French\n") || new.contains("\nletters large\n"), "{new}");
    assert!(new.contains(&format!("status off\n{END}")), "{new}");
    // Back to how Flyback came: the line goes, and a note behind it stays.
    let new = text(update(Some(old.as_bytes()), &with(&[("keyboard", 3)]), &keys(&["volume"])).unwrap());
    assert_eq!(new, old.replace("volume 65  # for the night", "# for the night"));
    // Several lines of the same are one again.
    let old = file("volume 1\nset volume = 2\necho x\nvolume=3\n", "");
    assert_eq!(text(update(Some(old.as_bytes()), &now, &keys(&["volume"])).unwrap()), file("volume 40\necho x\n", ""));
    // Line ends as in the part.
    let old = file("volume 1\n", "echo\n").replace('\n', "\r\n");
    assert_eq!(text(update(Some(old.as_bytes()), &now, &keys(&["volume"])).unwrap()), old.replace("volume 1", "volume 40"));
    // The last line of the file is the end of the part and doesn't end itself. Bytes that aren't UTF-8 are somebody's letters, too.
    let old = [b"\xE4\xF6\n".as_slice(), BEGIN.as_bytes(), b"\nvolume 1\n\xFC\n", END.as_bytes()].concat();
    let new = update(Some(&old), &now, &keys(&["volume"])).unwrap().text.unwrap();
    assert_eq!(new, [b"\xE4\xF6\n".as_slice(), BEGIN.as_bytes(), b"\nvolume 40\n\xFC\n", END.as_bytes()].concat());
    // Somebody has put the part elsewhere, and written its lines in capitals.
    let old = format!("echo a\n  {}\t\nvolume 1\n{}\necho b\n", BEGIN.to_uppercase(), END.to_uppercase());
    assert_eq!(text(update(Some(old.as_bytes()), &now, &keys(&["volume"])).unwrap()), old.replace("volume 1", "volume 40"));
}

#[test]
fn in_doubt_the_file_stays() {
    let s = with(&[("volume", 65)]);
    let why = |old: &[u8]| update(Some(old), &s, &keys(&["volume"])).unwrap_err();
    let whole = file("volume 1\n", "echo\n");
    assert_eq!(why(whole.replace(END, "").as_bytes()), Left::NoEnd);
    assert_eq!(why(whole.replace(BEGIN, "# -- something --").as_bytes()), Left::NoBegin);
    assert_eq!(why(format!("{END}\nvolume 1\n{BEGIN}\n").as_bytes()), Left::NoBegin);
    assert_eq!(why(format!("{whole}{whole}").as_bytes()), Left::Twice);
    assert_eq!(why(format!("{BEGIN}\n{whole}").as_bytes()), Left::Twice);
    assert_eq!(why(format!("{whole}{END}\n").as_bytes()), Left::Twice);
    assert_eq!(why(format!("{BEGIN}\n{BEGIN}\n").as_bytes()), Left::NoEnd);
    assert_eq!(why(b"echo\0\n"), Left::NoText);
    assert_eq!(why(&"v\0o\0l\0".repeat(9).into_bytes()), Left::NoText);
    assert_eq!(why(&vec![b'#'; LARGEST + 1]), Left::TooLarge);
    // With the sign that some editors begin a file with.
    assert!(update(Some(format!("\u{FEFF}{whole}").as_bytes()), &s, &keys(&["volume"])).unwrap().text.is_some() && is_alone(format!("\u{FEFF}{}", file("volume 1\n", "")).as_bytes()));
    for damaged in [whole.replace(END, ""), whole.replace(BEGIN, ""), format!("{whole}{whole}")] {
        assert!(!is_alone(damaged.as_bytes()));
    }
}

#[test]
fn lines_of_ones_own_win_and_it_says_so() {
    let s = with(&[("volume", 65), ("tick", 2), ("tick-pitch", 800), ("wifi", 1)]);
    let all = keys(&["volume", "tick", "wifi", "zone", "geometry 288p50"]);
    let against = |below: &str| update(Some(file("volume 65\ntick beep pitch 800\nset wifi on\n", below).as_bytes()), &s, &all).unwrap().against.into_iter().map(|a| (a.line - 5, a.text)).collect::<Vec<_>>();
    for (below, says) in [
        ("volume 60", vec![(1, "volume 60")]), ("echo\n\nvolume = 60  # loud\n", vec![(3, "volume = 60")]), ("set volume 60\n", vec![(1, "set volume 60")]),
        // The same as it is now, also if an earlier one says something else.
        ("volume 65\n", vec![]), ("volume 60\nvolume=65\n", vec![]), ("volume 65\nvolume 60\n", vec![(2, "volume 60")]),
        ("tick beep\n", vec![]), ("tick BEEP pitch 800\n", vec![]), ("tick beep pitch 900\n", vec![(1, "tick beep pitch 900")]), ("tick-pitch 900\n", vec![(1, "tick-pitch 900")]),
        ("wifi on\n", vec![]), ("wifi off\n", vec![(1, "wifi off")]), ("set wifi off\n", vec![(1, "set wifi off")]), ("wifi join home\n", vec![]),
        ("zone cet\n", vec![(1, "zone cet")]), ("zone utc\n", vec![]), ("geometry 288p50 x 2\n", vec![(1, "geometry 288p50 x 2")]), ("geometry 288p50 x 0 width 0%\n", vec![(1, "geometry 288p50 x 0 width 0%")]), ("geometry 288p50 x 0 y +0\n", vec![]), ("geometry x 2\n", vec![]),
        // Nobody knows when these run, or what they do.
        ("if true; then\n  volume 60\nfi\n", vec![]), ("volume $loud\n", vec![]), ("volume\n", vec![]), ("echo volume 60\n", vec![]), ("# volume 60\n", vec![]), ("volume 60 | cat\n", vec![]),
        ("letters large\n", vec![]),
    ] {
        assert_eq!(against(below), says.iter().map(|(n, t)| (*n, t.to_string())).collect::<Vec<_>>(), "{below}");
    }
    // Above the part it loses.
    assert!(update(Some(format!("volume 60\n{}", file("volume 65\n", "")).as_bytes()), &s, &all).unwrap().against.is_empty());
    // Also with a part that is new.
    let new = update(Some(b"volume 60\n"), &s, &all).unwrap();
    assert!(new.is_new && new.against.len() == 1 && new.against[0].line == 8, "{new:?}");
}

#[test]
fn what_was_changed() {
    let mut a = Settings::default();
    assert!(differing(&a, &a).is_empty());
    let before = a;
    set(&mut a, &[("volume", 3), ("tick-pitch", 900), ("saver-after", 5), ("effect", 1), ("effect-glow", 3), ("effect", 0), ("sound-out", 1), ("bluetooth", 1)]);
    a.zone = flyback_home::Zone::Central;
    a.start = Some("576i50");
    a.set_place(Mode::from_name("288p50").unwrap(), Place { x: 2, y: 0, wide: 0, high: 0 });
    assert_eq!(differing(&before, &a), ["volume", "effect", "tick", "saver", "sound-out", "bluetooth", "zone", "mode start", "geometry 288p50"]);
    assert_eq!(differing(&a, &before), differing(&before, &a));
    // That one would be the last thing the file says.
    let off = with(&[("autoexec", 0)]);
    assert!(differing(&before, &off).is_empty() && update(None, &off, &keys(&["autoexec", "volume"])).unwrap().text.is_none());
}

#[test]
fn whether_there_is_anything_else() {
    for (text, alone) in [
        (file("volume 1\n\n# hm\nset saver clock after 5\n", "\n# nothing\n"), true), (format!("#!/bin/sh\n{}", file("", "")), true), (file("volume 1\n", "volume 2\n"), false), (file("volume 1\nrun ringlet\n", ""), false), (file("saver clock\n", ""), false), (file("volume 1; run x\n", ""), false),
        ("volume 1\n".into(), false), (String::new(), false), ("echo\n".to_string() + &file("", ""), false),
    ] {
        assert_eq!(is_alone(text.as_bytes()), alone, "{text}");
    }
}

/// Whatever is in the file: all lines but those of the setting stay in their order, and a second time nothing changes.
#[test]
fn odd_files() {
    let pieces: [&[u8]; 22] = [
        BEGIN.as_bytes(), END.as_bytes(), b"volume 1", b"volume=2", b"  volume 3 # x", b"keyboard US", b"\n", b"\n", b"\r\n", b"\n", b"\n", b"#!/bin/sh", b"\xEF\xBB\xBF", b"\xFF\xFE", b" ", b"set ", b"zone", b"geometry 288p50 x", b"'", b"# --- settings", b"= = =", b"volume",
    ];
    let (mut seed, mut written) = (7u32, 0);
    let mut dice = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    let both = [40, 100].map(|v| with(&[("volume", v), ("letters", 2)]));
    for _ in 0..15_000 {
        let old: Vec<u8> = (0..dice(24)).flat_map(|_| pieces[dice(pieces.len())].iter().copied()).collect();
        let now = both[dice(2)];
        let Ok(done) = update(Some(&old), &now, &keys(&["volume"])) else { continue };
        let Some(new) = done.text else { continue };
        written += 1;
        let others = |data: &[u8]| {
            let text = String::from_utf8_lossy(data).replace('\r', "\n").replace('\u{FEFF}', "");
            let own = [BEGIN, END, "letters large"];
            text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains("volume") && !l.starts_with("# x") && !l.starts_with("# Flyback changes") && !l.starts_with("# Your own lines") && !own.contains(l)).map(String::from).collect::<Vec<_>>()
        };
        assert_eq!(others(&new), others(&old), "{:?}\n{:?}", String::from_utf8_lossy(&old), String::from_utf8_lossy(&new));
        assert_eq!(new.windows(3).filter(|w| w == b"\xEF\xBB\xBF").count(), old.windows(3).filter(|w| w == b"\xEF\xBB\xBF").count());
        assert_eq!(new.starts_with(b"\xEF\xBB\xBF"), old.starts_with(b"\xEF\xBB\xBF"));
        let again = update(Some(&new), &now, &keys(&["volume"])).unwrap();
        assert_eq!((again.text, again.is_new), (None, false), "{:?}", String::from_utf8_lossy(&new));
    }
    assert!(written > 1500, "{written}");
}
