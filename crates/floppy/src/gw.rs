//! The Greaseweazle's protocol, over anything that carries bytes. Firmware and host tools of the Greaseweazle are in the public domain (Keir Fraser).
//!
//! A command is `[code, length, ...]`, its answer `[code, acknowledgement, ...]`. A stream of flux ends with a zero.

use crate::flux::{Reading, Turn};
use alloc::{string::String, vec, vec::Vec};
use core::fmt;

/// As the device is found at USB, and the class of the interface with its two bulk endpoints.
pub const VENDOR: u16 = 0x1209;
pub const PRODUCT: u16 = 0x4D69;
/// Firmware before this one answers some of these commands in another way.
pub const OLDEST: (u8, u8) = (1, 0);

pub const GET_INFO: u8 = 0;
pub const SEEK: u8 = 2;
pub const HEAD: u8 = 3;
pub const SET_PARAMS: u8 = 4;
pub const MOTOR: u8 = 6;
pub const READ_FLUX: u8 = 7;
pub const WRITE_FLUX: u8 = 8;
pub const GET_FLUX_STATUS: u8 = 9;
pub const SELECT: u8 = 12;
pub const DESELECT: u8 = 13;
pub const SET_BUS: u8 = 14;
pub const SET_PIN: u8 = 15;
pub const RESET: u8 = 16;
pub const ERASE_FLUX: u8 = 17;
pub const GET_PIN: u8 = 20;

pub const PIN_DENSITY: u8 = 2;
pub const PIN_TRACK_0: u8 = 26;
pub const PIN_PROTECT: u8 = 28;

const INDEX: u8 = 1;
const SPACE: u8 = 2;
const ASTABLE: u8 = 3;

/// An answer comes in milliseconds, but the first seek of a drive may step out 256 times.
const ANSWER_MS: u32 = 5000;
/// The device gives up after two seconds without an index hole.
const FLUX_MS: u32 = 4000;
/// More than this is no answer to anything that is asked here.
const MOST: usize = 24 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No such command, or not so.
    Refused,
    NoIndex,
    NoTrack0,
    /// The device had more to say than anybody took.
    Overflow,
    /// It wanted more than it got.
    Underflow,
    Protected,
    /// No drive is chosen. So it is when nothing was said for ten seconds.
    NoDrive,
    BadCylinder,
    /// Another acknowledgement.
    Other(u8),
    /// It doesn't answer.
    Silent,
    /// It answers what it shouldn't.
    Nonsense,
    /// It only waits for new firmware.
    Update,
    /// Pulled out.
    Gone,
    /// Nobody may go there with this drive.
    TooFar,
    /// The head isn't where it should be.
    Lost,
}

impl Fault {
    fn of(code: u8) -> Result<(), Self> {
        Err(match code {
            0 => return Ok(()),
            1 => Self::Refused,
            2 => Self::NoIndex,
            3 => Self::NoTrack0,
            4 => Self::Overflow,
            5 => Self::Underflow,
            6 => Self::Protected,
            7 | 8 => Self::NoDrive,
            11 => Self::BadCylinder,
            other => Self::Other(other),
        })
    }

    /// Whether the same may go well at the next attempt.
    pub fn is_passing(self) -> bool {
        matches!(self, Self::Overflow | Self::Underflow | Self::Nonsense | Self::Lost)
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Refused => "the Greaseweazle doesn't know that command: its firmware may be too old",
            Self::NoIndex => "no index hole was seen: no disk in the drive, not closed, or turned over",
            Self::NoTrack0 => "the drive doesn't find track 0: no power, or another cable or drive letter",
            Self::Overflow => "the data came faster than it could be taken",
            Self::Underflow => "the data didn't come fast enough",
            Self::Protected => "the disk is write protected",
            Self::NoDrive => "no drive is chosen",
            Self::BadCylinder | Self::TooFar => "the drive doesn't go there",
            Self::Other(code) => return write!(f, "the Greaseweazle reports fault {code}"),
            Self::Silent => "the Greaseweazle doesn't answer",
            Self::Nonsense => "the Greaseweazle's answer makes no sense",
            Self::Update => "the Greaseweazle waits for new firmware: that needs gw on a PC",
            Self::Gone => "the Greaseweazle is gone",
            Self::Lost => "the head isn't where it should be",
        })
    }
}

