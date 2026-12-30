//! What is around: how many, and of what kind. More than that nobody learns.

use alloc::string::String;
#[cfg(feature = "count")]
pub use count::{Around, scan};

pub const LE_SCAN_HOW: u16 = 0x200B;
pub const LE_SCAN: u16 = 0x200C;
pub const LE_EVENT: u8 = 0x3E;
pub const LE_REPORT: u8 = 0x02;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pad,
    Keyboard,
    Mouse,
    /// Something to operate a computer with that doesn't say what.
    Input,
    Other,
}

impl Kind {
    /// By what LE devices call out: parts with a length and a type.
    pub fn of_call(call: &[u8]) -> Self {
        const SOME_SERVICES: u8 = 2;
        const SERVICES: u8 = 3;
        const LOOKS: u8 = 0x19;
        const INPUT_SERVICE: [u8; 2] = 0x1812u16.to_le_bytes();
        let mut kind = Self::Other;
        for part in parts(call) {
            match *part {
                [LOOKS, low, high] => match u16::from_le_bytes([low, high]) {
                    961 => return Self::Keyboard,
                    962 => return Self::Mouse,
                    963 | 964 => return Self::Pad,
                    960..=975 => kind = Self::Input,
                    _ => {}
                },
                [SOME_SERVICES | SERVICES, ref services @ ..] if services.as_chunks().0.contains(&INPUT_SERVICE) => kind = Self::Input,
                _ => {}
            }
        }
        kind
    }
}

fn parts(mut call: &[u8]) -> impl Iterator<Item = &[u8]> {
    core::iter::from_fn(move || {
        let (len, rest) = call.split_first()?;
        let (part, rest) = rest.split_at_checked((*len).into())?;
        call = rest;
        Some(part)
    })
}

/// What a device calls itself.
pub fn name(call: &[u8]) -> String {
    const SHORT_NAME: u8 = 8;
    const NAME: u8 = 9;
    let name = parts(call).find_map(|p| p.split_first().filter(|(kind, _)| [SHORT_NAME, NAME].contains(kind)));
    name.map(|(_, name)| String::from_utf8_lossy(name).chars().filter(|c| !c.is_control()).collect()).unwrap_or_default()
}

/// How many of which kind, classic ones, too: to see whether the radio hears anything.
#[cfg(feature = "count")]
mod count {
    use super::*;
    use crate::radio::{Error, Radio};
    use alloc::vec::Vec;

    const INQUIRE: u16 = 0x0401;
    const STOP_INQUIRY: u16 = 0x0402;
    const INQUIRY_RESULT: u8 = 0x02;

    /// The most that are told apart.
    const MOST: usize = 256;

    impl Kind {
        /// By the class that classic devices tell.
        fn of_class(class: [u8; 3]) -> Self {
            const PERIPHERAL: u8 = 5;
            match (class[1] & 0x1F, class[0] >> 6, class[0] >> 2 & 0xF) {
                (PERIPHERAL, _, 1 | 2) => Self::Pad,
                (PERIPHERAL, 1 | 3, _) => Self::Keyboard,
                (PERIPHERAL, 2, _) => Self::Mouse,
                (PERIPHERAL, ..) => Self::Input,
                _ => Self::Other,
            }
        }
    }

    /// What a scan has found. Addresses of LE devices change every few minutes, so a long scan counts some twice.
    #[derive(Default)]
    pub struct Around {
        /// Address, whether LE, and kind.
        seen: Vec<([u8; 6], bool, Kind)>,
    }

    impl Around {
        pub fn count(&self, le: bool, kind: Kind) -> usize {
            self.seen.iter().filter(|s| (s.1, s.2) == (le, kind)).count()
        }

        fn add(&mut self, address: [u8; 6], le: bool, kind: Kind) {
            match self.seen.iter_mut().find(|s| (s.0, s.1) == (address, le)) {
                Some(known) if known.2 == Kind::Other || known.2 == Kind::Input && kind != Kind::Other => known.2 = kind,
                Some(_) => {}
                None => {
                    if self.seen.len() < MOST {
                        self.seen.push((address, le, kind));
                    }
                }
            }
        }

        fn take(&mut self, data: &[u8], classic: bool) {
            match (if classic { INQUIRY_RESULT } else { LE_EVENT }, data) {
                // Lists of addresses, 3 bytes about each, their classes and clocks.
                (INQUIRY_RESULT, [count, rest @ ..]) => {
                    let count = *count as usize;
                    for i in 0..count {
                        let part = |at: usize| rest.get(count * at + i * 3..)?.first_chunk::<3>().copied();
                        let (Some(address), Some(class)) = (rest.get(i * 6..).and_then(|r| r.first_chunk()), part(9)) else { break };
                        self.add(*address, false, Kind::of_class(class));
                    }
                }
                // The chips send one at a time, but several are allowed.
                (LE_EVENT, [LE_REPORT, _, rest @ ..]) => {
                    let mut rest = rest;
                    while let Some(([_, _, address @ .., len], more)) = rest.split_first_chunk::<9>()
                        && let Some((call, more)) = more.split_at_checked((*len).into())
                    {
                        self.add(*address, true, Kind::of_call(call));
                        // Behind it how strong it was.
                        rest = more.get(1..).unwrap_or(&[]);
                    }
                }
                _ => {}
            }
        }
    }

    /// Listens to LE devices for so many seconds and calls the classic ones, which only answer when they want to be found.
    pub async fn scan(radio: &mut Radio, seconds: u8) -> Result<Around, Error> {
        let mut around = Around::default();
        // Only listening, half of the time, from anybody.
        radio.command(LE_SCAN_HOW, &[0, 0x60, 0, 0x30, 0, 0, 0]).await?;
        radio.command(LE_SCAN, &[1, 1]).await?;
        // For all who can be found, in units of 1.28 s.
        let units = (seconds as u32 * 100 / 128).clamp(1, 0x30) as u8;
        let inquired = radio.command(INQUIRE, &[0x33, 0x8B, 0x9E, units, 0]).await;
        let end = radio.wire.now() + seconds as u64 * 1_000_000;
        while radio.wire.now() < end {
            for code in [INQUIRY_RESULT, LE_EVENT] {
                while let Some(data) = radio.event(&|c, _| c == code) {
                    around.take(&data, code == INQUIRY_RESULT);
                }
            }
            radio.turn().await;
        }
        radio.command(LE_SCAN, &[0, 0]).await?;
        inquired?;
        // It may have ended by itself.
        match radio.command(STOP_INQUIRY, &[]).await {
            Ok(_) | Err(Error::Refused(..)) => Ok(around),
            Err(why) => Err(why),
        }
    }
}
