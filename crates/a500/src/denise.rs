//! Denise: the picture out of the log. A line needs nothing of the others but the registers it begins with, so several processors can
//! draw one picture. Pixels are high resolution ones, four in a cycle; a row begins where the beam goes back, at cycle $12.

use alloc::{boxed::Box, vec::Vec};

use crate::board::{Board, CLOCKS, LINES};
use crate::state::kept;

/// What is drawn of a line and of a picture: all that a television may show.
pub const WIDTH: usize = 720;
pub const HEIGHT: usize = 285;
const LEFT: usize = 122;
const TOP: usize = 26;
const FIRST_CLOCK: usize = 0x12;
const ROW: usize = 1024;
/// Where a picture can be cut into parts.
pub const PARTS: usize = 3;
const PART: usize = HEIGHT / PARTS;

/// A word for a register at a cycle.
#[derive(Clone, Copy, Debug, Default)]
pub struct Event {
    pub h: u8,
    /// Its address, halved.
    pub reg: u8,
    pub value: u16,
}

impl Event {
    /// Its cycle in the row.
    #[inline(always)]
    fn clock(&self) -> usize {
        if self.h as usize >= FIRST_CLOCK { self.h as usize - FIRST_CLOCK } else { self.h as usize + CLOCKS - FIRST_CLOCK }
    }
}

/// The registers of Denise as they are now.
#[derive(Clone, Debug)]
pub struct Look {
    regs: [u16; 256],
    /// Sprites that wait for their place.
    armed: u8,
    /// DIWHIGH was written after DIWSTRT, after DIWSTOP: it counts until the next write to them.
    high: [bool; 2],
}

impl Default for Look {
    fn default() -> Self {
        Self { regs: [0; 256], armed: 0, high: [false; 2] }
    }
}

impl Look {
    #[inline(always)]
    pub fn set(&mut self, reg: u16, value: u16) {
        self.regs[(reg >> 1) as usize & 0xFF] = value;
        match reg {
            0x08E | 0x090 => self.high[(reg as usize - 0x8E) / 2] = false,
            0x1E4 => self.high = [true; 2],
            _ => {}
        }
        if (0x140..0x180).contains(&reg) {
            let n = (reg - 0x140) >> 3;
            match reg & 6 {
                2 => self.armed &= !(1 << n),
                4 => self.armed |= 1 << n,
                _ => {}
            }
        }
    }

    #[inline(always)]
    pub(crate) fn get(&self, reg: usize) -> u16 {
        self.regs[reg >> 1]
    }

    /// The places where the window opens and closes.
    fn window(&self) -> (usize, usize) {
        let (start, stop) = (self.get(0x08E) as usize & 0xFF, self.get(0x090) as usize & 0xFF);
        let high = self.get(0x1E4) as usize;
        (
            window_place(start | if self.high[0] { (high >> 5 & 1) << 8 } else { 0 }),
            window_place(stop | if self.high[1] { (high >> 13 & 1) << 8 } else { 0x100 }),
        )
    }
}

/// All writes of one picture.
#[derive(Clone)]
pub struct Log {
    pub events: Vec<Event>,
    starts: [u32; LINES + 1],
    lines: usize,
    first: Look,
    /// One line before each part begins.
    before: [Look; PARTS],
    ecs: bool,
    /// Super high resolution as three versions of another emulator show it, for comparisons: 1, the upper bits of every other pixel; 2, one
    /// colour for four pixels; 3, every other pixel with its own colour.
    pub sharp: u8,
    /// It has a line more, and in an interlaced picture its lines are the upper ones.
    pub long: bool,
    pub laced: bool,
}

impl Log {
    pub(crate) fn fits(&self) -> bool {
        self.lines < LINES && self.starts[..=self.lines].is_sorted() && self.starts[self.lines] as usize <= self.events.len()
    }

    pub fn new() -> Self {
        Self {
            events: Vec::with_capacity(CLOCKS * LINES),
            starts: [0; LINES + 1],
            lines: 0,
            first: Look::default(),
            before: Default::default(),
            ecs: false,
            sharp: 0,
            long: true,
            laced: false,
        }
    }

    pub fn begin(&mut self, look: &Look, ecs: bool, long: bool) {
        self.events.clear();
        // A picture with a line less would leave the last one of another picture there, and be in a state with it.
        self.starts.fill(0);
        self.first = look.clone();
        (self.ecs, self.long, self.lines) = (ecs, long, 0);
        self.laced = look.get(0x100) & 4 != 0;
        self.before.iter_mut().for_each(|b| *b = look.clone());
    }

