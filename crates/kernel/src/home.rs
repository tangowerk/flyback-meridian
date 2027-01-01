//! The shell's transcript on the screen (crates/term), as long as neither a sender nor a game has it. Each page keeps the keys of
//! its lines, and only those that differ are drawn again, some in every turn of the main loop.

use crate::fb::PAGES;
use crate::{display::Display, picture::Picture, time};
use alloc::{sync::Arc, vec::Vec};
use crate::{card::{Shelf, User}, println, roms::Finder};
use core::task::Poll;
use flyback_games::System;
use flyback_home::{Bar, BarSpot, Coming, Letters, Limit, Part, Place, StatusSpot, Touch, Transcript};
use flyback_proto::{Mode, dither};
use flyback_term::{Faces, Hit, Screen, depth, menu_place};

/// Drawn per turn of the main loop: about this long, asked for every few lines.
const TURN_US: u64 = 600;
const LINES: usize = 4;

pub struct Home {
    screen: Screen,
    faces: Arc<Faces>,
    mode: Mode,
    /// 40 columns instead of 80.
    large: bool,
    /// Per page and line what was drawn there, 0: something else.
    keys: [Vec<u64>; PAGES],
    /// The page being drawn and its next line.
    drawing: Option<(usize, usize)>,
    /// The vsync of the last page.
    seq: Option<u32>,
    /// Tip of the mouse pointer, in pixels.
    pub pointer: Option<(i32, i32)>,
    /// What is under it, if a click does something with it.
    pub hover: Option<Place>,
    /// The transcript ends here just now.
    pub limit: Option<Limit>,
    /// The picture is pulled down: the bar stays, and the pointer isn't in the page.
    pub pulled: bool,
    /// Without a compositor: something lay over the last page, and was drawn into it.
    blended: bool,
    /// Lines drawn since `take_lines`.
    lines: usize,
}

impl Home {
    pub fn new(mode: Mode, large: bool) -> Self {
        Self::with(mode, large, Arc::default())
    }

    fn with(mode: Mode, large: bool, faces: Arc<Faces>) -> Self {
        Self { screen: Screen::new(mode, large, faces.clone()), faces, mode, large, keys: Default::default(), drawing: None, seq: None, pointer: None, hover: None, limit: None, pulled: false, blended: false, lines: 0 }
    }

    /// How it looks behind something else in this mode.
    pub fn still(&self, mode: Mode, t: &Transcript, coming: Option<Coming>, now: u64) -> Screen {
        let mut screen = Screen::new(mode, self.large, self.faces.clone());
        screen.is_still = true;
        screen.limit = self.limit;
        screen.show_coming(t, coming, now);
        screen
    }

    pub fn faces(&self) -> &Arc<Faces> {
        &self.faces
    }

    pub fn set_faces(&mut self, faces: Faces) {
        self.faces = Arc::new(faces);
        self.screen.set_faces(self.faces.clone());
    }

    /// Letters in a line, for the shell. Changes with the mode.
    pub fn columns(&self) -> usize {
        self.screen.bare().columns
    }

    /// Lines of text below the bar, above the status line if that is there (`status`), and on the whole screen.
    pub fn rows(&self, status: bool) -> (usize, usize) {
        let (g, below) = (self.screen.bare(), self.screen.bare().below_bar());
        (if status { below.above_status().rows } else { below.rows }, g.rows)
    }

    /// What of the status line is there.
    pub fn status(&self, x: i32, y: i32) -> Option<StatusSpot> {
        self.screen.status(x, y)
    }

    /// Lines that the bar needs with the menu that hangs from it.
    pub fn depth(&self, bar: &Bar) -> usize {
        depth(bar, self.screen.bare())
    }

    /// Where that menu is, in pixels.
    pub fn menu_place(&self, bar: &Bar) -> Option<(i32, i32, i32, i32)> {
        menu_place(bar, self.screen.bare())
    }

    /// What of the bar is there.
    pub fn bar(&self, x: i32, y: i32) -> Option<BarSpot> {
        self.screen.bar(x, y)
    }

