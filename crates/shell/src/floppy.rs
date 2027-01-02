//! `floppy`: real disks in real drives, at a Greaseweazle on USB. It reads them into a file, writes a file to one, and makes other files of files.
//!
//! What the drives and disks are is in `flyback_floppy`. Here is what a person says and hears, and what has to be sure before anything is written: nobody brings
//! back what was on an old disk.

use crate::{
    commands::{Done, May, may_replace, piece},
    fit,
    net::{Told, Wire},
    parse::Word,
    path,
    safe::{Pen, Writer},
    streams::Input,
    table::{Flags, how_to},
    text,
    work::{Ctx, Res, pause, says},
};
use alloc::{boxed::Box, format, string::{String, ToString}, vec::Vec};
use flyback_floppy::{
    Bits, Code, Device, FORMATS, Fault, Format, Kind, Place, Port, Reading, Sectors, Turn, Written,
    drive::{Drive, LOOKS, Pitch, pitch},
    format::{AMIGA, AMIGA_HD, C1541, C1541_40, Seen, pc_disk, recognise, seam},
    g64, scp,
};
use flyback_home::{News, Stage, Way, places};

const WRITE: &[&str] = &["Not now", "Write it"];
const ERASE: &[&str] = &["Not now", "Erase it"];
/// To the device at a time.
const PIECE: usize = 64 << 10;
/// Until the line is open again.
const OPEN_US: u64 = 5_000_000;
/// Until the one before is surely closed.
const CLOSED_US: u64 = 500_000;
/// Attempts for a track with sectors, if nobody says how many.
const TRIES: u8 = 5;
/// All tracks of an .scp are kept until it is written. What the room of this program allows, with some to spare.
const MOST_FLUX: usize = 34 << 20;
/// No other image of a floppy disk is larger.
const MOST_IMAGE: u64 = 4 << 20;
/// Tracks that can't be written, one after the other, until it makes no sense to go on.
const MOST_BAD: u32 = 3;
/// More changes in a turn than a disk with double density can have.
const DENSE: usize = 55_000;
/// Fewer are no track.
const SOME: usize = 500;
/// Ways of the head over a disk that cleans it.
const WIPES: u8 = 3;
/// Where the name of a disk for the 1541 is: in the 18th track's first sector.
const ID: usize = 0xA2;

/// The line to the device.
struct Line {
    ctx: Ctx,
    wire: Option<Wire>,
    /// Came while something was sent.
    came: Vec<u8>,
}

impl Line {
    fn now(&self) -> u64 {
        self.ctx.port.borrow().now
    }

    /// What of it went, and whether it still stands.
    async fn turn(&mut self, out: Vec<u8>) -> Result<usize, Fault> {
        let Some(wire) = &self.wire else { return Err(Fault::Gone) };
        let (n, news, stage) = wire.turn_with(out, 1).await;
        for one in news {
            if let News::Bytes(data, _) = one {
                self.came.extend(data);
            }
        }
        if self.came.is_empty() && matches!(stage, Stage::Failed(_) | Stage::Ended(_)) { Err(Fault::Gone) } else { Ok(n) }
    }
}

impl Port for Line {
    async fn send(&mut self, data: Vec<u8>) -> Result<(), Fault> {
        let (mut at, mut until) = (0, self.now() + OPEN_US);
        while at < data.len() {
            let n = self.turn(data[at..data.len().min(at + PIECE)].into()).await?;
            at += n;
            if n > 0 {
                until = self.now() + OPEN_US;
            } else if self.now() >= until {
                return Err(Fault::Silent);
            }
        }
        Ok(())
    }

    async fn some(&mut self, ms: u32) -> Result<Vec<u8>, Fault> {
        let until = self.now() + u64::from(ms) * 1000;
        while self.came.is_empty() {
            self.turn(Vec::new()).await?;
            if self.came.is_empty() && self.now() >= until {
                return Err(Fault::Silent);
            }
        }
        Ok(core::mem::take(&mut self.came))
    }

    /// The device ends what it is at when its line is opened anew.
    async fn clear(&mut self) -> Result<(), Fault> {
        self.wire = None;
        self.came.clear();
        let until = self.now() + OPEN_US;
        // The shell closes the old one in its next turn.
        let soon = self.now() + CLOSED_US;
        let wire = loop {
            match Wire::open(&self.ctx, Way::Floppy).await {
                Ok(wire) => break wire,
                Err(_) if self.now() < soon => pause().await,
                Err(_) => return Err(Fault::Gone),
            }
        };
        let is_open = wire.opens(until).await.map_err(|_| Fault::Gone)?;
        self.wire = Some(wire);
        if is_open { Ok(()) } else { Err(Fault::Silent) }
    }
}

/// What a person has said of the drives.
#[derive(Default)]
struct Drives(Vec<(Place, Kind)>);

impl Drives {
    async fn read(ctx: &Ctx) -> Res<Self> {
        let Some(found) = ctx.look(places::FLOPPY).await? else { return Ok(Self::default()) };
        let text = text::decode(&ctx.read(&found.path, 0, 4096).await?);
        let one = |line: &str| {
            let mut words = line.split('#').next()?.split_whitespace();
            Some((Place::of(words.next()?)?, Kind::of(words.next()?)?))
        };
        Ok(Self(text.lines().filter_map(one).take(Place::WORDS.len()).collect()))
    }

    fn kind(&self, place: Place) -> Option<Kind> {
        self.0.iter().rfind(|d| d.0 == place).map(|d| d.1)
    }

    async fn keep(&mut self, ctx: &Ctx, place: Place, kind: Option<Kind>) -> Res<()> {
        self.0.retain(|d| d.0 != place);
        self.0.extend(kind.map(|kind| (place, kind)));
        let lines: String = self.0.iter().map(|(place, kind)| format!("{} {}\n", place.word(), kind.word())).collect();
        let text = format!("# The drives at the Greaseweazle: floppy set a 3.5hd\n{lines}");
        let over = ctx.look(places::FLOPPY).await?.is_some();
        let mut writer = Writer::on(ctx, places::FLOPPY, over).await;
        let done = match writer.write(text.into_bytes()).await {
            Ok(()) => writer.finish().await,
            fault => fault,
        };
        if done.is_err() {
            writer.give_up().await;
        }
        done.map_err(|f| says(places::FLOPPY, &f))
    }
}

/// The options.
struct Wanted {
    flags: Flags,
    place: Place,
    kind: Option<Kind>,
}

impl Wanted {
    fn has(&self, c: char) -> bool {
        self.flags.iter().any(|f| f.0 == c)
    }

    fn value(&self, c: char) -> Option<&str> {
        self.flags.iter().rfind(|f| f.0 == c).map(|f| f.1.as_str())
    }

    fn number(&self, c: char, all: core::ops::RangeInclusive<u8>) -> Res<Option<u8>> {
        let Some(word) = self.value(c) else { return Ok(None) };
        word.parse().ok().filter(|n| all.contains(n)).map(Some).ok_or_else(|| format!("floppy: -{c} takes a number from {} to {}", all.start(), all.end()))
    }

    fn format(&self) -> Res<Option<Format>> {
        let Some(word) = self.value('t') else { return Ok(None) };
        let all = || FORMATS.iter().map(Format::word).collect::<Vec<_>>().join(", ");
        Format::of_word(word).map(Some).ok_or_else(|| format!("floppy: -t is one of {}", all()))
    }

    /// The first and the last.
    fn cylinders(&self) -> Res<Option<(u8, u8)>> {
        let Some(word) = self.value('c') else { return Ok(None) };
        let (a, b) = word.split_once('-').unwrap_or((word, word));
        match (a.parse(), b.parse()) {
            (Ok(a), Ok(b)) if a <= b && b < 84 => Ok(Some((a, b))),
            _ => Err("floppy: -c takes the number of a track, or the first and the last: -c 0-39".into()),
        }
    }

    fn heads(&self) -> Res<Option<u8>> {
        self.number('s', 0..=1)
    }

