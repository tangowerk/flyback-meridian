//! Forward faster than time goes, and back in it, while keys are held for that. The guest does the work and keeps the marks to go back to in its
//! own room (`emu::desk`); here is decided what the next piece of work is, and what is said about it.

use crate::{println, time};
use alloc::{format, string::String};
use luneo_beam_emu::ask::{CanGoBack, Ran, Run};

/// Keys that say so, as long as they are held.
pub const FORWARD: u8 = 1;
pub const BACK: u8 = 2;
/// This one switches it on and off.
pub const KEEP: u8 = 4;
/// Those of a controller, held together with Select: bits of `buttons::BUTTONS`.
const PAD_BACK: u32 = 1 << 10;
const PAD_FORWARD: u32 = 1 << 11;
const PAD_KEEP: u32 = 1 << 8;

/// What is held for that goes back so many pictures for each one shown, and after a while twice as many.
const STEP: u32 = 2;
const SLOWLY_US: u64 = 1_500_000;
/// The menu goes back so far at once.
pub const JUMP_S: u32 = 10;
/// What is said is said anew so often, and stays when nobody holds the keys any more.
const SAY_US: u64 = 500_000;
/// Of the time of a picture, for the pictures and the mark that are made in it: per cent.
const SHARE: u64 = 90;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    On,
    Fast,
    /// By so many pictures before the next one.
    Back(u32),
}

/// What the notice over the picture is to be.
pub enum Say {
    This(String),
    /// It is over.
    Nothing,
}

#[derive(Default)]
pub struct Rush {
    /// Fast without a key.
    kept: bool,
    keep_held: bool,
    /// The menu wants to go back once.
    jump: bool,
    way: Way,
    since: u64,
    /// Since the last time that something was said: pictures made, and when that was.
    made: u32,
    said: u64,
    /// For the log: all pictures of this way, forward or back, and in how many pieces of work.
    all: u32,
    pieces: u32,
    /// And the longest of these, in microseconds.
    longest: u64,
    /// The guest's last word.
    ran: Ran,
    say: Option<Say>,
}

impl Rush {
    /// Fast until the next time.
    pub fn toggle(&mut self) {
        self.kept = !self.kept;
    }

    pub fn is_kept(&self) -> bool {
        self.kept
    }

    pub fn jump(&mut self) {
        self.jump = true;
    }

    /// Another program is in front, or none.
    pub fn forget(&mut self) {
        self.ends(time::micros());
        if self.way != Way::On {
            self.say = Some(Say::Nothing);
        }
        *self = Self { say: self.say.take(), ..Self::default() };
    }

    /// It isn't as fast as time now, or goes the other way: how late it is says nothing.
    pub fn is_on(&self) -> bool {
        self.way != Way::On
    }

    pub fn goes_fast(&self) -> bool {
        self.way == Way::Fast
    }

    pub fn goes_back(&self) -> bool {
        matches!(self.way, Way::Back(_))
    }

    pub fn take_say(&mut self) -> Option<Say> {
        self.say.take()
    }

    pub fn ran(&self) -> &Ran {
        &self.ran
    }

    /// The next piece of work. `keys`: of `FORWARD`, `BACK` and `KEEP`, `pads`: what is held with Select. `period`: a picture's time in ns.
    pub fn next(&mut self, keys: u8, pads: u32, period: u64, video_hz: u32) -> Run {
        let keep = keys & KEEP != 0 || pads & PAD_KEEP != 0;
        if keep && !core::mem::replace(&mut self.keep_held, keep) {
            self.toggle();
        }
        self.keep_held = keep;
        let now = time::micros();
        let back = keys & BACK != 0 || pads & PAD_BACK != 0;
        let fast = self.kept || keys & FORWARD != 0 || pads & PAD_FORWARD != 0;
        let jump = core::mem::take(&mut self.jump);
        let way = if jump {
            Way::Back(JUMP_S * video_hz)
        } else if back {
            Way::Back(if self.goes_back() && now > self.since + SLOWLY_US { 2 * STEP } else { STEP })
        } else if fast {
            Way::Fast
        } else {
            Way::On
        };
        if core::mem::discriminant(&way) != core::mem::discriminant(&self.way) {
            self.ends(now);
            (self.since, self.said, self.made, self.all, self.pieces, self.longest) = (now, now, 0, 0, 0, 0);
        }
        self.way = way;
        let back = if let Way::Back(pictures) = way { pictures } else { 0 };
        let can = self.ran.can == CanGoBack::Yes;
        Run { time: (period * SHARE / 100_000) as u32, fast: way == Way::Fast, marks: true, back: if can { back } else { 0 }, ..Run::default() }
    }

    fn ends(&mut self, now: u64) {
        let ms = (now - self.since).max(1000) / 1000;
        match self.way {
            Way::On => return,
            Way::Fast => println!(
                "forward: {} pictures in {ms} ms, {} of them shown, {} us each and {} us for one that is shown, longest turn {} us",
                self.all, self.pieces, self.ran.quiet_us, self.ran.loud_us, self.longest
            ),
            Way::Back(_) => println!("back: {} pictures in {ms} ms, {} more in {} marks of {} KB, {} us each", self.all, self.ran.pictures, self.ran.marks, self.ran.bytes >> 10, self.ran.back_us),
        }
        // What was said about going back stays for its time: it is where one is now.
        if self.way == Way::Fast {
            self.say = Some(Say::Nothing);
        }
    }

    /// So many pictures were made in `took` microseconds. `video_hz`: how many are a second.
    pub fn done(&mut self, count: u32, took: u64, ran: Option<Ran>, title: &str, video_hz: u32) {
        let Some(ran) = ran else { return };
        self.ran = ran;
        self.pieces += 1;
        self.longest = self.longest.max(took);
        let now = time::micros();
        match self.way {
            Way::On => {}
            Way::Fast => {
                self.made += count;
                self.all += count;
                // At once, but not before there is a number.
                let us = now - self.said;
                if us >= if self.all == self.made { SAY_US / 2 } else { SAY_US } {
                    let tenths = (self.made as u64 * 10_000_000 / us + video_hz as u64 / 2) / video_hz.max(1) as u64;
                    self.say = Some(Say::This(format!("Forward x{}.{}", tenths / 10, tenths % 10)));
                    (self.made, self.said) = (0, now);
                }
            }
            Way::Back(_) => {
                self.all = self.all.saturating_add(ran.back);
                let is_first = core::mem::replace(&mut self.made, 1) == 0;
                if !is_first && now < self.said + SAY_US / 4 {
                    return;
                }
                self.said = now;
                let tenths = |pictures: u32| pictures.min(1 << 24) * 10 / video_hz.max(1);
                let (gone, left) = (tenths(self.all), tenths(ran.pictures));
                self.say = Some(Say::This(match ran.can {
                    CanGoBack::Unknown => "Nothing to go back to yet".into(),
                    CanGoBack::Never => format!("{title} can't go back"),
                    CanGoBack::NoRoom => "No memory left to go back".into(),
                    CanGoBack::Yes if left == 0 => format!("Back {}.{} s, no further", gone / 10, gone % 10),
                    CanGoBack::Yes => format!("Back {}.{} s of {}", gone / 10, gone % 10, (gone + left) / 10),
                }));
            }
        }
    }
}
