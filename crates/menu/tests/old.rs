//! What version 0.2.0 has written to a card is still understood, and a kernel of 0.2.0 understands what is written now.

use luneo_beam_menu::{PART, Settings};

const OLD: &[u8] = include_bytes!("old/settings-0.2.0.cfg");

#[test]
fn settings_of_0_2_0() {
    let s = Settings::read(OLD).expect("they are read");
    assert_eq!((s.number, s.volume, s.start, s.large, s.keyboard.code()), (4_000_000_000, 35, Some("240p60-384"), true, "us"));
    let now = s.write();
    // The first line of each part and its sum are how the other one knows it. Lines may come on top, none of the old ones is gone.
    for (old, new) in OLD.chunks(PART).zip(now.chunks(PART)) {
        let (old, new) = (std::str::from_utf8(old).unwrap(), std::str::from_utf8(new).unwrap());
        assert_eq!(old.lines().next(), new.lines().next());
        for line in old.lines().filter(|l| !l.starts_with("sum ")) {
            assert!(new.lines().any(|l| l == line), "{line}");
        }
    }
}
