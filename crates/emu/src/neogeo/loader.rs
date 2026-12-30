//! How a game gets into the memory: its .zip is read in pieces and unpacked at once, so only a little of it is ever there packed. The board's own
//! chips come first, from a .zip of their own.

use alloc::{format, string::{String, ToString}, vec::Vec};
use core::ops::Range;

use luneo_beam_neogeo::board::Bios;
use luneo_beam_neogeo::cart::{Cart, Part, Target};
use luneo_beam_zip::{Entry, Fault, Look, Stream};

use crate::wish::{MOST, Told, Wish};

/// Where people put the board's chips, and the name of it beside the games.
const BOARD: &str = "/roms/neogeo/neogeo.zip";
const BESIDE: &str = "neogeo.zip";
/// More has no collection of them.
const BOARD_MOST: usize = 32 << 20;
/// What is unpacked in one step, and sprites that are arranged in one.
const STEP: usize = 128 << 10;
const SPRITES: usize = 4096;
/// Read ahead: two answers.
const AHEAD: usize = 2 * MOST;
/// All of a game, unpacked. The room has 128 MB for this, the program and what it needs besides.
const ROOM: u64 = 112 << 20;
const ENCRYPTED: &str = "The chips of this cartridge are encrypted. That isn't supported yet";
/// One chip of each copy that begins, but shows nothing or nonsense, as its chips were wired in another way. No original has any of them.
const COPIES: [u32; 7] = [0x6DBE_E4DF, 0x1376_F43C, 0xA559_5656, 0x16B4_4144, 0x013A_509D, 0xAB5C_4DE0, 0xBB76_02C1];

/// The board's program, by country: the usual names, the usual one first.
const PROGRAMS: [&[&str]; 4] = [
    &["sp-s2.sp1", "sp-s3.sp1", "sp-s.sp1", "sp-e.sp1"],
    &["sp-u2.sp1", "sp1-u2", "usa_2slt.bin", "sp-u2.bin"],
    &["sp-j2.sp1", "sp-j3.sp1", "japan-j3.bin", "sp1-j3.bin", "vs-bios.rom"],
    &["uni-bios_4_0.rom", "uni-bios.rom", "uni-bios_3_3.rom", "uni-bios_3_2.rom", "uni-bios_3_1.rom", "uni-bios_3_0.rom", "uni-bios_2_3.rom", "uni-bios_1_3.rom"],
];

enum Stage {
    /// The board's .zip as a whole, from here or beside the game.
    Board(&'static str),
    /// Which files are here, for the size of the game's.
    Names,
    List(Look),
    /// Where each one goes, the next one last, and how far that is.
    Files(Vec<(Entry, Target)>, Option<Stream>, usize),
    Arrange(usize),
    Done,
}

pub struct Loader {
    name: String,
    country: usize,
    stage: Stage,
    pub cart: Cart,
    pub bios: Bios,
    /// Packed bytes that were read, from `at` on.
    data: Vec<u8>,
    at: u64,
    size: u64,
    wish: Option<Wish>,
    /// Unpacked so far, and in all.
    done: u64,
    all: u64,
    /// Of what is in the game: names and sums.
    pub sum: u64,
}

fn words(bytes: &[u8]) -> Vec<u16> {
    bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
}

/// A small file of a .zip that is there as a whole.
fn unpack(zip: &[u8], entry: &Entry) -> Result<Vec<u8>, Fault> {
    let (mut stream, mut out) = (Stream::new(entry)?, Vec::with_capacity(entry.size as usize));
    while let Some(some) = stream.step(zip, 0)? {
        out.extend_from_slice(some);
    }
    Ok(out)
}

impl Loader {
    pub fn new(name: &str, country: usize) -> Self {
        Self {
            name: name.to_string(), country, stage: Stage::Board(BOARD), cart: Cart::default(), bios: Bios::default(), data: Vec::new(), at: 0, size: 0, wish: None, done: 0, all: 0, sum: 0,
        }
    }

    /// Of 256: how far it is.
    pub fn part(&self) -> u32 {
        (self.done * 256).checked_div(self.all).unwrap_or(0).min(256) as u32
    }

