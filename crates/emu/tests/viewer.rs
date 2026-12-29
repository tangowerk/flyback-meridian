//! The picture viewer with a folder of its own, as the kernel has one on the card.

use std::task::Poll;

use luneo_beam_emu::{Emulator, Input, MOST, Mouse, Pad, Progress, Roms, System, Told, Wish};

/// A BMP of one colour with a white frame.
fn bitmap(width: u32, height: u32, colour: [u8; 3]) -> Vec<u8> {
    let mut data = b"BM".to_vec();
    [0, 0, 54, 40, width, height, 24 << 16 | 1, 0, 0, 0, 0, 0, 0].iter().for_each(|n: &u32| data.extend(n.to_le_bytes()));
    for y in 0..height {
        let row = data.len();
        data.extend((0..width).flat_map(|x| if x < 7 || y < 7 || x >= width - 7 || y >= height - 7 { [255; 3] } else { [colour[2], colour[1], colour[0]] }));
        data.resize(row + (width as usize * 3).next_multiple_of(4), 0);
    }
    data
}

const RED: u32 = 0xC0_0000;
const GREEN: u32 = 0x00_C000;
const BLUE: u32 = 0x00_00C0;

struct Tv {
    viewer: Emulator,
    files: Vec<(&'static str, Vec<u8>)>,
    asked: Vec<Wish>,
    /// Modes in their order.
    modes: Vec<&'static str>,
}

fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("a.bmp", bitmap(1200, 900, [0xC0, 0, 0])), ("B.bmp", bitmap(320, 200, [0, 0xC0, 0])), ("c.bmp", bitmap(1000, 700, [0, 0, 0xC0])), ("d.jpg", b"\xFF\xD8\xFF nothing".to_vec()),
        ("notes.txt", b"no picture".to_vec()),
    ]
}

impl Tv {
    fn new(name: &str) -> Self {
        let files = files();
        let data = &files.iter().find(|f| f.0 == name).unwrap().1;
        let viewer = Emulator::load(System::Viewer, name, data, &Roms::default(), 48_000, None).unwrap();
        let mut tv = Self { viewer, files, asked: Vec::new(), modes: Vec::new() };
        while *tv.viewer.progress() == Progress::Starting {
            tv.run(&Input::default(), 1);
        }
        tv.wait(30);
        tv
    }

    fn run(&mut self, input: &Input, pictures: u32) {
        for _ in 0..pictures {
            self.viewer.run_frame(input, &mut Vec::new());
            let mode = self.viewer.screen().unwrap();
            if self.modes.last() != Some(&mode) {
                self.modes.push(mode);
            }
            if let Some(wish) = self.viewer.wants() {
                self.viewer.told(&match &wish {
                    Wish::Names => Told::Names(self.files.iter().map(|f| (f.0.to_string(), f.1.len() as u64)).collect()),
                    Wish::Read { file, from, len } => {
                        assert!(*len <= MOST);
                        match self.files.iter().find(|f| f.0 == file) {
                            Some((_, data)) => Told::Read(data[*from as usize..].iter().copied().take(*len).collect()),
                            None => Told::Failed("it is gone".to_string()),
                        }
                    }
                    Wish::Write { .. } | Wish::Journal => panic!("it only looks"),
                });
                self.asked.push(wish);
            }
        }
    }

    fn wait(&mut self, pictures: u32) {
        self.run(&Input::default(), pictures);
    }

    fn press(&mut self, pad: Pad) {
        self.run(&Input { pads: [pad, Pad::default()], ..Input::default() }, 2);
        self.wait(60);
    }

    fn picture(&self) -> Vec<u32> {
        let video = self.viewer.video();
        let mut all = vec![0; video.width * video.height];
        all.chunks_exact_mut(video.width).enumerate().for_each(|(y, line)| self.viewer.line(y, line));
        all
    }

    fn middle(&self) -> u32 {
        let video = self.viewer.video();
        self.picture()[video.height / 2 * video.width + video.width / 2]
    }

    fn value(&mut self, name: &str) -> String {
        let mut text = [0; 100];
        let Poll::Ready(Ok(n)) = self.viewer.inside().read(name, 0, &mut text) else { panic!("{name}") };
        String::from_utf8(text[..n].to_vec()).unwrap()
    }

    fn write(&mut self, name: &str, value: &str) -> bool {
        self.viewer.inside().write(name, 0, value.as_bytes()) == Poll::Ready(Ok(()))
    }
}

#[test]
fn goes_through_the_folder() {
    let mut tv = Tv::new("a.bmp");
    assert_eq!((tv.middle(), tv.viewer.screen()), (RED, Some("576i50")));
    assert_eq!((tv.value("count"), tv.value("name"), tv.value("width")), ("4".into(), "a.bmp".into(), "1200".into()));
    tv.press(Pad::RIGHT);
    assert_eq!((tv.middle(), tv.viewer.screen(), tv.value("height")), (GREEN, Some("240p60-320"), "200".into()));
    tv.press(Pad::RIGHT);
    assert_eq!((tv.middle(), tv.viewer.screen()), (BLUE, Some("576i50")));
    // One that can't be read is black and says so.
    tv.press(Pad::RIGHT);
    assert!(tv.middle() == 0 && tv.picture().iter().any(|p| *p != 0) && tv.value("name") == "d.jpg");
    // Round in a circle, and back.
    tv.press(Pad::RIGHT);
    assert_eq!(tv.middle(), RED);
    tv.press(Pad::LEFT);
    tv.press(Pad::LEFT);
    assert_eq!(tv.middle(), BLUE);
}