/// What carries the bytes. Whoever waits in here lets everybody else go on.
#[allow(async_fn_in_trait)]
pub trait Port {
    /// All of it, as fast as it is taken.
    async fn send(&mut self, data: Vec<u8>) -> Result<(), Fault>;
    /// What has come, at least a byte. `Silent` after so many milliseconds without one.
    async fn some(&mut self, ms: u32) -> Result<Vec<u8>, Fault>;
    /// Ends whatever the device is at: it waits for a command then. Old bytes may still come.
    async fn clear(&mut self) -> Result<(), Fault>;
}

/// What the device says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub firmware: (u8, u8),
    /// Its clock.
    pub hz: u32,
    pub model: (u8, u8),
    /// At 480 Mbit/s.
    pub fast: bool,
}

const INFO: usize = 32;

impl Info {
    fn read(d: &[u8]) -> Option<Result<Self, Fault>> {
        let &[major, minor, main, last, a, b, c, e, model, sub, fast, ..] = d else { return None };
        let hz = u32::from_le_bytes([a, b, c, e]);
        if d.len() != INFO || main > 1 || fast > 1 || last < GET_FLUX_STATUS || !(1_000_000..=400_000_000).contains(&hz) {
            return None;
        }
        Some(if main == 0 { Err(Fault::Update) } else { Ok(Self { firmware: (major, minor), hz, model: (model, sub), fast: fast == 1 }) })
    }

    pub fn name(&self) -> String {
        let name = match self.model {
            (1, 0) => "F1",
            (1, 1 | 2) => "F1 Plus",
            (4, 0) => "V4",
            (4, 1) => "V4 Slim",
            (4, 2) => "V4.1",
            (7, 0) => "F7 v1",
            (7, 1 | 4) => "F7 Plus",
            (7, 2) => "F7 Lightning",
            (7, 3) => "F7 v2",
            (7, 5) => "F7 Lightning Plus",
            (7, 6) => "F7 Slim",
            (7, 7) => "F7 v3",
            (8, _) => "Adafruit Floppy",
            (a, b) => return alloc::format!("model {a}.{b}"),
        };
        name.into()
    }
}

/// A device that answers.
pub struct Device<P> {
    port: P,
    /// Came already, and wasn't asked for yet.
    rest: Vec<u8>,
    pub info: Info,
}

impl<P: Port> Device<P> {
    pub async fn begin(mut port: P) -> Result<Self, Fault> {
        let info = Self::meet(&mut port).await?;
        Ok(Self { port, rest: Vec::new(), info })
    }

    /// Ends whatever it was at, also if that was ours.
    pub async fn again(&mut self) -> Result<(), Fault> {
        self.rest.clear();
        self.info = Self::meet(&mut self.port).await?;
        Ok(())
    }

    /// The last of a stream may still come: its answer to this is known, and behind everything else.
    async fn meet(port: &mut P) -> Result<Info, Fault> {
        port.clear().await?;
        port.send(vec![GET_INFO, 3, 0]).await?;
        let mut came = Vec::new();
        loop {
            came.extend(port.some(ANSWER_MS).await.map_err(|why| if why == Fault::Silent && !came.is_empty() { Fault::Nonsense } else { why })?);
            if let Some(at) = came.len().checked_sub(INFO + 2)
                && let Some(info) = came[at..].strip_prefix(&[GET_INFO, 0]).and_then(Info::read)
            {
                return info;
            }
            if came.len() > MOST {
                return Err(Fault::Nonsense);
            }
        }
    }

    async fn bytes(&mut self, n: usize, ms: u32) -> Result<Vec<u8>, Fault> {
        while self.rest.len() < n {
            let more = self.port.some(ms).await?;
            self.rest.extend(more);
        }
        let left = self.rest.split_off(n);
        Ok(core::mem::replace(&mut self.rest, left))
    }

    /// A command, and so many bytes of its answer.
    async fn ask(&mut self, command: &[u8], more: usize) -> Result<Vec<u8>, Fault> {
        if !self.rest.is_empty() {
            return Err(Fault::Nonsense);
        }
        self.port.send(command.into()).await?;
        let head = self.bytes(2, ANSWER_MS).await?;
        if head[0] != command[0] {
            return Err(Fault::Nonsense);
        }
        Fault::of(head[1])?;
        self.bytes(more, ANSWER_MS).await
    }

