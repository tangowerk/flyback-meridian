//! The ROMs that somebody has, and how they are found among the files of a folder: by what is in them.

use alloc::{format, string::{String, ToString}, sync::Arc, vec::Vec};

use crate::{Rom, System, sum};
use flyback_systems::{has_ending, is_zip};
use flyback_zip::{Entries, TAIL, Unpack, find};

/// The ROMs there are, of all systems.
#[derive(Clone, Default)]
pub struct Roms(Vec<(&'static Rom, Arc<[u8]>)>);

impl Roms {
    /// Takes a file if a ROM is in it, whatever its name, and says whether. Of some ROMs changed ones are in use: any contents of the
    /// right size count then, under one of the usual names. A second file for the same ROM doesn't count.
    pub fn add(&mut self, file: &str, data: &[u8]) -> bool {
        let file = file.rsplit('/').next().unwrap_or(file);
        let sum = sum(data);
        let all = || System::ALL.iter().flat_map(|s| s.roms()).filter(|r| r.size == data.len());
        let known = all().any(|r| r.sum == sum);
        // For tests on a whole device: a free one in the place of a ROM that has to be the original.
        let free = |file: &str| cfg!(feature = "probe") && file == "free.rom";
        let mut new: Option<Arc<[u8]>> = None;
        // Two systems may have the same ROM.
        for rom in all().filter(|r| if known { r.sum == sum } else { r.changed && r.is_file(file) || free(file) }) {
            if self.get(rom).is_none() {
                self.0.push((rom, new.get_or_insert_with(|| Arc::from(data)).clone()));
            }
        }
        new.is_some()
    }

    /// Takes it as this ROM without a look: for tests, with free ones.
    pub fn put(&mut self, rom: &'static Rom, data: &[u8]) {
        self.0.retain(|(r, _)| *r != rom);
        self.0.push((rom, Arc::from(data)));
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'static Rom, &[u8])> {
        self.0.iter().map(|(rom, data)| (*rom, &**data))
    }

    pub fn get(&self, rom: &Rom) -> Option<&[u8]> {
        self.0.iter().find(|(r, _)| *r == rom).map(|(_, d)| &**d)
    }

    /// What `game` still needs, for the menu to name.
    pub fn missing(&self, system: System, game: &str) -> Vec<&'static Rom> {
        system.roms().iter().filter(|r| !r.extra && r.needed_by(game) && self.get(r).is_none()).collect()
    }
}

/// The largest .zip that is looked into: a set of MAME's for one machine has every ROM that there was for it.
const ZIP: usize = 1 << 20;
/// Most files of one that are unpacked.
const MOST: usize = 100;

/// A file that isn't one of the ROMs.
struct Other {
    name: String,
    size: usize,
    /// It was read, as its size is right, and calls itself a Kickstart of this version.
    read: Option<Option<(u16, u16)>>,
}

/// Looks for ROMs in the folder of a system. Whoever has the files reads those that `choose` wants, until nothing is missing.
pub struct Search {
    system: System,
    needs: Vec<&'static Rom>,
    roms: Roms,
    others: Vec<Other>,
}

impl Search {
    pub fn new(system: System, needs: impl Iterator<Item = &'static Rom>) -> Self {
        Self { system, needs: needs.collect(), roms: Roms::default(), others: Vec::new() }
    }

    /// The files that are worth reading, of all with their names and sizes: those with a usual name first, as people have both the
    /// original and a changed one.
    pub fn choose<T>(&mut self, files: impl Iterator<Item = (String, usize, T)>) -> Vec<(String, T)> {
        let mut chosen = Vec::new();
        for (name, size, file) in files.filter(|(n, ..)| !n.starts_with('.') && !has_ending(n, "txt")) {
            if self.needs.iter().any(|r| r.size == size) || is_zip(&name) && size <= ZIP {
                chosen.push((name, file));
            } else {
                self.others.push(Other { name, size, read: None });
            }
        }
        chosen.sort_by_key(|(name, _)| (is_zip(name), !self.needs.iter().any(|r| r.is_file(name))));
        chosen
    }

    pub fn offer(&mut self, name: String, data: &[u8]) {
        if is_zip(&name) {
            let files = self.unpack(data);
            // First those that are known by what is in them: a set has many versions, and any of them may have a usual name.
            for (name, data) in files.iter().filter(|(_, d)| self.needs.iter().any(|r| r.sum == sum(d))).chain(&files) {
                self.roms.add(name, data);
            }
            return;
        }
        if !self.roms.add(&name, data) {
            self.others.push(Other { name, size: data.len(), read: Some(kickstart(data)) });
        }
    }

    /// All of a .zip that is as large as one of the ROMs. What is damaged isn't there.
    fn unpack(&self, zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut all = Vec::new();
        let Ok(list) = find(&zip[zip.len().saturating_sub(TAIL)..], zip.len() as u64) else { return all };
        let Some(names) = zip.get(list.at as usize..).and_then(|z| z.get(..list.len)) else { return all };
        let mut entries = Entries::new(&list);
        let files = loop {
            match entries.step(names) {
                Ok(Some(files)) => break files,
                Ok(None) => {}
                Err(_) => return all,
            }
        };
        for file in files.iter().filter(|f| self.needs.iter().any(|r| r.size == f.size as usize)).take(MOST) {
            let Ok(mut out) = Unpack::new(file, file.size as usize) else { continue };
            let is_whole = loop {
                match out.step(zip) {
                    Ok(false) => {}
                    Ok(true) => break true,
                    Err(_) => break false,
                }
            };
            if is_whole {
                all.push((file.name.clone(), out.finish()));
            }
        }
        all
    }

    fn missing(&self) -> impl Iterator<Item = &'static Rom> {
        self.needs.iter().copied().filter(|r| self.roms.get(r).is_none())
    }

    pub fn is_done(&self) -> bool {
        self.missing().next().is_none()
    }

    /// The ROMs, or what a person has to do.
    pub fn finish(self) -> Result<Roms, String> {
        let folder = self.system.folder();
        for rom in self.missing().filter(|r| !r.extra) {
            // Of ROMs that may be changed only the name tells that a file is meant to be one.
            let meant = |o: &&Other| if rom.changed { rom.is_file(&o.name) } else { true };
            let Some(other) = self.others.iter().filter(meant).min_by_key(|o| (!rom.is_file(&o.name), o.read.is_none(), core::cmp::Reverse(o.size))) else { continue };
            let is = match other.read {
                None => format!("has {} bytes", other.size),
                Some(Some(version)) if version == ROM_1_3 => "is damaged or changed".to_string(),
                Some(Some((version, revision))) => format!("is Kickstart {}{version}.{revision}", release(version)),
                Some(None) => "is something else".to_string(),
            };
            return Err(format!("wrong ROM: roms/{folder}/{} {is}. Needed: {}, {} bytes, for example as {}", other.name, rom.name, rom.size, rom.file()));
        }
        // Most people see this first when they try a game that came with Flyback.
        let all: Vec<&Rom> = self.missing().filter(|r| !r.extra).collect();
        match all[..] {
            [] => Ok(self.roms),
            [r] => Err(format!("the {} isn't included with Flyback: copy it to /roms/{folder}/{} ({} bytes)", r.name, r.file(), r.size)),
            _ => Err(format!("not included with Flyback: copy to /roms/{folder} {}", all.iter().map(|r| format!("{} ({}, {} bytes)", r.file(), r.name, r.size)).collect::<Vec<_>>().join(", "))),
        }
    }
}