    pub fn line(&mut self, v: usize, look: &Look) {
        self.starts[v] = self.events.len() as u32;
        self.lines = v;
        if v >= TOP - 1 && (v - (TOP - 1)).is_multiple_of(PART) && (v - (TOP - 1)) / PART < PARTS {
            self.before[(v - (TOP - 1)) / PART] = look.clone();
        }
    }

    fn row(&self, v: usize) -> &[Event] {
        let end = if v < self.lines { self.starts[v + 1] as usize } else { self.events.len() };
        if v > self.lines { &[] } else { &self.events[self.starts[v] as usize..end] }
    }

    /// Whether the window is open sideways where a line begins, which has these registers then. A picture begins with an open one, and only
    /// the places in DIWSTRT and DIWSTOP change that: if the beam never gets there, it stays as it is, from line to line.
    fn window_before(&self, v: usize, look: &Look) -> bool {
        let in_window = |e: &&Event| matches!(e.reg as u16 * 2, 0x08E | 0x090 | 0x1E4);
        let after = |look: &Look, from: usize, to: usize, open: bool| {
            let (start, stop) = look.window();
            let at = |x: usize| (from..to).contains(&x).then_some(x);
            match (at(start), at(stop)) {
                (None, None) => open,
                (start, stop) => start > stop,
            }
        };
        // Nearly always the line before tells it.
        if v > 0 && !self.row(v - 1).iter().any(|e| in_window(&e)) {
            let open = after(look, 0, ROW, true);
            if open == after(look, 0, ROW, false) {
                return open;
            }
        }
        let (mut look, mut open) = (self.first.clone(), true);
        for v in 0..v {
            let mut from = 0;
            for e in self.row(v).iter().filter(in_window) {
                let to = 4 * e.clock();
                open = after(&look, from, to, open);
                look.set(e.reg as u16 * 2, e.value);
                from = to;
            }
            open = after(&look, from, ROW, open);
        }
        open
    }

    /// The lines of one part, 0x00RRGGBB.
    pub fn draw(&self, part: usize, out: &mut [u32]) {
        let first = TOP + part * PART;
        let mut painter = Painter::new(&self.before[part], self.ecs, self.window_before(first - 1, &self.before[part]));
        painter.sharp = self.sharp;
        painter.line(self.row(first - 1), None, None);
        for (y, out) in out.as_chunks_mut::<WIDTH>().0.iter_mut().enumerate().take(PART) {
            painter.line(self.row(first + y), Some(out), None);
        }
    }
}

impl Default for Log {
    fn default() -> Self {
        Self::new()
    }
}

/// Hold and modify, by the two highest planes (and the border): the part of the pixel before that stays, and where the new one goes.
const HAM_NEW: [u32; 8] = [0, 0x00_00FF, 0xFF_0000, 0x00_FF00, 0, 0, 0, 0];
const HAM_WHOLE: [u32; 8] = [!0, 0, 0, 0, !0, !0, !0, !0];

/// Eight pixels, one per byte, the leftmost in the lowest one.
const SPREAD: [u64; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut b = 0;
        while b < 8 {
            if i >> (7 - b) & 1 != 0 {
                t[i] |= 1 << (8 * b);
            }
            b += 1;
        }
        i += 1;
    }
    t
};

const BYTES: u64 = 0x0101_0101_0101_0101;
/// The border: colour 0, or black.
const BORDER: u8 = 64;
/// Nothing is there: every sprite is in front of it.
const NOTHING: u8 = 255;

fn rgb(c: u16) -> u32 {
    let c = c as u32;
    ((c & 0xF00) * 0x1100) | ((c & 0xF0) * 0x110) | ((c & 0xF) * 0x11)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// The planes are the number of the colour.
    Plain,
    /// By a table.
    Mapped,
    Ham,
    Super,
}

/// A small list in the order of the places.
struct Changes<const N: usize> {
    list: [(i16, u8, u16); N],
    count: usize,
}

impl<const N: usize> Changes<N> {
    fn new() -> Self {
        Self { list: [(0, 0, 0); N], count: 0 }
    }

