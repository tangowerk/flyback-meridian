//! What the screen shows and the jack plays while nobody sends: who this is, how to reach it, how it is, as a small demo
//! (crates/intro).

use crate::{audio::Audio, card, display::Display, mailbox, picture::Picture, println, time};
use alloc::{format, string::String};
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use luneo_beam_intro::{Info, Panel, Scene};
use luneo_beam_proto::{Mode, PORT, VERSION, dither};
use smoltcp::wire::Ipv4Address;

/// In the network too.
pub const NAME: &str = "luneo-beam";

/// After a sender its last picture stays for this long: it may come back.
const PATIENCE_US: u64 = 5_000_000;
const REFRESH_US: u64 = 1_000_000;
/// How long the start screen speaks of a sender of another version after its last packet.
const MISMATCH_US: u64 = 5_000_000;
/// Drawn per turn of the main loop, so that sound and network never wait for a whole picture.
const LINES: usize = 32;

pub struct Status {
    /// Not before this time.
    from: u64,
    refresh: u64,
    info: Info,
    /// The page being drawn: page, next line, frame, and the mode it is for.
    drawing: Option<(usize, usize, u32, Mode)>,
    /// Drawn since `take_frames`.
    frames: u32,
    last_sender: Option<Ipv4Address>,
    /// The version of a sender that isn't ours, and until when it counts.
    other: Option<(u8, u64)>,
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
        Self { from: 0, refresh: 0, info: Info { state: "", panel: Panel::new() }, drawing: None, frames: 0, last_sender: None, other: None, build: card::build().ok() }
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
        (self.refresh, self.drawing) = (0, None);
        audio.music(false);
    }

    /// Somebody sends in this other version of the protocol. Returns whether that is news.
    pub fn version(&mut self, theirs: u8) -> bool {
        let now = time::micros();
        let news = self.other.is_none_or(|(v, until)| v != theirs || now > until);
        self.other = Some((theirs, now + MISMATCH_US));
        if news {
            self.refresh = 0;
        }
        news
    }

    /// Whether a sender of another version is there.
    pub fn has_news(&self) -> bool {
        self.other.is_some_and(|(_, until)| time::micros() < until)
    }

    /// Whether the last picture of a sender stays a little longer: not if somebody pressed a key (at `used`) since.
    pub fn waits(&self, now: u64, used: u64) -> bool {
        now < self.from && used + PATIENCE_US < self.from
    }

    /// Somebody else draws from now on.
    pub fn stop(&mut self) {
        (self.refresh, self.drawing) = (0, None);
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
        if let Ok([_, t1000]) = mailbox::property(mailbox::TEMPERATURE, [0, 0]) {
            line("Chip", format_args!("{} C", t1000 / 1000));
        }
    }

    /// Call after a vsync while nobody sends: begins the next frame.
    pub fn vsync(&mut self, seq: u32, display: &Display, audio: &mut Audio, mbit: Option<u32>, address: Option<Ipv4Address>) {
        let now = time::micros();
        if now < self.from || self.drawing.is_some() {
            return;
        }
        if now >= self.refresh {
            self.refresh = now + REFRESH_US;
            let build = *self.build.get_or_insert_with(|| card::build().unwrap_or(0));
            self.other = self.other.filter(|(_, until)| now < *until);
            self.info.state = match (mbit, address) {
                _ if self.other.is_some_and(|(v, _)| v < VERSION) => "THE SENDER NEEDS AN UPDATE",
                _ if self.other.is_some() => "THIS RECEIVER NEEDS AN UPDATE",
                (None, _) => "NO NETWORK CABLE",
                (_, None) => "WAITING FOR AN ADDRESS",
                _ => "READY - WAITING FOR A PICTURE",
            };
            self.info.panel = Panel::new();
            // Never fails: what doesn't fit is cut off.
            let _ = write(&mut self.info.panel, self.last_sender, display, now / 1_000_000, build, mbit, address);
            audio.music(true);
        }
        self.drawing = display.free_page().map(|page| (page, 0, seq, display.mode()));
    }

    /// Call in every turn of the main loop: draws the next lines.
    pub fn poll(&mut self, display: &mut Display, picture: &mut Picture, audio: &Audio) {
        let (width, height, mode) = (display.fb.width, display.fb.height, display.mode());
        // The menu may have changed the mode since: the page is another one then, perhaps a smaller.
        self.drawing.take_if(|d| d.3 != mode);
        let Some((page, first, frame, _)) = self.drawing else { return };
        let lines = LINES.min(height - first);
        let scene = Scene::new(&self.info, (width, height), frame, audio.levels());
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

fn write(
    t: &mut Panel, last_sender: Option<Ipv4Address>, display: &Display, up: u64, build: u64, mbit: Option<u32>, address: Option<Ipv4Address>,
) -> fmt::Result {
    writeln!(t, "Name     {NAME}")?;
    writeln!(t, "Version  {}", env!("CARGO_PKG_VERSION"))?;
    match address {
        Some(a) => writeln!(t, "Address  {a}")?,
        None => writeln!(t, "Address  -")?,
    }
    writeln!(t, "Port     {PORT}")?;
    match mbit {
        Some(m) => writeln!(t, "Link     {m} Mbit/s")?,
        None => writeln!(t, "Link     down")?,
    }
    match display.mode().name() {
        Some(name) => writeln!(t, "Mode     {name}")?,
        None => writeln!(t, "Mode     {}x{}", display.mode().width(), display.mode().height())?,
    }
    match last_sender {
        Some(a) => writeln!(t, "Last     {a}")?,
        None => writeln!(t, "Last     nobody yet")?,
    }
    match build {
        0 => writeln!(t, "Build    not from card")?,
        b => {
            let (y, m, d) = date(b / 86_400);
            writeln!(t, "Build    {y}-{m:02}-{d:02} {:02}:{:02}", b / 3600 % 24, b / 60 % 60)?;
        }
    }
    write!(t, "Running  {}d {:02}:{:02}:{:02}", up / 86_400, up / 3600 % 24, up / 60 % 60, up % 60)?;
    match mailbox::property(mailbox::TEMPERATURE, [0, 0]) {
        Ok([_, t1000]) => write!(t, " {} C", t1000 / 1000),
        Err(_) => Ok(()),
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
