//! The keyboard: a small computer of its own that sends a key when the machine has confirmed the one before.

use crate::board::{Board, NEVER};
use crate::state::kept;

const US: u64 = 4;
const MS: u64 = crate::paula::CLOCK / 1000;

#[derive(Clone, Debug)]
pub struct Keyboard {
    pub at: u64,
    queue: [u8; 32],
    count: usize,
    /// Codes sent after it was switched on: 0 none, 1 "keys follow", 2 "no more", then the keys.
    stage: u8,
    waits: bool,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self { at: 300 * MS, queue: [0; 32], count: 0, stage: 0, waits: false }
    }
}

impl Keyboard {
    pub(crate) fn fits(&self) -> bool {
        self.count <= self.queue.len()
    }

    pub fn restart(&mut self, now: u64) {
        *self = Self { at: now + 300 * MS, ..Self::default() };
    }

    /// A key by its number, with 0x80 when it is let go.
    fn put(&mut self, code: u8) {
        if self.count < self.queue.len() {
            self.queue[self.count] = code;
            self.count += 1;
        }
    }
}

impl Board {
    pub fn key(&mut self, code: u8) {
        self.keyboard.put(code);
        if self.keyboard.stage == 2 && !self.keyboard.waits && self.keyboard.at == NEVER {
            self.keyboard.at = self.now;
            self.soon(self.now);
        }
    }

    pub(crate) fn keyboard_step(&mut self) {
        let k = &mut self.keyboard;
        k.at = NEVER;
        let code = match k.stage {
            0 => 0xFD,
            1 => 0xFE,
            _ if k.count == 0 => return,
            _ => k.queue[0],
        };
        k.waits = true;
        // Without an answer it tries again.
        k.at = self.now + 143 * MS;
        self.cias[0].receive(self.now, !code.rotate_left(1));
        self.soon(self.cias[0].at);
    }

    /// The machine has let the line go again.
    pub(crate) fn keyboard_heard(&mut self) {
        let k = &mut self.keyboard;
        if core::mem::take(&mut k.waits) {
            if k.stage < 2 {
                k.stage += 1;
            } else {
                k.queue.copy_within(1.., 0);
                k.count -= 1;
            }
            // Eight bits of 60 microseconds.
            let at = self.now + 480 * US;
            k.at = at;
            self.soon(at);
        }
    }
}

kept!(Keyboard { at queue count stage waits });