    fn add(&mut self, x: i16, reg: u8, value: u16) {
        if self.count < N {
            let mut i = self.count;
            while i > 0 && self.list[i - 1].0 > x {
                self.list[i] = self.list[i - 1];
                i -= 1;
            }
            self.list[i] = (x, reg, value);
            self.count += 1;
        }
    }

    fn all(&self) -> &[(i16, u8, u16)] {
        &self.list[..self.count]
    }
}

#[derive(Clone)]
struct Painter {
    look: Look,
    /// As the colours and priorities see them, which is a little later.
    con0: u16,
    con2: u16,
    con3: u16,
    ecs: bool,
    sharp: u8,
    window: bool,
    start: usize,
    stop: usize,
    colours: [u32; 128],
    mode: Mode,
    map: [u8; 128],
    depth: [u8; 128],
    /// Of the sprites, two in one: two bits each, and 16 if they are one.
    sprites: [[u8; ROW]; 4],
    painted: [(usize, usize); 4],
}

/// The place of a horizontal position of the window; the counter begins anew in a line.
fn window_place(x: usize) -> usize {
    match x {
        0..2 => usize::MAX,
        2..36 => 840 + 2 * (x - 2),
        36..456 => 2 * x - 72,
        _ => usize::MAX,
    }
}

impl Painter {
    fn new(look: &Look, ecs: bool, window: bool) -> Self {
        let mut p = Self {
            look: look.clone(),
            con0: look.get(0x100),
            con2: look.get(0x104),
            con3: look.get(0x106),
            ecs,
            sharp: 0,
            window,
            start: 0,
            stop: 0,
            colours: [0; 128],
            mode: Mode::Plain,
            map: [0; 128],
            depth: [0; 128],
            sprites: [[0; ROW]; 4],
            painted: [(ROW, 0); 4],
        };
        (0..32).for_each(|i| p.colour(i, look.get(0x180 + 2 * i)));
        p.place_window();
        p.set_mode();
        p
    }

    fn colour(&mut self, i: usize, value: u16) {
        self.colours[i] = rgb(value);
        if i == 0 {
            self.colour_border();
        }
        self.colours[32 + i] = rgb(value) >> 1 & 0x7F_7F7F;
    }

    fn colour_border(&mut self) {
        let black = self.ecs && self.con0 & 1 != 0 && self.con3 & 0x20 != 0;
        self.colours[BORDER as usize] = if black { 0 } else { self.colours[0] };
    }

    fn place_window(&mut self) {
        (self.start, self.stop) = self.look.window();
    }

    /// What the bits of the planes mean.
    fn set_mode(&mut self) {
        let (con0, con2) = (self.con0, self.con2);
        let depth = |v: u16| if v > 4 { NOTHING } else { v as u8 };
        let (front, back) = (depth(con2 & 7), depth(con2 >> 3 & 7));
        self.mode = if con0 & 0x40 != 0 && self.ecs {
            Mode::Super
        } else if con0 & 0x8800 == 0x800 {
            Mode::Ham
        } else if con0 & 0x400 != 0 || back == NOTHING || self.ecs && con2 & 0x200 != 0 {
            Mode::Mapped
        } else {
            Mode::Plain
        };
        for i in 0..64u8 {
            let (mut to, mut depth) = (i, if i == 0 { NOTHING } else { back });
            if con0 & 0x400 != 0 {
                let one = i & 1 | i >> 1 & 2 | i >> 2 & 4;
                let two = i >> 1 & 1 | i >> 2 & 2 | i >> 3 & 4;
                let first = one != 0 && (two == 0 || con2 & 0x40 == 0);
                (to, depth) = match (first, two != 0) {
                    (true, _) => (if front == NOTHING { 0 } else { one }, front),
                    (_, true) => (if back == NOTHING { 0 } else { 8 + two }, back),
                    _ => (0, NOTHING),
                };
            } else if self.mode == Mode::Mapped && i & 16 != 0 {
                // The fifth plane wins over the four below.
                to = i & 0x30;
            }
            if con0 & 0xF4C0 == 0x6000 && self.ecs && con2 & 0x200 != 0 {
                // KILLEHB: 32 colours twice instead of half as bright ones.
                to = i & 31;
            }
            (self.map[i as usize], self.depth[i as usize]) = (to, depth);
        }
        self.map[BORDER as usize] = BORDER;
        self.depth[BORDER as usize] = NOTHING;
    }