    fn kind(&self) -> Res<Kind> {
        let word = self.place.word();
        self.kind.ok_or_else(|| {
            format!("floppy: first say what drive {word} is, as nothing in it tells: floppy set {word} 3.5hd, 5.25hd (for 1.2 MB, 80 tracks) or 5.25dd (for 360 KB, 40 tracks). With a wrong one a disk is ruined")
        })
    }
}

fn fault(why: Fault) -> String {
    format!("floppy: {why}")
}

/// Where it works, and what it says while it does: a pipe gets that, too.
struct Room {
    ctx: Ctx,
    told: Told,
}

impl core::ops::Deref for Room {
    type Target = Ctx;

    fn deref(&self) -> &Ctx {
        &self.ctx
    }
}

fn line(ctx: &Room, words: impl Into<String>) {
    fit::hanging(ctx, words.into(), 3).into_iter().for_each(|l| ctx.told.say(l));
}

pub fn floppy(ctx: &Ctx, flags: Flags, words: Vec<Word>) -> Input {
    let told = Told::default();
    let room = Room { ctx: ctx.clone(), told: told.clone() };
    told.tale(async move { work(&room, flags, words).await })
}

async fn work(ctx: &Room, flags: Flags, words: Vec<Word>) -> Res<()> {
    let words: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    let mut drives = Drives::read(ctx).await?;
    let place = match flags.iter().rfind(|f| f.0 == 'd') {
        Some((_, word)) => Place::of(word).ok_or_else(|| format!("floppy: -d a or b, as the cable of a PC has them; 0, 1 or 2 at one of Shugart's. Not {word}"))?,
        None => drives.0.first().map_or(Place::A, |d| d.0),
    };
    let wanted = Wanted { kind: drives.kind(place), place, flags };
    let verb = words.first().map_or_else(|| "info".into(), |w| w.to_ascii_lowercase());
    // What doesn't belong to this verb is a mistake, and may be a bad one.
    let takes = match &*verb {
        "info" | "rpm" | "seek" | "clean" => "d",
        "read" => "dtcsrnif",
        "write" => "dcs",
        "erase" => "dcs",
        "convert" => "tcsrf",
        _ => "",
    };
    let rest = words.get(1..).unwrap_or_default();
    let known = matches!(&*verb, "info" | "rpm" | "seek" | "clean" | "read" | "write" | "erase" | "convert" | "set");
    if let Some(f) = wanted.flags.iter().find(|f| known && !takes.contains(f.0)) {
        return Err(format!("floppy: -{} isn't for {verb}. {}", f.0, how_to("floppy")));
    }
    match (&*verb, rest) {
        ("info", []) => info(ctx, &wanted).await,
        ("rpm", []) => rpm(ctx, &wanted).await,
        ("seek", [to]) => seek(ctx, &wanted, to).await,
        ("clean", []) => clean(ctx, &wanted).await,
        ("set", rest) => set(ctx, &mut drives, rest).await,
        ("read", [to]) => {
            let mut device = Box::pin(Source::drive(ctx, &wanted)).await?;
            let done = Box::pin(bring(ctx, &wanted, &mut device, to)).await;
            device.rest().await;
            done
        }
        ("convert", [from, to]) => {
            let mut source = Source::file(ctx, from, None).await?;
            Box::pin(bring(ctx, &wanted, &mut source, to)).await
        }
        ("write", [from]) => Box::pin(write(ctx, &wanted, from)).await,
        ("erase", []) => Box::pin(erase(ctx, &wanted)).await,
        ("read" | "write", []) => Err(format!("floppy: {verb} which file? {}", how_to("floppy"))),
        ("convert", _) => Err(format!("floppy: convert takes a file and a new one: floppy convert disk.scp disk.adf. {}", how_to("floppy"))),
        ("seek", _) => Err("floppy: to which track? floppy seek 40".into()),
        _ if known => Err(format!("floppy: too many words. {}", how_to("floppy"))),
        _ => Err(format!("floppy: there is no {verb}. {}", how_to("floppy"))),
    }
}

async fn set(ctx: &Room, drives: &mut Drives, words: &[&str]) -> Res<()> {
    let [place, kind] = words else {
        if !words.is_empty() {
            return Err("floppy: as in floppy set a 3.5hd; the others are 5.25hd, 5.25dd and none".into());
        }
        if drives.0.is_empty() {
            line(ctx, "No drive is set. floppy set a 3.5hd says what drive a is; the others are 5.25hd (for 1.2 MB) and 5.25dd (for 360 KB).");
            return Ok(());
        }
        drives.0.iter().map(|(place, kind)| format!("{}  {:<7} {}", place.word(), kind.word(), kind.name())).for_each(|l| line(ctx, l));
        return Ok(());
    };
    let at = Place::of(place).ok_or_else(|| format!("floppy: {place} is no drive: a or b, at a cable of Shugart's 0, 1 or 2"))?;
    let kind = match *kind {
        "none" => None,
        kind => Some(Kind::of(kind).ok_or_else(|| format!("floppy: {kind} is no drive that it knows: 3.5hd, 5.25hd (for 1.2 MB) or 5.25dd (for 360 KB)"))?),
    };
    drives.keep(ctx, at, kind).await?;
    Ok(())
}

type Unit = Drive<Line>;

/// The drive, chosen and turning.
async fn open(ctx: &Ctx, place: Place) -> Res<Unit> {
    // In its own words: nothing is plugged in, or somebody else has it.
    let wire = Wire::open(ctx, Way::Floppy).await.map_err(|why| format!("floppy: {why}"))?;
    let device = Device::begin(Line { ctx: ctx.clone(), wire: Some(wire), came: Vec::new() }).await.map_err(fault)?;
    let mut drive = Drive::new(device, place);
    drive.wake().await.map_err(fault)?;
    Ok(drive)
}

fn turns(rpm100: u32) -> String {
    format!("{}.{} turns in a minute", rpm100 / 100, rpm100 / 10 % 10)
}

async fn info(ctx: &Room, wanted: &Wanted) -> Res<()> {
    let mut drive = open(ctx, wanted.place).await?;
    let info = drive.device.info;
    line(ctx, format!("Greaseweazle {}, firmware {}.{}, USB at {} Mbit/s", info.name(), info.firmware.0, info.firmware.1, if info.fast { 480 } else { 12 }));
    let word = wanted.place.word();
    line(ctx, match wanted.kind {
        Some(kind) => format!("Drive {word}: {}", kind.name()),
        None => format!("Drive {word}: nobody has said yet what it is. floppy set {word} 3.5hd, 5.25hd or 5.25dd does"),
    });
    drive.seek(0).await.map_err(fault)?;
    line(ctx, "  track 0: found");
    // Without a disk the drive says anything about this.
    match drive.rpm().await {
        Err(Fault::NoIndex) => line(ctx, "  no index hole: no disk in it, not closed, or turned over"),
        Err(why) => return Err(fault(why)),
        Ok(rpm) => {
            line(ctx, format!("  {}", turns(rpm)));
            line(ctx, format!("  the disk {}", if drive.is_protected().await.map_err(fault)? { "is write protected" } else { "can be written" }));
            let mut source = Source::of(drive, wanted.kind);
            let look = look(ctx, &mut source).await?;
            line(ctx, format!("  on it: {}", look.says()));
            if let Some(why) = &look.doubt {
                line(ctx, format!("  Which one it can't say: {why}."));
            }
            if let Some(why) = wanted.kind.and_then(|k| look.denies(k)) {
                line(ctx, format!("  But {why}."));
            }
            source.rest().await;
            return Ok(());
        }
    }
    let _ = drive.rest().await;
    Ok(())
}

async fn rpm(ctx: &Room, wanted: &Wanted) -> Res<()> {
    let mut drive = open(ctx, wanted.place).await?;
    let mut all = Vec::new();
    for _ in 0..5 {
        let rpm = drive.rpm().await.map_err(fault)?;
        line(ctx, turns(rpm));
        all.push(rpm);
    }
    let _ = drive.rest().await;
    if let Some(kind) = wanted.kind.filter(|k| !all.iter().all(|rpm| k.is_speed(*rpm))) {
        ctx.code(1);
        line(ctx, format!("That isn't right for a drive of {}.", kind.name()));
            return Ok(());
    }
    Ok(())
}

