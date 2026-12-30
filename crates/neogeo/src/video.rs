//! The picture: a colour behind all, up to 381 columns of sprites, which can be made smaller, and the letters in front. Drawn line by line when
//! the beam comes to it, so whatever a program changes in between is seen from there on. "Comes to it" is said late: lines are only due then, and
//! are drawn before something changes, or at the end of the picture, which most of them are. There several processors can do it at once.

use alloc::vec;
use alloc::vec::Vec;

use luneo_beam_ym2610::kept;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 224;
/// The first line that is seen, of 264.
pub const TOP: usize = 16;
pub const LINES: usize = 264;
/// Here the picture is over, and the program is told.
pub const BLANK: usize = TOP + HEIGHT;

/// Sprites in one line, the others aren't drawn.
const MOST: usize = 96;
const SPRITES: usize = 381;
/// The control blocks behind the tiles: how small, where from above, where from the left.
const SMALL: usize = 0x8000;
const Y: usize = 0x8200;
const X: usize = 0x8400;
const FIX: usize = 0x7000;

/// Which of the 16 dots of a line are left when a sprite is made narrower: the leftmost one is the highest bit.
const NARROW: [u16; 16] = [
    0x0080, 0x0880, 0x0888, 0x2888, 0x288A, 0x2A8A, 0x2AAA, 0xAAAA, 0xAAEA, 0xBAEA, 0xBAEB, 0xBBEB, 0xBBEF, 0xFBEF, 0xFBFF, 0xFFFF,
];

/// One column, with what it has from the one it hangs on.
#[derive(Clone, Copy, Default)]
struct Column {
    number: u16,
    x: u16,
    y: u16,
    /// Lines it covers at most.
    lines: u16,
    tall: u8,
    wide: u8,
    /// It has more tiles than it can: the pattern repeats.
    again: bool,
}

#[derive(Clone)]
pub struct Video {
    /// 32K words of tiles, 2K of control.
    pub vram: Vec<u16>,
    at: u16,
    step: u16,
    /// Read when the address was set.
    ahead: u16,
    /// Two banks of 4096 colours, as the program wrote them.
    pub palette: Vec<u16>,
    pub bank: bool,
    pub shadow: bool,
    /// The board's own letters instead of the game's.
    pub own_letters: bool,
    /// 7: speed of the animation, 3: it stands still; and the timer's bits.
    pub mode: u16,
    animation: u8,
    animation_left: u8,
    /// Which columns there are now: has to be found out again.
    changed: bool,
    columns: Vec<Column>,
    /// The palette as it is seen, both banks, and all of it darker.
    colours: Vec<u32>,
    pub frame: Vec<u32>,
    /// Lines of the 264 that are drawn, and those that the beam has come to.
    pub drawn: usize,
    pub due: usize,
}

/// What draws needs of others: the cartridge's sprites, the letters of whoever has them now, and which lines are left of a sprite that is made smaller.
#[derive(Clone, Copy)]
pub struct Chips<'a> {
    pub sprites: &'a [u8],
    pub letters: &'a [u8],
    pub rows: &'a [u8],
}

kept!(Video { vram at step ahead palette bank shadow own_letters mode animation animation_left ; changed columns colours frame drawn due });

fn colour(v: u16, shadow: bool) -> u32 {
    // Five bits for each, and one that is dark for all.
    let dark = v as u32 >> 15 ^ 1;
    let level = |high: u32, low: u32| {
        let six = (v as u32 >> high & 15) << 2 | (v as u32 >> low & 1) << 1 | dark;
        let eight = six << 2 | six >> 4;
        if shadow { eight / 2 } else { eight }
    };
    level(8, 14) << 16 | level(4, 13) << 8 | level(0, 12)
}

impl Default for Video {
    fn default() -> Self {
        Self {
            vram: vec![0; 0x8800], at: 0, step: 0, ahead: 0, palette: vec![0; 0x2000], bank: false, shadow: false, own_letters: true, mode: 0, animation: 0, animation_left: 0, changed: true,
            columns: Vec::new(), colours: vec![0; 0x4000], frame: vec![0; WIDTH * HEIGHT], drawn: 0, due: 0,
        }
    }
}

/// A part of a picture to draw.
pub type Job<'a> = &'a mut (dyn FnMut() + Send);

/// What a program may change.
#[derive(Clone, Copy)]
pub enum Change {
    /// In the video memory, where the address is.
    Word(u16),
    /// Address, value and which halves of it.
    Colour(u32, u16, u16),
    Mode(u16),
    Bank(bool),
    Shadow(bool),
    Letters(bool),
}

