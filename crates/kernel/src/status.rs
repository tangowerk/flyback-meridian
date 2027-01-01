//! The start screen (crates/intro), a small demo, the screen savers (crates/saver), and what there is to say about the network and this device.

use crate::{audio::Audio, card, date, display::Display, heat::Heat, mailbox, picture::Picture, println, time};
use alloc::{boxed::Box, format, string::String};
use core::fmt;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use flyback_intro::Scene;
use flyback_proto::{Mode, PORT, VERSION, dither};
use flyback_saver::{Moment, Saver, Stage, TURN, Time};
use smoltcp::wire::Ipv4Address;

/// In the network, too. Not `flyback`: a card without a name of its own was found under this one before 0.3.0. New cards have a line with the new one.
pub const NAME: &str = "luneo-beam";

/// After a sender its last picture stays for this long: it may come back.
const PATIENCE_US: u64 = 5_000_000;
/// How long a sender of another version is told of after its last packet.
const MISMATCH_US: u64 = 5_000_000;
/// Drawn per turn of the main loop, so that sound and network never wait for a whole picture.
const LINES: usize = 32;
/// A saver has lines that take ten times as long as others: after so many microseconds it is somebody else's turn.
const PIECE_US: u64 = 700;

/// How well a saver keeps pace, for the log.
#[derive(Default)]
struct Pace {
    pictures: u32,
    /// Vsyncs that found the picture before unfinished, or no page.
    late: u32,
    /// Of all pictures, and of the longest piece of one, in microseconds.
    took: u64,
    longest: u64,
}

pub struct Status {
    /// Instead of the start screen, and what draws it.
    saver: Saver,
    stage: Option<Box<Stage>>,
    /// Pictures of the display when the one of now came: by turns there are several.
    turned: u32,
    pace: Pace,
    /// Not before this time.
    from: u64,
    /// The first frame since the start screen came.
    first: Option<u32>,
    /// The page being drawn: page, next line, frame, and the mode it is for.
    drawing: Option<(usize, usize, u32, Mode)>,
    /// The start screen on it.
    scene: Option<Box<Scene>>,
    /// Drawn since `take_frames`.
    frames: u32,
    last_sender: Option<Ipv4Address>,
    /// The version of a sender that isn't ours, and until when it counts.
    other: Option<(u8, u64)>,
    /// A mode that a sender wants and this output doesn't have, and until when it counts.
    refused: Option<(Mode, u64)>,
    /// Build on the card, 0: none. Read at the start, as that takes milliseconds.
    build: Option<u64>,
}

/// Milliseconds from the reset to the first start screen.
static SEEN: AtomicU32 = AtomicU32::new(0);

pub fn seen() -> u32 {
    SEEN.load(Relaxed)
}

/// Date and time for people, of seconds since 1970.
pub fn when(seconds: u64) -> String {
    let (y, m, d) = date(seconds / 86_400);
    format!("{y}-{m:02}-{d:02} {:02}:{:02}", seconds / 3600 % 24, seconds / 60 % 60)
}

impl Status {
    pub fn new() -> Self {
        Self { saver: Saver::Intro, stage: None, turned: 0, pace: Pace::default(), from: 0, first: None, drawing: None, scene: None, frames: 0, last_sender: None, other: None, refused: None, build: card::build().ok() }
    }

    /// When the kernel on the card was built.
    pub fn build(&self) -> Option<String> {
        self.build.filter(|&b| b > 0).map(when)
    }

    /// Drawn since the last call.
    pub fn take_frames(&mut self) -> u32 {
        core::mem::take(&mut self.frames)
    }

    /// Somebody sends.
    pub fn sender(&mut self, address: Ipv4Address, audio: &mut Audio) {
        self.last_sender = Some(address);
        self.from = time::micros() + PATIENCE_US;
        (self.first, self.drawing) = (None, None);
        audio.music(false);
    }