async fn seek(ctx: &Room, wanted: &Wanted, to: &str) -> Res<()> {
    // Without a word about the drive as far as any goes.
    let most = wanted.kind.unwrap_or(Kind::Wide).cylinders().1 - 1;
    let to = to.parse().ok().filter(|t| *t <= most).ok_or_else(|| format!("floppy: this drive goes from track 0 to {most}"))?;
    let mut drive = open(ctx, wanted.place).await?;
    drive.seek(0).await.map_err(fault)?;
    drive.seek(to).await.map_err(fault)?;
    let _ = drive.rest().await;
    Ok(())
}

async fn clean(ctx: &Room, wanted: &Wanted) -> Res<()> {
    let last = wanted.kind()?.cylinders().0 - 1;
    let mut drive = open(ctx, wanted.place).await?;
    drive.seek(0).await.map_err(fault)?;
    for n in 0..WIPES {
        ctx.status(format!("{} of {WIPES}", n + 1));
        for to in (0..=last).step_by(8).chain([last]) {
            drive.seek(to).await.map_err(fault)?;
            drive.seek(to / 2).await.map_err(fault)?;
        }
    }
    drive.seek(0).await.map_err(fault)?;
    let _ = drive.rest().await;
    Ok(())
}

/// Where tracks come from.
enum Source {
    /// `reach`: steps that its head can make.
    Drive { drive: Box<Unit>, index: bool, turns: u16, reach: u8, kind: Kind },
    Flux { path: String, head: scp::Head },
    Cells(Vec<u8>),
    /// `marks`: what stands behind some for each sector, 1 for a good one.
    Plain { format: Format, data: Vec<u8>, marks: Vec<u8> },
}

impl Source {
    fn of(drive: Unit, kind: Option<Kind>) -> Self {
        let kind = kind.unwrap_or(Kind::Wide);
        Self::Drive { drive: Box::new(drive), index: true, turns: 2, reach: kind.cylinders().1, kind }
    }

    async fn drive(ctx: &Room, wanted: &Wanted) -> Res<Self> {
        let (is_there, kind) = (!wanted.has('i'), wanted.kind()?);
        let mut drive = open(ctx, wanted.place).await?;
        drive.seek(0).await.map_err(fault)?;
        if is_there {
            let rpm = drive.rpm().await.map_err(|why| if why == Fault::NoIndex { format!("floppy: {why}. -i reads a 5.25 inch disk that is turned over") } else { fault(why) })?;
            line(ctx, format!("Drive {}: {}", wanted.place.word(), turns(rpm)));
        }
        let mut source = Self::of(drive, Some(kind));
        if let Self::Drive { index, .. } = &mut source {
            *index = is_there;
        }
        Ok(source)
    }

    /// `format`: what it is, if its size doesn't say so.
    async fn file(ctx: &Ctx, typed: &str, format: Option<Format>) -> Res<Self> {
        let found = ctx.find(&ctx.whole(typed)).await?;
        let (path, size) = (found.path, found.entry.size);
        let no = |why: &str| format!("floppy: {} {why}", path::shown(&path));
        let ending = ending(&path);
        if ending == "scp" {
            let head = scp::Head::read(&exactly(ctx, &path, 0, scp::HEAD).await?).ok_or_else(|| no("is no .scp that it can read"))?;
            return Ok(Self::Flux { path, head });
        }
        if size > MOST_IMAGE {
            return Err(no("is too large for a floppy disk"));
        }
        let mut data = exactly(ctx, &path, 0, size as usize).await?;
        let code = match &*ending {
            "g64" => return if g64::File::read(&data).is_some() { Ok(Self::Cells(data)) } else { Err(no("is no .g64 that it can read")) },
            "adf" => Code::Amiga,
            "d64" => Code::Commodore,
            _ => Code::Ibm,
        };
        // Some have a byte for each sector behind them, that says what was wrong with it.
        let plain = if code == Code::Commodore { size - if size % 257 == 0 { size / 257 } else { 0 } } else { size };
        let format = format.or(Format::of_size(code, plain)).filter(|f| f.bytes() as u64 == plain).ok_or_else(|| no("has the size of no floppy disk that it knows"))?;
        let marks = data.split_off(plain as usize);
        Ok(Self::Plain { format, data, marks })
    }

    /// Nothing turns any more. That it was asked is enough.
    async fn rest(&mut self) {
        if let Self::Drive { drive, .. } = self {
            let _ = drive.rest().await;
        }
    }

    /// How many steps the head of a drive can make, or what the file has.
    fn cylinders(&self) -> u8 {
        match self {
            Self::Drive { reach, .. } => *reach,
            Self::Flux { head, .. } => head.cylinders(),
            Self::Cells(data) => g64::File::read(data).map_or(0, |f| f.cylinders()),
            Self::Plain { format, .. } => format.cylinders,
        }
    }

    /// Whether a file has anything for this track.
    fn has(&self, cylinder: u8, head: u8) -> bool {
        match self {
            Self::Drive { reach, .. } => cylinder < *reach,
            Self::Flux { head: file, .. } => file.track(cylinder, head).is_some(),
            Self::Cells(data) => head == 0 && g64::File::read(data).is_some_and(|f| f.track(cylinder).is_some()),
            Self::Plain { format, .. } => cylinder < format.cylinders && head < format.heads,
        }
    }

    /// The sectors that were damaged already when this file was made, as it says itself.
    fn marked(&self, cylinder: u8, head: u8) -> Vec<u8> {
        let Self::Plain { format, marks, .. } = self else { return Vec::new() };
        let from = format.place(cylinder, head).start / usize::from(format.size);
        (0..format.sectors(cylinder)).filter(|n| marks.get(from + usize::from(*n)).is_some_and(|m| *m > 1)).map(|n| n + format.first()).collect()
    }

    /// Tracks between the others, which are left out.
    fn halves(&self) -> usize {
        if let Self::Cells(data) = self { g64::File::read(data).map_or(0, |f| f.halves()) } else { 0 }
    }

    /// Whether one step leads from track to track at 96 tracks in an inch or more.
    fn is_fine(&self) -> bool {
        match self {
            Self::Drive { kind, .. } => *kind != Kind::Wide,
            Self::Flux { head, .. } => head.fine,
            _ => false,
        }
    }

    /// That all its tracks are there as far as it says, before anything is done with them.
    async fn check(&self, ctx: &Ctx) -> Res<()> {
        let Self::Flux { path, head: file } = self else { return Ok(()) };
        for (cylinder, head) in (0..file.cylinders()).flat_map(|c| [(c, 0), (c, 1)]) {
            pause().await;
            let Some((from, len)) = file.track(cylinder, head) else { continue };
            let all = file.len(&exactly(ctx, path, from, len).await?).ok_or_else(|| format!("floppy: {}: track {cylinder}.{head} is damaged", path::shown(path)))?;
            exactly(ctx, path, from + (all as u64).saturating_sub(1), 1).await?;
        }
        Ok(())
    }

    fn has_second_side(&self) -> bool {
        match self {
            Self::Drive { .. } => true,
            Self::Flux { head, .. } => head.has_second_side(),
            Self::Cells(_) => false,
            Self::Plain { format, .. } => format.heads == 2,
        }
    }