    async fn tell(&mut self, command: &[u8]) -> Result<(), Fault> {
        self.ask(command, 0).await.map(drop)
    }

    /// Everything as after it was plugged in: no bus, no drive.
    pub async fn reset(&mut self) -> Result<(), Fault> {
        self.tell(&[RESET, 2]).await
    }

    pub async fn bus(&mut self, bus: u8) -> Result<(), Fault> {
        self.tell(&[SET_BUS, 3, bus]).await
    }

    pub async fn select(&mut self, unit: u8) -> Result<(), Fault> {
        self.tell(&[SELECT, 3, unit]).await
    }

    pub async fn deselect(&mut self) -> Result<(), Fault> {
        self.tell(&[DESELECT, 2]).await
    }

    pub async fn motor(&mut self, unit: u8, on: bool) -> Result<(), Fault> {
        self.tell(&[MOTOR, 4, unit, on.into()]).await
    }

    pub async fn seek(&mut self, cylinder: u8) -> Result<(), Fault> {
        self.tell(&[SEEK, 3, cylinder.min(127)]).await
    }

    pub async fn head(&mut self, head: u8) -> Result<(), Fault> {
        self.tell(&[HEAD, 3, head & 1]).await
    }

    /// `true`: high, which means off for most of them.
    pub async fn pin(&mut self, pin: u8) -> Result<bool, Fault> {
        Ok(self.ask(&[GET_PIN, 3, pin], 1).await?[0] != 0)
    }

    pub async fn set_pin(&mut self, pin: u8, high: bool) -> Result<(), Fault> {
        self.tell(&[SET_PIN, 4, pin, high.into()]).await
    }

    /// Microseconds from choosing a drive to using it and for a step, milliseconds after the last step and for the motor, and after how many the device
    /// switches everything off if nobody speaks to it.
    pub async fn delays(&mut self, [select, step, settle, motor, watch]: [u16; 5]) -> Result<(), Fault> {
        let mut command = vec![SET_PARAMS, 13, 0];
        [select, step, settle, motor, watch].iter().for_each(|d| command.extend(d.to_le_bytes()));
        self.tell(&command).await
    }

    /// What is under the head: so many whole turns, or if there is no index hole for so many ticks.
    pub async fn read(&mut self, turns: u16, ticks: u32) -> Result<Reading, Fault> {
        let mut command = vec![READ_FLUX, 8];
        command.extend(ticks.to_le_bytes());
        command.extend(if turns > 0 { turns + 1 } else { 0 }.to_le_bytes());
        self.tell(&command).await?;
        let mut stream = core::mem::take(&mut self.rest);
        let mut looked = 0;
        // Nothing in the stream itself is a zero.
        let end = loop {
            if let Some(at) = stream[looked..].iter().position(|b| *b == 0) {
                break looked + at;
            }
            looked = stream.len();
            if looked > MOST {
                return Err(Fault::Nonsense);
            }
            stream.extend(self.port.some(FLUX_MS).await?);
        };
        if end + 1 != stream.len() {
            return Err(Fault::Nonsense);
        }
        self.tell(&[GET_FLUX_STATUS, 2]).await?;
        heard(&stream[..end], self.info.hz, turns > 0)
    }

    /// Writes one turn. `index`: from the index hole until it comes again.
    pub async fn write(&mut self, turn: &Turn, index: bool) -> Result<(), Fault> {
        let stream = said(turn, self.info.hz);
        self.tell(&[WRITE_FLUX, 4, index.into(), index.into()]).await?;
        self.port.send(stream).await?;
        let status = self.bytes(1, ANSWER_MS).await?[0];
        Fault::of(status)
    }

    /// No change of the field for so long, from wherever the disk is now.
    pub async fn erase(&mut self, ticks: u32) -> Result<(), Fault> {
        let mut command = vec![ERASE_FLUX, 6];
        command.extend(ticks.to_le_bytes());
        self.tell(&command).await?;
        let status = self.bytes(1, ANSWER_MS).await?[0];
        Fault::of(status)
    }
}

/// A number in four bytes, none of them a zero.
pub(crate) fn n28(n: u32) -> [u8; 4] {
    [n << 1, n >> 6, n >> 13, n >> 20].map(|b| b as u8 | 1)
}

