//! What is in a folder, and why nothing comes of something that has to do with one.

use alloc::string::String;
use core::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    /// Can be started: a game for a guest.
    Game,
    /// The state of a guest: starting it goes on from there.
    State,
    /// A value of a running machine: reading gives it as text, writing changes it.
    Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Seconds since 1970, 0: unknown.
    pub time: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    NotFound,
    NotAFolder,
    IsAFolder,
    Exists,
    NotEmpty,
    ReadOnly,
    Full,
    NoCard,
    BadName,
    /// Nothing runs that could be looked into, or the thing can't be started.
    NoGuest,
    /// What is wrong with the other side's certificate.
    Certificate(String),
    /// Why there is no safe connection otherwise.
    Secure(String),
    Other(String),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Fault::NotFound => "not found",
            Fault::NotAFolder => "not a folder",
            Fault::IsAFolder => "is a folder",
            Fault::Exists => "exists already",
            Fault::NotEmpty => "not empty",
            Fault::ReadOnly => "can't be changed",
            Fault::Full => "the card is full",
            Fault::NoCard => "no card",
            Fault::BadName => "a name can't be like this",
            Fault::NoGuest => "nothing to start or look into",
            Fault::Certificate(why) | Fault::Secure(why) | Fault::Other(why) => why,
        })
    }
}
