//! How long it takes from a button of the first controller until the TV set shows another corner of the picture: for `crates/emu-check/c64/lag.asm`, whose
//! border is red as long as fire is down. Only in kernels with test-keys, for the log.

use crate::{println, time};

#[derive(Default)]
pub struct Lag {
    held: u32,
    /// Another button since then: the vsync, the time, and the picture that is the first one to know.
    began: Option<(u32, u64, Option<u32>)>,
    /// The number of the picture that is being drawn.
    frame: u32,
    corner: u32,
}

impl Lag {
    pub fn pressed(&mut self, held: u32, vsync: u32) {
        // What was held is taken back with every picture and looked at again.
        if held != self.held {
            (self.held, self.began) = (held, Some((vsync, time::micros(), None)));
        }
    }

    /// Core 1 begins the picture behind this one.
    pub fn given(&mut self, frame: u32) {
        if let Some((_, _, first @ None)) = &mut self.began {
            *first = Some(frame.wrapping_add(1));
        }
    }

    pub fn draws(&mut self, frame: u32) {
        self.frame = frame;
    }

    /// It is on the TV set from the next vsync on.
    pub fn shown(&mut self, pixels: &[u32], vsync: u32) {
        let corner = pixels.first().copied().unwrap_or_default();
        if core::mem::replace(&mut self.corner, corner) != corner && let Some((at, since, Some(first))) = self.began.take() {
            println!("lag: {} vsyncs, {} pictures, {} us until it was drawn", vsync.wrapping_add(1).wrapping_sub(at), self.frame.wrapping_sub(first), time::micros() - since);
        }
    }
}
