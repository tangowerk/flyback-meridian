//! A film for a cartridge that is too small for it, as Sprite_tm's flash cartridge and VEXTREME bring it: the program on the cartridge writes a 2 to
//! [`TURN`], and the next [`PIECE`] bytes of a file are at [`WINDOW`] then. What is in them is between the program and its file.
//!
//! The file is read by whoever runs the machine: [`Film::wants`], [`Film::told`]. As long as a piece isn't there, the machine stands still.

use alloc::{sync::Arc, vec::Vec};

use crate::state::{Keep, Keeper};

pub const TURN: u16 = 0x7FFF;
pub const WINDOW: usize = 0x4000;
pub const PIECE: usize = 0x600;
/// So much is asked for at once, and so much is there before it is needed: almost three seconds with 30 pieces a second.
const READ: usize = 0x1_0000;
const AHEAD: usize = 2 * READ;

#[derive(Clone, Default)]
pub struct Film {
    /// What the cartridge sees. Empty: it has never asked.
    pub(crate) window: Arc<Vec<u8>>,
    /// Where the next piece is in the file.
    at: u32,
    /// The program has asked for a piece that isn't there yet.
    pub(crate) waits: bool,
    /// What has been read, and from where on.
    ahead: Arc<Vec<u8>>,
    from: u32,
    /// Where the file ends, once that is known. 0: there is none.
    end: Option<u32>,
}

impl Film {
    pub(crate) fn turn(&mut self) {
        self.waits = self.end != Some(0);
        self.show();
    }

    /// The next piece, if somebody waits for it and it is there. After the last whole one comes the first one again.
    fn show(&mut self) {
        if !self.waits {
            return;
        }
        if self.end.is_some_and(|end| self.at as usize + PIECE > end as usize) {
            self.at = 0;
        }
        let begin = self.at.checked_sub(self.from).map(|n| n as usize);
        if let Some(piece) = begin.and_then(|b| self.ahead.get(b..b + PIECE)) {
            (self.window, self.waits) = (Arc::new(piece.to_vec()), false);
            self.at += PIECE as u32;
        }
    }

    /// From where on the file is to be read, and how much. The same again until there is an answer.
    pub fn wants(&mut self) -> Option<(u32, usize)> {
        if self.window.is_empty() && !self.waits || self.end == Some(0) {
            return None;
        }
        // After a state of another time what is there is of no use.
        if !(self.from..=self.from + self.ahead.len() as u32).contains(&self.at) {
            (self.ahead, self.from) = (Arc::default(), self.at);
        }
        let next = self.from + self.ahead.len() as u32;
        ((next - self.at) < AHEAD as u32 && self.end.is_none_or(|end| next < end)).then_some((next, READ))
    }

    /// What is there from `from` on; less than was wanted: the file ends there. `None`: there is no such file.
    pub fn told(&mut self, from: u32, data: Option<&[u8]>) {
        let Some(data) = data else {
            (self.end, self.waits) = (Some(0), false);
            return;
        };
        if data.len() < READ {
            let end = from + data.len() as u32;
            self.end = Some(if end < PIECE as u32 { 0 } else { end });
            self.waits &= self.end != Some(0);
        }
        if from == self.from + self.ahead.len() as u32 {
            let gone = (self.at.saturating_sub(self.from) as usize).min(self.ahead.len());
            self.ahead = Arc::new([&self.ahead[gone..], data].concat());
            self.from += gone as u32;
        }
        self.show();
    }

    /// Nothing at all for a cartridge without one: its states are as they always were.
    pub(crate) fn keep(&mut self, k: &mut Keeper) {
        let is_one = match k {
            Keeper::Out(_) => self.waits || !self.window.is_empty(),
            Keeper::In { rest, .. } => !rest.is_empty(),
        };
        if !is_one {
            (self.window, self.waits) = (Arc::default(), false);
            self.at = 0;
            return;
        }
        self.at.keep(k);
        self.waits.keep(k);
        let mut window = [0xFF; PIECE];
        window[..self.window.len()].copy_from_slice(&self.window);
        k.bytes(&mut window);
        k.refuse_if(self.at > 1 << 30 || !(self.at as usize).is_multiple_of(PIECE));
        self.window = Arc::new(window.to_vec());
    }
}
