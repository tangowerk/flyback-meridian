//! The music player with a folder of songs: what comes after what, and that nobody hears a gap.

use luneo_beam_emu::{Emulator, Input, MOST, Progress, Roms, System, Told, Wish};
use luneo_beam_emu_check::songs;
use std::task::Poll;

const RIGHT: u8 = 0x4F;
const LEFT: u8 = 0x50;
const DOWN: u8 = 0x51;
const ENTER: u8 = 0x28;
const SPACE: u8 = 0x2C;
const ESCAPE: u8 = 0x29;

/// A player and the folder on the card.
struct Table {
    e: Emulator,
    files: Vec<(String, Vec<u8>)>,
    /// The answer comes after so many pictures.
    slow: u32,
    wish: Option<(Wish, u32)>,
    sound: Vec<[i16; 2]>,
}

impl Table {
    fn new(files: Vec<(&str, Vec<u8>)>, first: usize) -> Self {
        let files: Vec<_> = files.into_iter().map(|(n, d)| (n.to_string(), d)).collect();
        let e = Emulator::load(System::Player, &files[first].0, &files[first].1, &Roms::default(), 48_000, None).unwrap();
        Self { e, files, slow: 0, wish: None, sound: Vec::new() }
    }

    fn picture(&mut self, key: Option<u8>) {
        let mut input = Input::default();
        key.into_iter().for_each(|k| input.keys.set(k, true));
        self.e.run_frame(&input, &mut self.sound);
        if let Some((wish, wait)) = self.wish.take() {
            assert_eq!(self.e.wants(), None, "a second wish");
            if wait > 0 {
                self.wish = Some((wish, wait - 1));
                return;
            }
            let told = match wish {
                Wish::Names => Told::Names(self.files.iter().map(|(n, d)| (n.clone(), d.len() as u64)).collect()),
                Wish::Read { file, from, len } => {
                    assert!(len <= MOST);
                    match self.files.iter().find(|(n, _)| *n == file) {
                        Some((_, data)) => Told::Read(data.iter().skip(from as usize).take(len).copied().collect()),
                        None => Told::Failed("no such file".into()),
                    }
                }
                Wish::Write { .. } | Wish::Journal => panic!("it never writes"),
            };
            self.e.told(&told);
        }
        self.wish = self.e.wants().map(|w| (w, self.slow));
    }

    fn pictures(&mut self, n: usize) {
        (0..n).for_each(|_| self.picture(None));
    }

    fn press(&mut self, key: u8) {
        self.picture(Some(key));
        self.pictures(1);
    }

    fn text(&mut self, path: &str) -> String {
        let mut data = [0; 60];
        let Poll::Ready(Ok(n)) = self.e.inside().read(path, 0, &mut data) else { panic!("{path}") };
        String::from_utf8(data[..n].to_vec()).unwrap()
    }

    fn write(&mut self, path: &str, value: &str) {
        assert_eq!(self.e.inside().write(path, 0, value.as_bytes()), Poll::Ready(Ok(())), "{path}");
    }

    fn number(&mut self, path: &str) -> usize {
        self.text(path).parse().unwrap()
    }

    fn name(&mut self) -> String {
        self.text("memory").lines().next().unwrap().into()
    }
}

/// eight.mod, heavy.xm, probe.mod, probe.xm.
fn folder() -> Vec<(&'static str, Vec<u8>)> {
    let mut all = songs::all();
    all.sort_by_key(|(n, _)| *n);
    all
}

#[test]
fn the_next_song_begins_with_the_next_sample() {
    // The third one takes 4 patterns of 64 rows of 6 ticks at 50 Hz.
    const LONG: usize = 4 * 64 * 6 * 960;
    for slow in [0, 7] {
        let mut t = Table::new(folder(), 2);
        t.slow = slow;
        t.pictures(LONG / 958 + 200);
        assert_eq!(t.name(), "probe.xm");
        let mut alone = Table::new(folder(), 3);
        alone.pictures(200);
        // Once the last of the old one is gone.
        let from = 48_000 * 4 / 10;
        let off = (from..150 * 958).map(|i| t.sound[LONG + i][0].abs_diff(alone.sound[i][0])).max().unwrap();
        assert!(off < 3, "{off}");
        assert!(alone.sound[from..].iter().any(|s| s[0] > 1000));
        // Loud before, and no silence between.
        assert!(t.sound[LONG - 3000..LONG + 3000].chunks(1000).all(|c| c.iter().any(|s| s[0].abs() > 300)));
    }
}