    /// What is there, `at` so many steps from the outermost track. `None`: nothing in this file.
    async fn track(&mut self, ctx: &Ctx, at: u8, head: u8) -> Res<Option<Reading>> {
        let one = |turn| Some(Reading { hz: scp::HZ, turns: Vec::from([turn]), index: true });
        // At 300 turns in a minute.
        let ticks = scp::HZ / 5;
        Ok(match self {
            Self::Drive { reach, .. } if at >= *reach => None,
            Self::Drive { drive, index, turns, kind, .. } => {
                drive.go(at, head).await.map_err(fault)?;
                Some(if *index {
                    drive.hear(*turns, 0).await.map_err(fault)?
                } else {
                    // Some more, as the turns are found by what comes again.
                    let mut heard = drive.hear(0, 210 * u32::from(*turns) + 80).await.map_err(fault)?.round(&kind.usual(drive.device.info.hz));
                    heard.turns.truncate((*turns).into());
                    heard
                })
            }
            Self::Flux { path, head: file } => {
                let Some((from, len)) = file.track(at, head) else { return Ok(None) };
                let damaged = || format!("floppy: {}: track {at}.{head} is damaged", path::shown(path));
                let start = exactly(ctx, path, from, len).await?;
                let track = exactly(ctx, path, from, file.len(&start).ok_or_else(damaged)?).await?;
                Some(file.reading(&track).ok_or_else(damaged)?)
            }
            Self::Cells(data) if head == 0 => g64::File::read(data).and_then(|f| f.track(at)).and_then(|(bits, _)| one(Turn::of(&bits, ticks, 0))),
            Self::Plain { format, data, .. } if at < format.cylinders && head < format.heads => {
                one(format.turn(&format.lay(at, head, &data[format.place(at, head)], id(format, data)), at, ticks, scp::HZ))
            }
            _ => None,
        })
    }

    /// The sectors of a track, with as many attempts as it takes, and how many that were.
    async fn sectors(&mut self, ctx: &Ctx, format: &Format, cylinder: u8, head: u8, steps: u8, tries: u8) -> Res<(Sectors, u8)> {
        if let Self::Drive { drive, index, .. } = self {
            return drive.read(format, (cylinder, head), steps, *index, tries).await.map_err(fault);
        }
        let mut all = Sectors::default();
        if let Some(heard) = self.track(ctx, cylinder * steps, head).await? {
            format.find(&heard, (cylinder, head), &mut all);
        }
        let marked = self.marked(cylinder, head);
        all.0.iter_mut().filter(|s| marked.contains(&s.number)).for_each(|s| s.good = false);
        Ok((all, 1))
    }
}

async fn exactly(ctx: &Ctx, path: &str, at: u64, len: usize) -> Res<Vec<u8>> {
    let mut all = Vec::new();
    while all.len() < len {
        let more = ctx.read(path, at + all.len() as u64, (len - all.len()).min(piece(path))).await?;
        if more.is_empty() {
            return Err(format!("floppy: {} ends too early", path::shown(path)));
        }
        all.extend(more);
    }
    Ok(all)
}

fn ending(path: &str) -> String {
    path::name(path).rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

fn id(format: &Format, data: &[u8]) -> [u8; 2] {
    let at = if format.code == Code::Commodore { format.place(17, 0).start + ID } else { usize::MAX - 2 };
    data.get(at..at + 2).and_then(|d| d.try_into().ok()).unwrap_or([0; 2])
}

const MIXED: &str = "its tracks are written in more than one way";

/// What a look at a disk, or at a file of one, says.
struct Look {
    pitch: Pitch,
    /// How it is written, and the cells in a turn.
    code: Option<(Code, u32)>,
    format: Option<Format>,
    /// Wherever it was looked at, it has no changes at all: new, or erased.
    empty: bool,
    /// Why there is no `format` although sectors were found.
    doubt: Option<String>,
    /// There are tracks that only a disk with 80 has.
    is_long: bool,
}

impl Look {
    fn says(&self) -> String {
        match (self.format, self.code) {
            (Some(f), _) => f.name.into(),
            (None, Some(_)) if self.is_mixed() => "tracks of more than one kind".into(),
            (None, Some((Code::Ibm, _))) => "sectors as a PC has them, but of another disk".into(),
            (None, Some((Code::Amiga, _))) => "tracks of an Amiga".into(),
            (None, Some((Code::Commodore, _))) => "tracks of a Commodore 1541".into(),
            (None, None) if self.empty => "nothing, where it looked".into(),
            (None, None) => "nothing that it knows".into(),
        }
    }

    fn is_mixed(&self) -> bool {
        self.doubt.as_deref() == Some(MIXED)
    }

    /// Whether what was found is never written with 96 tracks in an inch.
    fn is_wide(&self) -> bool {
        match (self.format, self.code) {
            (_, Some((Code::Commodore, _))) => true,
            (Some(f), _) => f.wide,
            (None, Some((code, cells))) => code == Code::Ibm && cells == 100_000 && !self.is_long,
            _ => false,
        }
    }

    fn denies(&self, kind: Kind) -> Option<&'static str> {
        kind.denies(self.pitch, self.is_wide())
    }
}

async fn look(ctx: &Ctx, source: &mut Source) -> Res<Look> {
    /// Behind what a drive for 40 tracks can reach.
    const LONG: [u8; 4] = [45, 55, 65, 79];
    if let Source::Plain { format, .. } = source {
        return Ok(Look { pitch: Pitch::Steps(1), code: Some((format.code, format.cells(0))), format: Some(*format), empty: false, doubt: None, is_long: !format.wide });
    }
    // Steps, side, and what is there.
    let (mut all, mut empty) = (Vec::new(), true);
    let (mut places, mut read) = (Vec::from(LOOKS.map(|at| (at, 0))), 0);
    places.reverse();
    while let Some((at, head)) = places.pop() {
        pause().await;
        let heard = source.track(ctx, at, head).await?;
        empty &= heard.as_ref().is_none_or(|h| h.changes() < SOME);
        if let Some(found) = heard.as_ref().and_then(recognise) {
            read += u32::from(found.2.0.iter().any(|s| s.good));
            all.push((at, head, found));
        }
        // Two are enough to know where the tracks are.
        if read == 2 {
            break;
        }
    }
    let pitch = pitch(&all.iter().map(|(at, _, found)| (*at, found.2.clone())).collect::<Vec<_>>());
    let steps = if pitch == Pitch::Steps(2) { 2 } else { 1 };
    let mut more = Vec::from([(0, 0), (0, 1)]);
    if all.is_empty() || all.iter().any(|a| a.2.0 == Code::Ibm) {
        more.extend([(steps, 0), (steps, 1)]);
        more.extend(all.iter().map(|a| (a.0, 1)));
    }
    for (at, head) in more {
        pause().await;
        let heard = source.track(ctx, at, head).await?;
        empty &= heard.as_ref().is_none_or(|h| h.changes() < SOME);
        if let Some(found) = heard.as_ref().and_then(recognise) {
            all.push((at, head, found));
        }
    }
    // The first side says what it is; the other one may have a disk of its own.
    let first = all.iter().filter(|a| a.1 == 0).min_by_key(|a| a.0).map(|a| (a.2.0, a.2.1));
    let mut look = Look { pitch, code: first, format: None, empty, doubt: None, is_long: false };
    let Some((code, cells)) = first else { return Ok(look) };
    if all.iter().any(|a| a.1 == 0 && a.2.0 != code) {
        look.doubt = Some(MIXED.into());
        return Ok(look);
    }
    match code {
        Code::Amiga if all.iter().any(|a| a.2.0 == code && a.2.1 != cells) => look.doubt = Some("its tracks are written with different densities".into()),
        Code::Amiga => look.format = Some(if cells == AMIGA_HD.cells { AMIGA_HD } else { AMIGA }),
        Code::Commodore => {
            // Some have five tracks more. One or two that are left of another disk don't make one of 40; they are named when it is read.
            let mut more = 0;
            for cylinder in 35..40 {
                pause().await;
                more += u32::from(has_sectors(source.track(ctx, cylinder * steps, 0).await?, cylinder));
            }
            look.format = Some(if more > 2 { C1541_40 } else { C1541 });
        }
        Code::Ibm => {
            // As many sectors have a disk of 360 KB and one of 720 KB: what is far inside says which.
            for (at, head) in LONG.into_iter().flat_map(|at| [(at, 0), (at, 1)]).filter(|_| steps == 1) {
                pause().await;
                if has_sectors(source.track(ctx, at, head).await?, at) {
                    look.is_long = true;
                    break;
                }
            }
            let wide = match source {
                _ if look.is_long => Some(false),
                _ if steps == 2 => Some(true),
                Source::Drive { kind: Kind::Wide, .. } => Some(true),
                Source::Drive { .. } => None,
                _ if source.is_fine() => Some(false),
                _ => (source.cylinders() <= 42).then_some(true),
            };
            let seen: Vec<Seen> = all.into_iter().filter(|a| a.2.0 == code).map(|(at, head, (_, cells, all))| Seen { cylinder: at / steps, head, cells, all }).collect();
            match pc_disk(&seen, wide) {
                Ok(format) => look.format = Some(format),
                Err(why) => look.doubt = Some(why),
            }
        }
    }
    Ok(look)
}

