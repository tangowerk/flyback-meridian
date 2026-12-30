//! Gives the system the whole card (crates/grow): what that needs of the kernel, and the page that shows how far it is.

use crate::{display::Display, println, restart::{self, Origin}, sd::{self, Card}, time};
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use luneo_beam_grow::{Disk, Error, Plan, Progress, Reason, Start};
use luneo_beam_menu::{View, view::{ACCENT, DIM, LETTER, LIGHT, LINE, WHITE}};

/// The page changes as often.
const SHOWN_US: u64 = 200_000;
/// Why nothing came of it can be read for so long.
const READ_US: u64 = 6_000_000;

/// Before anybody else uses the card, so it may be started again and again.
struct Alone(Card);

impl Alone {
    /// Once more after a fault that may have been one of the line.
    fn twice(&mut self, f: impl Fn(&Card) -> Result<(), sd::Error>) -> Result<(), sd::Error> {
        f(&self.0).or_else(|e| {
            println!("grow: {e}, once more");
            self.0 = Card::new()?;
            f(&self.0)
        })
    }
}

impl Disk for Alone {
    type Error = sd::Error;

    fn read(&mut self, at: u32, data: &mut [u8]) -> Result<(), sd::Error> {
        let data = core::cell::RefCell::new(data);
        self.twice(|card| card.read_all(at, &mut data.borrow_mut()))
    }

    fn write(&mut self, at: u32, data: &[u8]) -> Result<(), sd::Error> {
        self.twice(|card| card.write_all(at, data))
    }

    /// The card's own reset is the only way to make it forget what it hasn't stored.
    fn settle(&mut self) -> Result<(), sd::Error> {
        let size = Card::size();
        self.0.settle()?;
        self.0 = Card::new()?;
        if Card::size() == size { Ok(()) } else { Err(sd::Error::Interrupted) }
    }
}

/// While the system runs: single blocks, in between what others do.
struct Shared(Card);

impl Disk for Shared {
    type Error = sd::Error;

    fn read(&mut self, at: u32, data: &mut [u8]) -> Result<(), sd::Error> {
        self.0.read_all(at, data)
    }

    fn write(&mut self, at: u32, data: &[u8]) -> Result<(), sd::Error> {
        self.0.write_all(at, data)
    }

    fn settle(&mut self) -> Result<(), sd::Error> {
        self.0.settle()
    }
}

/// Which partition this start is from, for `plan`: 0 if it isn't known, else one more.
static FROM: AtomicU8 = AtomicU8::new(0);

/// In every start, before anybody writes to the card.
pub fn start(display: &mut Display, start: &restart::Start) {
    FROM.store(start.partition.map_or(0, |p| p.min(100) as u8 + 1), Relaxed);
    // A kernel on trial, or one from the network, may not be the one that the card would start with.
    if start.origin != Origin::Card || start.usb {
        return;
    }
    let card = match Card::started() {
        Ok(card) => card,
        Err(e) => return println!("grow: {e}"),
    };
    let (size, begun) = (Card::size(), time::micros());
    let (mut shown, mut last) = (0, Progress::default());
    let done = luneo_beam_grow::start(&mut Alone(card), size, start.partition, &mut |progress| {
        restart::watchdog();
        last = progress;
        let now = time::micros();
        if shown == 0 || now > shown + SHOWN_US {
            if shown == 0 {
                println!("grow: begins, the card has {} MB, started from partition {}", size >> 11, start.partition.unwrap_or(0));
            }
            shown = now;
            let percent = (progress.done * 100).checked_div(progress.all).unwrap_or(0).min(100) as i32;
            page(display, Some(percent), "The files get the whole card. Please leave it switched on.");
        }
    });
    let ms = (time::micros() - begun) / 1000;
    match done {
        Ok(Start::Nothing(None)) => println!("card: {} MB, partition {}, looked at in {ms} ms", size >> 11, start.partition.map_or(-1, |p| p as i32)),
        Ok(Start::Nothing(Some(why))) => println!("grow: a fresh card stays as it is: {why}"),
        Ok(Start::Restart) => {
            println!("grow: {} MB copied and compared in {ms} ms, restart from partition 2", last.all >> 11);
            page(display, Some(100), "The files get the whole card. It starts again now.");
            crate::uart::flush();
            restart::restart_from(2)
        }
        Ok(Start::Grown) => println!("grow: started from the new partition, it is the only one now, {ms} ms"),
        Ok(Start::Stays(why)) => {
            println!("grow: the card stays as it is: {why}");
            tell(display, format_args!("{why}"));
        }
        Err(e) => {
            println!("grow: the card stays as it is: {e}");
            // One that doesn't answer at all has other sorrows.
            if shown != 0 {
                tell(display, format_args!("the card has a fault"));
            }
        }
    }
    if shown != 0 {
        crate::pattern::draw(&mut display.fb, 0);
    }
}

fn tell(display: &mut Display, why: core::fmt::Arguments) {
    page(display, None, &alloc::format!("{why}"));
    restart::watchdog();
    time::sleep(READ_US);
    restart::watchdog();
}

/// A title and what there is to say about it: where the title is, and how wide the lines are.
pub fn words(v: &mut View, title: &str, text: &str) -> (i32, i32, i32) {
    let (w, h) = v.size();
    // The edges of a TV set hide some of it.
    let (x, y, width) = (w / 12, h / 2 - 32, w - w / 6);
    v.text(x, y, ACCENT, format_args!("{title}"));
    v.fill(x, y + LETTER + 3, width, 1, LINE);
    // As many letters as fit in every mode, word by word.
    let (mut at, mut line) = (0, 0);
    for word in text.split(' ') {
        if at > 0 && at + word.len() > (width / LETTER) as usize {
            (at, line) = (0, line + 1);
        }
        v.text(x + at as i32 * LETTER, y + 20 + line * 12, LIGHT, format_args!("{word}"));
        at += word.len() + 1;
    }
    (x, y, width)
}

fn page(display: &mut Display, percent: Option<i32>, text: &str) {
    let mut v = View::new((display.fb.width, display.fb.height));
    let (w, h) = v.size();
    v.fill(0, 0, w + 1, h + 1, 0xFF00_0000);
    let (x, y, width) = words(&mut v, if percent.is_some() { "LUNEO-BEAM MAKES ROOM" } else { "THE CARD STAYS AS IT IS" }, text);
    if let Some(percent) = percent {
        v.fill(x, y + 50, width, 8, LINE);
        v.fill(x, y + 50, width * percent / 100, 8, WHITE);
        v.text(x, y + 64, DIM, format_args!("{percent} %"));
    }
    for line in 0..display.fb.height {
        v.draw(line, display.fb.line(0, line));
    }
    display.fb.show_lines(0, 0, display.fb.height);
}

fn shared() -> Result<Shared, Error<sd::Error>> {
    if crate::seat::is_usb() {
        return Err(Error::Stays(Reason::NoCard));
    }
    if FROM.load(Relaxed) == 0 {
        return Err(Error::Stays(Reason::OldLoader));
    }
    Card::started().map(Shared).map_err(Error::Disk)
}

/// What it would lead to if a person wants it. Some ms.
pub fn plan() -> Result<Plan, Error<sd::Error>> {
    luneo_beam_grow::plan(&mut shared()?, Card::size())
}

/// The next start does it.
pub fn ask() -> Result<(), Error<sd::Error>> {
    luneo_beam_grow::ask(&mut shared()?, Card::size())
}