    /// In pixels.
    pub fn size(&self) -> (i32, i32) {
        (self.mode.width() as i32, self.mode.height() as i32)
    }

    /// See `Screen::most_back`: takes its time with a long transcript, only for keys that scroll.
    pub fn most_back(&mut self, t: &Transcript) -> usize {
        self.screen.most_back(t)
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        self.screen.hit(x, y)
    }

    /// See `Screen::letter`.
    pub fn letter(&self, x: i32, y: i32) -> Option<usize> {
        self.screen.letter(x, y)
    }

    /// See `Screen::touch` and `Screen::beyond`.
    pub fn touch(&self, x: i32, y: i32) -> (Option<Touch>, i32) {
        (self.screen.touch(x, y), self.screen.beyond(y))
    }

    pub fn slide(&self, place: Place, x: i32) -> Option<i32> {
        self.screen.slide(place, x)
    }

    /// Somebody else drew on the pages: call before the first `poll` after that, and after a new start of the signal.
    pub fn gone(&mut self) {
        self.keys = Default::default();
        (self.drawing, self.seq) = (None, None);
    }

    pub fn set_large(&mut self, large: bool) {
        self.start(self.mode, large);
    }

    fn start(&mut self, mode: Mode, large: bool) {
        *self = Self { pointer: self.pointer, hover: self.hover, limit: self.limit, pulled: self.pulled, blended: self.blended, lines: self.lines, ..Self::with(mode, large, self.faces.clone()) };
    }

    /// Drawn since the last call.
    pub fn take_lines(&mut self) -> usize {
        core::mem::take(&mut self.lines)
    }

    /// Call in every turn of the main loop while the shell has the screen. True: a new page was finished.
    pub fn poll(&mut self, t: &Transcript, coming: Option<Coming>, now: u64, display: &mut Display, picture: &mut Picture) -> bool {
        if display.mode() != self.mode {
            self.start(display.mode(), self.large);
        }
        let height = display.fb.height;
        let (page, mut y) = match self.drawing {
            Some(drawing) => drawing,
            None => {
                // At most one page per picture on the screen.
                if self.seq == Some(display.count()) {
                    return false;
                }
                let Some(page) = display.free_page() else { return false };
                self.seq = Some(display.count());
                self.screen.limit = self.limit;
                (self.screen.pointer, self.screen.hover, self.screen.has_bar) = (self.pointer.filter(|_| !self.pulled), self.hover, self.pulled);
                self.screen.show_coming(t, coming, now);
                // Without a compositor (QEMU) the menu is drawn into the page: it needs new ones all the time, and one more once that is gone.
                let over = !display.has_hardware() && (display.overlay().is_some() || self.pulled);
                if core::mem::replace(&mut self.blended, over) || over {
                    self.keys = Default::default();
                }
                self.keys[page].resize(height, 0);
                let shown = &self.keys[display.presented()];
                if shown.len() == height && shown.iter().enumerate().all(|(y, &key)| key == self.screen.key(y)) {
                    return false;
                }
                picture.forget(page);
                (page, 0)
            }
        };
        // The SCART output only has the upper 6 bits per colour.
        let six_bits = self.mode.is_scart().then(|| self.mode.timing().interlaced);
        let start = time::micros();
        let mut drawn = 0;
        while y < height {
            let key = self.screen.key(y);
            if self.keys[page][y] != key {
                if drawn > 0 && drawn % LINES == 0 && time::micros() - start > TURN_US {
                    break;
                }
                let line = display.fb.line(page, y);
                self.screen.draw(y, line);
                if let Some(interlaced) = six_bits {
                    dither(line, y, interlaced);
                }
                display.fb.show_lines(page, y, 1);
                self.keys[page][y] = key;
                drawn += 1;
            }
            y += 1;
        }
        self.lines += drawn;
        let done = y == height;
        self.drawing = (!done).then_some((page, y));
        if done {
            display.present(page);
        }
        done
    }
}

/// The ROM with them.
const LETTERS: &str = "character set";