/// Whether there are sectors that say that they are of this track.
fn has_sectors(heard: Option<Reading>, cylinder: u8) -> bool {
    heard.as_ref().and_then(recognise).is_some_and(|f| f.2.0.iter().any(|s| s.cylinder == cylinder))
}

/// What can be read of a track, and its sectors: if some are missing at first, with another clock, too.
fn known(heard: &Reading, format: Option<&Format>, (cylinder, head): (u8, u8)) -> Option<(Code, u32, Sectors)> {
    let (code, cells, mut all) = recognise(heard)?;
    if all.lost(format, cylinder, head) > 0 {
        all.add(code, heard, cells, true);
    }
    Some((code, cells, all))
}

/// What of a disk isn't in the file that is made of it.
#[derive(Default)]
struct Left {
    /// Tracks with sectors behind the last one.
    behind: Vec<String>,
    /// What the other side has.
    other: Option<Other>,
}

#[derive(Clone, Copy, PartialEq)]
enum Other {
    Sectors,
    /// Written with the disk turned over.
    Turned,
}

/// Looks for it. `last`: the last track that was taken. `is_one`: only the first side was, and nobody has asked for that.
async fn left(ctx: &Ctx, source: &mut Source, steps: u8, last: u8, heads: &[u8], is_one: bool) -> Res<Left> {
    /// Nobody writes more than these behind the last one.
    const MORE: u8 = 4;
    let mut left = Left::default();
    if let Source::Drive { turns, .. } = source {
        *turns = 1;
    }
    for cylinder in last + 1..source.cylinders().div_ceil(steps).min(last + 1 + MORE) {
        for &head in heads {
            pause().await;
            if has_sectors(source.track(ctx, cylinder * steps, head).await?, cylinder) {
                left.behind.push(format!("{cylinder}.{head}"));
            }
        }
    }
    if is_one && source.has_second_side() {
        for cylinder in [0, 4, 17, 30] {
            pause().await;
            let Some(heard) = source.track(ctx, cylinder * steps, 1).await? else { continue };
            left.other = if recognise(&heard).is_some() { Some(Other::Sectors) } else { recognise(&heard.backwards()).map(|_| Other::Turned) };
            if left.other.is_some() {
                break;
            }
        }
    }
    Ok(left)
}

/// What becomes of a disk.
enum Made {
    Flux(scp::File),
    Cells(Vec<(u8, Bits, u8)>),
    Plain { format: Format, data: Vec<u8>, bad: Vec<Bad> },
}

/// A sector that couldn't be read: of what is there, or not at all.
struct Bad {
    cylinder: u8,
    head: u8,
    number: u8,
    is_there: bool,
}

