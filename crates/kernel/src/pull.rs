//! The picture in front is pulled down, and what is behind it stands there as a still: whose it is, how it gets there, and when what is behind
//! comes to the front. How far down is a matter of `luneo_beam_menu::Pull`; the planes are display.rs's.

use crate::{display::{Display, Pulled}, println, time};
use alloc::{boxed::Box, sync::Arc};
use luneo_beam_home::Picture;
use luneo_beam_menu::{Pull as Way, Room};
use luneo_beam_gpu::Fit;
use luneo_beam_proto::dither;
use luneo_beam_term::{Geometry, Image, Screen, pointer};

/// Drawn per turn of the main loop: about this long, asked for every few lines.
const TURN_US: u64 = 400;
const LINES: usize = 4;
/// So long may it take until what was behind is in front.
/// The same for what is to be behind it: without that it isn't pulled down any more.
const LATE_US: u64 = 5_000_000;
/// After a change of the mode the picture is back in its place in this time, or it is taken as it is: but for what will be behind it.
const SETTLE_US: u64 = 500_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    Shell,
    Program(u32),
}

/// Who has the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Front {
    /// The start screen or a sender: they can't be pulled.
    #[default]
    Other,
    Shell,
    Program(u32),
    /// Nobody can tell just now.
    Changes,
}

/// What a still is drawn from.
pub enum Source {
    Shell(Box<Screen>),
    Program(Arc<Picture>),
}

struct Still {
    of: Behind,
    /// The rest of it, from this line on.
    draws: Option<(Source, usize)>,
    begun: u64,
}

struct Leaving {
    since: u64,
    /// The last page of the one before, once somebody else is in front.
    page: Option<usize>,
    /// The still has all of the screen until then.
    whole: bool,
}

pub struct Pull {
    pub way: Way,
    /// So many lines it is down on the screen.
    at: i32,
    /// So many of the lines it was pulled are taken back, as a menu needs the room.
    lift: i32,
    front: Front,
    still: Option<Still>,
    leaving: Option<Leaving>,
    /// It can be done now.
    can: bool,
    /// The signal is a new one since then, and the picture isn't back in its place yet.
    settles: Option<u64>,
    /// What the rest was made for: start of the signal, and the size of the letters.
    of: Option<(u32, bool)>,
    room: Room,
    image: Option<Image>,
    /// Until the log says something about it.
    longest: u64,
}

/// What the main loop knows.
pub struct Now {
    pub front: Front,
    pub behind: Option<Behind>,
    pub large: bool,
    /// Lines that a menu at the bar needs.
    pub menu: Option<usize>,
    /// A page of the device's menu is open.
    pub page: bool,
    /// Tip of the pointer.
    pub tip: Option<(i32, i32)>,
}

impl Pull {
    pub fn new() -> Self {
        Self { way: Way::default(), at: 0, lift: 0, front: Front::Other, still: None, leaving: None, can: false, settles: None, of: None, room: Room { height: 0, bar: 0 }, image: None, longest: 0 }
    }

    pub fn at(&self) -> i32 {
        self.at
    }

    pub fn room(&self) -> Room {
        self.room
    }

    /// The picture is where it stays, also after a change of the mode.
    pub fn is_placed(&self) -> bool {
        self.settles.is_none()
    }

    /// A button of the mouse can't hit anything in this line just now: what is seen isn't where it will be.
    pub fn swallows(&self, y: Option<i32>) -> bool {
        self.settles.is_some_and(|since| time::micros() < since + SETTLE_US || y.is_some_and(|y| y < self.way.lines()))
    }

    /// Whether there is something behind, and a way to show it.
    pub fn can(&self) -> bool {
        self.can && self.leaving.is_none()
    }

    /// The bar is there, the pointer is above everything, and what is in front goes on.
    pub fn is_there(&self) -> bool {
        self.way.is_there() || self.at > 0 || self.leaving.is_some()
    }

    /// What is behind it is on its way to the front: whose is that?
    pub fn leave(&mut self) -> Option<Behind> {
        let of = self.still.as_ref().filter(|_| self.leaving.is_none())?.of;
        self.way = Way::default();
        self.leaving = Some(Leaving { since: time::micros(), page: None, whole: true });
        Some(of)
    }

    fn end(&mut self, display: &mut Display) {
        (self.way, self.at, self.lift, self.still, self.leaving) = (Way::default(), 0, 0, None, None);
        self.settles = None;
        display.pull(Pulled::default());
    }

    /// Call in every turn of the main loop, after everybody else had a look at the keys. So many lines the pointer has to go up, as the picture does.
    pub fn poll(&mut self, now: &Now, source: impl FnOnce(Behind) -> Option<Source>, display: &mut Display) -> i32 {
        let start = time::micros();
        let shift = self.turn(now, source, display, start);
        self.longest = self.longest.max(time::micros() - start);
        shift
    }

