//! A change of the video mode, in many short steps: the main loop has other things to do meanwhile. The hardware is behind `Chip`, so that a PC can
//! test what matters most: no signal gets to the pins before its fields were measured.

#![no_std]
#![forbid(unsafe_code)]

pub mod adapter;
mod measure;
pub mod output;
pub mod sound;

use core::task::Poll;
use luneo_beam_proto::{Mode, Signal};
pub use measure::{Measure, Verdict};

/// What a change needs of the hardware. Nothing here may wait.
pub trait Chip {
    /// Microseconds.
    fn now(&self) -> u64;
    /// The TV set's adapter is there.
    fn has_scart(&self) -> bool;

    /// Asks the firmware for the timing of an HDMI mode. False: there is nothing to be asked. `anew`: also if it has that timing.
    fn ask_timing(&mut self, mode: Mode, anew: bool) -> bool;
    /// The firmware never says whether it did it.
    fn has_timing(&self, mode: Mode) -> bool;
    /// The next lines of the old memory go out of the cache. True: that was all.
    fn flush(&mut self) -> bool;
    /// Asks the firmware for memory for pages of this size: that of the one before is gone.
    fn ask_buffer(&mut self, width: usize, height: usize);
    /// The answer to either is there. Asked until it is, and then not again.
    fn is_answered(&mut self) -> bool;
    /// Takes the memory that the firmware has given. False: it has given none, as its HDMI isn't on yet.
    fn take_buffer(&mut self) -> bool;
    /// The firmware shows it.
    fn shows_buffer(&self) -> bool;
    /// The first page is that of the new mode from now on, and black from line 0 to the end after some calls. True: that was all.
    fn clear(&mut self) -> bool;
    /// `clear` begins at the first line again.
    fn clear_anew(&mut self);

    /// Takes the signal from the pins at once, and stops whatever makes one.
    fn dark(&mut self);
    /// A frame later: takes the compositor from HDMI, and stops the clock of the pixels.
    fn take_over(&mut self);
    fn clock_stands(&self) -> bool;
    /// Runs the signal, but not to the pins. False: there is no such clock.
    fn run(&mut self, signal: &Signal) -> bool;
    /// Whether a field has ended since the last call.
    fn field(&mut self) -> bool;
    /// The signal wasn't right.
    fn halt(&mut self);
    /// Lets the measured signal out. False: something else is still on the pins, ask again. `now`: without asking.
    fn pins(&mut self, now: bool) -> bool;
    /// Gives the compositor back to HDMI.
    fn give_back(&mut self);

    /// Whether the compositor shows our page for an HDMI port. `None`: there is no such hardware.
    fn finds_page(&mut self) -> Option<bool>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// There is the mode, with fields that end by themselves, one of them at this time.
    Shown { at: u64 },
    /// The same, but with the standard's signal: the other one wasn't right.
    Refused { at: u64 },
    /// There is the mode, but nothing that tells when a field ends.
    Blind,
    /// The firmware doesn't do it: another one has to be set.
    Failed,
}

/// The frame under way ends before anything is taken apart.
const FRAME_US: u64 = 20_000;
const CLOCK_US: u64 = 10_000;
/// How long the new timing may take to appear.
const TIMING_US: u64 = 500_000;
/// The registers may have had the new timing all along while HDMI was off, so they don't tell when it is on again. Until then the firmware
/// gives no memory, and is asked again after a while.
const BUFFER_US: u64 = 500_000;
const AGAIN_US: u64 = 3_000;
const SHOWS_US: u64 = 200_000;
/// After power on the firmware takes a while to put the picture into the display list.
const FIND_US: u64 = 3_000_000;
const FIELD_US: u64 = 100_000;
const PINS_US: u64 = 100_000;

#[derive(Clone, Copy)]
enum Step {
    Begin,
    Flush,
    /// The firmware has been asked for a timing.
    Timing,
    /// Its answer was there: the hardware tells.
    Changes { until: u64 },
    Buffer { until: u64 },
    /// It gave none.
    NoBuffer { at: u64, until: u64 },
    Clear,
    /// For SCART after HDMI: the firmware may show the memory only after its answer. Taking over before that would put its display list over ours.
    Shows { until: u64 },
    Settles { until: u64 },
    Dark { until: u64 },
    Clock { until: u64 },
    Fields(Measure),
    Pins { at: u64, until: u64 },
    Find { until: u64 },
    Field { until: u64 },
}

struct Change {
    mode: Mode,
    signal: Option<Signal>,
    step: Step,
    /// Somebody wants another one: it begins as soon as the firmware has answered.
    again: bool,
    /// With the standard's signal.
    refused: bool,
}

#[derive(Default)]
pub struct Switch {
    /// The compositor works for the TV set, or did when a change was given up.
    on_scart: bool,
    /// All modes over SCART share memory: with HDMI off the firmware doesn't answer for more.
    shared: bool,
    change: Option<Change>,
}

impl Switch {
    pub fn is_busy(&self) -> bool {
        self.change.is_some()
    }

    /// Changes to this mode, also in the middle of another change. `signal`: that of a mode over SCART, with the picture in its place.
    pub fn set(&mut self, mode: Mode, signal: Option<Signal>) {
        let waits = self.change.as_ref().is_some_and(|c| matches!(c.step, Step::Timing | Step::Buffer { .. }));
        match &mut self.change {
            Some(change) if waits => (change.mode, change.signal, change.again) = (mode, signal, true),
            _ => self.change = Some(Change { mode, signal, step: Step::Begin, again: false, refused: false }),
        }
    }

    /// Waits for the page of a mode that is set already.
    pub fn follow(&mut self, mode: Mode, now: u64) {
        self.change = Some(Change { mode, signal: None, step: Step::Find { until: now + FIND_US }, again: false, refused: false });
    }