async fn bring(ctx: &Room, wanted: &Wanted, source: &mut Source, typed: &str) -> Res<()> {
    let mut to = ctx.whole(typed);
    if ending(&to).is_empty() {
        to += ".scp";
    }
    let ending = ending(&to);
    let code = match &*ending {
        "scp" => None,
        "g64" | "d64" => Some(Code::Commodore),
        "adf" => Some(Code::Amiga),
        "img" | "ima" | "st" | "dsk" => Some(Code::Ibm),
        _ => return Err(format!("floppy: a disk becomes .scp (any disk), .adf, .d64, .g64 or .img, not .{ending}")),
    };
    let is_plain = !matches!(&*ending, "scp" | "g64");
    for c in ['c', 's'] {
        if is_plain && wanted.has(c) {
            return Err(format!("floppy: -{c} is for .scp{}: in a .{ending} nothing may be missing", if c == 'c' { " and .g64" } else { "" }));
        }
    }
    let (to, over) = match may_replace(ctx, &to, false, &mut Done { all: wanted.has('f') || ctx.sure, ..Done::default() }).await? {
        May::Keep => return Ok(()),
        May::Make => (to, false),
        May::Replace(old) => (old.path, true),
    };

    if let Source::Drive { drive, index, .. } = source && *index {
        // A person may have thought about the question for long.
        drive.wake().await.map_err(fault)?;
    }
    let look = look(ctx, source).await?;
    let chosen = wanted.format()?;
    let format = match (code, chosen.or(look.format)) {
        (None, format) => format,
        (Some(code), Some(format)) if format.code == code => Some(format),
        // All tracks of a .g64 are found by where they are.
        (Some(_), None) if ending == "g64" => Some(C1541),
        (_, Some(format)) if chosen.is_some() => return Err(format!("floppy: {} doesn't go into a .{ending}", format.name)),
        (Some(code), None) if look.doubt.is_some() && (look.is_mixed() || look.code.is_some_and(|c| c.0 == code)) => {
            return Err(format!("floppy: it can't be sure which disk this is: {}. -t says it, as in -t {}, and an .scp takes any disk", look.doubt.as_deref().unwrap_or_default(), if code == Code::Ibm { "720k" } else { "880k" }));
        }
        _ => return Err(format!("floppy: on this disk is {}: that is no .{ending}. An .scp takes any disk", look.says())),
    };
    let steps = match (look.pitch, source.is_drive()) {
        (Pitch::Steps(n), _) => n,
        (_, true) => wanted.kind.zip(format).map_or(1, |(kind, format)| kind.steps(format.wide)),
        _ => 1,
    };
    if let (Source::Drive { drive, .. }, Some(kind), Some(true)) = (&mut *source, wanted.kind, format.map(|f| f.dense)) {
        drive.set_dense(kind, true).await.map_err(fault)?;
    }
    line(ctx, format!("On it: {}{}", format.filter(|_| chosen.is_some()).map_or_else(|| look.says(), |f| f.name.into()), if steps == 2 { ", with two steps from track to track" } else { "" }));

    let dense = format.map_or(look.code.is_some_and(|c| c.1 > 150_000), |f| f.dense);
    let count = wanted.number('r', 1..=5)?.unwrap_or(if dense { 1 } else { 2 });
    if let Source::Drive { turns, .. } = source {
        *turns = if ending == "scp" { count.into() } else { 2 };
    }
    let reach = source.cylinders().div_ceil(steps);
    let usual = match format {
        Some(f) if is_plain => f.cylinders,
        // Copy protections are behind the last one, and nothing is lost by a look.
        _ => reach,
    };
    let (first, last) = wanted.cylinders()?.unwrap_or((0, usual.saturating_sub(1)));
    // A file that ends too early only misses the others.
    if last >= reach && (wanted.has('c') || source.is_drive()) {
        return Err(format!("floppy: there is no track {last}: the last one is {}", reach.saturating_sub(1)));
    }
    let heads: &[u8] = match (wanted.heads()?, format) {
        (Some(0), _) => &[0],
        (Some(_), _) => &[1],
        (_, Some(f)) if is_plain && f.heads == 1 => &[0],
        (_, Some(f)) if f.code == Code::Commodore => &[0],
        _ if !source.has_second_side() => &[0],
        _ => &[0, 1],
    };
    let tries = wanted.number('n', 1..=50)?.unwrap_or(TRIES);

    let mut into = match format {
        _ if ending == "scp" => Made::Flux(scp::File::default()),
        _ if ending == "g64" => Made::Cells(Vec::new()),
        Some(format) => Made::Plain { format, data: Vec::with_capacity(format.bytes()), bad: Vec::new() },
        None => return Err(format!("floppy: which disk is it? -t says so. {}", how_to("floppy"))),
    };
    // Sectors that the file has, but that nobody can read; tracks that weren't there; sectors that no such disk has.
    let (mut weak, mut gone, mut strange) = (Vec::new(), Vec::new(), 0);
    for cylinder in first..=last {
        ctx.status(format!("{} %", u32::from(cylinder - first) * 100 / u32::from(last - first + 1)));
        for &head in heads {
            pause().await;
            let said = match &mut into {
                Made::Plain { format, data, bad } => {
                    let (found, attempts) = source.sectors(ctx, format, cylinder, head, steps, tries).await?;
                    let missing = found.missing(format, cylinder);
                    strange += found.strange(format, cylinder);
                    let all = format.sectors(cylinder);
                    data.extend(found.bytes(format, cylinder));
                    let more = if attempts > 1 { format!(", {attempts} attempts") } else { String::new() };
                    let said = format!("{} of {all} sectors{more}", usize::from(all) - missing.len());
                    bad.extend(missing.into_iter().map(|number| Bad { cylinder, head, number, is_there: found.get(cylinder, number).is_some_and(|s| s.data.len() == usize::from(format.size)) }));
                    said
                }
                Made::Flux(file) => match source.track(ctx, cylinder * steps, head).await? {
                    None => {
                        gone.push((cylinder, head));
                        "not there".into()
                    }
                    Some(mut heard) => {
                        heard.turns.truncate(usize::from(count));
                        let (said, lost) = counted(&heard, format.as_ref(), (cylinder, head));
                        weak.push((cylinder, head, lost + source.marked(cylinder, head).len()));
                        file.add(cylinder, head, &heard);
                        if file.bytes > MOST_FLUX {
                            return Err(format!("floppy: that becomes too large for it. {}", if count > 1 { "-r 1 keeps one turn of each track" } else { "-c takes only some tracks" }));
                        }
                        said
                    }
                },
                Made::Cells(all) => match source.track(ctx, cylinder * steps, head).await?.and_then(|heard| g64::turn(&heard, cylinder)) {
                    Some((bits, speed)) => {
                        // What is in the file counts: one turn.
                        let heard = Reading { hz: scp::HZ, turns: Vec::from([Turn::of(&bits, scp::HZ / 5, 0)]), index: true };
                        let (said, lost) = counted(&heard, format.as_ref(), (cylinder, head));
                        weak.push((cylinder, head, lost + source.marked(cylinder, head).len()));
                        all.push((cylinder, bits, speed));
                        said
                    }
                    None => {
                        gone.push((cylinder, head));
                        "not there".into()
                    }
                },
            };
            line(ctx, format!("{cylinder:>2}.{head}  {said}"));
        }
    }

    let is_one = heads == [0] && !wanted.has('s');
    let mut left = if wanted.has('c') { Left::default() } else { left(ctx, source, steps, last, heads, is_one).await? };
    if let (Some(f), false) = (format, wanted.has('c') || wanted.has('s')) {
        // A file that ends too early.
        gone.extend((last + 1..f.cylinders).filter(|_| !is_plain).flat_map(|c| (0..f.heads).map(move |h| (c, h))));
        if !is_plain && heads == [0] && f.heads == 2 {
            gone.extend((0..=last).map(|c| (c, 1)));
            left.other = None;
        }
    }
    gone.sort_unstable();

    let mut pen = Pen::on(ctx, &to, over, piece(&to)).await;
    let (done, bad) = match into {
        Made::Flux(file) => {
            // That says where the tracks are when somebody reads the file, so it is only right for those that lie as close.
            let is_fine = steps == 1 && !format.is_some_and(|f| f.wide) && (source.is_fine() || last >= 42);
            let mut done = Ok(());
            for some in file.pieces(is_fine) {
                done = pen.add(&some).await;
                if done.is_err() {
                    break;
                }
            }
            (done, Vec::new())
        }
        Made::Cells(all) => (pen.add(&g64::write(&all)).await, Vec::new()),
        Made::Plain { format, mut data, bad } => {
            if ending == "d64" && !bad.is_empty() {
                data.extend(marks(&format, &bad));
            }
            (pen.add(&data).await, bad)
        }
    };
    let done = if done.is_ok() { pen.finish().await } else { done };
    if done.is_err() {
        pen.give_up().await;
    }
    done?;
    ctx.settle(&to).await?;
    let shown = path::shown(&to);
    let mut notes = Vec::new();
    weak.retain(|w| w.2 > 0);
    if !weak.is_empty() {
        let n = weak.iter().map(|w| w.2).sum();
        let tracks = spans(weak.iter().map(|w| (w.0, w.1)));
        notes.push(format!("{} in it can't be read: the disk is damaged there, or it is a copy protection. Tracks {tracks}", text::count(n, "sector")));
    }
    if !gone.is_empty() {
        notes.push(format!("Tracks that weren't there to be taken: {}", spans(gone.into_iter())));
    }
    if strange > 0 {
        notes.push(format!("{} that no such disk has {} on it, too, and not in the file", text::count(strange, "sector"), if strange == 1 { "is" } else { "are" }));
    }
    if !left.behind.is_empty() {
        notes.push(format!("Behind the last track that it takes are more with sectors: {}. An .scp takes them", left.behind.join(" ")));
    }
    if left.other == Some(Other::Sectors) {
        notes.push("The other side has sectors, too. An .scp of it alone is made with -s 1".into());
    }
    if source.halves() > 0 {
        notes.push(format!("{} between the others {} left out", text::count(source.halves(), "track"), if source.halves() == 1 { "is" } else { "are" }));
    }
    if !bad.is_empty() {
        line(ctx, format!("{shown} is written, but {} couldn't be read. What is there of them may be wrong, or is zeros:", text::count(bad.len(), "sector")));
        list(&bad).into_iter().flat_map(|l| fit::hanging(ctx, l, 7)).for_each(|l| line(ctx, l));
    } else if !notes.is_empty() {
        line(ctx, format!("{shown} is written, but it isn't a whole and good disk:"));
    } else {
        line(ctx, format!("{shown} is written."));
    }
    if !bad.is_empty() || !notes.is_empty() {
        ctx.code(1);
    }
    notes.into_iter().for_each(|n| line(ctx, format!("  {n}.")));
    if left.other == Some(Other::Turned) {
        line(ctx, "The other side has a disk of its own, which isn't in it. Turn the disk over and read that, too; -i does without the index hole.");
    }
    Ok(())
}

/// Tracks in few words: `5.0 7-9 12.1`.
fn spans(all: impl Iterator<Item = (u8, u8)>) -> String {
    let all: Vec<(u8, u8)> = all.collect();
    // For each cylinder which sides.
    let each: Vec<(u8, u8)> = all.chunk_by(|a, b| a.0 == b.0).map(|same| (same[0].0, same.iter().fold(0, |sides, t| sides | 1 << t.1))).collect();
    let parts = each.chunk_by(|a, b| a.0 + 1 == b.0 && a.1 == b.1).map(|row| {
        let (from, to) = (row[0].0, row[row.len() - 1].0);
        let side = match row[0].1 { 1 => ".0", 2 => ".1", _ => "" };
        if from == to { format!("{from}{side}") } else { format!("{from}{side}-{to}{side}") }
    });
    parts.collect::<Vec<_>>().join(" ")
}

impl Source {
    fn is_drive(&self) -> bool {
        matches!(self, Self::Drive { .. })
    }
}

/// What a track has, for somebody who reads along, and how many sectors of it can't be read.
fn counted(heard: &Reading, format: Option<&Format>, at: (u8, u8)) -> (String, usize) {
    match known(heard, format, at) {
        Some((_, _, all)) => {
            let good = all.0.iter().filter(|s| s.good).count();
            (format!("{} changes, {good} good sectors", heard.changes()), all.lost(format, at.0, at.1))
        }
        None => (format!("{} changes", heard.changes()), Sectors::default().lost(format, at.0, at.1)),
    }
}

/// A line for each track.
fn list(bad: &[Bad]) -> Vec<String> {
    bad.chunk_by(|a, b| (a.cylinder, a.head) == (b.cylinder, b.head)).map(|all| {
        let numbers: Vec<String> = all.iter().map(|b| b.number.to_string()).collect();
        format!("  {:>2}.{}  {}", all[0].cylinder, all[0].head, numbers.join(" "))
    }).collect()
}

/// What stands behind a .d64 for each sector: 1 for a good one, 5 for one with a wrong sum, 2 for none.
fn marks(format: &Format, bad: &[Bad]) -> Vec<u8> {
    let mut all = alloc::vec![1; format.bytes() / usize::from(format.size)];
    for b in bad {
        let at = format.place(b.cylinder, b.head).start / usize::from(format.size) + usize::from(b.number - format.first());
        if let Some(mark) = all.get_mut(at) {
            *mark = if b.is_there { 5 } else { 2 };
        }
    }
    all
}

