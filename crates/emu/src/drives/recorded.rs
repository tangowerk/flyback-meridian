//! Where things are in recorded.bin. Made by tools/drives/make.py, not by hand; the sources are in SOURCES.md.

use super::kinds::{Clip, Seek};

/// 1541: one turn of the running motor, a ring.
pub static C1541_RUN: Clip = Clip { from: 0, len: 4410, peak: 11523 };

/// 1541: the motor starts. The ring follows without a seam.
pub static C1541_UP: Clip = Clip { from: 4410, len: 3059, peak: 16774 };

/// 1541: it stops.
pub static C1541_DOWN: Clip = Clip { from: 7469, len: 3741, peak: 9878 };

/// 1541: a half step, from the outer to the inner tracks.
pub static C1541_STEPS: [Seek; 4] = [
    Seek { clip: Clip { from: 11210, len: 341, peak: 14054 }, step: 0, steps: 1, end: Clip::NONE },
    Seek { clip: Clip { from: 11551, len: 341, peak: 9740 }, step: 0, steps: 1, end: Clip::NONE },
    Seek { clip: Clip { from: 11892, len: 341, peak: 10295 }, step: 0, steps: 1, end: Clip::NONE },
    Seek { clip: Clip { from: 12233, len: 341, peak: 10955 }, step: 0, steps: 1, end: Clip::NONE },
];

/// 1541: the head against the stop, with all its rebounds.
pub static C1541_BUMP: Clip = Clip { from: 12574, len: 1308, peak: 51181 };

/// Amiga: whole seeks, one step after the other.
pub static AMIGA_STEPS: [Seek; 4] = [
    Seek { clip: Clip { from: 13882, len: 3414, peak: 9038 }, step: 23962, steps: 36, end: Clip { from: 17296, len: 2205, peak: 3454 } },
    Seek { clip: Clip { from: 19501, len: 3223, peak: 8029 }, step: 23934, steps: 34, end: Clip { from: 22724, len: 2205, peak: 2467 } },
    Seek { clip: Clip { from: 24929, len: 4752, peak: 8682 }, step: 24103, steps: 50, end: Clip { from: 29681, len: 2205, peak: 2509 } },
    Seek { clip: Clip { from: 31886, len: 3656, peak: 8661 }, step: 23708, steps: 39, end: Clip { from: 35542, len: 2205, peak: 2439 } },
];

/// Amiga: the running motor, a ring.
pub static AMIGA_RUN: Clip = Clip { from: 37747, len: 8930, peak: 164 };

/// Amiga: a disk goes in.
pub static AMIGA_IN: Clip = Clip { from: 46677, len: 4190, peak: 49747 };

/// Amiga: a disk comes out.
pub static AMIGA_OUT: Clip = Clip { from: 50867, len: 3749, peak: 55585 };
