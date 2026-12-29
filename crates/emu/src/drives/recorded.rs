//! Where things are in recorded.bin. Made by tools/drives/make.py, not by hand; the sources are in SOURCES.md.

use super::kinds::{Clip, Piece};

/// 1541: one turn of the running motor, a ring.
pub static C1541_RUN: Clip = Clip { from: 0, len: 4410, peak: 11523 };

/// 1541: the motor starts. The ring follows without a seam.
pub static C1541_UP: Clip = Clip { from: 4410, len: 3059, peak: 16774 };

/// 1541: it stops.
pub static C1541_DOWN: Clip = Clip { from: 7469, len: 3741, peak: 9878 };

/// 1541: a half step, from the outer to the inner tracks.
pub static C1541_STEPS: [Clip; 4] = [
    Clip { from: 11210, len: 341, peak: 14054 },
    Clip { from: 11551, len: 341, peak: 9740 },
    Clip { from: 11892, len: 341, peak: 10295 },
    Clip { from: 12233, len: 341, peak: 10955 },
];

/// 1541: the head against the stop, with all its rebounds.
pub static C1541_BUMP: Clip = Clip { from: 12574, len: 1308, peak: 51181 };

/// Amiga: a step.
pub static AMIGA_CLICK: Piece = Piece { from: 13882, len: 4488 };

/// Amiga: the motor takes hold of a disk that is new.
pub static AMIGA_SNATCH: Piece = Piece { from: 18940, len: 19892 };

/// Amiga: the motor starts.
pub static AMIGA_START: Piece = Piece { from: 41332, len: 21724 };

/// Amiga: one turn of the running motor, a ring.
pub static AMIGA_SPIN: Piece = Piece { from: 65776, len: 10068 };
