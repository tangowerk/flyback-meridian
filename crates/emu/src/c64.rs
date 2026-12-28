//! The C64, a PAL one with a 6581, with the core of badline. Disks run in a true 1541.

use alloc::{vec, format, string::{String, ToString}, sync::Arc, vec::Vec};

use badline_core::c64::cart::Cartridge;
use badline_core::c64::input::{self as matrix, RSHIFT, key_by_name};
use badline_core::c64::{C64 as Core, Roms as CoreRoms, palette};
use badline_core::drive::{DosRom, MechConfig};
use badline_core::media::{Disk, FluxTrack, crt::Crt};

use crate::{Error, Input, Machine, Pad, Progress, Rom, Roms, Video, disk, has_ending, sum};

/// Usual names first (as the archives and VICE have them), then short ones that a card without long names can hold.
pub static ROMS: [Rom; 4] = [
    Rom { name: "BASIC", files: &["basic.901226-01.bin", "basic-901226-01.bin", "basic.rom", "basic.bin", "basic"], size: 0x2000, only: &[] },
    Rom { name: "KERNAL", files: &["kernal.901227-03.bin", "kernal-901227-03.bin", "kernal.rom", "kernal.bin", "kernal"], size: 0x2000, only: &[] },
    Rom {
        name: "character set",
        files: &["characters.901225-01.bin", "chargen-901225-01.bin", "chargen.rom", "chargen.bin", "chargen"],
        size: 0x1000,
        only: &[],
    },
    Rom {
        name: "1541 DOS",
        files: &["1541-ii.251968-03.bin", "dos1541ii-251968-03.bin", "dos1541.rom", "dos1541.bin", "dos1541-ii", "dos1541"],
        size: 0x4000,
        only: &["d64"],
    },
];

/// Pictures until BASIC must have said READY, and until a program must have been loaded: 10 s and 10 min.
const READY_LIMIT: u32 = 500;
const LOAD_LIMIT: u32 = 30_000;
/// Pictures with the processor outside of the ROMs, after which a program has started itself while loading.
const TAKEN_OVER: u32 = 50;

const STATE: &[u8; 4] = b"LBS2";
/// Magic, sum of the game, sum of the rest. Then the length of the changes on disk and these: they can be read without the
/// core, whose part another version of it may not understand.
const HEADER: usize = 20;

#[derive(Clone)]
pub(crate) enum Game {
    /// The disk as in its image; its tracks are shared with the drive until they are written.
    Disk(Disk),
    Program(Arc<[u8]>),
    Cartridge,
}

/// The way to a running game: what a person would do at the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Ready,
    Loading,
    Run,
    Over,
}

#[derive(Clone)]
pub struct C64 {
    pub(crate) core: Core,
    pub(crate) game: Game,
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
}