    /// Call in every turn while it `is_busy`.
    pub fn poll(&mut self, chip: &mut impl Chip) -> Poll<End> {
        let Some(mut change) = self.change.take() else { return Poll::Pending };
        let end = self.step(&mut change, chip);
        if end.is_pending() {
            self.change = Some(change);
        }
        end
    }

    fn step(&mut self, c: &mut Change, chip: &mut impl Chip) -> Poll<End> {
        let now = chip.now();
        let scart = c.mode.is_scart() && chip.has_scart();
        match &mut c.step {
            Step::Begin => {
                (c.again, c.refused) = (false, false);
                chip.clear_anew();
                if scart && self.shared && self.on_scart {
                    chip.dark();
                    self.on_scart = true;
                    c.step = Step::Dark { until: now + FRAME_US };
                } else {
                    c.step = Step::Flush;
                }
            }
            Step::Flush => {
                if chip.flush() {
                    let was_scart = core::mem::take(&mut self.on_scart);
                    if was_scart {
                        chip.give_back();
                    }
                    if !c.mode.is_scart() && chip.ask_timing(c.mode, was_scart) {
                        c.step = Step::Timing;
                    } else {
                        self.ask_buffer(c, scart, now + BUFFER_US, chip);
                    }
                }
            }
            Step::Timing => {
                if chip.is_answered() {
                    c.step = if c.again { Step::Begin } else { Step::Changes { until: now + TIMING_US } };
                }
            }
            Step::Changes { until } => {
                if chip.has_timing(c.mode) {
                    self.ask_buffer(c, scart, now + BUFFER_US, chip);
                } else if now > *until {
                    return Poll::Ready(End::Failed);
                }
            }
            Step::Buffer { until } => {
                if chip.is_answered() {
                    // Also for a mode that nobody wants any more: who comes next may have use for it.
                    let given = chip.take_buffer();
                    self.shared &= given;
                    c.step = match (c.again, given) {
                        (true, _) => Step::Begin,
                        (_, true) => Step::Clear,
                        (_, false) => Step::NoBuffer { at: now + AGAIN_US, until: *until },
                    };
                }
            }
            Step::NoBuffer { at, until } => {
                if now > *until {
                    return Poll::Ready(End::Failed);
                }
                if now >= *at {
                    let until = *until;
                    self.ask_buffer(c, scart, until, chip);
                }
            }
            Step::Clear => {
                if chip.clear() {
                    c.step = if scart { Step::Shows { until: now + SHOWS_US } } else { Step::Find { until: now + FIND_US } };
                }
            }
            Step::Shows { until } => {
                if chip.shows_buffer() || now > *until {
                    c.step = Step::Settles { until: now + 1000 };
                }
            }
            Step::Settles { until } => {
                if now >= *until {
                    chip.dark();
                    self.on_scart = true;
                    c.step = Step::Dark { until: now + FRAME_US };
                }
            }
            Step::Dark { until } => {
                if chip.clear() && now >= *until {
                    chip.take_over();
                    c.step = Step::Clock { until: now + CLOCK_US };
                }
            }
            Step::Clock { until } => {
                if chip.clock_stands() || now > *until {
                    let Some(signal) = &c.signal else { return Poll::Ready(End::Blind) };
                    if !chip.run(signal) {
                        return self.refuse(c, chip);
                    }
                    c.step = Step::Fields(Measure::new(signal.period_ns(), chip.now()));
                }
            }
            Step::Fields(measure) => loop {
                let from = chip.now();
                let seen = chip.field();
                match measure.look(from, seen, chip.now()) {
                    Verdict::Right { at } => {
                        c.step = Step::Pins { at, until: at + PINS_US };
                        break;
                    }
                    Verdict::Wrong => return self.refuse(c, chip),
                    // A field ends in a moment: only who looks all the time knows when.
                    Verdict::Stay => {}
                    Verdict::Later => break,
                }
            },
            Step::Pins { at, until } => {
                if chip.pins(now > *until) {
                    let at = *at;
                    return Poll::Ready(if c.refused { End::Refused { at } } else { End::Shown { at } });
                }
            }
            Step::Find { until } => match chip.finds_page() {
                None => return Poll::Ready(End::Blind),
                Some(true) => {
                    chip.field();
                    c.step = Step::Field { until: now + FIELD_US };
                }
                Some(false) if now > *until => return Poll::Ready(End::Blind),
                Some(false) => {}
            },
            Step::Field { until } => {
                if chip.field() {
                    // Still there: not the list of the mode before.
                    if chip.finds_page() == Some(true) {
                        return Poll::Ready(End::Shown { at: now });
                    }
                    c.step = Step::Find { until: now + FIND_US };
                } else if now > *until {
                    return Poll::Ready(End::Blind);
                }
            }
        }
        Poll::Pending
    }

    fn ask_buffer(&mut self, c: &mut Change, scart: bool, until: u64, chip: &mut impl Chip) {
        let size = if scart { Mode::SCART_576I50 } else { c.mode };
        self.shared = scart;
        chip.ask_buffer(size.width(), size.height());
        c.step = Step::Buffer { until };
    }

    /// The standard's signal instead, or none.
    fn refuse(&mut self, c: &mut Change, chip: &mut impl Chip) -> Poll<End> {
        chip.halt();
        match c.mode {
            Mode::Scart(standard) if !c.refused => {
                (c.refused, c.signal) = (true, Some(standard.plain()));
                chip.dark();
                c.step = Step::Dark { until: chip.now() + FRAME_US };
                Poll::Pending
            }
            _ => Poll::Ready(End::Blind),
        }
    }
}
