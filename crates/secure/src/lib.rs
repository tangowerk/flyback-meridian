//! What the kernel and the helper for https say to each other. The helper (`crates/https`, which is `/apps/https.app` on the card) is a guest: it
//! gets the bytes of strangers and makes others of them, in a room of its own. It sees no address and no file, and the kernel believes no number of
//! its answers.
//!
//! One question, one answer, as bytes, little endian. The kernel carries what is encrypted to the network and back.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

/// First in every question and answer. A helper of another number isn't asked anything more.
pub const VERSION: u32 = 1;
/// The helper's file: `https.app`, in the folder with the apps.
pub const FILE: &str = "https";
/// In its head.
pub const NAME: &str = "HTTPS";
/// So many connections it has at a time, each with a number of the kernel's choice.
pub const MOST_CALLS: usize = 12;
/// Most bytes of one question: that have come, and that are to be said.
pub const PIECE: usize = 16 << 10;
/// Most bytes of a question, and of one of the two parts of an answer: a whole record that was still waited for comes out together with the next piece.
pub const MOST_ASK: usize = 3 * PIECE;
pub const MOST_PART: usize = 3 * PIECE;
pub const MOST_ANSWER: usize = 2 * MOST_PART + 64;
/// Longest name of a computer (DNS).
pub const MOST_NAME: usize = 253;
/// Random bytes that come with every question.
pub const FRESH: usize = 32;
/// SHA-256 of a certificate.
pub const PRINT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask<'a> {
    /// From the chip's generator: new for a connection that begins, and else as often as it gives some.
    pub fresh: [u8; FRESH],
    /// Seconds since 1970, never 0: without the time nobody can say whether a certificate holds.
    pub now: u64,
    pub call: u32,
    pub what: What<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What<'a> {
    /// A new connection, to the computer with this name.
    Open(&'a str),
    /// The same for something that isn't the web (news, IRC): http isn't offered there, as some of these servers hang up on that.
    Call(&'a str),
    /// To somebody whose certificate nobody vouches for, as is the custom in Gemini. Whoever answers has the key for it, but may be anybody: the first
    /// `PRINT` bytes that seem to be said are the fingerprint of the certificate, and whoever asks compares it before anything is sent there.
    Trust(&'a str),
    /// What has come from the network, and what is to be said once it is open. `finish`: nothing more will be said.
    Go { heard: &'a [u8], say: &'a [u8], finish: bool },
    /// Nobody needs it any more. The answer is `Ended`.
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer<'a> {
    pub call: u32,
    pub stage: Stage,
    /// For the network.
    pub send: &'a [u8],
    /// What the other side has said.
    pub plain: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Opening,
    /// The other side is who it says that it is: from here on secrets may be sent.
    Open,
    /// It has said that this was all.
    Ended,
    Failed(Why),
}

/// Why there is no connection. Numbers in the answer: never put in another order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Expired,
    NotYet,
    WrongName,
    /// Nobody whom Flyback knows has signed it.
    Unknown,
    /// Signed with something that can be forged today, or that Flyback doesn't know.
    Weak,
    /// Anything else that is wrong with it.
    Certificate,
    /// No version or cipher that both know.
    NothingInCommon,
    /// It said no.
    Refused,
    /// This isn't TLS, or somebody has changed it on its way.
    Garbled,
    /// More connections than there is room for.
    Full,
    /// No such name can be.
    NoName,
}

impl Why {
    const ALL: [Why; 11] = [Why::Expired, Why::NotYet, Why::WrongName, Why::Unknown, Why::Weak, Why::Certificate, Why::NothingInCommon, Why::Refused, Why::Garbled, Why::Full, Why::NoName];

    /// Whether it is the certificate, not the connection.
    pub fn is_certificate(self) -> bool {
        matches!(self, Why::Expired | Why::NotYet | Why::WrongName | Why::Unknown | Why::Weak | Why::Certificate)
    }

    /// For a person, behind the name of the computer.
    pub fn text(self) -> &'static str {
        match self {
            Why::Expired => "its certificate has expired",
            Why::NotYet => "its certificate doesn't hold yet: is the clock right?",
            Why::WrongName => "its certificate is for another name",
            Why::Unknown => "nobody known vouches for its certificate",
            Why::Weak => "its certificate can be forged: it is signed in an old way",
            Why::Certificate => "its certificate is wrong",
            Why::NothingInCommon => "it knows no https that is safe today",
            Why::Refused => "it refuses https",
            Why::Garbled => "what it says is no https",
            Why::Full => "too many https connections",
            Why::NoName => "no name can be like this",
        }
    }
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        self.0.split_off(..n)
    }

    fn byte(&mut self) -> Option<u8> {
        self.0.split_off_first().copied()
    }

    fn word(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn part(&mut self, most: usize) -> Option<&'a [u8]> {
        let n = self.word()? as usize;
        if n > most { None } else { self.take(n) }
    }
}

fn put(out: &mut Vec<u8>, part: &[u8]) {
    out.extend((part.len() as u32).to_le_bytes());
    out.extend(part);
}

