//! The C64, a PAL one with a 6581, with the core of badline. Disks run in a true 1541.

mod disk;
mod files;
mod values;

use alloc::{boxed::Box, vec, format, string::{String, ToString}, sync::Arc, vec::Vec};

use badline_core::c64::cart::Cartridge;
use badline_core::c64::input::{self as matrix, RSHIFT, key_by_name};
use badline_core::c64::modem::Interface;
use badline_core::c64::{C64 as Core, Roms as CoreRoms, palette};
use badline_core::drive::{DosRom, MechConfig};
use badline_core::media::{Disk, FluxTrack, crt::Crt, d64};

use crate::drives::{Doings, kinds};
use crate::state::{self, Reader};
use crate::{Crew, Error, Game as Files, Input, Inside, Machine, Modem, Pad, Progress, Roms, System, Video, has_ending, sum};

/// In `System::C64.options()`: where the modem is, if there is one.
const MODEM: usize = 2;
const MODEMS: [Option<Interface>; 3] = [None, Some(Interface::Userport), Some(Interface::SwiftLinkDe)];

/// Pictures until BASIC must have said READY, and until a program must have been loaded: 10 s and 10 min.
const READY_LIMIT: u32 = 500;
const LOAD_LIMIT: u32 = 30_000;
/// Cycles from one look at the head of the drive to the next, about 1 ms.
const LOOK: u32 = 1024;
/// Pictures with the processor outside of the ROMs, after which a program has started itself while loading.
const TAKEN_OVER: u32 = 50;

/// Then the length of the changes on disk and these: they can be read without the core, whose part another version of it may not
/// understand.
const STATE: &[u8; 4] = b"LBS2";
#[derive(Clone)]
enum Game {
    Disks(Disks),
    Program(Arc<[u8]>),
    Cartridge,
}

/// The disks of a game. Tracks are shared between all copies of a disk until one is written.
#[derive(Clone)]
struct Disks {
    /// As in the files, with the sums of these.
    images: Arc<[(Disk, u64)]>,
    /// The one in the drive.
    inside: usize,
    /// The others as the game left them. `None`: as in the image, or in the drive.
    away: Vec<Option<Disk>>,
}

/// The way to a running game: what a person would do at the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Ready,
    Loading,
    Run,
    Over,
}

impl Stage {
    /// From a state.
    fn of(byte: u8) -> Self {
        match byte {
            0 => Stage::Ready,
            1 => Stage::Loading,
            2 => Stage::Run,
            _ => Stage::Over,
        }
    }

    /// `failed`: why it didn't start, or nothing.
    fn progress(self, failed: String) -> Progress {
        match self {
            _ if !failed.is_empty() => Progress::Failed(failed),
            Stage::Over => Progress::Running,
            _ => Progress::Starting,
        }
    }
}

#[derive(Clone)]
pub struct C64 {
    core: Core,
    game: Game,
    /// Sum of the game's file.
    id: u64,
    stage: Stage,
    /// Pictures in this stage, and how many of the last ones in a row had the processor outside of the ROMs.
    waited: u32,
    outside: u32,
    /// Still to be typed.
    typing: Vec<u8>,
    progress: Progress,
    /// A state was loaded: nobody knows what the disk in it has.
    loaded: bool,
    rate: u32,
    colours: [u32; 16],
    seen: files::Seen,
    head: Head,
    marked: Option<Marked>,
    modem: Option<Interface>,
}

/// What was written to the disks when the last mark was made, and the tracks of the one in the drive then: as long as they are the same nobody
/// has to look for it again, nor make them of it.
#[derive(Clone)]
struct Marked {
    tracks: Vec<FluxTrack>,
    changes: Vec<u8>,
}

fn are_same(a: &[FluxTrack], b: &[FluxTrack]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(&a.flux, &b.flux) && a.cells == b.cells)
}

/// What was seen of the drive's head, for its noise only.
#[derive(Clone, Default)]
struct Head {
    /// In half tracks, and which coil pulls it.
    place: u8,
    coil: u8,
    /// In this picture: when, and whether it hit the stop.
    moves: Vec<(u32, bool)>,
}

