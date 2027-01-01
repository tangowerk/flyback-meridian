//! What is said over SSH, before the stream: one question, one answer.

use crate::{SECRET, VERSION};
use alloc::{string::{String, ToString}, vec, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Record from now on.
    Now,
    /// Record from the next start on, whatever starts it.
    Next,
    /// The same, and start again at once.
    Restart,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The port of the stream and its key.
    Ready(u16, [u8; SECRET]),
    /// Why not, for people.
    No(String),
}

impl Ask {
    /// Bytes of a question, always.
    pub const LEN: usize = 2;

    pub fn write(self) -> [u8; Self::LEN] {
        [VERSION, match self {
            Ask::Now => 1,
            Ask::Next => 2,
            Ask::Restart => 3,
        }]
    }

    /// `Err`: what the PC should hear.
    pub fn read(bytes: [u8; Self::LEN]) -> Result<Self, &'static str> {
        match bytes {
            [VERSION, 1] => Ok(Ask::Now),
            [VERSION, 2] => Ok(Ask::Next),
            [VERSION, 3] => Ok(Ask::Restart),
            [VERSION, _] => Err("that makes no sense here"),
            _ => Err("the program on the PC and this device are of different versions"),
        }
    }
}

impl Answer {
    /// No answer is longer.
    pub const MOST: usize = 1024;

    pub fn write(&self) -> Vec<u8> {
        match self {
            Answer::Ready(port, secret) => {
                let mut out = vec![1];
                out.extend(port.to_le_bytes());
                out.extend(secret);
                out
            }
            Answer::No(why) => [&[0], why.as_bytes()].concat(),
        }
    }

    /// All that the device said until it closed the channel.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [1, a, b, secret @ ..] => Some(Answer::Ready(u16::from_le_bytes([*a, *b]), secret.try_into().ok()?)),
            [0, why @ ..] => Some(Answer::No(core::str::from_utf8(why).ok()?.to_string())),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for ask in [Ask::Now, Ask::Next, Ask::Restart] {
            assert_eq!(Ask::read(ask.write()), Ok(ask));
        }
        assert!(Ask::read([VERSION, 0]).is_err() && Ask::read([VERSION + 1, 1]).is_err());
        for answer in [Answer::Ready(24_199, [7; SECRET]), Answer::No("weil nicht".into())] {
            let data = answer.write();
            assert!(data.len() <= Answer::MOST);
            assert_eq!(Answer::read(&data), Some(answer));
        }
        assert_eq!(Answer::read(&[1, 2, 3, 4]), None);
        assert_eq!(Answer::read(&[]), None);
        assert_eq!(Answer::read(&[0, 0xFF]), None);
    }
}
