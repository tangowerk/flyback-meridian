//! What the system wants of the radio, and what it hears of it. The radio's flow and the main loop share it.

use crate::{attributes::Input, link::Peer, pairing::Bond, radio::Error, scan::Kind, start::About};
use alloc::{string::String, vec::Vec};

/// Reports that nobody has fetched; the oldest go first.
const MOST: usize = 64;

pub enum Wish {
    /// Shows for so many seconds what is around and could be paired.
    Look(u8),
    /// One of those that were found, by its place.
    Pair(usize),
    /// A device that is known, by its place.
    Forget(usize),
    /// Counts what is around for so many seconds.
    #[cfg(feature = "count")]
    Count(u8),
    /// So many starts.
    #[cfg(feature = "count")]
    Drill(u8),
}

pub enum News {
    /// The chip works.
    Ready(About),
    /// It doesn't, or not any more.
    Failed(Error),
    /// A device is in use. `link` is its number as long as it is; by `who` it is known again when it comes back. `is_new`: it was just paired. `types`: it may, because digits
    /// were typed on it when it was paired.
    Opened { link: u16, who: u32, input: Input, is_new: bool, types: bool },
    Report { link: u16, number: u8, data: Vec<u8> },
    /// Of a device that has a place of its own for it. Others say it in a report.
    Battery { link: u16, percent: u8 },
    Closed { link: u16 },
    /// The list of those that are known has changed: it wants to be kept.
    Bonds,
    /// `Desk::found` has.
    Found,
    /// What went to a device or came from it, for the log: no addresses, and of keys only that they came.
    Step(String),
    /// To be typed on the device that is being paired, and Enter; `None`: not any more. For the screen, never for the log.
    Code(Option<u32>),
    /// Pairing went wrong.
    NotPaired(Error),
    /// What the chip says it can: questions and answers.
    #[cfg(feature = "count")]
    Can(Vec<(u16, Vec<u8>)>),
    #[cfg(feature = "count")]
    Drilled(String),
    #[cfg(feature = "count")]
    Counted(Result<crate::scan::Around, Error>),
}

/// Something that could be paired: for the person before the screen, and for nobody else.
pub struct Found {
    pub(crate) peer: Peer,
    pub kind: Kind,
    pub name: String,
    /// In dBm: near is -40, far away -90.
    pub strength: i8,
    /// Of a classic one: how to page it.
    pub(crate) page: [u8; 3],
}

#[derive(Default)]
pub struct Desk {
    pub wish: Option<Wish>,
    pub bonds: Vec<Bond>,
    pub found: Vec<Found>,
    /// For the device in use with this number: handle and report.
    pub messages: Vec<(u16, u16, Vec<u8>)>,
    pub(crate) news: Vec<News>,
}

/// The oldest one.
pub(crate) fn first<T>(list: &mut Vec<T>) -> Option<T> {
    if list.is_empty() { None } else { Some(list.remove(0)) }
}

impl Desk {
    pub fn take_news(&mut self) -> Option<News> {
        first(&mut self.news)
    }

    pub(crate) fn tell(&mut self, news: News) {
        if self.news.len() >= MOST
            && let Some(at) = self.news.iter().position(|n| matches!(n, News::Report { .. }))
        {
            self.news.remove(at);
        }
        self.news.push(news);
    }
}