    fn planes(&self) -> usize {
        let con0 = self.look.get(0x100);
        let n = (con0 >> 12 & 7) as usize;
        let most = if con0 & 0x40 != 0 && self.ecs { 2 } else if con0 & 0x8000 != 0 { 4 } else { return n.min(6) };
        if n > most { 0 } else { n }
    }

    /// The words of the odd (0) or the even planes (1) go through the shift registers.
    #[inline(always)]
    fn shift(&self, row: &mut [u8; ROW], words: &[u16; 6], side: usize, clock: usize) {
        let con0 = self.look.get(0x100);
        let at = 4 * clock + 2 + 2 * (self.look.get(0x102) >> (4 * side) & 1) as usize;
        let mut halves = [0u64; 2];
        for p in (side..self.planes()).step_by(2) {
            halves[0] |= SPREAD[(words[p] >> 8) as usize] << p;
            halves[1] |= SPREAD[(words[p] & 0xFF) as usize] << p;
        }
        let keep = BYTES * if side == 0 { 0xAA } else { 0x55 };
        let mut put = |at: usize, v: u64, keep: u64| {
            if let Some(to) = row.get_mut(at..at + 8) {
                let to: &mut [u8; 8] = to.try_into().unwrap();
                *to = (u64::from_le_bytes(*to) & keep | v).to_le_bytes();
            }
        };
        if con0 & 0x40 != 0 && self.ecs {
            // Two pixels in one: the right one two bits higher.
            let mut v = 0;
            for (i, half) in halves.into_iter().enumerate() {
                for x in 0..4 {
                    let two = half >> (16 * x);
                    v |= (two & 3 | (two >> 8 & 3) << 2) << (8 * (4 * i + x));
                }
            }
            put(at, v, BYTES * if side == 0 { 0xFA } else { 0xF5 });
        } else if con0 & 0x8000 != 0 {
            put(at, halves[0], keep);
            put(at + 8, halves[1], keep);
        } else {
            for (i, half) in halves.into_iter().enumerate() {
                for (j, four) in [half as u32, (half >> 32) as u32].into_iter().enumerate() {
                    let f = four as u64;
                    let f = (f | f << 16) & 0x0000_FFFF_0000_FFFF;
                    let f = (f | f << 8) & 0x00FF_00FF_00FF_00FF;
                    put(at + 16 * i + 8 * j, f | f << 8, keep);
                }
            }
        }
    }

    /// A sprite as it is between two changes: it begins if its place is in between.
    fn sprite(&mut self, n: usize, from: i32, to: i32) {
        if self.look.armed >> n & 1 == 0 {
            return;
        }
        let r = 0x140 + 8 * n;
        let (pos, control) = (self.look.get(r), self.look.get(r + 2));
        let x = 2 * (((pos & 0xFF) << 1 | control & 1) as i32) - 70;
        if x < from.max(0) || x >= to || x as usize + 32 > ROW {
            return;
        }
        let x = x as usize;
        let (a, b) = (self.look.get(r + 4), self.look.get(r + 6));
        let one = (self.look.get(0x142 + 8 * (n | 1)) as u8 & 0x80) >> 3;
        let (shift, keep) = if n & 1 == 0 { (0, 0xFC) } else { (2, 0xF3) };
        // In super high resolution the newer chip draws them half as wide.
        let width = if self.ecs && self.look.get(0x100) & 0x40 != 0 { 1 } else { 2 };
        let row = &mut self.sprites[n / 2];
        for (i, pixels) in row[x..x + 16 * width].chunks_exact_mut(width).enumerate() {
            let v = ((a >> (15 - i) & 1 | (b >> (15 - i) & 1) << 1) as u8) << shift | one;
            pixels.iter_mut().for_each(|p| *p = *p & keep & 0x0F | v);
        }
        let p = &mut self.painted[n / 2];
        *p = (p.0.min(x), p.1.max(x + 32));
    }