#[test]
fn the_right_button_goes_back() {
    let mut tv = Tv::new("a.bmp");
    let right = Input { mouse: Mouse { right: true, ..Mouse::default() }, ..Input::default() };
    tv.press(Pad::UP);
    tv.run(&right, 2);
    assert_eq!((tv.viewer.progress(), tv.middle()), (&Progress::Running, RED));
    tv.wait(2);
    tv.run(&right, 1);
    assert_eq!(tv.viewer.progress(), &Progress::Over);
}

/// The next one is read before anybody asks for it: it comes at once.
#[test]
fn the_next_one_is_there_already() {
    let mut tv = Tv::new("a.bmp");
    tv.write("mode", "576i50");
    tv.wait(100);
    let asked = tv.asked.len();
    assert!(tv.asked.iter().any(|w| matches!(w, Wish::Read { file, .. } if file == "B.bmp")));
    tv.run(&Input { pads: [Pad::RIGHT, Pad::default()], ..Input::default() }, 1);
    // Drawn in some pictures, and a short change from one to the other.
    let after = (1..).find(|_| {
        tv.wait(1);
        tv.middle() == GREEN
    });
    assert!(after.unwrap() < 20, "{after:?}");
    assert!(tv.asked[asked..].iter().all(|w| matches!(w, Wish::Read { file, .. } if file == "c.bmp")));
}

#[test]
fn slide_show() {
    let mut tv = Tv::new("a.bmp");
    assert!(tv.write("slideshow", "2") && !tv.write("slideshow", "4000") && !tv.write("slideshow", "often"));
    tv.modes.clear();
    let mut seen = Vec::new();
    for _ in 0..50 * 12 {
        tv.wait(1);
        let now = tv.middle();
        if [RED, GREEN, BLUE].contains(&now) && seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    assert!(seen.starts_with(&[RED, GREEN, BLUE, RED]), "{seen:x?}");
    // The TV set never gets dark in between.
    assert_eq!(tv.modes, ["576i50"]);
    tv.press(Pad::UP);
    assert_eq!(tv.value("slideshow"), "3");
    tv.press(Pad::FIRE);
    assert_eq!(tv.value("slideshow"), "0");
}

#[test]
fn near_and_around() {
    let mut tv = Tv::new("a.bmp");
    let corner = |tv: &Tv| tv.picture()[720 * 40 + 60];
    assert_eq!((tv.value("zoom"), tv.write("zoom", "50"), tv.write("zoom", "210")), ("100".into(), false, true));
    // The note is gone by then.
    tv.wait(150);
    assert_eq!((tv.value("zoom"), tv.picture()[0], corner(&tv)), ("200".into(), RED, RED));
    // To the upper left corner of it.
    tv.run(&Input { pads: [Pad::UP_LEFT, Pad::default()], ..Input::default() }, 300);
    tv.wait(5);
    assert_eq!((tv.picture()[0], corner(&tv)), (0xFF_FFFF, RED));
    // What went by is as if it was drawn from anew.
    let (moved, state) = (tv.picture(), tv.viewer.save_state());
    tv.viewer.load_state(&state).unwrap();
    assert!(tv.picture() == moved);
    // Arrows don't turn the page there.
    assert_eq!(tv.value("name"), "a.bmp");
    tv.press(Pad::EAST);
    assert_eq!((tv.value("zoom"), tv.viewer.progress().clone()), ("100".into(), Progress::Running));
    tv.press(Pad::EAST);
    assert_eq!(tv.viewer.progress(), &Progress::Over);
    // Whoever comes back isn't at the end again.
    let state = tv.viewer.save_state();
    let mut again = Tv::new("a.bmp");
    again.viewer.load_state(&state).unwrap();
    assert_eq!(again.viewer.progress(), &Progress::Running);
}

/// After a restart only the file it was started with is there, but another one was looked at.
#[test]
fn goes_on_where_it_was() {
    let mut tv = Tv::new("a.bmp");
    tv.press(Pad::RIGHT);
    tv.press(Pad::RIGHT);
    assert!(tv.write("slideshow", "30") && tv.write("mode", "480i60"));
    tv.wait(150);
    let state = tv.viewer.save_state();
    let mut again = Tv::new("a.bmp");
    // Somebody waits for an answer that never comes.
    again.viewer.load_state(&state).unwrap();
    assert_eq!((again.viewer.progress(), again.viewer.screen()), (&Progress::Starting, Some("480i60")));
    again.wait(150);
    assert_eq!((again.value("slideshow"), again.value("mode"), again.middle()), ("30".into(), "480i60".into(), BLUE));
    assert_eq!(*again.viewer.progress(), Progress::Running);
    assert!(again.picture() == tv.picture());
}

#[test]
fn files_that_go_away() {
    let mut tv = Tv::new("a.bmp");
    tv.files.retain(|f| f.0 != "c.bmp");
    assert!(tv.write("name", "C.BMP") && !tv.write("name", "notes.txt"));
    tv.wait(100);
    assert!(tv.middle() == 0 && tv.value("name") == "c.bmp" && tv.value("width") == "0");
    tv.press(Pad::LEFT);
    assert_eq!(tv.middle(), GREEN);
    // No folder at all.
    let mut tv = Tv::new("B.bmp");
    let state = tv.viewer.save_state();
    let files = std::mem::take(&mut tv.files);
    tv.viewer = Emulator::load(System::Viewer, "B.bmp", &files[1].1, &Roms::default(), 0, None).unwrap();
    tv.viewer.load_state(&state).unwrap();
    tv.press(Pad::RIGHT);
    assert_eq!((tv.middle(), tv.value("count")), (GREEN, "1".into()));
}
