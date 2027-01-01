//! What the system wants of Wi-Fi, and what it hears of it. The flow to the chip and the main loop share it.

use crate::{bus::Error, found::{self, Found}, start::About};
use alloc::{collections::VecDeque, string::String, vec::Vec};

/// Frames of the network that wait, each way. The chip has room for some more.
const MOST: usize = 64;

/// A network that we may join.
#[derive(Clone, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    /// 8 to 63 characters, or nothing for an open one.
    pub password: String,
}

pub enum Wish {
    /// Looks for what is around: `Desk::found`, and `News::Scanned` at the end.
    Scan,
    /// Needn't be among `Desk::known`.
    Join(Known),
    /// Out of the network. It goes by itself to those that are known.
    Leave,
    /// Is a network itself: name, password, channel.
    #[cfg(feature = "host")]
    Host(Known, u8),
}

pub enum News {
    Ready(About),
    /// It doesn't work, or not any more.
    Failed(Error),
    /// A step of the start, for the log.
    Step(&'static str),
    Scanned,
    /// In a network, by its name.
    Joined(String),
    /// Out of it again.
    Left,
    /// Why joining went wrong, by the name of the network.
    NotJoined(String, &'static str),
}

#[derive(Default)]
pub struct Desk {
    pub wish: Option<Wish>,
    /// The networks that it goes to by itself, the liked one first.
    pub known: Vec<Known>,
    pub found: Vec<Found>,
    /// A cable is plugged in, and the network goes over it: Wi-Fi rests then.
    pub cable: bool,
    /// Bluetooth is on. It has the same antenna.
    pub shares: bool,
    /// A scan is over, and how it ended.
    pub(crate) scan: Option<u32>,
    news: Vec<News>,
    coming: VecDeque<Vec<u8>>,
    going: VecDeque<Vec<u8>>,
    /// Frames that found no room, each way.
    pub lost: [u32; 2],
    /// Bytes, each way.
    #[cfg(feature = "host")]
    pub count: [u64; 2],
    /// In a network: frames may go out.
    pub(crate) is_up: bool,
}

impl Desk {
    pub fn take_news(&mut self) -> Option<News> {
        if self.news.is_empty() { None } else { Some(self.news.remove(0)) }
    }

    pub(crate) fn tell(&mut self, news: News) {
        self.news.push(news);
    }

    pub(crate) fn scanned(&mut self, status: u32, data: &[u8]) {
        /// There is more to come.
        const PART: u32 = 8;
        if status != PART {
            self.scan = Some(status);
        } else if let Some(one) = found::read(data) {
            found::keep(&mut self.found, one);
        }
    }

    pub(crate) fn came(&mut self, frame: &[u8]) {
        #[cfg(feature = "host")]
        (self.count[0] += frame.len() as u64);
        if !self.is_up || self.coming.len() >= MOST {
            self.lost[0] += u32::from(self.is_up);
            return;
        }
        self.coming.push_back(frame.into());
    }

    pub(crate) fn leaves(&mut self) -> Option<Vec<u8>> {
        let frame = self.going.pop_front();
        #[cfg(feature = "host")]
        (self.count[1] += frame.as_ref().map_or(0, |f| f.len() as u64));
        frame
    }

    /// Whether one waits to go out.
    pub(crate) fn has_more(&self) -> bool {
        !self.going.is_empty()
    }

    pub(crate) fn up(&mut self, is_up: bool) {
        self.is_up = is_up;
        self.coming.clear();
        self.going.clear();
    }

    pub fn is_up(&self) -> bool {
        self.is_up
    }

    pub fn has_frames(&self) -> bool {
        !self.coming.is_empty()
    }

    /// Nobody wants those that have come.
    pub fn drop_frames(&mut self) {
        self.coming.clear();
    }

    /// The next frame from the network.
    pub fn take(&mut self) -> Option<Vec<u8>> {
        self.coming.pop_front()
    }

    pub fn has_room(&self) -> bool {
        self.is_up && self.going.len() < MOST
    }

    /// One for the network. Without room it is gone, as in every network.
    pub fn send(&mut self, frame: Vec<u8>) {
        if self.has_room() && frame.len() <= crate::frame::MOST {
            self.going.push_back(frame);
        } else {
            self.lost[1] += 1;
        }
    }
}
