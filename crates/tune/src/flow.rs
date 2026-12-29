//! Which row comes after which, and how fast. A look at the length of a song needs nothing else.

use alloc::{vec, vec::Vec};

use crate::keep::{Keep, Kept, keep};
use crate::song::{CHANNELS, Cell, Mark, Song};

#[derive(Clone)]
pub struct Flow {
    /// Microseconds since the start.
    pub time: u64,
    pub order: usize,
    pub row: u16,
    /// Ticks per row.
    pub speed: u32,
    /// Beats per minute, if a row were a quarter of one: a tick takes 2.5 s through this.
    pub tempo: u32,
    /// Of everything, up to 64.
    pub loudness: u8,
    /// So often the row is held for its whole length again.
    pub delay: u8,
    /// How often it came around.
    pub rounds: u32,
    /// After this row: a place in the order, a row of the next pattern, one of this pattern.
    jump: Option<u16>,
    leave: Option<u16>,
    back: Option<u16>,
    /// FastTracker begins the pattern after a repeated part at the row where that began.
    slip: u16,
    /// Per channel: first row of a part that is repeated, and how often it still is.
    loops: [[u8; 2]; CHANNELS],
    /// Where patterns were begun, as place in the order and row: a song that is there again has come around.
    seen: Vec<u32>,
}

impl Flow {
    pub fn new(song: &Song) -> Self {
        let (speed, tempo) = (song.speed, song.tempo);
        Self { time: 0, order: 0, row: 0, speed, tempo, loudness: 64, delay: 0, rounds: 0, jump: None, leave: None, back: None, slip: 0, loops: [[0; 2]; CHANNELS], seen: vec![0] }
    }

    /// Begins at this place, as if all before had been played.
    pub fn at(song: &Song, order: usize) -> Self {
        let mut flow = Self::new(song);
        let mark = song.marks.get(order).copied().flatten().unwrap_or(Mark { speed: song.speed, tempo: song.tempo, loudness: 64, ..Mark::default() });
        (flow.order, flow.row, flow.time, flow.speed, flow.tempo, flow.loudness) = (order, mark.row, mark.time, mark.speed, mark.tempo, mark.loudness);
        flow.seen = song.marks.iter().enumerate().filter_map(|(i, m)| m.filter(|m| m.time <= mark.time).map(|m| seen(i, m.row))).collect();
        flow.seen.push(seen(order, mark.row));
        flow
    }

    pub fn pattern(&self, song: &Song) -> usize {
        song.orders.get(self.order).copied().unwrap_or(0) as usize
    }

    /// Of a tick, in microseconds.
    pub fn tick(&self) -> u64 {
        2_500_000 / self.tempo.max(1) as u64
    }

    /// Those effects that change the way or the speed.
    pub fn effect(&mut self, channel: usize, cell: Cell, is_mod: bool) {
        let value = cell.value;
        match (cell.effect, value >> 4) {
            (11, _) => self.jump = Some(value as u16),
            (13, _) => self.leave = Some((value >> 4) as u16 * 10 + (value & 15) as u16),
            (14, 6) => {
                let Some([first, left]) = self.loops.get_mut(channel) else { return };
                match value & 15 {
                    0 => *first = self.row as u8,
                    times => {
                        *left = if *left == 0 { times } else { *left - 1 };
                        if *left > 0 {
                            self.back = Some(*first as u16);
                        }
                        self.slip = if is_mod { 0 } else { *first as u16 };
                    }
                }
            }
            (14, 14) => self.delay = value & 15,
            (15, _) if value >= 32 => self.tempo = value as u32,
            (15, _) if value > 0 => self.speed = value as u32,
            (16, _) => self.loudness = value.min(64),
            _ => {}
        }
    }

    /// The row in one step.
    pub fn pass(&mut self, song: &Song) {
        self.time += self.tick() * self.speed as u64 * (1 + self.delay as u64);
        self.next(song);
    }

    /// The row after this one.
    pub fn next(&mut self, song: &Song) {
        self.delay = 0;
        let (jump, leave, back) = (self.jump.take(), self.leave.take(), self.back.take());
        if jump.is_some() || leave.is_some() {
            self.enter(song, jump.map_or(self.order + 1, |j| j as usize), leave.unwrap_or(0));
        } else if let Some(row) = back {
            self.row = row;
        } else if self.row + 1 >= song.pattern_rows(self.pattern(song)) {
            self.enter(song, self.order + 1, self.slip);
        } else {
            self.row += 1;
        }
    }

    fn enter(&mut self, song: &Song, order: usize, row: u16) {
        let length = song.orders.len();
        self.order = if order < length { order } else if song.restart < length { song.restart } else { 0 };
        self.row = if row < song.pattern_rows(self.pattern(song)) { row } else { 0 };
        self.slip = 0;
        let place = seen(self.order, self.row);
        if self.seen.contains(&place) {
            self.rounds += 1;
            self.seen.clear();
            // Unless this is the first look at the song.
            if let Some(mark) = song.marks.get(self.order).copied().flatten().filter(|m| m.row == self.row && song.length > 0) {
                self.time = mark.time;
            }
        }
        self.seen.push(place);
    }
}

fn seen(order: usize, row: u16) -> u32 {
    (order as u32) << 16 | row as u32
}

impl Kept for Flow {
    fn keep(&mut self, to: &mut dyn Keep) {
        keep!(to; self.time, self.order, self.row, self.speed, self.tempo, self.loudness, self.delay, self.rounds, self.jump, self.leave, self.back, self.slip, self.loops, self.seen);
    }
}