    fn turn(&mut self, now: &Now, source: impl FnOnce(Behind) -> Option<Source>, display: &mut Display, start: u64) -> i32 {
        self.can = now.behind.is_some() && matches!(now.front, Front::Shell | Front::Program(_)) && display.can_pull();
        let of = Some((display.signals(), now.large));
        if self.of != of {
            // All that was on the screen is gone, or everything has another size.
            self.of = of;
            let g = Geometry::new(display.mode(), now.large);
            let before = core::mem::replace(&mut self.room, Room { height: g.height as i32, bar: (g.bar() + g.top) as i32 });
            self.way.fit(before.height, self.room);
            (self.still, self.at, self.image) = (None, display.pulled().lines as i32, None);
            self.settles = Some(start);
            if self.leaving.is_some() {
                self.end(display);
            }
        }
        if !self.is_there() {
            self.settles = None;
            self.front = now.front;
            return 0;
        }
        // It stays pulled as far as it was: with the new signal comes a new still, and then the picture goes down to there again.
        if display.is_changing() {
            self.settles = Some(start);
            return 0;
        }
        if now.front != self.front && now.front != Front::Changes {
            let leaving = self.leaving.get_or_insert(Leaving { since: start, page: None, whole: false });
            leaving.page.get_or_insert(display.presented());
        }
        if let Some(leaving) = &mut self.leaving {
            if now.front == Front::Changes {
                leaving.since = start;
            }
            // The first picture of the one that comes takes all of the screen.
            if leaving.page.is_some_and(|p| p != display.presented()) || start > leaving.since + LATE_US {
                self.end(display);
                self.front = now.front;
            } else if leaving.whole {
                self.at = self.room.height;
                display.pull(Pulled { lines: self.at as usize, pointer: None });
            }
            return 0;
        }
        let Some(behind) = now.behind.filter(|_| display.can_pull()) else {
            // It was ended from elsewhere.
            if now.front != Front::Changes {
                self.end(display);
            }
            return 0;
        };
        if self.still.as_ref().is_none_or(|s| s.of != behind) {
            let Some(source) = source(behind) else {
                self.end(display);
                return 0;
            };
            display.begin_still();
            self.still = Some(Still { of: behind, draws: Some((source, 0)), begun: start });
        }
        let is_ready = self.still.as_mut().is_some_and(|s| s.draw(display));
        self.way.turn(start, self.room);
        let mut shift = 0;
        if is_ready {
            self.settles = None;
            let (lines, most) = (self.way.lines(), self.room.height - now.menu.unwrap_or(0) as i32);
            let lift = if now.page { lines } else { (lines - most.max(0)).max(0) };
            shift = core::mem::replace(&mut self.lift, lift) - lift;
            self.at = lines - lift;
        } else if self.settles.is_some_and(|since| start > since + LATE_US) {
            println!("pull: nothing is behind, given up");
            self.end(display);
            return 0;
        }
        if display.has_hardware() && display.pulled().lines as i32 == self.at && now.tip.is_none() && display.pulled().pointer.is_none() {
            return -shift;
        }
        let image = match &mut self.image {
            Some(image) => image,
            none => {
                let image = pointer(&Geometry::new(display.mode(), now.large));
                display.set_pointer(image.width, &image.pixels);
                none.insert(image)
            }
        };
        let pointer = now.tip.filter(|_| !now.page).map(|(x, y)| (x - image.tip.0, y + shift - image.tip.1));
        if !self.way.is_there() && self.at == 0 {
            self.end(display);
        } else {
            display.pull(Pulled { lines: self.at as usize, pointer });
        }
        -shift
    }

    /// For the log: the longest turn since the last call.
    pub fn take_longest(&mut self) -> u64 {
        core::mem::take(&mut self.longest)
    }
}

impl Still {
    /// Some lines of it. True: all are there.
    fn draw(&mut self, display: &mut Display) -> bool {
        let Some((source, next)) = &mut self.draws else { return true };
        let (start, mode, size) = (time::micros(), display.mode(), (display.fb.width, display.fb.height));
        let fit = match source {
            Source::Program(p) => Fit::lines((p.width, p.height), size),
            Source::Shell(_) => Fit::default(),
        };
        while *next < size.1 && time::micros() - start < TURN_US {
            for y in *next..(*next + LINES).min(size.1) {
                let line = display.still_line(y);
                match source {
                    Source::Shell(screen) => screen.draw(y, line),
                    Source::Program(p) => fit.line(&p.pixels, y, line),
                }
                dither(line, y, mode.timing().interlaced);
            }
            *next += LINES;
        }
        let done = *next >= size.1;
        if done {
            display.show_still();
            println!("pull: {:?} is behind, after {} us", self.of, time::micros() - self.begun);
            self.draws = None;
        }
        done
    }
}
