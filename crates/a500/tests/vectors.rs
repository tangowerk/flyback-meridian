//! The processor against the vectors of `scripts/m68000-tests.sh`: registers, memory, every access and every pause. Without them it
//! only says so.

use luneo_beam_a500::cpu::{Bus, Cpu};
use std::{collections::HashMap, fmt::Write, path::Path};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Access {
    Idle(u32),
    Read(u32, u16),
    Write(u32, u16, u16),
}

#[derive(Default)]
struct Memory {
    words: HashMap<u32, u16>,
    seen: Vec<Access>,
}

impl Bus for Memory {
    fn read(&mut self, at: u32) -> u16 {
        let value = self.words.get(&at).copied().unwrap_or(0);
        self.seen.push(Access::Read(at, value));
        value
    }
    fn write(&mut self, at: u32, value: u16, lanes: u16) {
        let to = self.words.entry(at).or_default();
        *to = *to & !lanes | value & lanes;
        self.seen.push(Access::Write(at, value & lanes, lanes));
    }
    fn idle(&mut self, clocks: u32) {
        match self.seen.last_mut() {
            _ if clocks == 0 => {}
            Some(Access::Idle(n)) => *n += clocks,
            _ => self.seen.push(Access::Idle(clocks)),
        }
    }
    fn level(&mut self) -> u8 {
        0
    }
    fn acknowledge(&mut self, level: u8) -> u8 {
        24 + level
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (now, rest) = self.0.split_at(n);
        self.0 = rest;
        now
    }
    fn number(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap())
    }
    /// Its size and a magic number come first.
    fn part(&mut self, magic: u32) {
        self.number();
        assert_eq!(self.number(), magic);
    }
}

/// D0 to D7, A0 to A6, the two stack pointers, SR, PC, the two prefetched words; then the memory.
type State = ([u32; 21], Vec<(u32, u16)>);

fn state(r: &mut Reader) -> State {
    r.part(0x0123_4567);
    let registers = std::array::from_fn(|_| r.number());
    let memory = (0..r.number()).map(|_| (r.number(), u16::from_le_bytes(r.bytes(2).try_into().unwrap()))).collect();
    (registers, memory)
}

fn set(registers: &[u32; 21]) -> Cpu {
    let mut cpu = Cpu::new();
    cpu.d.copy_from_slice(&registers[..8]);
    cpu.a[..7].copy_from_slice(&registers[8..15]);
    (cpu.a[7], cpu.other_sp) = (registers[15], registers[16]);
    cpu.set_sr(registers[17] as u16);
    (cpu.pc, cpu.ird, cpu.irc) = (registers[18], registers[19] as u16, registers[20] as u16);
    cpu
}

fn get(cpu: &Cpu) -> [u32; 21] {
    let mut out = [0; 21];
    out[..8].copy_from_slice(&cpu.d);
    out[8..15].copy_from_slice(&cpu.a[..7]);
    (out[15], out[16]) = if cpu.supervisor { (cpu.other_sp, cpu.a[7]) } else { (cpu.a[7], cpu.other_sp) };
    (out[17], out[18], out[19], out[20]) = (cpu.sr() as u32, cpu.pc, cpu.ird as u32, cpu.irc as u32);
    out
}

/// How many tests, how many of them wrong, those with an address error, how many of them wrong; and the first few.
fn file(data: &[u8], show: usize) -> ([u32; 4], String) {
    let mut r = Reader(data);
    assert_eq!(r.number(), 0x1A3F_5D71);
    let (mut counts, mut text) = ([0; 4], String::new());
    for _ in 0..r.number() {
        r.part(0xABC1_2367);
        r.part(0x89AB_CDEF);
        let n = r.number() as usize;
        let name = String::from_utf8_lossy(r.bytes(n)).into_owned();
        let (before, after) = (state(&mut r), state(&mut r));
        r.part(0x4567_89AB);
        let _clocks = r.number();
        let mut wanted = Vec::new();
        let mut address_error = false;
        for _ in 0..r.number() {
            let (kind, clocks) = (r.bytes(1)[0], r.number());
            if kind == 0 {
                match wanted.last_mut() {
                    Some(Access::Idle(n)) => *n += clocks,
                    _ => wanted.push(Access::Idle(clocks)),
                }
                continue;
            }
            let [_, at, value, upper, lower] = std::array::from_fn(|_| r.number());
            let lanes = (upper * 0xFF00 + lower * 0xFF) as u16;
            match kind {
                1 => wanted.push(Access::Write(at, value as u16 & lanes, lanes)),
                2 => wanted.push(Access::Read(at, value as u16)),
                3 => wanted.extend([Access::Read(at, 0), Access::Idle(2), Access::Write(at, value as u16 & lanes, lanes)]),
                _ => address_error = true,
            }
        }
        let mut bus = Memory { words: before.1.iter().copied().collect(), seen: vec![] };
        let mut cpu = set(&before.0);
        // They were made without tracing.
        cpu.instruction(&mut bus);
        // A byte is read as a word here, and there as its half.
        let same = |a: &Access, b: &Access| match (a, b) {
            (Access::Read(at, _), Access::Read(there, _)) => at == there,
            _ => a == b,
        };
        let good = get(&cpu) == after.0
            && after.1.iter().all(|(at, value)| bus.words.get(at).copied().unwrap_or(0) == *value)
            && bus.seen.len() == wanted.len()
            && bus.seen.iter().zip(&wanted).all(|(a, b)| same(a, b));
        let i = 2 * address_error as usize;
        counts[i] += 1;
        if !good {
            counts[i + 1] += 1;
            if counts[i + 1] <= show as u32 {
                let differ: Vec<_> = (0..21).filter(|&i| get(&cpu)[i] != after.0[i]).map(|i| format!("{}: {:x} not {:x}", ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "a0", "a1", "a2", "a3", "a4", "a5", "a6", "usp", "ssp", "sr", "pc", "ird", "irc"][i], get(&cpu)[i], after.0[i])).collect();
                writeln!(text, "  {name} sr {:x} pc {:x}: {differ:?}\n    here  {:x?}\n    there {wanted:x?}", before.0[17], before.0[18], bus.seen).unwrap();
            }
        }
    }
    (counts, text)
}

#[test]
fn does_as_the_vectors_say() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m68000-tests");
    let Ok(files) = std::fs::read_dir(&folder) else {
        return println!("not there: scripts/m68000-tests.sh fetches them");
    };
    let only = std::env::var("ONLY").ok();
    let mut paths: Vec<_> = files.map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "bin")).collect();
    paths.sort();
    let show = if only.is_some() { 4 } else { 1 };
    let results: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = paths
            .iter()
            .filter(|p| only.as_ref().is_none_or(|o| p.file_name().unwrap().to_string_lossy().starts_with(&**o)))
            .map(|p| (p, s.spawn(move || file(&std::fs::read(p).unwrap(), show))))
            .collect();
        all.into_iter().map(|(p, t)| (p.file_name().unwrap().to_string_lossy().replace(".json.bin", ""), t.join().unwrap())).collect()
    });
    let mut all = [0; 4];
    for (name, (counts, text)) in &results {
        (0..4).for_each(|i| all[i] += counts[i]);
        if counts[1] + counts[3] > 0 {
            println!("{name}: {} of {} wrong, with address errors {} of {}\n{}", counts[1], counts[0], counts[3], counts[2], if only.is_some() { text } else { "" });
        }
    }
    println!("{} of {} wrong, with address errors {} of {}", all[1], all[0], all[3], all[2]);
    assert_eq!((all[1], all[3]), (0, 0));
}