const ROM_1_3: (u16, u16) = (34, 5);

/// Version and revision of a Kickstart, if it is one: they come after the marks of a ROM and a jump.
fn kickstart(data: &[u8]) -> Option<(u16, u16)> {
    let word = |at: usize| data.get(at..at + 2).map(|w| u16::from_be_bytes([w[0], w[1]]));
    (matches!(word(0)?, 0x1111 | 0x1114) && word(2)? == 0x4EF9).then_some((word(12)?, word(14)?))
}

/// The name people know it by.
fn release(version: u16) -> &'static str {
    match version {
        33 => "1.2, ",
        34 => "1.3, ",
        37 => "2.04, ",
        39 => "3.0, ",
        40 => "3.1, ",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Nothing but zeros, and an end that gives the sum.
    fn with_sum(size: usize, wanted: u64) -> Vec<u8> {
        const STEP: u64 = 0x9e37_79b9_7f4a_7c15;
        let inverse = (0..6).fold(1u64, |i, _| i.wrapping_mul(2u64.wrapping_sub(STEP.wrapping_mul(i))));
        let mut data = vec![0; size];
        let before = (0..size / 8 - 1).fold(size as u64, |h, _| h.wrapping_mul(STEP).rotate_left(29));
        data[size - 8..].copy_from_slice(&(wanted.rotate_right(29).wrapping_mul(inverse) ^ before).to_le_bytes());
        assert_eq!(sum(&data), wanted);
        data
    }

    fn like(version: u16, revision: u16) -> Vec<u8> {
        let mut data = vec![0; 0x4_0000];
        for (at, word) in [(0, 0x1111), (2, 0x4EF9), (12, version), (14, revision)] {
            data[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
        data
    }

    /// What comes of a folder with these files, and how many of them were read.
    fn search(system: System, game: &str, files: &[(&str, Vec<u8>)]) -> (Result<Roms, String>, usize) {
        let mut search = Search::new(system, system.roms().iter().filter(|r| r.needed_by(game)));
        let mut read = 0;
        for (name, data) in search.choose(files.iter().map(|(n, d)| (n.to_string(), d.len(), d))) {
            if search.is_done() {
                break;
            }
            search.offer(name, data);
            read += 1;
        }
        (search.finish(), read)
    }

    #[test]
    fn known_by_contents() {
        let kick = &System::Amiga.roms()[0];
        let real = with_sum(kick.size, kick.sum);
        let (found, read) = search(System::Amiga, "a.adf", &[("kick31.rom", vec![1; 0x8_0000]), ("a.bin", vec![1; kick.size]), ("my amiga", real.clone()), ("z", like(33, 180))]);
        assert_eq!((found.unwrap().get(kick), read), (Some(&real[..]), 2));
        let c64 = |i: usize| &System::C64.roms()[i];
        let real: Vec<_> = (0..3).map(|i| with_sum(c64(i).size, c64(i).sum)).collect();
        let (found, _) = search(System::C64, "a.prg", &[("1", real[2].clone()), ("2", real[1].clone()), ("3", real[0].clone())]);
        let found = found.unwrap();
        assert!((0..3).all(|i| found.get(c64(i)) == Some(&real[i])));
        // A changed one by its name goes before the original, and what is known isn't taken for what its name says.
        let (found, _) = search(System::C64, "a.prg", &[("original", real[1].clone()), ("KERNAL.ROM", vec![7; 0x2000]), ("basic.rom", vec![8; 0x2000]), ("chargen", vec![9; 0x1000])]);
        assert_eq!(found.unwrap().get(c64(1)).unwrap()[0], 7);
        assert_eq!(search(System::C64, "a.prg", &[("kernal.rom", real[0].clone()), ("chargen", vec![9; 0x1000])]).0.err().unwrap(), "the KERNAL isn't included with Flyback: copy it to /roms/c64/kernal.rom (8192 bytes)");
    }

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut zip, mut out) = (flyback_zip::write::Zip::new(), Vec::new());
        for (name, data) in files {
            out.extend(zip.begin(name, false, [0x21, 0]).unwrap());
            out.extend(zip.add(data));
            out.extend(zip.end().unwrap());
        }
        out.extend(zip.finish().unwrap());
        out
    }

    #[test]
    fn sets_of_several_in_a_zip() {
        let r = |i: usize| &System::Spectrum.roms()[i];
        let real: Vec<_> = (0..4).map(|i| with_sum(r(i).size, r(i).sum)).collect();
        // The right one behind another that has its usual name, and the halves of the other machine in a second one.
        let small = zip(&[("48.rom", &[7; 0x4000]), ("readme.txt", b"no ROM"), ("whatever.bin", &real[0])]);
        let large = zip(&[("sub/zx128_0.rom", &real[2]), ("zx128_1.rom", &real[3])]);
        let (found, _) = search(System::Spectrum, "a.tap", &[("spectrum.zip", small.clone()), ("spec128.zip", large.clone())]);
        let found = found.unwrap();
        assert!([0, 2, 3].iter().all(|i| found.get(r(*i)) == Some(&real[*i])) && found.get(r(1)).is_none());
        // A file goes before a .zip, and what only the 128K needs isn't missed.
        let (found, _) = search(System::Spectrum, "a.tap", &[("spectrum.zip", small.clone()), ("48.rom", vec![9; 0x4000])]);
        assert_eq!(found.unwrap().get(r(0)).unwrap()[0], 9);
        // Another version counts by its name in there, too.
        assert_eq!(search(System::Spectrum, "", &[("a.zip", zip(&[("48.rom", &[7; 0x4000])]))]).0.unwrap().get(r(0)).unwrap()[0], 7);
        assert_eq!(search(System::Spectrum, "a.tap", &[("spec128.zip", large)]).0.err().unwrap(), "the 48K ROM isn't included with Flyback: copy it to /roms/spectrum/48.rom (16384 bytes)");
        // Damaged ones have nothing in them.
        for i in (0..small.len()).step_by(7) {
            let mut bad = small.clone();
            bad[i] ^= 0x55;
            let _ = search(System::Spectrum, "a.tap", &[("a.zip", bad)]);
            let _ = search(System::Spectrum, "a.tap", &[("a.zip", small[..i].to_vec())]);
        }
    }

    #[test]
    fn a_person_hears_what_to_do() {
        let says = |system, game, files: &[(&str, Vec<u8>)]| search(system, game, files).0.err().unwrap();
        assert_eq!(says(System::Amiga, "a.adf", &[("readme.txt", vec![1; 9]), ("._kick13.rom", vec![1; 4096])]), "the Kickstart 1.3 isn't included with Flyback: copy it to /roms/amiga/kick13.rom (262144 bytes)");
        assert_eq!(says(System::C64, "a.d64", &[("chargen", vec![1; 0x1000]), ("x", vec![1; 0x2000])]),
            "not included with Flyback: copy to /roms/c64 basic.rom (BASIC, 8192 bytes), kernal.rom (KERNAL, 8192 bytes), dos1541.rom (1541 DOS, 16384 bytes)");
        let needed = ". Needed: Kickstart 1.3, 262144 bytes, for example as kick13.rom";
        for (name, data, is) in [
            ("kick31.rom", vec![1; 0x8_0000], "has 524288 bytes"), ("kick12.rom", like(33, 180), "is Kickstart 1.2, 33.180"), ("kick13.rom", like(34, 5), "is damaged or changed"),
            ("kick.rom", like(36, 1), "is Kickstart 36.1"), ("kick13.rom", vec![1; 0x4_0000], "is something else"),
        ] {
            assert_eq!(says(System::Amiga, "a.adf", &[("other", vec![1; 5]), (name, data)]), format!("wrong ROM: roms/amiga/{name} {is}{needed}"));
        }
        // With the two bytes of a program in front, as some copies are.
        assert_eq!(says(System::C64, "a.prg", &[("kernal", vec![1; 0x2002]), ("other", vec![1; 5])]),
            "wrong ROM: roms/c64/kernal has 8194 bytes. Needed: KERNAL, 8192 bytes, for example as kernal.rom");
    }
}