    pub fn wants(&mut self) -> Option<Wish> {
        self.wish = match &mut self.stage {
            Stage::Board(file) => Some(Wish::Read { file: file.to_string(), from: self.data.len() as u64, len: MOST }),
            Stage::Names => Some(Wish::Names),
            Stage::List(look) => {
                let (from, room) = look.rest();
                (!room.is_empty()).then(|| Wish::Read { file: self.name.clone(), from, len: room.len().min(MOST) })
            }
            Stage::Files(..) => {
                let from = self.at + self.data.len() as u64;
                (self.data.len() < AHEAD && from < self.size).then(|| Wish::Read { file: self.name.clone(), from, len: MOST })
            }
            _ => None,
        };
        self.wish.clone()
    }

    pub fn told(&mut self, answer: &Told) -> Result<(), String> {
        let (Some(wish), stage) = (self.wish.take(), &mut self.stage) else { return Ok(()) };
        match (answer, stage) {
            (Told::Failed(_), Stage::Board(file)) if *file == BOARD => (*file, self.data) = (BESIDE, Vec::new()),
            (Told::Failed(_), Stage::Board(_)) => return Err(format!("The board's own chips are missing: {BOARD}")),
            (Told::Failed(why), _) => return Err(why.clone()),
            (Told::Read(data), Stage::Board(_)) => {
                self.data.extend_from_slice(data);
                if self.data.len() > BOARD_MOST {
                    return Err(format!("{BESIDE} is too large"));
                }
                if data.len() < MOST {
                    self.board()?;
                    (self.data, self.stage) = (Vec::new(), Stage::Names);
                }
            }
            (Told::Names(all), Stage::Names) => {
                let (_, size) = all.iter().find(|(name, _)| name.eq_ignore_ascii_case(&self.name)).ok_or("the game isn't there any more")?;
                (self.size, self.stage) = (*size, Stage::List(Look::new(*size)));
            }
            (Told::Read(data), Stage::List(look)) => {
                let (_, room) = look.rest();
                let n = data.len().min(room.len());
                if n == 0 {
                    return Err("the game ends too soon".to_string());
                }
                room[..n].copy_from_slice(&data[..n]);
                look.add(n);
            }
            // Only what goes on where the last piece ended: the place may have changed meanwhile.
            (Told::Read(data), Stage::Files(..)) if matches!(&wish, Wish::Read { from, .. } if *from == self.at + self.data.len() as u64) => {
                if data.is_empty() {
                    return Err("the game ends too soon".to_string());
                }
                self.data.extend_from_slice(data);
            }
            _ => {}
        }
        Ok(())
    }

    fn board(&mut self) -> Result<(), String> {
        let zip = core::mem::take(&mut self.data);
        let bad = |why: Fault| format!("{BESIDE}: {why}");
        let mut look = Look::new(zip.len() as u64);
        let all = loop {
            let (at, room) = look.rest();
            let n = room.len();
            room.copy_from_slice(zip.get(at as usize..at as usize + n).ok_or("neogeo.zip is damaged")?);
            look.add(n);
            if let Some(all) = look.poll().map_err(bad)? {
                break all;
            }
        };
        let get = |names: &[&str]| match names.iter().find_map(|n| all.iter().find(|e| e.name.rsplit('/').next().is_some_and(|e| e.eq_ignore_ascii_case(n)))) {
            Some(entry) => unpack(&zip, entry).map(Some).map_err(bad),
            None => Ok(None),
        };
        let missing = |what: &str| format!("{what} is missing in {BESIDE}");
        // Any other country is better than none.
        let mut program = get(PROGRAMS[self.country.min(3)])?;
        for names in PROGRAMS {
            if program.is_none() {
                program = get(names)?;
            }
        }
        self.bios = Bios {
            program: words(&program.ok_or_else(|| missing("sp-s2.sp1"))?),
            rows: get(&["000-lo.lo"])?.ok_or_else(|| missing("000-lo.lo"))?,
            letters: get(&["sfix.sfix", "sfix.sfx"])?.ok_or_else(|| missing("sfix.sfix"))?,
            sound: get(&["sm1.sm1"])?.unwrap_or_default(),
        };
        Ok(())
    }

