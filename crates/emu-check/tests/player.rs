//! The music player with a folder of songs: what comes after what, and that nobody hears a gap.

use flyback_emu::{Emulator, Input, MOST, Progress, Roms, System, Told, Wish};
use flyback_emu_check::songs;
use badline_core::c64::{C64, Roms as CoreRoms, psid::SidTune, sid::SidModel};
use badline_core::cpu::Bus;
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
                Wish::Names => Told::Names(self.files.iter().filter(|(n, _)| !n.starts_with('/')).map(|(n, d)| (n.clone(), d.len() as u64)).collect()),
                Wish::Read { file, from, len } => {
                    assert!(len <= MOST);
                    match self.files.iter().find(|(n, _)| *n == file) {
                        Some((_, data)) => Told::Read(data.iter().skip(from as usize).take(len).copied().collect()),
                        None => Told::Failed("no such file".into()),
                    }
                }
                _ => panic!("it never writes"),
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
    all.retain(|(n, _)| !n.ends_with(".sid") && *n != "early.mod");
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
    // For the shell's status line.
    assert!(t.text("song/now").starts_with("0 ") && t.text("song/now").splitn(4, ' ').count() == 4, "{}", t.text("song/now"));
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

/// The same tune in the whole C64 of badline, which has its own way to start a SID file: mono, 48 kHz.
fn in_a_c64(file: &[u8], song: u16, seconds: usize) -> Vec<f32> {
    // What the interrupts of such music need of the KERNAL, as long as there: where a sample gets between two writes of a voice depends on it.
    let mut kernal = vec![0x60; 0x2000];
    for (at, code) in [
        (0xFF48, &[0x48, 0x8A, 0x48, 0x98, 0x48, 0xBA, 0xBD, 0x04, 0x01, 0x29, 0x10, 0xF0, 0x03, 0x6C, 0x16, 0x03, 0x6C, 0x14, 0x03][..]),
        (0xFE43, &[0x78, 0x6C, 0x18, 0x03]),
        (0xEA81, &[0x68, 0xA8, 0x68, 0xAA, 0x68, 0x40]),
        (0xFFFA, &[0x43, 0xFE, 0, 0, 0x48, 0xFF]),
    ] {
        kernal[at - 0xE000..][..code.len()].copy_from_slice(code);
    }
    let mut m = C64::new(CoreRoms::new(&[0; 0x2000], &kernal, &[0; 0x1000]).unwrap());
    let tune = SidTune::parse(file).unwrap();
    m.set_sid_model(if tune.flags >> 4 & 3 == 2 { SidModel::Mos8580 } else { SidModel::Mos6581 });
    m.set_audio_rate(48_000);
    // As after the start, with the picture on.
    m.bus.write(0xD011, 0x1B);
    if tune.rsid {
        // One that has its own interrupts begins with a picture, as in the player: badline's routine before it takes 19 cycles.
        m.run_cycles(312 * 63 - 19);
        m.take_audio_stereo();
    }
    m.bus.write(0xD418, 15);
    // The first timer as the KERNAL leaves it.
    for (at, value) in [(0xDC04, 0x25), (0xDC05, 0x40), (0xDC0D, 0x81), (0xDC0E, 0x11)] {
        m.bus.write(at, value);
    }
    m.start_sid_tune(&tune, song).unwrap();
    m.run_cycles(seconds as u64 * 985_249);
    m.take_audio_stereo().0
}