    fn line(&mut self, events: &[Event], out: Option<&mut [u32; WIDTH]>, collisions: Option<&mut u16>) {
        let mut row = [0u8; ROW];
        let mut changes = Changes::<256>::new();
        let mut windows = Changes::<64>::new();
        let mut words = [0u16; 6];
        // From which cycle on each half of the planes waits for its turn.
        let mut waits = [usize::MAX; 2];
        let mut opened = ROW;
        let mut since = [0i32; 8];
        let mut drawn = false;
        for e in events {
            let clock = e.clock();
            let (reg, x) = (e.reg as u16 * 2, 4 * clock as i16);
            match reg {
                0x110..=0x11E => {
                    self.look.set(reg, e.value);
                    if reg == 0x110 {
                        self.turns(&mut row, &words, &mut waits, clock + 1);
                        words.copy_from_slice(&self.look.regs[0x88..0x8E]);
                        waits = [clock + 1; 2];
                        opened = opened.min(4 * clock + 3);
                        drawn = true;
                    }
                }
                0x180.. if reg < 0x1C0 => {
                    self.look.set(reg, e.value);
                    changes.add(x, e.reg, e.value);
                }
                0x100..=0x106 => {
                    self.turns(&mut row, &words, &mut waits, clock);
                    self.look.set(reg, e.value);
                    match reg {
                        0x100 => changes.add((x - 4).max(0), e.reg, e.value),
                        0x104 => changes.add(x + 4, e.reg, e.value),
                        0x106 => changes.add((x - 4).max(0), e.reg, e.value),
                        _ => {}
                    }
                }
                0x140..=0x17E => {
                    let n = (reg as usize - 0x140) / 8;
                    let at = x as i32 + if reg & 4 == 0 { 6 } else { 4 };
                    self.sprite(n, since[n], at);
                    since[n] = at;
                    self.look.set(reg, e.value);
                }
                0x08E | 0x090 | 0x1E4 => windows.add(x, e.reg, e.value),
                _ => self.look.set(reg, e.value),
            }
        }
        self.turns(&mut row, &words, &mut waits, CLOCKS + 8);
        if self.look.armed != 0 {
            (0..8).for_each(|n| self.sprite(n, since[n], ROW as i32));
        }
        let open = self.border(&mut row, &windows, opened, drawn);
        if let Some(found) = collisions {
            self.collide(&row, open, found);
        }
        match out {
            Some(out) => self.colour_all(&row, &changes, out),
            None => {
                for &(_, reg, value) in changes.all() {
                    self.apply(reg, value);
                }
            }
        }
        for (row, painted) in self.sprites.iter_mut().zip(&mut self.painted) {
            if painted.0 < painted.1 {
                row[painted.0..painted.1].fill(0);
                *painted = (ROW, 0);
            }
        }
    }

    /// Up to a cycle: whose turn has come goes to the screen.
    #[inline(always)]
    fn turns(&self, row: &mut [u8; ROW], words: &[u16; 6], waits: &mut [usize; 2], to: usize) {
        for (side, wait) in waits.iter_mut().enumerate() {
            if *wait >= to {
                continue;
            }
            let con0 = self.look.get(0x100);
            let mask = if con0 & 0x40 != 0 && self.ecs { 1 } else if con0 & 0x8000 != 0 { 3 } else { 7 };
            let scroll = (self.look.get(0x102) >> (4 * side + 1)) as usize & mask;
            let turn = (*wait..to).find(|clock| ((clock + FIRST_CLOCK) % CLOCKS) & mask == scroll);
            match turn {
                Some(clock) => {
                    self.shift(row, words, side, clock);
                    *wait = usize::MAX;
                }
                None => *wait = to,
            }
        }
    }

    /// Clears what is outside of the window. Gives where it is open, from the first opening to the last closing.
    fn border(&mut self, row: &mut [u8; ROW], windows: &Changes<64>, opened: usize, drawn: bool) -> (usize, usize) {
        let mut open = (ROW, 0);
        let mut from = 0;
        let (mut clear_from, mut clear) = (0, !self.window);
        for i in 0..=windows.count {
            let to = if i < windows.count { windows.list[i].0 as usize } else { ROW };
            let mut turns = [(self.start, true), (self.stop, false)];
            if turns[1].0 < turns[0].0 {
                turns.swap(0, 1);
            }
            for (at, opens) in turns.into_iter().filter(|t| (from..to).contains(&t.0)) {
                if opens && clear {
                    let at = at.max(opened);
                    self.clear(row, clear_from, at);
                    (clear, clear_from) = (false, at);
                    open.0 = open.0.min(at);
                } else if !opens && !clear {
                    (clear, clear_from) = (true, at.max(clear_from));
                    open.1 = open.1.max(at);
                }
                self.window = opens;
            }
            if i < windows.count {
                let (_, reg, value) = windows.list[i];
                self.look.set(reg as u16 * 2, value);
                self.place_window();
            }
            from = to;
        }
        if clear {
            self.clear(row, clear_from, ROW);
        } else {
            if open.0 == ROW {
                // It was open all the time.
                self.clear(row, 0, opened);
                open.0 = opened;
            }
            open.1 = ROW;
        }
        if !drawn { (ROW, 0) } else { open }
    }