    fn plan(&mut self, all: Vec<Entry>) -> Result<Vec<(Entry, Target)>, String> {
        let names: Vec<(&str, usize)> = all.iter().map(|e| (e.name.as_str(), e.size as usize)).collect();
        if names.iter().map(|n| n.1 as u64).sum::<u64>() > ROOM {
            return Err(format!("too large: at most {} MB, unpacked", ROOM >> 20));
        }
        let locked = names.iter().any(|(n, _)| n.to_ascii_lowercase().ends_with("sma"));
        let targets = self.cart.plan(&names).map_err(|what| format!("Not a game for the Neo Geo: {what} is missing"))?;
        if locked {
            return Err(ENCRYPTED.to_string());
        }
        if all.iter().any(|e| COPIES.contains(&e.sum())) {
            return Err("This is a copy whose chips are wired in a way of its own. That isn't supported".to_string());
        }
        let mut files: Vec<(Entry, Target)> = all.into_iter().zip(targets).filter_map(|(e, t)| Some((e, t?))).collect();
        if self.cart.fix.is_empty() {
            // Its letters lie among encrypted sprites. The program may still say that it is for another machine.
            files.retain(|(_, target)| matches!(target.part, Part::Program(_)));
        }
        self.sum = files.iter().fold(0, |sum, (e, _)| sum ^ crate::sum(format!("{} {}", e.name, e.sum()).as_bytes()));
        self.all = files.iter().map(|(e, _)| e.size as u64).sum::<u64>() * 9 / 8;
        // As they lie in the .zip, so that it is read from its start to its end. The next one is the last.
        files.sort_by_key(|(e, _)| core::cmp::Reverse(e.at()));
        Ok(files)
    }

    /// Goes on with what is there. True: all of it is done.
    pub fn step(&mut self) -> Result<bool, String> {
        let wrong = |why: Fault| why.to_string();
        match &mut self.stage {
            Stage::List(look) => {
                if look.rest().1.is_empty() && let Some(all) = look.poll().map_err(wrong)? {
                    self.stage = Stage::Files(self.plan(all)?, None, 0);
                }
            }
            Stage::Files(files, stream, at) => {
                let end = self.done + STEP as u64;
                while self.done < end {
                    let Some((entry, target)) = files.last() else {
                        if !self.cart.settle() {
                            return Err("No program of a game is in it, or it is encrypted. That isn't supported yet".to_string());
                        }
                        if self.cart.is_elsewhere() {
                            return Err("This is for another machine than the Neo Geo".to_string());
                        }
                        if self.cart.fix.is_empty() || self.cart.is_locked() {
                            return Err(ENCRYPTED.to_string());
                        }
                        (self.data, self.stage) = (Vec::new(), Stage::Arrange(0));
                        return Ok(false);
                    };
                    let now = match stream {
                        Some(now) => now,
                        None => stream.insert(Stream::new(entry).map_err(wrong)?),
                    };
                    let Range { start, end } = now.wants();
                    // What lies before it isn't needed any more, or was never read.
                    if start > self.at + self.data.len() as u64 || start < self.at {
                        (self.data, self.at) = (Vec::new(), start);
                    } else if start - self.at >= MOST as u64 {
                        self.data.drain(..(start - self.at) as usize);
                        self.at = start;
                    }
                    if end > self.at + self.data.len() as u64 {
                        return Ok(false);
                    }
                    match now.step(&self.data, self.at).map_err(wrong)? {
                        Some(out) => {
                            self.cart.put(*target, *at, out);
                            (*at, self.done) = (*at + out.len(), self.done + out.len() as u64);
                        }
                        None => {
                            files.pop();
                            (*stream, *at) = (None, 0);
                        }
                    }
                }
            }
            Stage::Arrange(at) => {
                let (from, more) = (*at, self.cart.arrange(*at, SPRITES));
                self.done += SPRITES as u64 * 128 / 8;
                self.stage = if more { Stage::Arrange(from + SPRITES) } else { Stage::Done };
            }
            Stage::Done => return Ok(true),
            _ => {}
        }
        Ok(false)
    }
}
