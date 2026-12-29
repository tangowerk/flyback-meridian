//! When the words of the picture are fetched. Agnus has a few flip-flops for it, which DDFSTRT, DDFSTOP, the window and the DMA bit
//! set and clear while a line goes by. The table of a line is worked out in advance and again when one of these registers is written.

use crate::board::{Board, CLOCKS, slot};
use crate::state::kept;

const START: u16 = 1;
const STOP: u16 = 2;
/// The hard limits: fetching may begin, fetching has to end.
const MAY: u16 = 4;
const MUST_END: u16 = 8;
const DMA_ON: u16 = 16;
const DMA_OFF: u16 = 32;
const WINDOW_OPENS: u16 = 64;
const WINDOW_CLOSES: u16 = 128;
const MODE: u16 = 256;

#[derive(Clone, Copy, Debug, Default)]
struct Signal {
    h: usize,
    what: u16,
    con0: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct State {
    /// The window is open in this line.
    window: bool,
    dma: bool,
    may: bool,
    started: bool,
    runs: bool,
    /// The next unit is the last one, this one is.
    ends: bool,
    last: bool,
    count: usize,
    con0: u16,
}

#[derive(Clone, Debug)]
pub struct Fetch {
    /// The slots, 0 where nothing is fetched.
    pub planes: [u8; CLOCKS + 1],
    /// Where fetching begins: sprites behind that place lose theirs.
    pub begins: usize,
    /// Something is different from the line before.
    pub changed: bool,
    start: usize,
    stop: usize,
    top: usize,
    bottom: usize,
    window: [u16; 3],
    signals: [Signal; 40],
    count: usize,
    touched: bool,
    first: State,
    after: State,
}

impl Default for Fetch {
    fn default() -> Self {
        Self {
            planes: [0; CLOCKS + 1],
            begins: usize::MAX,
            changed: true,
            start: 0,
            stop: 0,
            top: 0,
            bottom: 0x100,
            window: [0; 3],
            signals: [Signal::default(); 40],
            count: 0,
            touched: true,
            first: State::default(),
            after: State::default(),
        }
    }
}

impl Fetch {
    pub(crate) fn fits(&self) -> bool {
        self.count <= self.signals.len()
    }

    fn signal(&mut self, h: usize, what: u16, con0: u16) {
        if h >= CLOCKS {
            return;
        }
        let place = self.signals[..self.count].iter().position(|s| s.h >= h).unwrap_or(self.count);
        if place < self.count && self.signals[place].h == h {
            let s = &mut self.signals[place];
            s.what |= what;
            if what & MODE != 0 {
                s.con0 = con0;
            }
        } else if self.count < self.signals.len() {
            self.signals.copy_within(place..self.count, place + 1);
            self.signals[place] = Signal { h, what, con0 };
            self.count += 1;
        }
        self.touched = true;
    }

    fn forget(&mut self, from: usize, what: u16) {
        self.signals[..self.count].iter_mut().filter(|s| s.h >= from).for_each(|s| s.what &= !what);
        self.touched = true;
    }

    /// What every line begins with.
    fn usual(&mut self) {
        self.count = 0;
        self.signal(0x18, MAY, 0);
        self.signal(self.start, START, 0);
        self.signal(self.stop, STOP, 0);
        self.signal(0xD8, MUST_END, 0);
        self.touched = false;
    }

