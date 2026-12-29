//! Damaged and cut off games: an error or a machine that runs somehow, never a panic. And a hard disk whose file is changed, shorter or gone.

use badline_core::media::crt::{Chip, ChipKind, Crt};
use luneo_beam_emu::{Emulator, Game, Input, Progress, System, JOURNAL, Told, Wish};
use luneo_beam_emu_check::amiga::hard_disk_user;
use luneo_beam_emu_check::{PROBE, roms, samples};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }

    fn damage(&mut self, data: &mut Vec<u8>) {
        for _ in 0..1 + self.below(5) {
            // Headers are at the beginning, a disk's names in the middle.
            let near = [data.len(), 256, 0x16800][self.below(3)].min(data.len());
            let at = near - 1 - self.below(near.min(1024));
            data[at] = [0, 0xFF, 0x7F, self.below(256) as u8][self.below(4)];
        }
        match self.below(8) {
            0 => data.truncate(self.below(data.len())),
            1 => data.extend_from_within(..self.below(data.len())),
            _ => {}
        }
    }
}

fn rounds(few: u64) -> u64 {
    std::env::var("FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(few)
}

/// `FUZZ=5000 cargo test -p luneo-beam-emu-check --test damage` looks longer.
#[test]
fn damaged_games() {
    let mut cartridge = vec![0; 0x2000];
    cartridge[..PROBE.len().min(0x2000)].copy_from_slice(&PROBE[..PROBE.len().min(0x2000)]);
    let chips = vec![Chip { kind: ChipKind::Rom, bank: 0, load: 0x8000, data: cartridge }];
    let cartridge = Crt { version: 0x100, hw_type: 0, hw_subtype: 0, exrom: false, game: true, name: "PROBE".into(), chips }.to_bytes();
    let (roms, mut random) = (roms(), Random(3));
    let mut games: Vec<_> = [System::C64, System::Amiga].into_iter().flat_map(|s| samples(s).into_iter().map(move |(n, d)| (s, n, d))).collect();
    games.push((System::C64, "probe.crt", cartridge));
    for round in 0..rounds(1) {
        for (system, name, data) in &games {
            let mut data = data.clone();
            // All kinds of cartridges.
            if *name == "probe.crt" && random.below(2) == 0 {
                data[0x17] = random.below(90) as u8;
            }
            random.damage(&mut data);
            let Ok(mut e) = Emulator::load(*system, name, &data, &roms, 48_000, None) else { continue };
            for _ in 0..20 + round % 3 * 100 {
                e.run_frame(&Input::default(), &mut Vec::new());
            }
            e.save_changes();
            let state = e.save_state();
            e.load_state(&state).unwrap_or_else(|e| panic!("{name}, round {round}: {e}"));
        }
    }
}

#[test]
fn a_hard_disk_that_changes() {
    const NAME: &str = "Work.HDF";
    let (disk, roms, mut random) = (hard_disk_user(), roms(), Random(5));
    let start = || Emulator::load_game(System::Amiga, &Game { name: NAME, disks: &[&disk], first: 0, options: &[] }, &roms, 48_000, None).unwrap();
    for round in 0..rounds(4) {
        let mut image: Vec<u8> = (0..4000 * 128u32).flat_map(|i| (i ^ 0x5A5A_0000).to_be_bytes()).collect();
        let (mut e, mut gone, mut state) = (start(), false, None);
        // Some cards have no room for it.
        let mut journal = vec![0; if round % 4 == 3 { 0 } else { 1 << 20 }];
        for _ in 0..400 {
            match random.below(180) {
                5 if !journal.is_empty() => {
                    let at = random.below(journal.len().min(64 << 10));
                    journal[at] ^= 1 << random.below(8);
                }
                0 => image.truncate(random.below(image.len() + 1)),
                1 => image.resize(image.len() + random.below(2 << 20), 1),
                2 => gone = !gone,
                3 => state = Some(e.save_state()),
                4 => {
                    if random.below(2) == 0 {
                        e = start();
                    }
                    // Of another size it is refused.
                    _ = state.as_ref().map(|s| e.load_state(s));
                }
                _ => {}
            }
            e.run_frame(&Input::default(), &mut Vec::new());
            let Some(wish) = e.wants() else { continue };
            let room = journal.len() as u64;
            let image = match &wish {
                Wish::Read { file, .. } | Wish::Write { file, .. } if file == JOURNAL => &mut journal,
                _ => &mut image,
            };
            e.told(&match wish {
                _ if random.below(400) == 0 => Told::Failed("the card is gone".into()),
                Wish::Names if gone => Told::Names(Vec::new()),
                Wish::Names => Told::Names(vec![("ä.adf".into(), 7), (NAME.into(), image.len() as u64)]),
                _ if gone => Told::Failed("no such file".into()),
                Wish::Journal if room == 0 => Told::Failed("no room".into()),
                Wish::Journal => Told::Journal { size: room, whose: 1, seed: random.below(1000) as u64 },
                Wish::Read { from, len, .. } => Told::Read(image.iter().skip(from as usize).take(len).copied().collect()),
                Wish::Write { from, data, .. } => match image.get_mut(from as usize..).and_then(|i| i.get_mut(..data.len())) {
                    Some(place) => {
                        place.copy_from_slice(&data);
                        Told::Written
                    }
                    None => Told::Failed("beyond the end".into()),
                },
            });
        }
        if let Progress::Failed(why) = e.progress() {
            assert!(!why.is_empty(), "round {round}");
        }
    }
}