impl C64 {
    pub fn load(name: &str, data: &[u8], roms: &Roms, changes: Option<&[u8]>) -> Result<C64, Error> {
        // The caller has checked that they are there.
        let rom = |i: usize| roms.get(&ROMS[i]).unwrap_or_default();
        let mut core = Core::new(CoreRoms::new(rom(0), rom(1), rom(2)).map_err(Error::Game)?);
        let id = sum(data);
        let mut stage = Stage::Ready;
        let game = if has_ending(name, "crt") {
            let cartridge = Crt::parse(data).and_then(|c| Cartridge::from_crt(&c)).map_err(Error::Game)?;
            core.bus.set_cartridge(Some(cartridge));
            stage = Stage::Over;
            Game::Cartridge
        } else if has_ending(name, "d64") {
            let image = Disk::from_image(data).map_err(Error::Game)?;
            let mut disk = image.clone();
            if let Some(changes) = changes {
                disk::apply(&mut disk, changes, id).ok_or(Error::Changes)?;
            }
            core.set_drive(8, Some(DosRom::new(rom(3)).map_err(Error::Game)?));
            core.set_drive_config(8, MechConfig::ideal());
            core.attach_disk(8, Some(disk));
            Game::Disk(image)
        } else {
            if data.len() < 3 || data.len() - 2 + u16::from_le_bytes([data[0], data[1]]) as usize > 0x1_0000 {
                return Err(Error::Game("not a program".to_string()));
            }
            Game::Program(data.into())
        };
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

/// The changes on disk in a state, also in one whose machine can't be loaded any more.
pub fn changes_in(state: &[u8]) -> Option<&[u8]> {
    let (header, rest) = state.split_at_checked(HEADER)?;
    let (size, rest) = rest.split_first_chunk::<4>()?;
    (header[..4] == *STATE).then(|| rest.get(..u32::from_le_bytes(*size) as usize))?.filter(|c| !c.is_empty())
}

const LOAD: &str = "LOAD\"*\",8,1";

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
        let frame = self.core.bus.vic.frame;
        while self.core.bus.vic.frame == frame {
            self.core.tick();
        }
        self.core.sync_drives();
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
        let vic = &self.core.bus.vic;
        let t = vic.timing();
        let line = &vic.last_frame[(t.visible_y + y) * t.fb_width + t.column_of_x(t.visible_x)..][..384];
        for (out, colour) in out.iter_mut().zip(line) {
            *out = self.colours[*colour as usize & 15];
        }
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
        let mut out = Vec::from(STATE);
        out.extend(self.id.to_le_bytes());
        out.extend([0; 8]);
        // The tracks are 3.5 MB that don't pack, and nearly all of them are those of the image.
        let mut tracks = Vec::new();
        let mut changes = Vec::new();
        if let Game::Disk(image) = &self.game
            && let Some(disk) = self.core.disk_mut(8)
        {
            changes = disk::changes(image, disk, self.id);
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
        let check = sum(&out[HEADER..]);
        out[HEADER - 8..HEADER].copy_from_slice(&check.to_le_bytes());
        out
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let (header, mut rest) = state.split_at_checked(HEADER).ok_or(Error::State)?;
        if header[..4] != *STATE || header[4..12] != self.id.to_le_bytes() || header[12..] != sum(rest).to_le_bytes() {
            return Err(Error::State);
        }
        let mut take = |n: usize| {
            let (taken, left) = rest.split_at_checked(n).ok_or(Error::State)?;
            rest = left;
            Ok(taken)
        };
        let size = u32::from_le_bytes(take(4)?.try_into().map_err(|_| Error::State)?);
        let changes = take(size as usize)?;
        let stage = match take(1)?[0] {
            0 => Stage::Ready,
            1 => Stage::Loading,
            2 => Stage::Run,
            _ => Stage::Over,
        };
        let mut number = || Ok(u32::from_le_bytes(take(4)?.try_into().map_err(|_| Error::State)?));
        let (waited, outside) = (number()?, number()?);
        let mut text = || {
            let n = take(1)?[0] as usize;
            take(n)
        };
        let (typing, failed) = (text()?.to_vec(), String::from_utf8_lossy(text()?).into_owned());
        // Only now, so that a bad state changes nothing.
        let mut core = Core::from_state(rest).map_err(|_| Error::State)?;
        if let Game::Disk(image) = &self.game {
            let mut disk = image.clone();
            disk::apply(&mut disk, changes, self.id).ok_or(Error::State)?;
            put_tracks(&mut core, disk.tracks);
        }
        self.core = core;
        (self.stage, self.waited, self.outside, self.typing, self.loaded) = (stage, waited, outside, typing, true);
        self.progress = match stage {
            _ if !failed.is_empty() => Progress::Failed(failed),
            Stage::Over => Progress::Running,
            _ => Progress::Starting,
        };
        self.set_sound_rate(self.rate);
        Ok(())
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        let Game::Disk(image) = &self.game else { return None };
        if !self.loaded && !self.core.drive(8).is_some_and(|d| d.bus.mech.modified() || d.bus.mech.changing()) {
            return None;
        }
        let disk = self.core.disk_mut(8)?;
        disk.dirty = false;
        self.loaded = false;
        Some(disk::changes(image, disk, self.id))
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
