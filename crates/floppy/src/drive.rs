//! One drive at the device: where its head is, how fast it turns, and a track at a time.

use crate::flux::{Reading, Turn};
use crate::format::{Format, Sectors};
use crate::gw::{Device, Fault, PIN_DENSITY, PIN_PROTECT, PIN_TRACK_0, Port};
use alloc::vec::Vec;

/// What a person has to say of a drive, as nothing in it tells: two with the same plug differ in how far apart their tracks are, and whoever
/// guesses wrong ruins a disk without noticing, as it reads back what it wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 3.5", DD and HD.
    Small,
    /// 5.25" for 1.2 MB: 96 tracks in an inch.
    Fine,
    /// 5.25" for 360 KB: 48 tracks in an inch.
    Wide,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Small, Self::Fine, Self::Wide];

    pub fn word(self) -> &'static str {
        match self {
            Self::Small => "3.5hd",
            Self::Fine => "5.25hd",
            Self::Wide => "5.25dd",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.word().eq_ignore_ascii_case(word))
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "3.5 inch",
            Self::Fine => "5.25 inch for 1.2 MB, 96 tracks in an inch",
            Self::Wide => "5.25 inch for 360 KB, 48 tracks in an inch",
        }
    }

    /// As many as there usually are, and how many the head can reach without a knock.
    pub fn cylinders(self) -> (u8, u8) {
        if self == Self::Wide { (40, 42) } else { (80, 83) }
    }

    /// Steps from one track of such a disk to the next.
    pub fn steps(self, wide: bool) -> u8 {
        if self == Self::Fine && wide { 2 } else { 1 }
    }

    /// Why such a disk can't be written here.
    pub fn refuses(self, format: &Format) -> Option<&'static str> {
        match self {
            Self::Small if format.large => Some("that is for 5.25 inch disks"),
            Self::Fine | Self::Wide if !format.large => Some("that is for 3.5 inch disks"),
            Self::Wide if format.dense || !format.wide => Some("this drive can't write so much on a disk"),
            _ => None,
        }
    }

    /// Times of a turn in hundredths of a second that are right for it.
    fn turns(self) -> &'static [u32] {
        if self == Self::Fine { &[20_000, 16_667] } else { &[20_000] }
    }

    /// How long a turn may take, in such ticks.
    pub fn usual(self, hz: u32) -> Vec<u32> {
        self.turns().iter().map(|us10| (u64::from(hz) * u64::from(*us10) / 100_000) as u32).collect()
    }

    /// Whether a drive of this kind turns so fast.
    pub fn is_speed(self, rpm100: u32) -> bool {
        self.turns().iter().any(|us10| (600_000_000 / us10).abs_diff(rpm100) <= 600_000_000 / us10 / 33)
    }
}

/// Which one at the cable: on that of a PC a and b, on Shugart's 0 to 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    bus: u8,
    unit: u8,
}

impl Place {
    pub const A: Self = Self { bus: 1, unit: 0 };
    pub const WORDS: [&str; 5] = ["a", "b", "0", "1", "2"];

    pub fn of(word: &str) -> Option<Self> {
        let at = Self::WORDS.iter().position(|w| w.eq_ignore_ascii_case(word.trim_end_matches(':')))? as u8;
        Some(if at < 2 { Self { bus: 1, unit: at } } else { Self { bus: 2, unit: at - 2 } })
    }

    pub fn word(self) -> &'static str {
        Self::WORDS[usize::from(if self.bus == 1 { self.unit } else { self.unit + 2 })]
    }
}

/// How writing a track went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// All sectors came back as they should, at this attempt.
    Good(u8),
    /// It holds no known sectors, but as many changes as were written.
    Counted(u8),
    Bad,
}

/// Attempts for whatever goes wrong in the device or on its way.
const TRIES: u8 = 5;
/// A track is written so often at most.
const WRITES: u8 = 3;
/// Microseconds from choosing a drive, and for a step; milliseconds after the last one, for the motor, and until the device switches everything off.
/// Old drives lose steps at 3 ms.
const DELAYS: [u16; 5] = [10, 6000, 15, 750, 10_000];

pub struct Drive<P> {
    pub device: Device<P>,
    place: Place,
    /// Ticks of a turn, as last measured.
    pub turn: Option<u32>,
    /// Pin 2, for drives that listen to it: high for disks with high density. Otherwise nobody touches it.
    dense: Option<bool>,
    is_set: bool,
}

