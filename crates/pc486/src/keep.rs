//! The machine as bytes and back: `crates/keep`, and what of the processor is kept.

pub use luneo_beam_keep::{Keep, Keeper};

use crate::kept;
use crate::segments::Segment;

/// Several fields at once.
pub(crate) trait KeepAll {
    fn keep_all(self, k: &mut Keeper);
}

impl<A: Keep, B: Keep, C: Keep, D: Keep, E: Keep> KeepAll for (&mut A, &mut B, &mut C, &mut D, &mut E) {
    fn keep_all(self, k: &mut Keeper) {
        self.0.keep(k);
        self.1.keep(k);
        self.2.keep(k);
        self.3.keep(k);
        self.4.keep(k);
    }
}

kept!(crate::flags::Flags { result twist carry overflow adjust kept });
kept!(Segment { selector access base limit readable writable });
kept!(crate::float::Float { mant head });
