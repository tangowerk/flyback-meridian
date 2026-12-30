//! The start screen (crates/intro), a small demo, and what there is to say about the network and this device.

use crate::{audio::Audio, card, display::Display, heat::Heat, mailbox, picture::Picture, println, time};
use alloc::{format, string::String};
use core::fmt;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use luneo_beam_intro::{Scene, Sound};
use luneo_beam_proto::{Mode, PORT, VERSION, dither};
use smoltcp::wire::Ipv4Address;

/// In the network too.
pub const NAME: &str = "luneo-beam";

/// After a sender its last picture stays for this long: it may come back.
const PATIENCE_US: u64 = 5_000_000;
/// How long a sender of another version is told of after its last packet.
const MISMATCH_US: u64 = 5_000_000;
/// Drawn per turn of the main loop, so that sound and network never wait for a whole picture.
const LINES: usize = 32;

pub struct Status {
    /// Not before this time.
    from: u64,
    /// The first frame since the start screen came.
    first: Option<u32>,
    /// The page being drawn: page, next line, frame, and the mode it is for.
    drawing: Option<(usize, usize, u32, Mode)>,
    /// What the music did when it was begun.
    sound: Sound,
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
        Self { from: 0, first: None, drawing: None, sound: Sound::default(), frames: 0, last_sender: None, other: None, refused: None, build: card::build().ok() }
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

    /// Somebody else draws from now on.
    pub fn stop(&mut self) {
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
        if time::micros() < self.from || self.drawing.is_some() {
            return;
        }
        if self.first.is_none() {
            self.first = Some(seq);
            audio.music(true);
        }
        self.drawing = display.free_page().map(|page| (page, 0, seq, display.mode()));
        if self.drawing.is_some() {
            self.sound = audio.look();
        }
    }

    /// Call in every turn of the main loop: draws the next lines.
    pub fn poll(&mut self, display: &mut Display, picture: &mut Picture) {
        let (width, height, mode) = (display.fb.width, display.fb.height, display.mode());
        // The menu may have changed the mode since: the page is another one then, perhaps a smaller.
        self.drawing.take_if(|d| d.3 != mode);
        let Some((page, first, frame, _)) = self.drawing else { return };
        let lines = LINES.min(height - first);
        let scene = Scene::new((width, height), frame, frame.wrapping_sub(self.first.unwrap_or(frame)), self.sound);
        for y in first..first + lines {
            let line = display.fb.line(page, y);
            scene.draw(y, core::iter::once(&mut *line));
            // The SCART output only has the upper 6 bits per colour.
            if mode.is_scart() {
                dither(line, y, mode.timing().interlaced);
            }
        }
        display.fb.show_lines(page, first, lines);
        self.drawing = Some((page, first + lines, frame, mode));
        if first + lines == height {
            self.drawing = None;
            self.frames += 1;
            picture.forget(page);
            display.present(page);
            if seen() == 0 {
                SEEN.store((time::since_reset() / 1000) as u32, Relaxed);
                println!("start screen {} ms after the reset", seen());
            }
        }
    }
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