/// What has to be right before anybody is asked. What the disk in it says, and how fast it turns.
async fn is_ready(wanted: &Wanted, drive: &mut Unit, kind: Kind, dense: bool) -> Res<()> {
    drive.set_dense(kind, dense).await.map_err(fault)?;
    drive.seek(0).await.map_err(fault)?;
    let rpm = drive.rpm().await.map_err(fault)?;
    if !kind.is_speed(rpm) {
        return Err(format!("floppy: drive {} makes {}: that isn't right for {}. Nothing was changed", wanted.place.word(), turns(rpm), kind.name()));
    }
    if drive.is_protected().await.map_err(fault)? {
        return Err(format!("{}. Nothing was changed", fault(Fault::Protected)));
    }
    Ok(())
}

fn only_a_person(ctx: &Ctx, verb: &str) -> Res<()> {
    if ctx.sure { Err(format!("floppy: only a person can {verb} a disk, not a script")) } else { Ok(()) }
}

/// A track that is to be on the disk.
struct Laid {
    /// None: nothing is to be there.
    turn: Option<Turn>,
    /// Its sectors, as far as anybody knows them.
    code: Option<(Code, u32)>,
    good: Sectors,
    /// So many more should be there, or are damaged.
    lost: usize,
}

impl Laid {
    /// Of the turns that a file has of it the one with the most good sectors: only that is written.
    fn of(heard: Option<Reading>, format: Option<&Format>, at: (u8, u8)) -> Self {
        let lost = Sectors::default().lost(format, at.0, at.1);
        let Some(heard) = heard.filter(|h| h.changes() >= SOME) else { return Self { turn: None, code: None, good: Sectors::default(), lost } };
        let mut best = Self { turn: heard.turns.first().cloned(), code: None, good: Sectors::default(), lost };
        for turn in heard.turns {
            let one = Reading { hz: heard.hz, turns: Vec::from([turn]), index: true };
            let Some((code, cells, mut good)) = known(&one, format, at) else { continue };
            let lost = good.lost(format, at.0, at.1);
            good.0.retain(|s| s.good);
            if best.code.is_none() || (lost, best.good.0.len()) < (best.lost, good.0.len()) {
                let by = seam(&one, code, cells);
                let turn = one.turns.into_iter().next().map(|turn| by.map_or_else(|| turn.clone(), |by| turn.turned(by)));
                best = Self { turn, code: Some((code, cells)), good, lost };
            }
            if best.lost == 0 {
                break;
            }
        }
        best
    }

    /// Whether what was read back is the same. `None`: nobody can say.
    fn is_in(&self, heard: &Reading) -> Option<bool> {
        let (code, cells) = self.code.filter(|_| !self.good.0.is_empty())?;
        let mut found = Sectors::default();
        for firm in [false, true] {
            found.add(code, heard, cells, firm);
            if self.good.0.iter().all(|s| found.0.iter().any(|f| f.good && (f.cylinder, f.head, f.number) == (s.cylinder, s.head, s.number) && f.data == s.data)) {
                return Some(true);
            }
        }
        Some(false)
    }
}

async fn write(ctx: &Room, wanted: &Wanted, typed: &str) -> Res<()> {
    only_a_person(ctx, "write")?;
    let kind = wanted.kind()?;
    let mut source = Source::file(ctx, typed, None).await?;
    let name = String::from(path::name(typed));
    source.check(ctx).await?;
    let what = look(ctx, &mut source).await?;
    let first = Laid::of(source.track(ctx, 0, 0).await?, None, (0, 0));

    let format = match &source {
        Source::Plain { format, .. } => Some(*format),
        _ => what.format,
    };
    if let Some(why) = format.and_then(|f| kind.refuses(&f)) {
        return Err(format!("floppy: {name} is {}: {why}", format.map_or("", |f| f.name)));
    }
    let all = source.cylinders();
    // In a file with each step of a drive for 96 tracks in an inch every other one is a track.
    let apart = if what.pitch == Pitch::Steps(2) { 2 } else { 1 };
    let count = all.div_ceil(apart);
    let wide = match format {
        Some(f) => f.wide,
        None => kind != Kind::Small && count <= 42 && !(apart == 1 && source.is_fine()),
    };
    let steps = kind.steps(wide);
    let dense = format.map_or_else(|| first.turn.as_ref().is_some_and(|t| t.gaps.len() > DENSE), |f| f.dense);
    if kind == Kind::Wide && (dense || !wide) {
        return Err(format!("floppy: {name} has more on it than this drive can write"));
    }
    // A file that ends too early: what such a disk has behind that is empty then, and not what was there before.
    let count = count.max(format.map_or(0, |f| f.cylinders));
    let (from, to) = wanted.cylinders()?.unwrap_or((0, count.saturating_sub(1)));
    if to >= count || u16::from(to) * u16::from(steps) >= kind.cylinders().1.into() {
        return Err(format!("floppy: there is no track {to} in {name}, or for this drive"));
    }
    let heads: &[u8] = match (wanted.heads()?, source.has_second_side() || format.is_some_and(|f| f.heads == 2)) {
        (Some(1), false) => return Err(format!("floppy: {name} has only one side")),
        (Some(0), _) | (None, false) => &[0],
        (Some(_), _) => &[1],
        (None, true) => &[0, 1],
    };

    let gone: Vec<(u8, u8)> = (from..=to).flat_map(|c| heads.iter().map(move |h| (c, *h))).filter(|(c, h)| !source.has(c * apart, *h)).collect();

    let mut target = Source::of(open(ctx, wanted.place).await?, wanted.kind);
    let now = {
        let Source::Drive { drive, .. } = &mut target else { return Ok(()) };
        is_ready(wanted, drive, kind, dense).await?;
        look(ctx, &mut target).await?
    };
    let Source::Drive { mut drive, .. } = target else { return Ok(()) };
    if let Some(why) = now.denies(kind) {
        let _ = drive.rest().await;
        return Err(format!("floppy: drive {} is set to {}, but {why}. Nothing was changed", wanted.place.word(), kind.word()));
    }
    let sides = match heads { [0] => "side 0 only", [_] => "side 1 only", _ => "both sides" };
    line(ctx, format!("{name}: {}, {} tracks, {sides}", what.says(), to - from + 1));
    if kind != Kind::Small && now.pitch == Pitch::Unknown {
        line(ctx, format!("The disk doesn't tell whether drive {} is what you said: be sure that it really is for {}.", wanted.place.word(), if kind == Kind::Fine { "1.2 MB" } else { "360 KB" }));
    }
    if steps == 2 {
        line(ctx, "This drive writes narrow tracks. A drive with 40 tracks reads them best from a disk that was never written before.");
    }
    if !gone.is_empty() {
        line(ctx, format!("These tracks aren't in {name}, and will be empty on the disk: {}.", spans(gone.iter().copied())));
    }
    if source.halves() > 0 {
        line(ctx, format!("{} between the others in {name} won't be written.", text::count(source.halves(), "track")));
    }
    // It is cut if it is too long: what counts has to be in front of that.
    let missing = if gone.is_empty() { String::new() } else { format!(" {} {} missing in it.", text::count(gone.len(), "track"), if gone.len() == 1 { "is" } else { "are" }) };
    let question = format!("Write {} to drive {}, {}?{missing} On the disk now: {}. {} WILL BE LOST, for good.", fit::middle(&name, 40), wanted.place.word(), kind.word(), now.says(), part(wanted, (from, to), heads));
    // What was said before it comes in front of it.
    pause().await;
    if ctx.ask(question, WRITE).await != 1 {
        let _ = drive.rest().await;
        return Ok(());
    }
    // Everything was switched off in the meantime, and nobody knows what was done to it.
    drive.wake().await.map_err(fault)?;
    is_ready(wanted, &mut drive, kind, dense).await?;

    let (mut bad, mut row, mut unsure, mut holes, mut good) = (Vec::<String>::new(), 0, 0, 0, 0);
    let reach = kind.cylinders().1;
    let mut begun = None;
    let done: Res<()> = async {
        for cylinder in from..=to {
            ctx.status(format!("{} %", u32::from(cylinder - from) * 100 / u32::from(to - from + 1)));
            for &head in heads {
                pause().await;
                let laid = Laid::of(source.track(ctx, cylinder * apart, head).await?, format.as_ref(), (cylinder, head));
                let is_gone = gone.contains(&(cylinder, head));
                if !is_gone {
                    holes += laid.lost + source.marked(cylinder, head).len();
                }
                good += laid.good.0.len();
                let at = cylinder * steps;
                if steps == 2 && at + 1 < reach {
                    // What another drive has left there would be heard, too.
                    drive.go(at + 1, head).await.map_err(fault)?;
                    drive.erase().await.map_err(fault)?;
                }
                drive.go(at, head).await.map_err(fault)?;
                let Some(turn) = &laid.turn else {
                    drive.erase().await.map_err(fault)?;
                    line(ctx, format!("{cylinder:>2}.{head}  erased: {}", if is_gone { "the file doesn't have it" } else { "nothing is there in the file" }));
                    continue;
                };
                let Some(ticks) = drive.turn else { return Err(fault(Fault::NoIndex)) };
                let turn = turn.scaled(ticks.into(), turn.ticks.max(1).into());
                let done = drive.write(&turn, |heard| laid.is_in(heard)).await.map_err(fault)?;
                let again = |n| if n > 1 { format!(", {n} attempts") } else { String::new() };
                line(ctx, format!("{cylinder:>2}.{head}  {}", match done {
                    Written::Good(n) => format!("{} sectors written and read back{}", laid.good.0.len(), again(n)),
                    Written::Counted(n) => format!("written; no sectors that it knows, as many changes as there should be{}", again(n)),
                    Written::Bad => "can't be written: what is read back is something else".into(),
                }));
                unsure += u32::from(matches!(done, Written::Counted(_)));
                if done == Written::Bad {
                    bad.push(format!("{cylinder}.{head}"));
                    row += 1;
                    if row == MOST_BAD {
                        return Err(format!("floppy: {MOST_BAD} tracks one after the other can't be written, so it has ended: the disk is worn or of another kind, or the head is dirty"));
                    }
                } else {
                    row = 0;
                    if begun.is_none() && matches!(done, Written::Good(_)) {
                        begun = Some((at, head, laid));
                    }
                }
            }
        }
        // Else tracks of the old disk were left behind the new one.
        if !wanted.has('c') && !wanted.has('s') {
            for at in (to + 1) * steps..reach {
                for &head in heads {
                    drive.go(at, head).await.map_err(fault)?;
                    drive.erase().await.map_err(fault)?;
                }
            }
        }
        // Whoever has lost steps on the way has written over this one.
        if let Some((at, head, laid)) = begun {
            drive.seek(0).await.map_err(fault)?;
            drive.go(at, head).await.map_err(fault)?;
            if laid.is_in(&drive.hear(2, 0).await.map_err(fault)?) == Some(false) {
                return Err(format!("floppy: track {}.{head} was good, and now it isn't: the head has lost its way", at / steps));
            }
        }
        Ok(())
    }.await;
    let _ = drive.rest().await;
    done.map_err(|why| format!("{why}. The disk in drive {} isn't good now", wanted.place.word()))?;
    if !bad.is_empty() {
        return Err(format!("floppy: the disk is not good: {} can't be written", bad.join(" ")));
    }
    if holes > 0 {
        line(ctx, format!("{} {} missing or damaged in {name} already, and so on the disk, too.", text::count(holes, "sector"), if holes == 1 { "is" } else { "are" }));
    }
    if !gone.is_empty() {
        line(ctx, format!("{} {} missing in {name}, and empty on the disk: {}.", text::count(gone.len(), "track"), if gone.len() == 1 { "is" } else { "are" }, spans(gone.iter().copied())));
    }
    if source.halves() > 0 {
        line(ctx, format!("{} between the others in {name} {} not on it.", text::count(source.halves(), "track"), if source.halves() == 1 { "is" } else { "are" }));
    }
    let is_whole = holes == 0 && gone.is_empty() && source.halves() == 0;
    if !is_whole {
        ctx.code(1);
    }
    let what = if wanted.has('c') || wanted.has('s') { format!("What you chose of {name}") } else { name };
    line(ctx, match unsure {
        0 if good == 0 => format!("{what} is on the disk, but there is no sector in it."),
        0 if is_whole => format!("{what} is on the disk, and every sector was read back."),
        0 => format!("{what} is on the disk, and all others were read back."),
        n => format!("{what} is on the disk. Of {} nobody can say whether they are good.", text::count(n as usize, "track")),
    });
    Ok(())
}