#[test]
fn keys() {
    let mut t = Table::new(folder(), 0);
    t.pictures(20);
    assert_eq!((t.name().as_str(), t.number("song/songs"), t.number("song/number")), ("eight.mod", 4, 1));
    t.press(RIGHT);
    t.pictures(10);
    assert_eq!(t.name(), "heavy.xm");
    // Twice at once, and all around.
    t.press(LEFT);
    t.press(LEFT);
    t.pictures(20);
    assert_eq!(t.name(), "probe.xm");
    // The first press only shows the list.
    t.press(DOWN);
    t.press(DOWN);
    t.press(DOWN);
    t.press(ENTER);
    t.pictures(20);
    assert_eq!((t.name().as_str(), t.number("song/paused")), ("heavy.xm", 0));
    t.press(SPACE);
    t.pictures(2);
    assert_eq!(t.number("song/paused"), 1);
    let (seconds, before) = (t.number("song/row"), t.sound.len());
    t.pictures(50);
    assert!(t.sound[before..].iter().all(|s| *s == [0; 2]) && t.number("song/row") == seconds);
    t.press(ENTER);
    t.pictures(50);
    assert!(t.number("song/paused") == 0 && t.number("song/row") != seconds);
    t.write("song/number", "3");
    t.pictures(20);
    assert_eq!(t.name(), "probe.mod");
    t.write("song/order", "2");
    t.pictures(2);
    assert_eq!((t.number("song/order"), t.number("song/seconds")), (2, 15));
    // All silent.
    (1..=4).for_each(|i| t.write(&format!("mute/0{i}"), "1"));
    t.pictures(3);
    let before = t.sound.len();
    t.pictures(50);
    assert!(t.sound[before..].iter().all(|s| *s == [0; 2]));
}

#[test]
fn a_state_brings_its_song_back() {
    let mut t = Table::new(folder(), 0);
    t.pictures(20);
    t.press(RIGHT);
    t.pictures(200);
    let state = t.e.save_state();
    let mut other = Table::new(folder(), 0);
    other.slow = 3;
    other.e.load_state(&state).unwrap();
    // Also from a state that was made before the song was there again.
    other.pictures(2);
    let again = other.e.save_state();
    other.e.load_state(&again).unwrap();
    other.wish = None;
    other.pictures(60);
    assert_eq!(other.name(), "heavy.xm");
    let first = other.sound.iter().position(|s| *s != [0; 2]).unwrap();
    let from = t.sound.len();
    t.pictures(100);
    let there = t.sound[from..].iter().position(|s| *s != [0; 2]).unwrap();
    assert!(t.sound[from + there..][..30_000].iter().zip(&other.sound[first..]).all(|(a, b)| a[0].abs_diff(b[0]) < 3));
    // Its file has gone: the one it was started with.
    let mut gone = Table::new(folder(), 0);
    gone.files.remove(1);
    gone.e.load_state(&state).unwrap();
    gone.pictures(20);
    assert_eq!(gone.name(), "eight.mod");
    assert!(gone.sound.iter().any(|s| s[0] > 1000));
}

#[test]
fn what_cannot_be_played_is_left_out() {
    let mut files = folder();
    files[1].1 = b"no song at all".to_vec();
    let mut t = Table::new(files, 0);
    t.pictures(20);
    t.press(RIGHT);
    t.pictures(20);
    assert_eq!(t.name(), "probe.mod");
    // Nobody else there: from its start.
    let mut t = Table::new(folder()[..1].to_vec(), 0);
    t.pictures(100);
    t.press(RIGHT);
    assert!(t.number("song/seconds") == 0 && t.name() == "eight.mod");
}

#[test]
fn escape_ends_it_but_not_its_state() {
    let mut t = Table::new(folder(), 0);
    t.pictures(100);
    assert_eq!(*t.e.progress(), Progress::Running);
    t.press(ESCAPE);
    assert_eq!(*t.e.progress(), Progress::Over);
    let state = t.e.save_state();
    let mut again = Table::new(folder(), 0);
    again.e.load_state(&state).unwrap();
    again.pictures(1);
    assert_eq!(*again.e.progress(), Progress::Running);
    assert!((1..3).contains(&again.number("song/seconds")));
}
