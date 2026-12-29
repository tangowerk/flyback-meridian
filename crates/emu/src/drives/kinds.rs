//! The kinds of drives: which recordings they are made of, and how loud each is beside the others.

use super::recorded::*;

/// A piece of recorded.bin, 8 bits a sample, each piece packed as loud as can be.
#[derive(Clone, Copy)]
pub struct Clip {
    pub from: u32,
    pub len: u32,
    /// How loud its loudest sample was, of 65535.
    pub peak: u16,
}

impl Clip {
    /// Silence.
    pub const NONE: Clip = Clip { from: 0, len: 0, peak: 0 };
}

/// A piece of recorded.bin in blocks with a scale of their own, for so many samples.
#[derive(Clone, Copy)]
pub struct Piece {
    pub from: u32,
    pub len: u32,
}

pub enum Kind {
    Click(Click),
    Strike(Strike),
}

/// See `click.rs`.
pub struct Click {
    pub click: Piece,
    /// The motor takes hold of a disk that is new, it starts, one turn of it as a ring.
    pub snatch: Piece,
    pub start: Piece,
    pub spin: Piece,
    /// Microseconds from one step to the next, for machines that only tell where the head is.
    pub step: u32,
}

/// See `strike.rs`.
pub struct Strike {
    /// From the outer to the inner tracks, and how many steps of the head there are from stop to stop.
    pub steps: &'static [Clip],
    pub places: u16,
    /// Microseconds from one step to the next, for machines that only tell where the head is, and the least that the mechanics can follow.
    pub step: u32,
    pub least: u32,
    /// The head against its stop.
    pub bump: Clip,
    /// The motor starts, one turn as a ring, it stops.
    pub up: Clip,
    pub run: Clip,
    pub down: Clip,
    /// How loud: steps and bumps, motor, in 256ths of the recording.
    pub levels: [i32; 2],
}

/// 3.5 inches, 80 tracks. The loudness of its parts is that of the recordings.
pub static AMIGA: Kind = Kind::Click(Click { click: AMIGA_CLICK, snatch: AMIGA_SNATCH, start: AMIGA_START, spin: AMIGA_SPIN, step: 4200 });

/// 5.25 inches, 35 tracks in half steps. Of its disks there is no recording.
pub static C1541: Kind = Kind::Strike(Strike {
    steps: &C1541_STEPS,
    places: 70,
    step: 15_000,
    least: 1500,
    bump: C1541_BUMP,
    up: C1541_UP,
    run: C1541_RUN,
    down: C1541_DOWN,
    levels: [170, 45],
});