    /// Somebody sends in this other version of the protocol. Returns whether that is news.
    pub fn version(&mut self, theirs: u8) -> bool {
        let now = time::micros();
        let news = self.other.is_none_or(|(v, until)| v != theirs || now > until);
        self.other = Some((theirs, now + MISMATCH_US));
        news
    }

    /// Somebody wants a mode of the other output. Returns whether that is news.
    pub fn refused(&mut self, mode: Mode) -> bool {
        let now = time::micros();
        let news = self.refused.is_none_or(|(m, until)| m != mode || now > until);
        self.refused = Some((mode, now + MISMATCH_US));
        news
    }

    /// How it goes with pictures from the network, for a person.
    pub fn reception(&self, mbit: Option<u32>, address: Option<Ipv4Address>) -> String {
        if let Some((mode, _)) = self.refused.filter(|(_, until)| time::micros() < *until) {
            return match mode.is_scart() {
                true => format!("The PC wants to send {mode}, which is for a CRT. This device has HDMI: choose 720p60 there."),
                false => format!("The PC wants to send {mode}, which is for HDMI. This device has a CRT: choose 576i50 there."),
            };
        }
        match (self.other.filter(|(_, until)| time::micros() < *until), mbit, address) {
            (Some((v, _)), ..) if v < VERSION => "The PC that sends needs an update.".into(),
            (Some(_), ..) => "This device needs an update to show what the PC sends.".into(),
            (_, None, _) => "No network cable.".into(),
            (.., None) => "Waiting for an address in the network.".into(),
            (.., Some(address)) => format!("Waiting for a picture at {address}, port {PORT}."),
        }
    }

    /// Nobody sends any more, and nobody wants to see the last picture.
    pub fn forget_sender(&mut self) {
        self.from = 0;
    }

    /// Whether the last picture of a sender stays a little longer: not if somebody pressed a key (at `used`) since.
    pub fn waits(&self, now: u64, used: u64) -> bool {
        now < self.from && used + PATIENCE_US < self.from
    }

    /// The start screen or this saver from now on.
    pub fn show(&mut self, saver: Saver, audio: &mut Audio) {
        if saver != self.saver {
            self.stop();
            if saver != Saver::Intro {
                audio.music(false);
            }
            self.saver = saver;
        }
    }

    /// The next one, with the picture `seq` as its first.
    fn begin(&mut self, seq: u32) {
        self.tell_saver();
        let seed = time::micros() as u32;
        let saver = match self.saver {
            Saver::Random => Saver::any(seed, self.stage.as_ref().map(|s| s.saver), date::now() != 0),
            saver => saver,
        };
        println!("saver: {}", saver.name());
        (self.stage, self.turned) = (Some(Box::new(Stage::new(saver, seed))), seq);
    }

    /// How it goes with the saver, since the last time.
    pub fn tell_saver(&mut self) {
        let Pace { pictures, late, took, longest } = core::mem::take(&mut self.pace);
        if pictures > 0 {
            let name = self.stage.as_ref().map_or("start", |s| s.saver.name());
            println!("saver {name}: {pictures} pictures, {late} late, {} us each, longest piece {longest} us", took / pictures as u64);
        }
    }

    /// Somebody else draws from now on.
    pub fn stop(&mut self) {
        self.tell_saver();
        (self.stage, self.scene) = (None, None);
        (self.first, self.drawing) = (None, None);
    }

    pub fn last_sender(&self) -> Option<Ipv4Address> {
        self.last_sender
    }

    /// Kernel, time since the start and temperature.
    pub fn write_system(&mut self, mut line: impl FnMut(&str, fmt::Arguments)) {
        let up = time::micros() / 1_000_000;
        match self.build {
            None | Some(0) => line("Kernel", format_args!("not from card")),
            Some(b) => {
                let (y, m, d) = date(b / 86_400);
                line("Kernel", format_args!("{y}-{m:02}-{d:02} {:02}:{:02}", b / 3600 % 24, b / 60 % 60));
            }
        }
        line("Running", format_args!("{}d {:02}:{:02}:{:02}", up / 86_400, up / 3600 % 24, up / 60 % 60, up % 60));
        // Not behind a change of the mode, which takes the firmware long.
        if !mailbox::is_busy() {
            line("Chip", format_args!("{}", Heat::now()));
        }
    }