impl<P: Port> Drive<P> {
    pub fn new(device: Device<P>, place: Place) -> Self {
        Self { device, place, turn: None, dense: None, is_set: false }
    }

    /// Chooses it and lets it turn. Also after a pause, when the device has switched everything off.
    pub async fn wake(&mut self) -> Result<(), Fault> {
        self.is_set = false;
        self.device.again().await?;
        self.device.reset().await?;
        self.device.delays(DELAYS).await?;
        self.device.bus(self.place.bus).await?;
        self.device.select(self.place.unit).await?;
        if let Some(dense) = self.dense {
            // Not every model has this pin to set.
            match self.device.set_pin(PIN_DENSITY, dense).await {
                Ok(()) | Err(Fault::Other(_) | Fault::Refused) => (),
                Err(why) => return Err(why),
            }
        }
        self.device.motor(self.place.unit, true).await?;
        self.is_set = true;
        Ok(())
    }

    /// Nothing turns any more.
    pub async fn rest(&mut self) -> Result<(), Fault> {
        self.device.motor(self.place.unit, false).await?;
        self.device.deselect().await
    }

    /// What kind of disk is in it. Some drives for 1.2 MB turn slower then.
    pub async fn set_dense(&mut self, kind: Kind, dense: bool) -> Result<(), Fault> {
        if kind != Kind::Fine || self.dense == Some(dense) {
            return Ok(());
        }
        (self.dense, self.turn) = (Some(dense), None);
        if self.is_set { self.wake().await } else { Ok(()) }
    }

    /// To this cylinder, counted in steps of the drive. The sensor for track 0 has to agree, or steps were lost: then from the beginning.
    pub async fn seek(&mut self, cylinder: u8) -> Result<(), Fault> {
        let mut last = Fault::Lost;
        for _ in 0..3 {
            if !self.is_set {
                self.wake().await?;
            }
            match self.device.seek(cylinder).await {
                // Low means that it is there.
                Ok(()) if self.device.pin(PIN_TRACK_0).await? != (cylinder == 0) => return Ok(()),
                Ok(()) => last = Fault::Lost,
                Err(why @ (Fault::Gone | Fault::Silent | Fault::NoTrack0)) => return Err(why),
                Err(why) => last = why,
            }
            self.is_set = false;
        }
        Err(last)
    }

    pub async fn is_protected(&mut self) -> Result<bool, Fault> {
        Ok(!self.device.pin(PIN_PROTECT).await?)
    }

    /// Turns in a minute, in hundredths.
    pub async fn rpm(&mut self) -> Result<u32, Fault> {
        let heard = self.hear(2, 0).await?;
        let turn = heard.turn().ok_or(Fault::NoIndex)?;
        self.turn = Some(turn);
        Ok((u64::from(heard.hz) * 6000 / u64::from(turn)) as u32)
    }

    /// So many turns from here, or, without an index hole, so many milliseconds.
    pub async fn hear(&mut self, turns: u16, ms: u32) -> Result<Reading, Fault> {
        let ticks = (u64::from(self.device.info.hz) * u64::from(ms) / 1000).min(u32::MAX.into()) as u32;
        let mut last = Fault::Silent;
        for _ in 0..TRIES {
            match self.device.read(turns, ticks).await {
                Err(why) if why.is_passing() => last = why,
                done => return done,
            }
            // What else comes of that is thrown away. The head stays where it is, and the drive chosen.
            self.device.again().await?;
        }
        Err(last)
    }

    pub async fn go(&mut self, cylinder: u8, head: u8) -> Result<(), Fault> {
        self.seek(cylinder).await?;
        self.device.head(head).await
    }

