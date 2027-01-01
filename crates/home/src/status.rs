//! The line at the lower edge of the shell's screen: where one is, what plays, and what one should know. The shell fills it, the screen draws it.

use alloc::{string::String, vec::Vec};

/// What plays, or waits to go on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Playing {
    pub title: String,
    pub paused: bool,
    /// Where it is and how long it takes, in seconds. 0: nobody knows, as of a radio station.
    pub at: u32,
    pub all: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The folder one is in. Empty: there is no line.
    pub folder: String,
    pub playing: Option<Playing>,
    /// A few words each, the first ones matter most.
    pub notes: Vec<String>,
    /// Empty: the clock isn't set.
    pub clock: String,
}

/// What of the line is at some place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusSpot {
    /// The sign before the song: it pauses, or goes on.
    Pause,
    /// The song: to the player.
    Song,
    Ground,
}