    fn clear(&mut self, row: &mut [u8; ROW], from: usize, to: usize) {
        let to = to.min(ROW);
        if from < to {
            row[from..to].fill(BORDER);
            for (sprites, painted) in self.sprites.iter_mut().zip(&self.painted) {
                let (a, b) = (from.max(painted.0), to.min(painted.1));
                if a < b {
                    sprites[a..b].fill(0);
                }
            }
        }
    }

    fn apply(&mut self, reg: u8, value: u16) {
        match reg as usize * 2 {
            0x100 => {
                self.con0 = value;
                self.set_mode();
                self.colour_border();
            }
            0x104 => {
                self.con2 = value;
                self.set_mode();
            }
            0x106 => {
                self.con3 = value;
                self.colour_border();
            }
            _ => self.colour(reg as usize & 31, value),
        }
    }

    fn colour_all(&mut self, row: &[u8; ROW], changes: &Changes<256>, out: &mut [u32; WIDTH]) {
        let sprites = self.painted.iter().fold((ROW, 0), |a, p| (a.0.min(p.0), a.1.max(p.1)));
        let mut from = LEFT;
        let mut held = self.colours[0];
        for i in 0..=changes.count {
            let to = if i < changes.count { (changes.list[i].0 as usize).clamp(from, LEFT + WIDTH) } else { LEFT + WIDTH };
            if from < to {
                let part = &mut out[from - LEFT..to - LEFT];
                self.colour_part(row, from, part, &mut held);
                let (a, b) = (from.max(sprites.0), to.min(sprites.1));
                if a < b {
                    self.over(row, a, &mut out[a - LEFT..b - LEFT]);
                }
                from = to;
            }
            if i < changes.count {
                let (_, reg, value) = changes.list[i];
                self.apply(reg, value);
            }
        }
    }

    #[inline(always)]
    fn colour_part(&self, row: &[u8; ROW], from: usize, out: &mut [u32], held: &mut u32) {
        let pixels = &row[from..from + out.len()];
        match self.mode {
            Mode::Plain => out.iter_mut().zip(pixels).for_each(|(o, p)| *o = self.colours[*p as usize & 127]),
            Mode::Mapped => out.iter_mut().zip(pixels).for_each(|(o, p)| *o = self.colours[self.map[*p as usize & 127] as usize & 127]),
            Mode::Ham => {
                let mut next = |p: u8| {
                    // The map only differs with two playfields at once.
                    let c = self.map[p as usize & 127] & 15;
                    let kind = p as usize >> 4 & 7;
                    // Without a jump for each pixel, which nobody can foresee. What a colour register gives is only of use for the first kind
                    // and the border, whose number is a bit of its own.
                    let colour = self.colours[(c & (p >> 6 & 1).wrapping_sub(1) | p & BORDER) as usize];
                    let new = (c as u32 * 0x11_1111) & HAM_NEW[kind] | colour & HAM_WHOLE[kind];
                    *held = *held & !(HAM_NEW[kind] | HAM_WHOLE[kind]) | new;
                    *held
                };
                // In low resolution two next to each other are the same, and the second one changes nothing any more.
                let odd = (from & 1).min(out.len());
                let ((alone, out), (one, pixels)) = (out.split_at_mut(odd), pixels.split_at(odd));
                alone.iter_mut().zip(one).for_each(|(o, &p)| *o = next(p));
                for (o, p) in out.chunks_mut(2).zip(pixels.chunks(2)) {
                    match (o, p) {
                        ([a, b], &[p, q]) => {
                            *a = next(p);
                            *b = if p == q { *a } else { next(q) };
                        }
                        (o, p) => o.iter_mut().zip(p).for_each(|(o, &p)| *o = next(p)),
                    }
                }
            }
            Mode::Super => {
                for (i, o) in out.iter_mut().enumerate() {
                    let x = from + i;
                    let (a, b) = (row[x & !1], row[x | 1]);
                    if (a | b) & BORDER != 0 {
                        *o = self.colours[row[x] as usize & 127];
                        continue;
                    }
                    if self.sharp == 3 {
                        *o = self.colours[row[x] as usize & 3];
                        continue;
                    }
                    if self.sharp == 1 {
                        let c = self.colours[(row[x] & 3 | (row[x + 1] & 3) << 2) as usize];
                        *o = (c >> 6 & 0x03_0303) * 0x55;
                        continue;
                    }
                    if self.sharp == 2 {
                        let c = self.colours[(a & 3 | (b & 3) << 2) as usize];
                        *o = ((c >> 6 & 0x03_0303) + (c >> 4 & 0x03_0303)) * 0x2A;
                        continue;
                    }
                    // Four pixels make two numbers of colours; of each colour the left ones show the upper bits, the right ones the lower.
                    let [p, q] = [(a & 3) | (b & 3) << 2, a >> 2 & 3 | b & 12].map(|n| self.colours[n as usize & 15]);
                    let half = |c: u32| if x & 1 == 0 { (c >> 6 & 0x03_0303) * 0x55 } else { (c >> 4 & 0x03_0303) * 0x55 };
                    let (p, q) = (half(p), half(q));
                    *o = (p >> 1 & 0x7F_7F7F) + (q >> 1 & 0x7F_7F7F);
                }
            }
        }
    }