impl<'a> Ask<'a> {
    pub fn put(&self, out: &mut Vec<u8>) {
        out.extend(VERSION.to_le_bytes());
        out.extend(self.fresh);
        out.extend(self.now.to_le_bytes());
        out.extend(self.call.to_le_bytes());
        match self.what {
            What::Open(host) => {
                out.push(0);
                put(out, host.as_bytes());
            }
            What::Go { heard, say, finish } => {
                out.extend([1, finish as u8]);
                put(out, heard);
                put(out, say);
            }
            What::Close => out.push(2),
            What::Call(host) => {
                out.push(3);
                put(out, host.as_bytes());
            }
            What::Trust(host) => {
                out.push(4);
                put(out, host.as_bytes());
            }
        }
    }

    /// `None`: it isn't whole, or of another version.
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut from = Bytes(bytes);
        if from.word()? != VERSION {
            return None;
        }
        let fresh = from.take(FRESH)?.try_into().ok()?;
        let now = u64::from_le_bytes(from.take(8)?.try_into().ok()?);
        let call = from.word()?;
        let what = match from.byte()? {
            0 => What::Open(core::str::from_utf8(from.part(MOST_NAME)?).ok()?),
            1 => {
                let finish = from.byte()? != 0;
                What::Go { heard: from.part(PIECE)?, say: from.part(PIECE)?, finish }
            }
            2 => What::Close,
            // Helpers of 0.1.0 don't know this one and the next, and give no answer.
            3 => What::Call(core::str::from_utf8(from.part(MOST_NAME)?).ok()?),
            4 => What::Trust(core::str::from_utf8(from.part(MOST_NAME)?).ok()?),
            _ => return None,
        };
        from.0.is_empty().then_some(Self { fresh, now, call, what })
    }
}

impl<'a> Answer<'a> {
    pub fn put(&self, out: &mut Vec<u8>) {
        out.extend(VERSION.to_le_bytes());
        out.extend(self.call.to_le_bytes());
        out.push(match self.stage {
            Stage::Opening => 0,
            Stage::Open => 1,
            Stage::Ended => 2,
            Stage::Failed(why) => 3 + Why::ALL.iter().position(|w| *w == why).unwrap_or(0) as u8,
        });
        put(out, self.send);
        put(out, self.plain);
    }

    pub fn read(bytes: &'a [u8]) -> Result<Self, Wrong> {
        let mut from = Bytes(bytes);
        if from.word().ok_or(Wrong::Damaged)? != VERSION {
            return Err(Wrong::Version);
        }
        Self::rest(from).ok_or(Wrong::Damaged)
    }

    fn rest(mut from: Bytes<'a>) -> Option<Self> {
        let call = from.word()?;
        let stage = match from.byte()? {
            0 => Stage::Opening,
            1 => Stage::Open,
            2 => Stage::Ended,
            n => Stage::Failed(*Why::ALL.get(n as usize - 3)?),
        };
        let (send, plain) = (from.part(MOST_PART)?, from.part(MOST_PART)?);
        from.0.is_empty().then_some(Self { call, stage, send, plain })
    }
}

/// An answer that is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// The helper's file is from another Flyback.
    Version,
    Damaged,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn asks() -> Vec<Ask<'static>> {
        [What::Open("a.example"), What::Go { heard: &[1; 300], say: &[], finish: false }, What::Go { heard: &[], say: &[2; PIECE], finish: true }, What::Close, What::Call("a.example"), What::Trust("a.example")]
            .map(|what| Ask { fresh: [7; FRESH], now: 1 << 40, call: 9, what }).into()
    }

    fn answers() -> Vec<Answer<'static>> {
        let stages = [Stage::Opening, Stage::Open, Stage::Ended].into_iter().chain(Why::ALL.map(Stage::Failed));
        stages.map(|stage| Answer { call: 3, stage, send: &[1; 70], plain: &[2; MOST_PART] }).collect()
    }

    #[test]
    fn all_of_it_arrives_or_nothing() {
        for ask in asks() {
            let mut bytes = Vec::new();
            ask.put(&mut bytes);
            assert!(bytes.len() <= MOST_ASK);
            assert_eq!(Ask::read(&bytes), Some(ask));
            (0..bytes.len()).for_each(|n| assert_eq!(Ask::read(&bytes[..n]), None));
            bytes.push(0);
            assert_eq!(Ask::read(&bytes), None);
        }
        for answer in answers() {
            let mut bytes = Vec::new();
            answer.put(&mut bytes);
            assert!(bytes.len() <= MOST_ANSWER);
            assert_eq!(Answer::read(&bytes), Ok(answer));
            (0..bytes.len()).step_by(7).for_each(|n| assert_eq!(Answer::read(&bytes[..n]), Err(Wrong::Damaged)));
            bytes[0] ^= 1;
            assert_eq!(Answer::read(&bytes), Err(Wrong::Version));
        }
    }

    #[test]
    fn no_number_is_believed() {
        for answer in answers() {
            let mut good = Vec::new();
            answer.put(&mut good);
            for at in 0..14 {
                for value in [0, 1, 13, 14, 127, 255] {
                    let mut bytes = good.clone();
                    bytes[at] = value;
                    let _ = Answer::read(&bytes);
                }
            }
        }
        let much = vec![0; MOST_PART + 1];
        let mut bytes = Vec::new();
        Answer { call: 1, stage: Stage::Open, send: &[], plain: &much }.put(&mut bytes);
        assert_eq!(Answer::read(&bytes), Err(Wrong::Damaged));
    }

    #[test]
    fn sentences_fit_behind_a_name() {
        assert!(Why::ALL.iter().all(|w| w.text().len() <= 60 && !w.text().ends_with('.')));
    }
}
