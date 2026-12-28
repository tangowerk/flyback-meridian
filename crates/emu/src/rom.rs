//! What a system needs besides the game. None of it is in this project: the user brings it.

use alloc::{sync::Arc, vec::Vec};

use crate::{System, has_ending};

#[derive(Debug, PartialEq, Eq)]
pub struct Rom {
    /// For people, e.g. "KERNAL".
    pub name: &'static str,
    /// The names a file with it may have, the usual one first, in small letters.
    pub files: &'static [&'static str],
    pub size: usize,
    /// Endings of the games that need it; empty: all.
    pub(crate) only: &'static [&'static str],
}

impl Rom {
    pub fn needed_by(&self, game: &str) -> bool {
        self.only.is_empty() || self.only.iter().any(|e| has_ending(game, e))
    }
}

/// The ROMs there are, of all systems.
#[derive(Clone, Default)]
pub struct Roms(Vec<(&'static Rom, Arc<[u8]>)>);

impl Roms {
    /// Takes a file if its name and size are those of a ROM, and says whether. The contents are not looked at:
    /// changed ROMs are in use. A second file for the same ROM doesn't count.
    pub fn add(&mut self, file: &str, data: &[u8]) -> bool {
        let file = file.rsplit('/').next().unwrap_or(file);
        let known = System::ALL.iter().flat_map(|s| s.roms()).find(|r| r.files.iter().any(|f| f.eq_ignore_ascii_case(file)));
        match known {
            Some(rom) if rom.size == data.len() && self.get(rom).is_none() => {
                self.0.push((rom, data.into()));
                true
            }
            _ => false,
        }
    }

    pub fn get(&self, rom: &Rom) -> Option<&[u8]> {
        self.0.iter().find(|(r, _)| *r == rom).map(|(_, d)| &**d)
    }
}