    fn work_out(&mut self, ecs: bool) {
        let mut state = self.first;
        if !state.window {
            (state.runs, state.count) = (false, 0);
        }
        self.begins = usize::MAX;
        self.planes = [0; CLOCKS + 1];
        let mut order = order(state.con0, ecs);
        let mut from = 0;
        for i in 0..=self.count {
            let signal = if i < self.count { self.signals[i] } else { Signal { h: CLOCKS, what: 0, con0: 0 } };
            let to = signal.h.min(CLOCKS);
            for h in from..to {
                let place = state.count << 1 | h & 1;
                if place == 0 {
                    if state.last {
                        (state.runs, state.last) = (false, false);
                        if !ecs {
                            state.may = false;
                        }
                    }
                    if state.ends {
                        (state.ends, state.last) = (false, true);
                    }
                }
                if state.runs {
                    self.planes[h] = order[state.last as usize][place];
                    state.count = (state.count + (h & 1)) & 3;
                    self.begins = self.begins.min(h);
                } else {
                    state.count = 0;
                }
            }
            from = to;
            if signal.what & MODE != 0 {
                state.con0 = signal.con0;
                order = self::order(state.con0, ecs);
            }
            state.see(signal.what, ecs);
        }
        state.ends &= ecs;
        if ecs {
            state.may = false;
        }
        self.after = state;
    }
}

impl State {
    fn see(&mut self, what: u16, ecs: bool) {
        let on = |bits: u16| what & bits != 0;
        if !ecs {
            if on(DMA_OFF) {
                (self.dma, self.runs, self.count) = (false, false, 0);
            } else if on(DMA_ON) {
                self.dma = true;
            }
        }
        if on(WINDOW_CLOSES) {
            (self.window, self.runs, self.count) = (false, false, 0);
        } else if on(WINDOW_OPENS) {
            self.window = true;
        }
        if on(MAY) {
            self.may = true;
            if ecs {
                self.runs |= self.started && !on(STOP);
            }
        }
        if on(MUST_END) {
            self.ends |= self.runs;
        }
        let begin = |s: &mut Self| s.runs = (s.runs || s.may) && s.window && s.dma;
        if ecs {
            match (on(START), on(STOP)) {
                (true, true) if on(MAY) => {
                    self.started = true;
                    begin(self);
                }
                (true, true) => {
                    self.ends |= self.runs;
                    if on(MUST_END) {
                        self.started = true;
                    } else {
                        self.started = self.window;
                        begin(self);
                    }
                }
                (true, false) => {
                    self.started = true;
                    begin(self);
                }
                (false, true) => {
                    self.started = false;
                    self.ends |= self.runs;
                }
                _ => {}
            }
            if on(DMA_OFF) {
                (self.dma, self.runs, self.count) = (false, false, 0);
            } else if on(DMA_ON) {
                self.dma = true;
                self.runs = (self.runs || self.may) && self.window && self.started;
            }
        } else if on(START) && (!on(STOP) || !self.runs) {
            begin(self);
        } else if on(STOP) {
            self.ends |= self.runs;
        }
    }
}

/// The planes of a unit of eight cycles, and of the last one.
fn order(con0: u16, ecs: bool) -> [[u8; 8]; 2] {
    let planes = (con0 >> 12 & 7) as u8;
    let (places, planes, last): ([u8; 8], u8, usize) = if con0 & 0x40 != 0 && ecs {
        ([1, 0, 1, 0, 1, 0, 1, 0], if planes > 2 { 0 } else { planes }, 6)
    } else if con0 & 0x8000 != 0 {
        ([3, 1, 2, 0, 3, 1, 2, 0], if planes > 4 { 0 } else { planes }, 4)
    } else {
        ([9, 3, 5, 1, 9, 2, 4, 0], if planes > 6 { 4 } else { planes }, 0)
    };
    let mut units = [[0; 8]; 2];
    for (i, p) in places.into_iter().enumerate().filter(|(_, p)| *p < planes) {
        units[0][i] = slot::PLANE + p;
        units[1][i] = slot::PLANE + p + if i >= last { slot::LAST } else { 0 };
    }
    units
}

impl Board {
    /// The table of a new line.
    pub(crate) fn plan_line(&mut self) {
        let f = &mut self.fetch;
        let mut first = f.after;
        first.dma = self.dmacon & 0x300 == 0x300;
        first.con0 = self.con0;
        if self.v == f.bottom || self.v == crate::board::LINES - 1 {
            first.window = false;
        } else if self.v == f.top {
            first.window = true;
        }
        let new = f.touched || first != f.first;
        if f.touched {
            f.usual();
        }
        f.first = first;
        if new {
            f.work_out(self.config.ecs_agnus);
        }
        if new || f.changed {
            f.changed = false;
            self.plan();
        }
    }

    fn plan_again(&mut self) {
        self.fetch.work_out(self.config.ecs_agnus);
        self.plan();
        self.fetch.changed = true;
    }

    pub(crate) fn fetch_enabled(&mut self, on: bool) {
        self.fetch.signal(self.h + 3, if on { DMA_ON } else { DMA_OFF }, 0);
        self.plan_again();
    }

    pub(crate) fn fetch_mode(&mut self) {
        self.fetch.signal(self.h, MODE, self.con0);
        self.plan_again();
    }

    /// DDFSTRT, DDFSTOP.
    pub(crate) fn set_fetch(&mut self, reg: u16, value: u16) {
        let (h, value) = (self.h, value as usize);
        let f = &mut self.fetch;
        let (old, what, from) = if reg == 0x092 { (&mut f.start, START, h) } else { (&mut f.stop, STOP, h + 1) };
        if core::mem::replace(old, value) == value && value != h {
            return;
        }
        f.forget(from, what);
        if value > h {
            f.signal(value, what, 0);
        }
        self.plan_again();
    }

    /// DIWSTRT, DIWSTOP, DIWHIGH.
    pub(crate) fn set_window(&mut self, reg: u16, value: u16) {
        let f = &mut self.fetch;
        let which = [0x08E, 0x090, 0x1E4].iter().position(|r| *r == reg).unwrap_or(0);
        f.window[which] = value;
        let [start, stop, high] = f.window.map(|w| w as usize);
        if which == 2 {
            f.top = start >> 8 | (high & 7) << 8;
            f.bottom = stop >> 8 | high & 0x700;
            return;
        }
        if which == 0 {
            f.top = start >> 8;
        } else {
            f.bottom = stop >> 8 | if stop & 0x8000 != 0 { 0 } else { 0x100 };
        }
        let now = if self.v == f.bottom && which == 1 {
            WINDOW_CLOSES
        } else if self.v == f.top && self.v != f.bottom {
            WINDOW_OPENS
        } else {
            return;
        };
        f.signal(self.h + 2, now, 0);
        self.plan_again();
    }
}

kept!(Signal { h what con0 });
kept!(State { window dma may started runs ends last count con0 });
kept!(Fetch { planes begins changed start stop top bottom window signals count touched first after });
