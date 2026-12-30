//! How long it takes from a button of the first controller until the TV set shows another corner of the picture, and where the time goes: for
//! crates/emu-check/c64/lag.asm and those like it, whose picture is red as long as fire is down. Only in kernels with test-keys, for the log.

use crate::{println, time};

/// What happens to one picture, in microseconds since the start.
#[derive(Clone, Copy, Default)]
struct Way {
    /// Its number.
    frame: u32,
    /// Core 1 gets what is held.
    given: u64,
    /// Core 0 has the picture.
    came: u64,
    /// It begins to draw it.
    drawn: u64,
}

#[derive(Default)]
pub struct Lag {
    held: u32,
    /// Another button since then: the vsync, the time, and the picture that is the first one to know, with the time when it was begun.
    began: Option<(u32, u64, Option<(u32, u64)>)>,
    /// The number of the picture that is being drawn.
    frame: u32,
    /// Of the last pictures: the next one may be begun and even be ready while one is drawn.
    ways: [Way; 4],
    corner: u32,
}

impl Lag {
    pub fn pressed(&mut self, held: u32, vsync: u32) {
        if held != self.held {
            (self.held, self.began) = (held, Some((vsync, time::micros(), None)));
        }
    }

    fn way(&mut self, frame: u32) -> &mut Way {
        &mut self.ways[frame as usize % 4]
    }

    /// Core 1 begins the picture behind this one.
    pub fn given(&mut self, frame: u32) {
        let (frame, given) = (frame.wrapping_add(1), time::micros());
        *self.way(frame) = Way { frame, given, ..Way::default() };
        if let Some((_, _, first @ None)) = &mut self.began {
            *first = Some((frame, given));
        }
    }

    pub fn came(&mut self, frame: u32) {
        self.way(frame).came = time::micros();
    }

    pub fn draws(&mut self, frame: u32) {
        self.frame = frame;
        self.way(frame).drawn = time::micros();
    }

    /// It is on the TV set from the next vsync on, which comes in `left` microseconds.
    pub fn shown(&mut self, pixels: &[u32], vsync: u32, left: u64) {
        let corner = pixels.first().copied().unwrap_or_default();
        let (now, frame, way) = (time::micros(), self.frame, *self.way(self.frame));
        // One from before the button changes for another reason.
        let knows = |began: &mut (_, _, Option<(u32, u64)>)| began.2.is_some_and(|(first, _)| frame.wrapping_sub(first) as i32 >= 0) && way.frame == frame;
        if core::mem::replace(&mut self.corner, corner) != corner && let Some((at, since, Some((first, begun)))) = self.began.take_if(knows) {
            println!(
                "lag: {} vsyncs, {} pictures, {} us until it was drawn: {} until the machine got it, {} for the program, {} for the picture, {} until it was drawn, {} to draw it; {left} until the vsync",
                vsync.wrapping_add(1).wrapping_sub(at), frame.wrapping_sub(first), now - since, begun - since, way.given - begun, way.came - way.given, way.drawn - way.came, now - way.drawn
            );
        }
    }
}