/// How like each other two pieces are, 1: but for the volume the same. The second one may begin up to `late` samples later or earlier.
fn likeness(one: &[f32], other: &[f32], late: usize) -> (f64, isize) {
    let part = &one[late..one.len() - late];
    let power = |s: &[f32]| s.iter().map(|s| *s as f64 * *s as f64).sum::<f64>();
    (0..=2 * late)
        .map(|from| {
            let there = &other[from..from + part.len()];
            let both: f64 = part.iter().zip(there).map(|(a, b)| *a as f64 * *b as f64).sum();
            (both / (power(part) * power(there)).sqrt().max(1e-9), from as isize - late as isize)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

#[test]
fn a_sid_file_sounds_as_in_a_whole_c64() {
    let new = songs::Head { flags: 0b10_01_00, ..songs::PSID };
    // The tune, and for how many seconds it can be compared: that all writes are the same is tested beside the player (sid.rs), but a few cycles
    // more or less in front of one are another phase of a voice, and after a while another sound.
    for (head, song, seconds) in [(songs::PSID, 1, 6), (songs::PSID, 2, 3), (songs::PSID, 3, 3), (new, 1, 6), (songs::RSID, 1, 6), (songs::SAMPLES, 1, 5), (songs::TWO, 1, 6), (songs::THREE, 1, 6)] {
        let file = songs::sid(head);
        let mut t = Table::new(vec![("a.sid", file.clone())], 0);
        t.write("song/tune", &song.to_string());
        t.pictures(seconds * 50 + 5);
        let ours: Vec<f32> = t.sound.iter().map(|s| (s[0] as f32 + s[1] as f32) / 65536.0).collect();
        let whole = in_a_c64(&file, song, seconds + 1);
        for part in (0..seconds).map(|s| s * 48_000..(s + 1) * 48_000) {
            let (like, late) = likeness(&ours[part.clone()], &whole[part.clone()], 100);
            println!("{} {song} {part:?}: {like} {late}", head.title);
            assert!(like > 0.9 && late.abs() < 8, "{} {song} {part:?}: {like} {late}", head.title);
        }
    }
}

/// Loud and silent pictures: whether there was a sound in the last second.
fn sounds(t: &Table) -> bool {
    t.sound[t.sound.len() - 48_000..].iter().any(|s| s[0].abs() > 200)
}

#[test]
fn the_tunes_of_a_sid_file() {
    let files = vec![("a.sid", songs::sid(songs::PSID)), ("b.sid", songs::sid(songs::TWO)), ("c.mod", folder().remove(0).1)];
    let mut t = Table::new(files, 0);
    t.pictures(100);
    let at = |t: &mut Table| (t.name(), t.number("song/tune"));
    assert_eq!((at(&mut t), t.text("song/title"), t.text("song/author")), (("a.sid".into(), 1), "Three Voices".into(), "flyback".into()));
    assert!(sounds(&t));
    // Its time is up: softer first, then the next tune, which ends by itself some seconds later, and the third one.
    t.write("song/length", "6");
    t.pictures(195);
    assert_eq!(at(&mut t).1, 1);
    let loud = |s: &[[i16; 2]]| s.iter().map(|s| s[0].unsigned_abs()).max().unwrap();
    assert!(loud(&t.sound[t.sound.len() - 4000..]) < loud(&t.sound[48_000..96_000]) / 4);
    t.pictures(10);
    assert_eq!(at(&mut t).1, 2);
    t.write("song/length", "0");
    t.pictures(400);
    assert_eq!((at(&mut t).1, t.number("song/seconds") < 4), (3, true));
    // Then the next file, by its time or by hand, and back.
    t.press(RIGHT);
    t.pictures(10);
    assert_eq!((at(&mut t), t.number("song/channels")), (("b.sid".into(), 1), 6));
    t.press(RIGHT);
    assert_eq!(at(&mut t).1, 2);
    t.press(LEFT);
    t.press(LEFT);
    t.pictures(10);
    assert_eq!(at(&mut t).0, "a.sid");
    t.write("song/tune", "3");
    t.write("song/length", "1");
    t.pictures(80);
    assert_eq!(at(&mut t).0, "b.sid");
    // Endless.
    t.write("song/length", "0");
    t.pictures(100);
    assert_eq!(at(&mut t), ("b.sid".into(), 1));
}

#[test]
fn a_sid_file_alone_goes_on() {
    let mut t = Table::new(vec![("a.sid", songs::sid(songs::PSID))], 0);
    t.write("song/length", "2");
    t.write("song/tune", "3");
    t.pictures(200);
    assert!(sounds(&t) && t.number("song/seconds") >= 3);
    // The short one comes again.
    t.write("song/tune", "2");
    t.write("song/again", "1");
    t.pictures(400);
    assert!(t.number("song/tune") == 2 && t.number("song/seconds") < 7);
}

/// Its samples never stop: with an 8580 that is hardly heard, and over; with a 6581 it is loud and goes on. Music isn't cut short.
#[test]
fn a_soft_tone_is_an_end() {
    for (chip, tune, seconds, then) in [("2", 2, 20, 3), ("1", 2, 20, 2), ("2", 1, 60, 1), ("1", 1, 60, 1)] {
        let mut t = Table::new(vec![("a.sid", songs::sid(songs::SAMPLES))], 0);
        t.write("sound/chip", chip);
        t.write("song/tune", &tune.to_string());
        t.pictures(seconds * 50);
        assert_eq!(t.number("song/tune"), then, "chip {chip}, tune {tune}");
    }
}

#[test]
fn chips_and_voices() {
    let one = |values: &[(&str, &str)]| {
        let mut t = Table::new(vec![("a.sid", songs::sid(songs::PSID))], 0);
        values.iter().for_each(|(path, value)| t.write(path, value));
        t.pictures(60);
        t.sound
    };
    let file = one(&[]);
    assert!(file == one(&[("sound/chip", "1")]) && file != one(&[("sound/chip", "2")]));
    let mutes = [("mute/01", "1"), ("mute/02", "1"), ("mute/03", "1")];
    let loud = |sound: &[[i16; 2]]| sound[24_000..].iter().map(|s| s[0].unsigned_abs()).max().unwrap();
    assert!(loud(&one(&mutes)) < 100 && loud(&one(&mutes[..2])) > 500, "{} {}", loud(&one(&mutes)), loud(&one(&mutes[..2])));
}

/// One from before there were SID files: the same without what is set for them.
#[test]
fn an_old_state_is_taken() {
    let mut t = Table::new(folder(), 0);
    t.pictures(100);
    let new = t.e.save_state();
    let mut old = new.clone();
    // Behind the head and the name of the file: its sum.
    let at = 20 + 2 + "eight.mod".len() + 8;
    old.drain(at..at + 3);
    old[3] = b'1';
    let sum = flyback_emu::sum(&old[20..]).to_le_bytes();
    old[12..20].copy_from_slice(&sum);
    let mut again = Table::new(folder(), 0);
    again.e.load_state(&old).unwrap();
    assert!(again.e.save_state() == new);
}

/// Started with a song, left in a SID file further on in the folder, on after the power was off.
#[test]
fn a_state_of_another_file() {
    let files = || vec![("a.xm", songs::all().into_iter().find(|(n, _)| *n == "probe.xm").unwrap().1), ("b.sid", songs::sid(songs::PSID))];
    let mut t = Table::new(files(), 0);
    t.pictures(20);
    t.press(RIGHT);
    t.pictures(20);
    t.write("song/tune", "3");
    t.write("sound/chip", "1");
    t.pictures(100);
    let state = t.e.save_state();
    t.sound.clear();
    t.pictures(50);
    let mut again = Table::new(files(), 0);
    again.e.load_state(&state).unwrap();
    again.pictures(20);
    assert_eq!((again.name(), again.number("song/tune"), again.text("song/title")), ("b.sid".into(), 3, "Three Voices".into()));
    again.pictures(50);
    assert!(sounds(&again));
}

/// As large as a file: what is behind a song in it doesn't matter.
fn large(mut song: Vec<u8>, mb: usize) -> Vec<u8> {
    song.resize(mb << 20, 0);
    song
}

/// Two that have no room side by side: the first one goes before the second one comes, and is there again if that can't be played.
#[test]
fn large_songs() {
    let all = folder();
    let song = |i: usize, mb: usize| large(all[i].1.clone(), mb);
    let mut t = Table::new(vec![("a.mod", song(0, 9)), ("b.mod", song(2, 10))], 0);
    t.pictures(100);
    assert!(t.sound.iter().any(|s| s[0] > 1000));
    t.press(RIGHT);
    t.pictures(10);
    // Not there yet, but it is what the person wants.
    assert_eq!(t.name(), "a.mod");
    let state = t.e.save_state();
    t.pictures(150);
    assert_eq!(t.name(), "b.mod");
    for loading in [false, true] {
        let mut other = Table::new(t.files.iter().map(|(n, d)| (if n == "a.mod" { "a.mod" } else { "b.mod" }, d.clone())).collect(), 0);
        if loading {
            other.pictures(10);
            other.press(RIGHT);
            other.pictures(10);
            other.wish = None;
        }
        other.e.load_state(&state).unwrap();
        other.pictures(150);
        assert_eq!(other.name(), "b.mod");
        assert!(other.sound.iter().rev().take(48_000).any(|s| s[0] > 1000));
    }
    // One that can't be played.
    let mut t = Table::new(vec![("a.mod", song(0, 9)), ("b.mod", large(b"nothing".to_vec(), 10))], 0);
    t.pictures(10);
    t.press(RIGHT);
    t.pictures(20);
    assert_eq!(t.number("song/channels"), 0);
    t.pictures(200);
    let from = t.sound.len();
    t.pictures(100);
    assert!(t.name() == "a.mod" && t.sound[from..].iter().any(|s| s[0] > 1000));
}

/// The files aren't as they were when the folder was read.
#[test]
fn files_change_meanwhile() {
    let mut t = Table::new(folder(), 0);
    t.pictures(2);
    // Larger, shorter, gone.
    let all = std::mem::take(&mut t.files);
    t.files = all.into_iter().map(|(n, d)| (n.clone(), if n == "heavy.xm" { large(d, 14) } else if n == "probe.mod" { d[..500].to_vec() } else { d })).filter(|f| f.0 != "probe.xm").collect();
    for _ in 0..3 {
        t.press(RIGHT);
        t.pictures(100);
        assert_eq!(t.name(), "eight.mod");
    }
    let from = t.sound.len();
    t.pictures(100);
    assert!(t.sound[from..].iter().any(|s| s[0] > 1000));
    // Nobody can read the folder, or there is nothing in it.
    let mut t = Table::new(folder(), 0);
    t.files.clear();
    t.pictures(20);
    [RIGHT, LEFT, DOWN, DOWN, ENTER].into_iter().for_each(|k| t.press(k));
    assert_eq!((t.name().as_str(), t.number("song/songs")), ("eight.mod", 0));
}

#[test]
fn what_is_set_within_is_told() {
    let mut t = Table::new(folder(), 0);
    let all = |t: &Table| (0..5).map(|i| t.e.option(i).unwrap()).collect::<Vec<_>>();
    assert_eq!(all(&t), System::Player.standard().collect::<Vec<_>>());
    // Tab, and R.
    t.press(0x2B);
    t.press(0x15);
    t.write("sound/volume", "68");
    t.write("song/length", "0");
    assert_eq!(all(&t), [0, 5, 1, 7, 1]);
    t.write("song/length", "280");
    assert_eq!(all(&t)[1], 3);
    // It stays as exact as it was said.
    assert_eq!(t.number("sound/volume"), 68);
}

/// Of the collection's list, somewhere on the card: 5 MB, a piece at a time.
#[test]
fn lengths_from_the_list() {
    // The sum of the first file.
    let ours = "c8008583d64e496fb74b75a8fbfabc21=0:04 0:07.5 1:00\r\n";
    let other = "; /MUSICIANS/A/Abc.sid\r\n0123456789abcdef0123456789abcdef=1:02 0:03.456\r\n";
    let list = [&other.repeat(40_000)[..], ours, &other.repeat(20_000)].concat().into_bytes();
    let files = vec![("a.sid", songs::sid(songs::PSID)), ("b.sid", songs::sid(songs::TWO)), ("/music/DOCUMENTS/Songlengths.md5", list)];
    let mut t = Table::new(files, 0);
    assert_eq!(t.number("song/seconds-all"), 180);
    t.pictures(100);
    // Three more, in which it gets softer.
    assert_eq!((t.number("song/seconds-all"), t.number("song/tune")), (7, 1));
    t.pictures(260);
    assert_eq!((t.number("song/seconds-all"), t.number("song/tune")), (11, 2));
    // Endless stays endless, and a file that isn't in it is as long as people say.
    t.write("song/length", "0");
    assert_eq!(t.number("song/seconds-all"), 0);
    t.write("song/length", "120");
    t.write("song/number", "2");
    t.pictures(200);
    assert_eq!((t.name(), t.number("song/seconds-all")), ("b.sid".into(), 120));
    t.write("song/number", "1");
    t.pictures(200);
    assert_eq!(t.number("song/seconds-all"), 7);
}