/// The upper part has 2K only.
fn place(at: u16) -> usize {
    if at & 0x8000 != 0 { at as usize & 0x87FF } else { at as usize }
}

impl Video {
    pub fn set_address(&mut self, at: u16) {
        (self.at, self.ahead) = (at, self.vram[place(at)]);
    }

    pub fn set_step(&mut self, step: u16) {
        self.step = step;
    }

    pub fn read(&self, step: bool) -> u16 {
        if step { self.step } else { self.ahead }
    }

    pub fn write(&mut self, v: u16) {
        let at = place(self.at);
        if at >= SMALL {
            self.changed = true;
        }
        self.vram[at] = v;
        self.set_address(self.at & 0x8000 | self.at.wrapping_add(self.step) & 0x7FFF);
    }

    pub fn animation(&self) -> u8 {
        self.animation & 7
    }

    pub fn colour_at(&self, at: u32) -> u16 {
        self.palette[at as usize >> 1 & 0xFFF | (self.bank as usize) << 12]
    }

    pub fn set_colour(&mut self, at: u32, v: u16, lanes: u16) {
        let i = at as usize >> 1 & 0xFFF | (self.bank as usize) << 12;
        self.palette[i] = self.palette[i] & !lanes | v & lanes;
        self.show(i);
    }

    fn show(&mut self, i: usize) {
        let v = self.palette[i];
        (self.colours[i], self.colours[i + 0x2000]) = (colour(v, false), colour(v, true));
    }

    /// After a state was loaded.
    pub fn renew(&mut self) {
        self.changed = true;
        (0..0x2000).for_each(|i| self.show(i));
    }

    /// A picture is over.
    pub fn next(&mut self) {
        if self.animation_left == 0 {
            (self.animation_left, self.animation) = ((self.mode >> 8) as u8, self.animation.wrapping_add(1));
        } else {
            self.animation_left -= 1;
        }
    }

    fn find_columns(&mut self) {
        self.changed = false;
        self.columns.clear();
        let mut last = Column::default();
        for n in 1..=SPRITES {
            let (small, y) = (self.vram[SMALL + n], self.vram[Y + n]);
            let mut now = Column { number: n as u16, wide: (small >> 8) as u8 & 15, ..last };
            if y & 0x40 != 0 {
                // Hangs on the one before it.
                now.x = last.x.wrapping_add(last.wide as u16 + 1) & 0x1FF;
            } else {
                let rows = y & 0x3F;
                now.x = self.vram[X + n] >> 7;
                now.y = 0x200 - (y >> 7);
                (now.tall, now.again, now.lines) = (small as u8, rows > 32, if rows > 32 { 0x200 } else { rows * 16 });
            }
            last = now;
            if now.lines > 0 {
                self.columns.push(now);
            }
        }
    }

    /// Whether something that is seen changes with this, so that the lines that are due have to be drawn before.
    pub fn is_seen(&self, change: Change) -> bool {
        self.drawn < self.due
            && match change {
                Change::Word(v) => self.vram[place(self.at)] != v,
                Change::Colour(at, v, lanes) => (self.colour_at(at) ^ v) & lanes != 0,
                Change::Mode(v) => (self.mode ^ v) & 8 != 0,
                Change::Bank(is) => self.bank != is,
                Change::Shadow(is) => self.shadow != is,
                Change::Letters(own) => self.own_letters != own,
            }
    }

    /// All lines that are due, in so many parts that can be drawn at once.
    pub fn draw(&mut self, chips: Chips, parts: usize, work: &mut dyn FnMut(&mut [Job])) {
        let lines = self.drawn.clamp(TOP, BLANK)..self.due.clamp(TOP, BLANK);
        self.drawn = self.due;
        if lines.is_empty() {
            return;
        }
        if self.changed {
            self.find_columns();
        }
        let mut frame = core::mem::take(&mut self.frame);
        let this = &*self;
        let out = &mut frame[(lines.start - TOP) * WIDTH..(lines.end - TOP) * WIDTH];
        let each = lines.len().div_ceil(parts.max(1));
        let mut jobs: Vec<_> = out
            .chunks_mut(each * WIDTH)
            .enumerate()
            .map(|(n, out)| {
                let first = lines.start + n * each;
                move || out.as_chunks_mut::<WIDTH>().0.iter_mut().zip(first..).for_each(|(out, line)| this.draw_line(line, out, chips))
            })
            .collect();
        match &mut jobs[..] {
            [one] => one(),
            jobs => work(&mut jobs.iter_mut().map(|j| j as Job).collect::<Vec<_>>()),
        }
        drop(jobs);
        self.frame = frame;
    }