fn of_n28(b: &[u8]) -> Option<u32> {
    let &[a, b, c, d] = b.get(..4)? else { return None };
    Some(u32::from(a) >> 1 | u32::from(b & 0xFE) << 6 | u32::from(c & 0xFE) << 13 | u32::from(d & 0xFE) << 20)
}

/// What a stream from the device says. With `turns` only what is between the first index hole and the last one.
pub fn heard(stream: &[u8], hz: u32, turns: bool) -> Result<Reading, Fault> {
    // Times since the beginning.
    let (mut now, mut changes, mut holes, mut at) = (0u64, Vec::new(), Vec::new(), 0);
    while let Some(&b) = stream.get(at) {
        let (time, len) = match b {
            0 => return Err(Fault::Nonsense),
            1..250 => (b.into(), 1),
            250..255 => {
                let low = *stream.get(at + 1).ok_or(Fault::Nonsense)?;
                (250 + (u32::from(b) - 250) * 255 + u32::from(low).saturating_sub(1), 2)
            }
            255 => {
                let n = stream.get(at + 2..).and_then(of_n28).ok_or(Fault::Nonsense)?;
                match stream[at + 1] {
                    INDEX => holes.push(now + u64::from(n)),
                    SPACE => now += u64::from(n),
                    _ => return Err(Fault::Nonsense),
                }
                at += 6;
                continue;
            }
        };
        now += u64::from(time);
        changes.push(now);
        at += len;
    }
    let between = |from: u64, to: u64| {
        let (a, b) = (changes.partition_point(|c| *c < from), changes.partition_point(|c| *c < to));
        let mut before = from;
        let gaps = changes[a..b.max(a)].iter().map(|c| (c - core::mem::replace(&mut before, *c)).try_into().unwrap_or(u32::MAX)).collect();
        Turn { ticks: to.saturating_sub(from).try_into().unwrap_or(u32::MAX), gaps }
    };
    if !turns {
        return Ok(Reading { hz, turns: vec![between(0, now + 1)], index: false });
    }
    let turns: Vec<Turn> = holes.windows(2).map(|w| between(w[0], w[1])).collect();
    // A drive at 250 to 400 turns in a minute. Anything else is no index hole.
    let is_turn = |t: &Turn| (hz / 7..hz / 4).contains(&t.ticks);
    if turns.is_empty() || !turns.iter().all(is_turn) { Err(if turns.is_empty() { Fault::NoIndex } else { Fault::Nonsense }) } else { Ok(Reading { hz, turns, index: true }) }
}

/// The stream for a turn that is written. It goes on a little longer, as the index hole ends it and no two turns are the same.
fn said(turn: &Turn, hz: u32) -> Vec<u8> {
    let us = |n: u32| (u64::from(hz) * u64::from(n) / 1_000_000) as u32;
    let mut out = Vec::with_capacity(turn.gaps.len() * 2 + 64);
    let sum: u64 = turn.gaps.iter().map(|g| u64::from(*g)).sum();
    let tail = u64::from(turn.ticks).saturating_sub(sum).min(1 << 27) as u32;
    let (mut more, mut left) = (Vec::new(), turn.ticks / 50);
    for (i, gap) in turn.gaps.iter().take_while(|g| **g < us(100)).enumerate() {
        more.push(if i == 0 { gap + tail } else { *gap });
        left = left.saturating_sub(*gap);
        if left == 0 {
            break;
        }
    }
    if more.is_empty() {
        more.push(tail.max(1));
    }
    // What doesn't fit into a change that the drive can hear is given to the next one.
    let mut owed = 0u32;
    for gap in turn.gaps.iter().copied().chain(more) {
        let gap = gap.saturating_add(core::mem::take(&mut owed)).min((1 << 28) - 1);
        if gap < us(1) {
            owed = gap;
        } else if gap > us(150) {
            // Here was nothing. Old data would stay there, so it is written over with changes too quick for any drive to hear.
            out.extend([0xFF, SPACE]);
            out.extend(n28(gap));
            out.extend([0xFF, ASTABLE]);
            out.extend(n28(us(5) / 4));
        } else {
            push_time(&mut out, gap);
        }
    }
    // The end of the last time is only heard with the next one.
    push_time(&mut out, us(100));
    out.push(0);
    out
}