impl Head {
    fn look(&mut self, core: &Core, at: u32) {
        let Some(drive) = core.drive(8) else { return };
        let (place, coil) = (drive.bus.mech.half_track, drive.bus.via2.pb_out() & 3);
        if place != self.place {
            (0..place.abs_diff(self.place)).for_each(|_| self.moves.push((at, false)));
        } else if place == 0 && coil == 0 && self.coil == 1 {
            // Driven on outwards at the stop: with every fourth coil it is thrown against it.
            self.moves.push((at, true));
        }
        (self.place, self.coil) = (place, coil);
    }
}

impl C64 {
    pub fn load(files: &Files, roms: &Roms, changes: Option<&[u8]>) -> Result<C64, Error> {
        let (name, data) = (files.name, files.data());
        // The caller has checked that they are there.
        let rom = |i: usize| roms.get(&System::C64.roms()[i]).unwrap_or_default();
        let mut core = Core::new(CoreRoms::new(rom(0), rom(1), rom(2)).map_err(Error::Game)?);
        let id = sum(data);
        let mut stage = Stage::Ready;
        let game = if has_ending(name, "crt") {
            let cartridge = Crt::parse(data).and_then(|c| Cartridge::from_crt(&c)).map_err(Error::Game)?;
            core.bus.set_cartridge(Some(cartridge));
            stage = Stage::Over;
            Game::Cartridge
        } else if has_ending(name, "d64") {
            let images = files.disks.iter().map(|data| Ok((Disk::from_image(data).map_err(Error::Game)?, sum(data)))).collect::<Result<Arc<_>, Error>>()?;
            let mut disks = Disks { away: vec![None; images.len()], images, inside: files.first };
            if let Some(changes) = changes {
                disk::apply_all(&mut disks, changes).ok_or(Error::Changes)?;
                // It starts from the beginning.
                disks.inside = files.first;
            }
            let disk = disks.take(files.first);
            core.set_drive(8, Some(DosRom::new(rom(3)).map_err(Error::Game)?));
            core.set_drive_config(8, MechConfig::ideal());
            core.attach_disk(8, Some(disk));
            Game::Disks(disks)
        } else {
            if data.len() < 3 || data.len() - 2 + u16::from_le_bytes([data[0], data[1]]) as usize > 0x1_0000 {
                return Err(Error::Game("not a program".to_string()));
            }
            Game::Program(data.into())
        };
        let modem = MODEMS[files.option(System::C64, MODEM)];
        plug(&mut core, modem);
        Ok(C64 {
            core,
            game,
            id,
            stage,
            waited: 0,
            outside: 0,
            typing: Vec::new(),
            progress: if stage == Stage::Over { Progress::Running } else { Progress::Starting },
            loaded: false,
            rate: 0,
            colours: palette::colodore(Default::default()).map(|[r, g, b]| u32::from_be_bytes([0, r, g, b])),
            seen: Default::default(),
            head: Head::default(),
            marked: None,
            modem,
        })
    }

    fn enter(&mut self, stage: Stage, typing: String) {
        (self.stage, self.typing, self.waited, self.outside) = (stage, typing.into_bytes(), 0, 0);
    }

    /// One look per picture; `Err`: why it doesn't go on.
    fn start(&mut self) -> Result<(), String> {
        if !self.typing.is_empty() {
            let typed = self.core.queue_keys(&self.typing);
            self.typing.drain(..typed);
            return Ok(());
        }
        self.waited += 1;
        match self.stage {
            Stage::Ready if self.waiting() => match &self.game {
                Game::Program(prg) => {
                    let (start, _) = self.core.load_prg(prg)?;
                    self.enter(Stage::Run, if start == 0x0801 { "RUN\r".to_string() } else { format!("SYS{start}\r") });
                }
                _ => self.enter(Stage::Loading, format!("{LOAD}\r")),
            },
            Stage::Ready if self.waited > READY_LIMIT => return Err("BASIC doesn't start".to_string()),
            Stage::Loading => {
                let pc = self.core.cpu.pc;
                self.outside = if pc < 0xa000 || (0xc000..0xd000).contains(&pc) { self.outside + 1 } else { 0 };
                if self.outside >= TAKEN_OVER {
                    self.enter(Stage::Over, String::new());
                } else if self.waiting() {
                    let screen = self.core.screen_text();
                    let after = screen.iter().rposition(|l| l.starts_with(LOAD)).map_or(&[][..], |i| &screen[i + 1..]);
                    if after.iter().any(|l| l.starts_with("READY.")) {
                        if let Some(error) = after.iter().find(|l| l.starts_with('?')) {
                            return Err(error.clone());
                        }
                        self.enter(Stage::Run, "RUN\r".to_string());
                    }
                }
                if self.waited > LOAD_LIMIT {
                    return Err("loading doesn't end".to_string());
                }
            }
            Stage::Run => self.enter(Stage::Over, String::new()),
            _ => {}
        }
        Ok(())
    }