    /// The sprites, where they are in front.
    fn over(&self, row: &[u8; ROW], from: usize, out: &mut [u32]) {
        for (i, o) in out.iter_mut().enumerate() {
            let x = from + i;
            for (pair, sprites) in self.sprites.iter().enumerate() {
                let v = sprites[x];
                if v & 15 == 0 {
                    continue;
                }
                let c = if v & 16 != 0 {
                    v & 15
                } else {
                    4 * pair as u8 + if v & 3 != 0 { v & 3 } else { v >> 2 & 3 }
                };
                if (pair as u8) < self.depth[row[x] as usize & 127] {
                    *o = self.colours[16 + c as usize];
                }
                break;
            }
        }
    }

    /// CLXDAT: which of the sprites and planes touch in this line.
    fn collide(&self, row: &[u8; ROW], (from, to): (usize, usize), found: &mut u16) {
        let con = self.look.get(0x098);
        let (uses, wants) = ((con >> 6 & 63) as u8, con as u8 & 63);
        let dual = self.con0 & 0x400 != 0;
        for x in (from..to.min(ROW)).step_by(2) {
            let different = (row[x] ^ wants) & uses;
            let (odd, even) = (different & 0x15 == 0, different & 0x2A == 0);
            *found |= (odd && even) as u16;
            let mut groups = 0u16;
            for (pair, sprites) in self.sprites.iter().enumerate() {
                let v = sprites[x];
                groups |= ((v & 3 != 0 || (v & 12 != 0 && con >> (12 + pair) & 1 != 0)) as u16) << pair;
            }
            if groups != 0 {
                if odd && (even || dual) {
                    *found |= groups << 1;
                }
                if even {
                    *found |= groups << 5;
                }
                for (bit, both) in [3, 5, 9, 6, 10, 12].into_iter().enumerate() {
                    *found |= ((groups & both == both) as u16) << (9 + bit);
                }
            }
        }
    }
}

/// What touched what is only looked for when a program asks: that is a second pass through the log.
#[derive(Clone, Default)]
pub struct Collisions {
    painter: Option<Box<Painter>>,
    line: usize,
    data: u16,
    /// Pictures for which it still looks after a question.
    wanted: u8,
}

impl Collisions {
    pub fn take(&mut self) -> u16 {
        core::mem::take(&mut self.data) | 0x8000
    }

    fn run(&mut self, log: &Log, to: usize) {
        let painter = self.painter.get_or_insert_with(|| Box::new(Painter::new(&log.first, log.ecs, true)));
        for v in self.line..to {
            let mut found = 0;
            painter.line(log.row(v), None, Some(&mut found));
            if v >= TOP {
                self.data |= found;
            }
        }
        self.line = self.line.max(to);
    }

    pub fn picture_over(&mut self, log: &Log) {
        if self.wanted > 0 {
            self.wanted -= 1;
            self.run(log, log.lines + 1);
        }
        self.painter = None;
        self.line = 0;
    }
}

