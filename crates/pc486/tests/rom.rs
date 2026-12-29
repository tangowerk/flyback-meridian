//! test386.asm (`scripts/80386-tests.sh` fetches and builds it): a ROM that runs instead of a BIOS and tries real, protected and virtual
//! 8086 mode, paging, privileges and tasks. It stops at the first thing that is wrong. Without it this only says so.

use std::path::Path;

use luneo_beam_pc486::{Bus, Cpu, Map};

const ROM: u32 = 0x10_0000;

#[derive(Default)]
struct Board {
    /// What it is about to test.
    post: Vec<u8>,
    text: Vec<u8>,
}

impl Bus for Board {
    fn map(&self, page: u32) -> Map {
        match page {
            0..0xE0 => Map::Ram(page << 12),
            0xE0..=0xFF => Map::Rom(ROM + ((page - 0xE0) << 12)),
            0xF_FFE0..=0xF_FFFF => Map::Rom(ROM + ((page - 0xF_FFE0) << 12)),
            _ => Map::Bus,
        }
    }
    fn read(&mut self, _: &mut [u8], _: u32, _: u8, _: &mut u64) -> u32 {
        !0
    }
    fn write(&mut self, _: &mut [u8], _: u32, _: u8, _: u32, _: &mut u64) {}
    fn input(&mut self, _: u16, _: u8, _: &mut u64) -> u32 {
        !0
    }
    fn output(&mut self, _: &mut [u8], port: u16, _: u8, value: u32, _: &mut u64) -> bool {
        match port {
            0x190 => self.post.push(value as u8),
            0xE9 => self.text.push(value as u8),
            _ => {}
        }
        true
    }
    fn acknowledge(&mut self) -> u8 {
        0
    }
}

#[test]
fn test386() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/80386-tests/rom");
    let Ok(rom) = std::fs::read(folder.join("test386.bin")) else {
        return println!("not there: scripts/80386-tests.sh fetches it");
    };
    let mut mem = luneo_beam_pc486::memory(0x12_0000);
    mem[ROM as usize..][..rom.len()].copy_from_slice(&rom);
    let mut cpu = Cpu::new(Board::default(), mem);
    let until = 200_000_000;
    while !cpu.halted && !cpu.shut_down && cpu.count < until && cpu.bus.post.last() != Some(&0xFF) {
        cpu.run(until);
    }
    let text = String::from_utf8_lossy(&cpu.bus.text).into_owned();
    if let Ok(to) = std::env::var("TEXT") {
        std::fs::write(to, &text).unwrap();
    }
    println!("{} instructions, posts {:02x?}", cpu.count, cpu.bus.post);
    assert!(cpu.bus.post.last() == Some(&0xFF), "stopped at {:x}:{:x}, down: {}, text ends {:?}", cpu.selector(luneo_beam_pc486::CS), cpu.eip, cpu.shut_down, &text[text.len().saturating_sub(300)..]);
    // What it calculated, as a real processor does.
    let right = std::fs::read_to_string(folder.join("test386-EE-reference.txt")).unwrap();
    for (n, (got, want)) in text.lines().zip(right.lines()).enumerate() {
        assert_eq!(got.trim_end(), want.trim_end(), "line {}", n + 1);
    }
    assert_eq!(text.lines().count(), right.lines().count());
}