    /// BASIC has said something and waits for a key.
    fn waiting(&self) -> bool {
        self.core.bus.ram[0xc6] == 0 && self.core.screen_contains("READY.")
    }

    fn hold(&mut self, input: &Input) {
        let to = &mut self.core.bus.input;
        to.release_all();
        to.restore = input.keys.has(RESTORE);
        for usage in 0..=u8::MAX {
            if input.keys.has(usage)
                && let Some((name, shifted)) = key(usage)
                && let Some(key) = key_by_name(name)
            {
                to.set_key(key, true);
                if shifted {
                    to.set_key(RSHIFT, true);
                }
            }
        }
        // Most games for one player want port 2.
        [to.joy2, to.joy1] = input.pads.map(|pad| {
            let lines = [
                (Pad::UP, matrix::JOY_UP),
                (Pad::DOWN, matrix::JOY_DOWN),
                (Pad::LEFT, matrix::JOY_LEFT),
                (Pad::RIGHT, matrix::JOY_RIGHT),
                (Pad::FIRE, matrix::JOY_FIRE),
            ];
            lines.iter().filter(|(b, _)| pad.has(*b)).fold(0, |lines, (_, line)| lines | line)
        });
    }
}

impl Disks {
    /// Out of the box, for the drive.
    fn take(&mut self, disk: usize) -> Disk {
        self.away[disk].take().unwrap_or_else(|| self.images[disk].0.clone())
    }
}

/// Whether its numbers can be those of a machine: the beam within the picture, and the sound at most a second behind. It would
/// compute all that is missing in one go.
fn goes_on(core: &Core) -> bool {
    let (vic, now) = (&core.bus.vic, core.cpu.cycles);
    let t = vic.timing();
    let sids = core.bus.extra_sids.iter().map(|x| &x.sid).chain([&core.bus.sid]);
    (1..=t.cycles).contains(&vic.cycle) && vic.line < t.lines && now < 1 << 40 && sids.into_iter().all(|s| now.saturating_sub(s.time) < 1_000_000)
}

/// The modem that was chosen, whatever a state had. A cartridge in its place wins.
fn plug(core: &mut Core, modem: Option<Interface>) {
    if core.modem().map(|m| m.iface) != modem {
        core.set_modem(modem);
    }
    core.with_modem(&mut |modem, _| modem.set_line(0, true));
}

/// Puts back what was taken out of the disk in the drive.
fn put_tracks(core: &mut Core, tracks: Vec<FluxTrack>) {
    if let Some(disk) = core.disk_mut(8) {
        disk.tracks = tracks;
    }
    // In the middle of writing the drive has just looked for its place on the empty track.
    if let Some(drive) = core.bus.iec.drives[0].as_deref_mut() {
        drive.bus.mech.reseek();
    }
}

/// See [`crate::blank_disk`]. The usual 35 tracks.
pub fn blank_disk(name: Option<&str>) -> Option<Vec<u8>> {
    let Some(name) = name else { return Some(vec![0; 683 * 256]) };
    let name: String = name.chars().filter(|c| *c == ' ' || c.is_ascii_graphic()).take(16).collect();
    d64::build(&name, b"00", &[]).ok()
}

/// The changes on disk in a state, also in one whose machine can't be loaded any more.
pub fn changes_in(state: &[u8]) -> Option<&[u8]> {
    let (size, rest) = state::peek(state, STATE)?.split_first_chunk::<4>()?;
    rest.get(..u32::from_le_bytes(*size) as usize).filter(|c| !c.is_empty())
}

