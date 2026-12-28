//! The ROMs that somebody has.

use alloc::{sync::Arc, vec::Vec};

use crate::{Rom, System};

/// The ROMs there are, of all systems.
#[derive(Clone, Default)]
pub struct Roms(Vec<(&'static Rom, Arc<[u8]>)>);

impl Roms {
    /// Takes a file if its name and size are those of a ROM, and says whether. The contents are not looked at:
    /// changed ROMs are in use. A second file for the same ROM doesn't count.
    pub fn add(&mut self, file: &str, data: &[u8]) -> bool {
        let file = file.rsplit('/').next().unwrap_or(file);
        let mut new: Option<Arc<[u8]>> = None;
        // Two systems may have ROMs of the same name.
        for rom in System::ALL.iter().flat_map(|s| s.roms()).filter(|r| r.size == data.len() && r.is_file(file)) {
            if self.get(rom).is_none() {
                self.0.push((rom, new.get_or_insert_with(|| Arc::from(data)).clone()));
            }
        }
        new.is_some()
    }

    pub fn get(&self, rom: &Rom) -> Option<&[u8]> {
        self.0.iter().find(|(r, _)| *r == rom).map(|(_, d)| &**d)
    }

    /// What `game` still needs, for the menu to name.
    pub fn missing(&self, system: System, game: &str) -> Vec<&'static Rom> {
        system.roms().iter().filter(|r| r.needed_by(game) && self.get(r).is_none()).collect()
    }
}