    /// Call after a vsync while the start screen is to be seen: begins the next frame.
    pub fn vsync(&mut self, seq: u32, display: &Display, audio: &mut Audio) {
        if time::micros() < self.from {
            return;
        }
        if self.drawing.is_some() {
            self.pace.late += 1;
            return;
        }
        let is_intro = self.saver == Saver::Intro;
        if self.first.is_none() {
            self.first = Some(seq);
            if is_intro {
                audio.music(true);
            } else {
                self.begin(seq);
            }
        }
        if self.saver == Saver::Random && seq.wrapping_sub(self.turned) >= TURN {
            self.begin(seq);
        }
        self.drawing = display.free_page().map(|page| (page, 0, seq, display.mode()));
        match (&self.drawing, &mut self.stage) {
            (None, _) => self.pace.late += 1,
            (Some(_), None) => {
                let since = seq.wrapping_sub(self.first.unwrap_or(seq));
                self.scene = Some(Box::new(Scene::new((display.fb.width, display.fb.height), seq, since, audio.look())));
            }
            (Some((.., mode)), Some(stage)) => {
                let before = time::micros();
                let frame = seq.wrapping_sub(self.turned);
                let left = (self.saver == Saver::Random).then(|| TURN.saturating_sub(frame));
                stage.begin((mode.width(), mode.height()), &Moment { frame, left, time: clock() });
                self.pace.add(before);
            }
        }
    }

    /// Call in every turn of the main loop: draws the next lines.
    pub fn poll(&mut self, display: &mut Display, picture: &mut Picture) {
        let (height, mode) = (display.fb.height, display.mode());
        // The menu may have changed the mode since: the page is another one then, perhaps a smaller.
        self.drawing.take_if(|d| d.3 != mode);
        let Some((page, first, frame, _)) = self.drawing else { return };
        let lines = LINES.min(height - first);
        let before = time::micros();
        let mut end = first + lines;
        for y in first..first + lines {
            if self.stage.is_some() && y.is_multiple_of(4) && y > first && time::micros() > before + PIECE_US {
                end = y;
                break;
            }
            let line = display.fb.line(page, y);
            match (&self.stage, &mut self.scene) {
                (Some(stage), _) => stage.draw(y, line),
                (None, Some(scene)) => scene.draw(y, core::iter::once(&mut *line)),
                (None, None) => (),
            }
            // The SCART output only has the upper 6 bits per colour.
            if mode.is_scart() {
                dither(line, y, mode.timing().interlaced);
            }
        }
        display.fb.show_lines(page, first, end - first);
        self.pace.add(before);
        self.drawing = Some((page, end, frame, mode));
        if end == height {
            self.drawing = None;
            self.frames += 1;
            self.pace.pictures += 1;
            picture.forget(page);
            display.present(page);
            if seen() == 0 {
                SEEN.store((time::since_reset() / 1000) as u32, Relaxed);
                println!("start screen {} ms after the reset", seen());
            }
        }
    }
}

impl Pace {
    /// Something was done since `before`.
    fn add(&mut self, before: u64) {
        let took = time::micros() - before;
        (self.took, self.longest) = (self.took + took, self.longest.max(took));
    }
}

/// The time of day here, if somebody has told it.
fn clock() -> Option<Time> {
    let now = Some(date::now()).filter(|now| *now != 0)?;
    let here = date::zone().local(now);
    Some(Time { minutes: (here / 60 % 1440) as u16, ms: (here % 60 * 1000 + time::micros() / 1000 % 1000) as u16 })
}

/// Year, month, day of a day since 1970 (Howard Hinnant's algorithm).
fn date(days: u64) -> (u64, u64, u64) {
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (d, m) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    (year + era * 400 + (m <= 2) as u64, m, d)
}