const LOAD: &str = "LOAD\"*\",8,1";

impl C64 {
    /// From this line on as many as `out` takes.
    fn lines(&self, first: usize, out: &mut [u32]) {
        let vic = &self.core.bus.vic;
        let t = vic.timing();
        // It looks for this column from the left, which takes longer than a line.
        let left = t.column_of_x(t.visible_x);
        let rows = vic.last_frame[(t.visible_y + first) * t.fb_width..].chunks_exact(t.fb_width);
        for (out, row) in out.as_chunks_mut::<384>().0.iter_mut().zip(rows) {
            for (out, colour) in out.iter_mut().zip(&row[left..][..384]) {
                *out = self.colours[*colour as usize & 15];
            }
        }
    }
}

impl Machine for C64 {
    fn video(&self) -> Video {
        let t = self.core.bus.vic.timing();
        Video { width: 384, height: 272, clock: self.core.clock_hz(), ticks: t.cycles as u32 * t.lines as u32 }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        if self.stage != Stage::Over {
            self.progress = match self.start() {
                Ok(()) if self.stage != Stage::Over => Progress::Starting,
                Ok(()) => Progress::Running,
                Err(why) => {
                    self.enter(Stage::Over, String::new());
                    Progress::Failed(why)
                }
            };
        }
        // A key held too early would get between the letters typed.
        let nothing = Input::default();
        self.hold(if self.stage == Stage::Over { input } else { &nothing });
        let (frame, begin) = (self.core.bus.vic.frame, self.core.cpu.cycles);
        self.head.moves.clear();
        while self.core.bus.vic.frame == frame {
            for _ in 0..LOOK {
                self.core.tick();
                if self.core.bus.vic.frame != frame {
                    self.core.sync_drives();
                    break;
                }
            }
            // The drive is only as far as somebody has asked it, but whoever waits for it asks all the time.
            self.head.look(&self.core, (self.core.cpu.cycles - begin) as u32);
        }
        if self.rate == 0 && self.stage != Stage::Over {
            // The caller runs fast without sound. The SID is only computed when somebody asks for it, and then all that was left
            // out: seconds of it would hold up the first picture of the game.
            let now = self.core.cpu.cycles;
            self.core.bus.sid.clock_to(now);
        }
        if self.rate > 0 {
            let (middle, side) = self.core.take_audio_stereo();
            let sample = |v: f32| (v * 32767.0) as i16;
            sound.extend(middle.iter().enumerate().map(|(i, m)| {
                let s = side.get(i).copied().unwrap_or(0.0);
                [sample(m + s), sample(m - s)]
            }));
        }
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        self.lines(y, &mut out[..384]);
    }

    fn whole(&self, out: &mut [u32], _: &dyn Crew) {
        self.lines(0, out);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
        // Also the same rate again would click.
        if self.core.audio_rate() != rate {
            self.core.set_audio_rate(rate);
        }
    }

