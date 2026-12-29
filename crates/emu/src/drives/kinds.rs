//! The kinds of drives: which recordings they are made of, and how loud each is beside the others.

use super::recorded::*;

/// A piece of recorded.bin, 8 bits a sample at [`super::RECORDED`] Hz.
#[derive(Clone, Copy)]
pub struct Clip {
    pub from: u32,
    pub len: u32,
    /// How loud its loudest sample was, of 65535: each is packed as loud as can be.
    pub peak: u16,
}

impl Clip {
    /// There is no recording: silence.
    pub const NONE: Clip = Clip { from: 0, len: 0, peak: 0 };
}

/// Steps of the head as they followed each other, or a single one.
pub struct Seek {
    pub clip: Clip,
    /// Samples from one step to the next, in 256ths, and how many there are. 0: it is one step, all of it.
    pub step: u32,
    pub steps: u32,
    /// How it dies away: after a step that no other one follows.
    pub end: Clip,
}

pub struct Kind {
    pub steps: &'static [Seek],
    /// Steps of the head from the outer to the inner stop, if `steps` go from the outer to the inner tracks. 0: any of them anywhere.
    pub places: u16,
    /// Microseconds from one step to the next, for machines that only tell where the head is, and the least that the mechanics can follow.
    pub step: u32,
    pub least: u32,
    /// Samples until a step is there in full. In a seek that goes on as it was recorded nothing is heard of it, but it would take the edge off a
    /// single step.
    pub edge: u8,
    /// The head against its stop.
    pub bump: Clip,
    /// The motor starts, one or more turns as a ring, it stops. Without the first or the last the ring gets faster and slower, in milliseconds.
    pub up: Clip,
    pub run: Clip,
    pub down: Clip,
    pub ramp: (u16, u16),
    /// A disk goes in and out.
    pub inwards: Clip,
    pub outwards: Clip,
    /// How loud: steps and bumps, motor, disks, in 256ths of the recording.
    pub levels: [u16; 3],
}

/// 3.5 inches, 80 tracks. Its motor is hardly there in the recording: raised by 16 dB against the steps, the disks lowered by 11.
pub static AMIGA: Kind = Kind {
    steps: &AMIGA_STEPS,
    places: 0,
    step: 4200,
    least: 1500,
    edge: 24,
    bump: Clip::NONE,
    up: Clip::NONE,
    run: AMIGA_RUN,
    down: Clip::NONE,
    ramp: (400, 300),
    inwards: AMIGA_IN,
    outwards: AMIGA_OUT,
    levels: [380, 2400, 110],
};

/// 5.25 inches, 35 tracks in half steps. Of its disks there is no recording.
pub static C1541: Kind = Kind {
    steps: &C1541_STEPS,
    places: 70,
    step: 15_000,
    least: 1500,
    edge: 2,
    bump: C1541_BUMP,
    up: C1541_UP,
    run: C1541_RUN,
    down: C1541_DOWN,
    ramp: (0, 0),
    inwards: Clip::NONE,
    outwards: Clip::NONE,
    levels: [170, 45, 0],
};