    /// Line `line` of the 264.
    fn draw_line(&self, line: usize, out: &mut [u32; WIDTH], Chips { sprites, letters, rows }: Chips) {
        let from = (self.bank as usize) << 12 | (self.shadow as usize) << 13;
        let colours = &self.colours[from..from + 0x1000];
        out.fill(colours[0xFFF]);
        let (mut count, moving) = (0, self.mode & 8 == 0);
        let tiles = sprites.len() / 128;
        let most = tiles.next_power_of_two().max(1) - 1;
        for c in &self.columns {
            let inside = (line as u16).wrapping_sub(c.y) & 0x1FF;
            if inside >= c.lines {
                continue;
            }
            count += 1;
            if count > MOST {
                break;
            }
            if (WIDTH as u16..0x1F1).contains(&c.x) {
                continue;
            }
            // The lower half of a tall one is the upper one in a mirror: the ROM only knows 16 tiles.
            let (mut row, mut turned, tall) = (inside & 0xFF, inside & 0x100 != 0, c.tall as u16);
            if turned {
                row ^= 0xFF;
            }
            if c.again {
                row %= (tall + 1) * 2;
                if row > tall {
                    row = (tall + 1) * 2 - 1 - row;
                    turned = !turned;
                }
            }
            let Some(at) = rows.get((c.tall as usize) << 8 | row as usize) else { continue };
            let (mut dots, mut tile) = (at & 15, at >> 4);
            if turned {
                (dots, tile) = (dots ^ 15, tile ^ 31);
            }
            let words = &self.vram[(c.number as usize) << 6 | (tile as usize) << 1..][..2];
            let mut number = words[0] as usize | (words[1] as usize & 0xF0) << 12;
            if moving {
                if words[1] & 8 != 0 {
                    number = number & !7 | self.animation as usize & 7;
                } else if words[1] & 4 != 0 {
                    number = number & !3 | self.animation as usize & 3;
                }
            }
            if words[1] & 2 != 0 {
                dots ^= 15;
            }
            let Some(line) = sprites.get((number & most) * 128 + dots as usize * 8..).and_then(|s| s.first_chunk::<8>()) else { continue };
            let line = u64::from_le_bytes(*line);
            if line != 0 {
                let palette = (words[1] >> 8) as usize * 16;
                stripe(out, c.x, if words[1] & 1 != 0 { mirrored(line) } else { line }, NARROW[c.wide as usize], &colours[palette..palette + 16]);
            }
        }
        // The letters: 40 columns of 32, one behind the other.
        let row = line / 8;
        for (i, out) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            let word = self.vram[FIX + i * 32 + row] as usize;
            let Some(tile) = letters.get((word & 0xFFF) * 32..).and_then(|s| s.first_chunk::<32>()) else { continue };
            let line = [16, 24, 0, 8].map(|at| tile[at + line % 8]);
            if line != [0; 4] {
                let palette = &colours[(word >> 12) * 16..][..16];
                for (two, v) in out.as_chunks_mut::<2>().0.iter_mut().zip(line) {
                    if v & 15 != 0 {
                        two[0] = palette[v as usize & 15];
                    }
                    if v >> 4 != 0 {
                        two[1] = palette[v as usize >> 4];
                    }
                }
            }
        }
    }
}

/// 16 dots of 4 bits the other way round.
fn mirrored(v: u64) -> u64 {
    let v = v.swap_bytes();
    v >> 4 & 0x0F0F_0F0F_0F0F_0F0F | (v & 0x0F0F_0F0F_0F0F_0F0F) << 4
}

/// 16 dots or fewer from `x` on, which may be left of the picture.
#[inline]
fn stripe(out: &mut [u32], x: u16, mut line: u64, narrow: u16, palette: &[u32]) {
    let Some(palette) = palette.first_chunk::<16>() else { return };
    if narrow == 0xFFFF
        && let Some(out) = out.get_mut(x as usize..).and_then(|o| o.first_chunk_mut::<16>())
    {
        for dot in out {
            let v = line as usize & 15;
            *dot = if v != 0 { palette[v] } else { *dot };
            line >>= 4;
        }
        return;
    }
    let (mut x, mut keep) = (x, narrow);
    for _ in 0..16 {
        if keep & 0x8000 != 0 {
            let v = line as usize & 15;
            if v != 0 && let Some(dot) = out.get_mut(x as usize) {
                *dot = palette[v];
            }
            x = (x + 1) & 0x1FF;
        }
        (keep, line) = (keep << 1, line >> 4);
    }
}