    fn progress(&self) -> &Progress {
        &self.progress
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, self.id);
        // The tracks are 3.5 MB that don't pack, and nearly all of them are those of the image.
        let mut tracks = Vec::new();
        let mut changes = Vec::new();
        if let Game::Disks(disks) = &self.game
            && let Some(disk) = self.core.disk_mut(8)
        {
            changes = disk::all_changes(disks, disk);
            let empty = vec![FluxTrack::default(); disk.tracks.len()];
            tracks = core::mem::replace(&mut disk.tracks, empty);
        }
        out.extend((changes.len() as u32).to_le_bytes());
        out.extend(changes);
        out.push(self.stage as u8);
        out.extend(self.waited.to_le_bytes());
        out.extend(self.outside.to_le_bytes());
        let failed = if let Progress::Failed(why) = &self.progress { why.as_bytes() } else { &[] };
        for text in [&self.typing[..], failed] {
            let text = &text[..text.len().min(255)];
            out.push(text.len() as u8);
            out.extend(text);
        }
        out.extend(self.core.save_state());
        put_tracks(&mut self.core, tracks);
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut rest = Reader(state::open(state, STATE, self.id)?);
        let size = rest.number()?;
        let changes = rest.take(size as usize)?;
        let stage = Stage::of(rest.byte()?);
        let (waited, outside) = (rest.number()?, rest.number()?);
        let mut text = || {
            let n = rest.byte()?;
            rest.take(n.into())
        };
        let (typing, failed) = (text()?.to_vec(), String::from_utf8_lossy(text()?).into_owned());
        // Only now, so that a bad state changes nothing.
        let mut core = Core::from_state(rest.0).ok().filter(goes_on).ok_or(Error::State)?;
        if let Game::Disks(now) = &mut self.game {
            let mut disks = Disks { images: now.images.clone(), inside: now.inside, away: vec![None; now.images.len()] };
            disk::apply_all(&mut disks, changes).ok_or(Error::State)?;
            put_tracks(&mut core, disks.take(disks.inside).tracks);
            *now = disks;
        }
        plug(&mut core, self.modem);
        self.core = core;
        (self.stage, self.waited, self.outside, self.typing, self.loaded, self.marked) = (stage, waited, outside, typing, true, None);
        self.progress = stage.progress(failed);
        self.set_sound_rate(self.rate);
        Ok(())
    }

    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        // Outside of the core, as in a state.
        let mut tracks = Vec::new();
        if let Game::Disks(disks) = &self.game
            && let Some(disk) = self.core.disk_mut(8)
        {
            if self.marked.as_ref().is_none_or(|m| !are_same(&m.tracks, &disk.tracks)) {
                self.marked = Some(Marked { changes: disk::all_changes(disks, disk), tracks: disk.tracks.clone() });
            }
            let empty = vec![FluxTrack::default(); disk.tracks.len()];
            tracks = core::mem::replace(&mut disk.tracks, empty);
        }
        let changes = self.marked.as_ref().map_or(&[][..], |m| &m.changes);
        let failed = if let Progress::Failed(why) = &self.progress { why.as_bytes() } else { &[] };
        // Where the head is is only for its noise: gone back it hasn't moved.
        out.extend([self.stage as u8, self.head.place, self.head.coil]);
        out.extend([self.waited, self.outside].iter().flat_map(|n| n.to_le_bytes()));
        // What grows is at the end: the rest stays where it is.
        let head = out.len();
        out.extend([0; 4]);
        *out = self.core.save_plain(core::mem::take(out));
        put_tracks(&mut self.core, tracks);
        let size = (out.len() - head - 4) as u32;
        out[head..head + 4].copy_from_slice(&size.to_le_bytes());
        for part in [&self.typing[..], failed, changes] {
            out.extend((part.len() as u32).to_le_bytes());
            out.extend(part);
        }
        true
    }

    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        let mut rest = Reader(mark);
        let (stage, place, coil) = (Stage::of(rest.byte()?), rest.byte()?, rest.byte()?);
        let (waited, outside) = (rest.number()?, rest.number()?);
        let mut part = || {
            let n = rest.number()?;
            rest.take(n as usize)
        };
        let (plain, typing, failed, changes) = (part()?, part()?.to_vec(), String::from_utf8_lossy(part()?).into_owned(), part()?);
        let mut tracks = None;
        if let Game::Disks(now) = &mut self.game {
            let disk = self.core.disk_mut(8).filter(|d| self.marked.as_ref().is_some_and(|m| m.changes == changes && are_same(&m.tracks, &d.tracks)));
            tracks = Some(match disk {
                Some(disk) => core::mem::take(&mut disk.tracks),
                None => {
                    (self.marked, self.loaded) = (None, true);
                    let mut disks = Disks { images: now.images.clone(), inside: now.inside, away: vec![None; now.images.len()] };
                    disk::apply_all(&mut disks, changes).ok_or(Error::State)?;
                    let tracks = disks.take(disks.inside).tracks;
                    *now = disks;
                    tracks
                }
            });
        }
        self.core.back_to_plain(plain).map_err(|_| Error::State)?;
        plug(&mut self.core, self.modem);
        if let Some(tracks) = tracks {
            put_tracks(&mut self.core, tracks);
        }
        self.head = Head { place, coil, moves: Vec::new() };
        (self.stage, self.waited, self.outside, self.typing) = (stage, waited, outside, typing);
        self.progress = stage.progress(failed);
        self.rate = self.core.audio_rate();
        Ok(())
    }

    fn has_disk(&self) -> bool {
        matches!(self.game, Game::Disks(_))
    }

    fn drives(&self) -> usize {
        matches!(self.game, Game::Disks(_)) as usize
    }

    fn disk(&self, drive: usize) -> Option<usize> {
        if let Game::Disks(disks) = &self.game { (drive == 0).then_some(disks.inside) } else { None }
    }

    fn insert(&mut self, drive: usize, disk: Option<usize>) -> bool {
        let Game::Disks(disks) = &mut self.game else { return false };
        let Some(disk) = disk.filter(|d| drive == 0 && *d < disks.images.len()) else { return false };
        let Some(before) = self.core.disk_mut(8) else { return false };
        // The next look only sees what is written to the new one.
        self.loaded |= before.dirty;
        disks.away[disks.inside] = Some(before.clone());
        let next = disks.take(disk);
        disks.inside = disk;
        self.core.insert_disk(8, Some(next));
        (self.seen, self.marked) = (Default::default(), None);
        true
    }

    fn drives_did(&mut self, doings: &mut Doings) {
        let Some(drive) = self.core.drive(8) else { return };
        let doing = doings.drive(0, &kinds::C1541, drive.bus.via2.pb_out() & 4 != 0, drive.bus.mech.half_track.into());
        self.head.moves.iter().for_each(|(at, stop)| if *stop { doing.bump(*at) } else { doing.step(*at) });
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn with_modem(&mut self, f: &mut dyn FnMut(&mut Modem, u64)) {
        self.core.with_modem(f);
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        let Game::Disks(disks) = &self.game else { return None };
        if !self.loaded && !self.core.drive(8).is_some_and(|d| d.bus.mech.modified() || d.bus.mech.changing()) {
            return None;
        }
        let disk = self.core.disk_mut(8)?;
        disk.dirty = false;
        // Whoever goes back from here to a disk of before has another one than was kept now.
        (self.loaded, self.marked) = (false, None);
        Some(disk::all_changes(disks, disk))
    }
}