impl Board {
    /// Up to the line before this one.
    pub(crate) fn collide(&mut self) {
        self.collisions.wanted = 50;
        self.collisions.run(&self.log, self.log.lines);
    }
}

kept!(Event { h reg value });
kept!(Look { regs armed high });
kept!(Log { events starts lines first before ecs long laced; sharp });
// The painter only lives within a picture.
kept!(Collisions { line data wanted; painter });

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with one word of colour 1 in each line, and what is written into the places of the window: line, cycle, both registers.
    /// Gives whether the word is there at lines 0, 100 and 200 of what is shown: one in each part.
    fn shown(first: [u16; 2], later: &[(usize, u8, [u16; 2])]) -> [bool; 3] {
        let mut look = Look::default();
        for (reg, value) in [(0x100, 0x1200), (0x182, 0xF00), (0x08E, first[0]), (0x090, first[1])] {
            look.set(reg, value);
        }
        let mut log = Log::new();
        log.begin(&look, false, true);
        for v in 0..LINES {
            log.line(v, &look);
            let mut add = |h, reg: u16, value| {
                log.events.push(Event { h, reg: (reg / 2) as u8, value });
                look.set(reg, value);
            };
            add(0x60, 0x110, 0xFFFF);
            for &(_, h, places) in later.iter().filter(|l| l.0 == v) {
                add(h, 0x08E, places[0]);
                add(h + 2, 0x090, places[1]);
            }
        }
        [0, 100, 200].map(|y| {
            let mut out = alloc::vec![0; WIDTH * PART];
            log.draw(y / PART, &mut out);
            out[y % PART * WIDTH..][..WIDTH].contains(&0xFF_0000)
        })
    }

    /// By the book, pixel by pixel, against the way without choices: in pairs and not, from every place.
    #[test]
    fn hold_and_modify() {
        let mut look = Look::default();
        for (reg, value) in [(0x100, 0x6A00), (0x104, 0x24)].into_iter().chain((0..32).map(|i| (0x180 + 2 * i, 0x123 * i + 0x4F1))) {
            look.set(reg, value);
        }
        let p = Painter::new(&look, false, true);
        assert!(p.mode == Mode::Ham);
        let mut random = 0x1234_5678u32;
        let mut row = [0u8; ROW];
        for x in 0..ROW {
            random = random.wrapping_mul(0x19_660D).wrapping_add(0x3C6E_F35F);
            // Mostly two alike, and now and then the border.
            row[x] = if random >> 30 != 0 && x > 0 { row[x - 1] } else if random >> 27 & 7 == 0 { BORDER } else { (random >> 16) as u8 & 63 };
        }
        for (from, len) in (0..40).flat_map(|from| [0, 1, 2, 3, 64, 701].map(|len| (from, len))) {
            let (mut out, mut held, mut want) = (alloc::vec![0; len], 0x12_34_56, 0x12_34_56u32);
            p.colour_part(&row, from, &mut out, &mut held);
            for (x, &got) in out.iter().enumerate() {
                let v = row[from + x];
                let n = v as u32 & 15;
                want = match v >> 4 {
                    0 => p.colours[n as usize],
                    1 => want & 0xFF_FF00 | (n * 0x11),
                    2 => want & 0x00_FFFF | (n * 0x11) << 16,
                    3 => want & 0xFF_00FF | (n * 0x11) << 8,
                    _ => p.colours[BORDER as usize],
                };
                assert_eq!(got, want, "{x} of {len} from {from}");
            }
            assert_eq!(held, want);
        }
    }

    #[test]
    fn a_window_whose_places_never_come_stays_as_it_is() {
        const USUAL: [u16; 2] = [0x2C81, 0x2CC1];
        const NEVER: [u16; 2] = [0x2C01, 0x00FF];
        assert_eq!(shown(USUAL, &[]), [true; 3]);
        // A picture begins with an open one.
        assert_eq!(shown(NEVER, &[]), [true; 3]);
        assert_eq!(shown(USUAL, &[(0, 0x18, NEVER)]), [true; 3]);
        // At the left of a later line it is closed, in the middle open.
        assert_eq!(shown(USUAL, &[(1, 0x18, NEVER)]), [false; 3]);
        assert_eq!(shown(USUAL, &[(1, 0x80, NEVER)]), [true; 3]);
        assert_eq!(shown(NEVER, &[(60, 0x18, USUAL), (62, 0x18, NEVER)]), [true, false, false]);
    }
}