/// What is lost.
fn part(wanted: &Wanted, (from, to): (u8, u8), heads: &[u8]) -> String {
    let side = match heads { [0] => " OF SIDE 0", [_] => " OF SIDE 1", _ => "" };
    match (wanted.has('c'), side) {
        (false, "") => "ALL OF IT".into(),
        (false, side) => format!("ALL{side}"),
        (true, side) if from == to => format!("TRACK {from}{side}"),
        (true, side) => format!("TRACKS {from} TO {to}{side}"),
    }
}

async fn erase(ctx: &Room, wanted: &Wanted) -> Res<()> {
    only_a_person(ctx, "erase")?;
    let kind = wanted.kind()?;
    // Some disks have more tracks than usual.
    let (from, to) = wanted.cylinders()?.unwrap_or((0, kind.cylinders().1 - 1));
    if to >= kind.cylinders().1 {
        return Err(format!("floppy: this drive goes to track {}", kind.cylinders().1 - 1));
    }
    let heads: &[u8] = match wanted.heads()? {
        Some(0) => &[0],
        Some(_) => &[1],
        None => &[0, 1],
    };
    let mut target = Source::of(open(ctx, wanted.place).await?, wanted.kind);
    if let Source::Drive { drive, .. } = &mut target {
        is_ready(wanted, drive, kind, false).await?;
    }
    let now = look(ctx, &mut target).await?;
    let Source::Drive { mut drive, .. } = target else { return Ok(()) };
    let dense = now.format.is_some_and(|f| f.dense);
    let question = format!("Erase the disk in drive {}, {}? On it now: {}. {} WILL BE LOST, for good.", wanted.place.word(), kind.word(), now.says(), part(wanted, (from, to), heads));
    // What was said before it comes in front of it.
    pause().await;
    if ctx.ask(question, ERASE).await != 1 {
        let _ = drive.rest().await;
        return Ok(());
    }
    drive.wake().await.map_err(fault)?;
    is_ready(wanted, &mut drive, kind, dense).await?;
    let mut still = Vec::new();
    let done: Result<(), Fault> = async {
        for cylinder in from..=to {
            ctx.status(format!("{} %", u32::from(cylinder - from) * 100 / u32::from(to - from + 1)));
            for &head in heads {
                drive.go(cylinder, head).await?;
                pause().await;
                drive.erase().await?;
                // Without changes there is none, and noise has no sectors.
                if recognise(&drive.hear(1, 0).await?).is_some() {
                    still.push((cylinder, head));
                    if still.len() == MOST_BAD as usize && usize::from(cylinder - from) < MOST_BAD as usize {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }.await;
    let _ = drive.rest().await;
    done.map_err(|why| format!("{}. Only a part of the disk is erased", fault(why)))?;
    if !still.is_empty() {
        return Err(format!("floppy: the disk isn't erased: there are still sectors on {}", spans(still.into_iter())));
    }
    line(ctx, match (wanted.has('c'), heads) {
        (false, [0, 1]) => "The disk is erased. It has no sectors now: a computer has to format it, or floppy write does.".into(),
        (false, heads) => format!("Side {} is erased. The other one is as it was.", heads[0]),
        (true, heads) => format!("Erased: {}. All else is as it was.", spans((from..=to).flat_map(|c| heads.iter().map(move |h| (c, *h))))),
    });
    Ok(())
}