/// Page up: pulls a line of its own, not one of the matrix.
const RESTORE: u8 = 0x4b;

/// The C64's key in the place of a PC's, and whether it needs the shift key. As in badline.
fn key(usage: u8) -> Option<(&'static str, bool)> {
    const LETTERS_AND_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890";
    let plain = match usage {
        0x04..=0x27 => &LETTERS_AND_DIGITS[usage as usize - 4..usage as usize - 3],
        0x28 | 0x58 => "RETURN",
        0x29 => "RUNSTOP",
        0x2a | 0x4c => "DEL",
        0x2b => "CTRL",
        0x2c => "SPACE",
        0x2d => "+",
        0x2e => "-",
        0x2f => "@",
        0x30 => "*",
        0x31 | 0x32 => "=",
        0x33 => ":",
        0x34 => ";",
        0x35 => "LEFT_ARROW",
        0x36 => ",",
        0x37 => ".",
        0x38 => "/",
        0x3a | 0x3b => "F1",
        0x3c | 0x3d => "F3",
        0x3e | 0x3f => "F5",
        0x40 | 0x41 => "F7",
        0x49 => "POUND",
        0x4a => "HOME",
        0x4d => "UP_ARROW",
        0x4f | 0x50 => "CRSR_RIGHT",
        0x51 | 0x52 => "CRSR_DOWN",
        0xe0 => "CBM",
        0xe1 => "LSHIFT",
        0xe5 => "RSHIFT",
        _ => return None,
    };
    Some((plain, matches!(usage, 0x3b | 0x3d | 0x3f | 0x41 | 0x50 | 0x52)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_of_the_c64_can_be_pressed() {
        let mut held = [0; 8];
        for (name, _) in (0..=u8::MAX).filter_map(key) {
            let key = key_by_name(name).unwrap_or_else(|| panic!("{name}"));
            held[key.col as usize] |= 1 << key.row;
        }
        assert_eq!(held, [0xff; 8]);
    }
}
