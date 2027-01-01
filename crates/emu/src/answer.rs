//! What a guest answers, as bytes. Nearly all of it is what apps of others say, too: crates/flyback-app, `answer.rs`.

pub use flyback_app::answer::*;

use crate::{Error, Rom, System};

pub(crate) fn all_roms() -> impl Iterator<Item = &'static Rom> {
    System::ALL.iter().flat_map(|s| s.roms())
}

/// For the way: ROMs by their places in our own lists.
impl From<Error> for flyback_app::Error {
    fn from(why: Error) -> Self {
        match why {
            Error::Ending => Self::Ending,
            Error::Roms(roms) => Self::Roms(roms.iter().filter_map(|rom| all_roms().position(|r| r == *rom)).collect()),
            Error::Game(why) => Self::Game(why),
            Error::Changes => Self::Changes,
            Error::State => Self::State,
            Error::OlderState => Self::OlderState,
            Error::NewerState => Self::NewerState,
        }
    }
}

/// Places that aren't in our lists are left out: a guest says them.
impl From<flyback_app::Error> for Error {
    fn from(why: flyback_app::Error) -> Self {
        use flyback_app::Error as Its;
        match why {
            Its::Ending => Self::Ending,
            Its::Roms(places) => Self::Roms(places.into_iter().filter_map(|i| all_roms().nth(i)).collect()),
            Its::Game(why) => Self::Game(why),
            Its::Changes => Self::Changes,
            Its::State => Self::State,
            Its::OlderState => Self::OlderState,
            Its::NewerState => Self::NewerState,
        }
    }
}