pub(crate) fn push_time(out: &mut Vec<u8>, ticks: u32) {
    match ticks {
        0 => (),
        1..250 => out.push(ticks as u8),
        250..1525 => out.extend([(250 + (ticks - 250) / 255) as u8, (1 + (ticks - 250) % 255) as u8]),
        _ => {
            out.extend([0xFF, SPACE]);
            out.extend(n28(ticks - 249));
            out.push(249);
        }
    }
}

/// A hole, so many ticks after the last change.
pub(crate) fn push_hole(out: &mut Vec<u8>, ticks: u32) {
    out.extend([0xFF, INDEX]);
    out.extend(n28(ticks));
}

/// What the device makes of a stream to be written: times between changes. `None`: it refuses it.
pub(crate) fn written(stream: &[u8], hz: u32) -> Option<Vec<u32>> {
    let least = hz / 1_250_000;
    let (mut gaps, mut time, mut at) = (Vec::new(), 0u32, 0);
    while let Some(&b) = stream.get(at) {
        match b {
            0 => return Some(gaps),
            1..250 => time += u32::from(b),
            250..255 => {
                at += 1;
                time += 250 + (u32::from(b) - 250) * 255 + u32::from(*stream.get(at)?) - 1;
            }
            255 => {
                let n = stream.get(at + 2..).and_then(of_n28)?;
                match stream[at + 1] {
                    SPACE => time = time.checked_add(n)?,
                    ASTABLE if (least..1 << 16).contains(&n) => {
                        // Nobody hears these: for a drive they are nothing.
                        gaps.push(time);
                        time = 0;
                    }
                    _ => return None,
                }
                at += 6;
                continue;
            }
        }
        at += 1;
        if time >= least {
            gaps.push(core::mem::take(&mut time));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_times_come_back() {
        for n in [0, 1, 127, 128, 16383, 16384, 1 << 20, (1 << 28) - 1] {
            assert!(of_n28(&n28(n)) == Some(n) && n28(n).iter().all(|b| *b != 0));
        }
        let mut stream = Vec::new();
        let times = [1, 249, 250, 251, 504, 505, 1524, 1525, 1526, 100_000];
        times.iter().for_each(|t| push_time(&mut stream, *t));
        let heard = heard(&stream, 72_000_000, false).unwrap();
        assert_eq!(heard.turns[0].gaps, times);
        assert!(!stream.contains(&0));
    }

    #[test]
    fn a_hole_is_where_it_is_said_to_be_also_behind_the_next_change() {
        let mut stream = vec![100];
        push_hole(&mut stream, 250);
        for _ in 0..72_000 {
            push_time(&mut stream, 200);
        }
        push_hole(&mut stream, 50);
        stream.push(200);
        let heard = heard(&stream, 72_000_000, true).unwrap();
        assert_eq!((heard.turns.len(), heard.turns[0].ticks, heard.turns[0].gaps[0]), (1, 72_000 * 200 - 200, 150));
        assert_eq!(heard.turns[0].gaps.len(), 72_000 - 1);
    }

    #[test]
    fn any_stream_is_taken_or_refused() {
        let mut seed = 1u32;
        for _ in 0..3000 {
            let stream: Vec<u8> = (0..40).map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if seed >> 30 == 0 { 255 } else { (seed >> 16) as u8 }
            }).collect();
            let _ = (heard(&stream, 72_000_000, true), heard(&stream, 1, false), written(&stream, 72_000_000));
        }
    }

    #[test]
    fn what_is_written_has_the_times_that_were_meant() {
        let turn = Turn { ticks: 14_400_000, gaps: vec![288; 49_000] };
        let gaps = written(&said(&turn, 72_000_000), 72_000_000).unwrap();
        assert!(gaps[..49_000].iter().all(|g| *g == 288));
        // The rest up to the hole, and a little more.
        assert_eq!(gaps[49_000], 14_400_000 - 49_000 * 288 + 288);
        assert!(gaps.len() > 49_500);
        // Too short ones are put together, nothing gets lost.
        let gaps = written(&said(&Turn { ticks: 1000, gaps: vec![30, 50, 300, 20_000, 300] }, 72_000_000), 72_000_000).unwrap();
        assert_eq!(gaps[..4], [80, 300, 20_000, 300]);
    }
}