    /// The sectors of a track: read again, from a little further away, as long as some are missing. `steps`: from one track to the next. `index`: whether
    /// there is a hole. How many attempts it took.
    pub async fn read(&mut self, format: &Format, (cylinder, head): (u8, u8), steps: u8, index: bool, tries: u8) -> Result<(Sectors, u8), Fault> {
        let (mut found, mut is_empty) = (Sectors::default(), true);
        let at = cylinder * steps;
        for attempt in 1..=tries.max(1) {
            if attempt > 2 {
                // From the one side and from the other: the head comes to rest a little elsewhere.
                self.seek(if attempt % 2 == 1 { at + 1 } else { at.saturating_sub(1) }).await?;
            }
            self.go(at, head).await?;
            let heard = if index { self.hear(2, 0).await? } else { self.hear(0, 500).await? };
            let mut one = Sectors::default();
            format.find(&heard, (cylinder, head), &mut one);
            is_empty &= one.0.is_empty();
            if one.cylinder() != Some(cylinder) {
                // The head is somewhere else: what is there doesn't belong to this track.
                one.0.retain(|s| s.cylinder == cylinder);
            }
            one.0.into_iter().for_each(|s| found.take(s));
            if found.missing(format, cylinder).is_empty() {
                return Ok((found, attempt));
            }
            // Nothing at all was ever written here: more attempts make no sense.
            if attempt == 2 && is_empty {
                return Ok((found, attempt));
            }
        }
        Ok((found, tries.max(1)))
    }

    /// Writes a turn to where the head is, and reads it back. `is_good`: what a reading has of it, `None`: that isn't known for this track.
    pub async fn write(&mut self, turn: &Turn, is_good: impl Fn(&Reading) -> Option<bool>) -> Result<Written, Fault> {
        for attempt in 1..=WRITES {
            let mut last = Ok(());
            for _ in 0..TRIES {
                last = self.device.write(turn, true).await;
                match last {
                    Err(why) if why.is_passing() => self.device.again().await?,
                    _ => break,
                }
            }
            last?;
            let heard = self.hear(2, 0).await?;
            match is_good(&heard) {
                Some(true) => return Ok(Written::Good(attempt)),
                // Two in a hundred are changes that the drive adds or loses in a track that was never meant to be read.
                None if heard.changes().abs_diff(turn.gaps.len()) <= turn.gaps.len() / 50 + 8 => return Ok(Written::Counted(attempt)),
                _ => (),
            }
        }
        Ok(Written::Bad)
    }

    /// Erases where the head is, a little more than a turn.
    pub async fn erase(&mut self) -> Result<(), Fault> {
        let turn = self.turn.ok_or(Fault::NoIndex)?;
        self.device.erase(turn + turn / 10).await
    }
}

/// What the headers of a disk say about where the head is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pitch {
    /// Nothing could be read.
    Unknown,
    /// So many steps lead from one of its tracks to the next.
    Steps(u8),
    /// Neither one nor two: this is no disk that anybody knows, or the head isn't where it is thought to be.
    Odd,
}

/// Where the disk is looked at for this: far enough in that one and two steps differ. Two that can be read are enough.
pub const LOOKS: [u8; 5] = [4, 10, 16, 24, 32];

impl Kind {
    /// Whether what the disk says can be true in such a drive, or why not. `wide`: what was found is only ever written with 48 tracks in an inch.
    /// Then it stands for the drive: nothing may be written with a wrong one.
    pub fn denies(self, pitch: Pitch, wide: bool) -> Option<&'static str> {
        match (self, pitch) {
            (_, Pitch::Unknown) => None,
            (Self::Fine, Pitch::Steps(1)) if wide => Some("the disk in it has 48 tracks in an inch, and one step leads from each to the next: this is a drive for 360 KB, 5.25dd"),
            (Self::Wide, Pitch::Steps(2)) => Some("two steps lead from each track of its disk to the next: this is a drive for 1.2 MB, 5.25hd"),
            (Self::Wide, Pitch::Steps(1)) if !wide => Some("the disk in it has 96 tracks in an inch, and one step leads from each to the next: this is a drive for 1.2 MB, 5.25hd"),
            (Self::Small, Pitch::Steps(2)) | (_, Pitch::Odd) => Some("the tracks of the disk in it aren't where they belong: another kind of drive has written it, or this one isn't what you said"),
            _ => None,
        }
    }
}

/// By what was read there.
pub fn pitch(readings: &[(u8, Sectors)]) -> Pitch {
    let says: Vec<(u8, u8)> = readings.iter().filter_map(|(at, all)| {
        let good = Sectors(all.0.iter().filter(|s| s.good).cloned().collect());
        Some((*at, good.cylinder()?))
    }).collect();
    match &says[..] {
        [] => Pitch::Unknown,
        all if all.iter().all(|(at, c)| at == c) => Pitch::Steps(1),
        all if all.iter().all(|(at, c)| *at == c * 2) => Pitch::Steps(2),
        _ => Pitch::Odd,
    }
}