/// The C64's own letters, if its character ROM is on the card: read when the first screen of one is there.
#[derive(Default)]
pub struct OwnLetters {
    /// The transcript that was looked through.
    seen: u32,
    finder: Option<Finder>,
    done: bool,
}

impl OwnLetters {
    /// Call in every turn of the main loop while the shell has the screen.
    pub fn poll(&mut self, t: &Transcript, shelf: &mut Shelf, home: &mut Home) {
        if self.done {
            return;
        }
        let Some(finder) = &mut self.finder else {
            if core::mem::replace(&mut self.seen, t.version) == t.version {
                return;
            }
            // What is new is at the end.
            let is_c64 = |p: &Part| matches!(p, Part::Cells(c) if c.letters == Letters::Petscii);
            if t.blocks.iter().rev().take(2).flat_map(|b| &b.parts).any(is_c64) {
                self.finder = Some(Finder::new(System::C64, System::C64.roms().iter().filter(|r| r.name == LETTERS)));
            }
            return;
        };
        match finder.poll(User::Letters, shelf) {
            Poll::Pending => return,
            Poll::Ready(Ok(())) => {
                // Without them the built in ones are fine.
                let found = self.finder.take().and_then(|f| f.finish().ok());
                let mut faces = Faces::clone(home.faces());
                if found.as_ref().and_then(|roms| roms.get(System::C64.roms().iter().find(|r| r.name == LETTERS)?)).is_some_and(|rom| faces.read_rom(Letters::Petscii, rom)) {
                    println!("shell: the C64's own letters are here");
                    home.set_faces(faces);
                }
            }
            Poll::Ready(Err(why)) => println!("shell: the C64's letters: {why}"),
        }
        *self = Self { done: true, ..Self::default() };
    }
}

/// Shows made-up transcripts in several modes for scripts/qemu-test.py, instead of everything else, and measures.
#[cfg(feature = "home-test")]
pub fn test(mut display: Display) -> ! {
    use crate::restart;
    use flyback_term::sample;

    // SAFETY: called once, and nothing else runs.
    let mut picture = unsafe { Picture::new() };
    let mut home = Home::new(display.mode(), false);
    // Until a page is on the screen; returns the longest turn and all of them, in microseconds.
    let mut show = |home: &mut Home, display: &mut Display, t: &Transcript| {
        let (mut longest, mut all) = (0, 0);
        // Not every change can be seen: a letter that is typed is hidden by another computer's screen.
        let end = time::micros() + 200_000;
        loop {
            display.vsync();
            let (before, lines) = (time::micros(), home.lines);
            let done = home.poll(t, None, 0, display, &mut picture);
            let took = time::micros() - before;
            longest = longest.max(took);
            // Not those that only waited for the next picture.
            if done || home.lines > lines {
                all += took;
            }
            if done || home.drawing.is_none() && time::micros() > end {
                return (home.take_lines(), longest, all);
            }
        }
    };
    loop {
        for (name, page) in [("480p60", "files"), ("576i50", "guest"), ("288p50", "states"), ("240p60-256", "machine"), ("720p50", "guest"), ("576i50", "pc"), ("240p60-320", "pc"), ("288p50", "c64")] {
            restart::watchdog();
            if let Some(mode) = Mode::from_name(name) {
                display.set_mode(mode);
                display.finish();
            }
            home.gone();
            let mut t = sample::transcript(page);
            let full = show(&mut home, &mut display, &t);
            // A letter, on a page that has the rest: with some turns before, all pages do.
            let mut letter = full;
            for i in 0..8 {
                t.typing.push((b'a' + i) as char);
                t.version += 1;
                letter = show(&mut home, &mut display, &t);
            }
            t = sample::transcript(page);
            t.version += 100;
            show(&mut home, &mut display, &t);
            println!("home {name} {page}: lines, longest turn and all in us: page {full:?}, letter {letter:?}");
            let end = time::micros() + 1_500_000;
            while time::micros() < end {
                display.vsync();
            }
        }
    }
}
