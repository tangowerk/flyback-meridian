//! The processor against the vectors of `scripts/80386-tests.sh`, taken from a real 386: registers and memory after one instruction in
//! real mode, whether it worked or was an exception. Without them it only says so.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use luneo_beam_pc486::flags::{AF, CF, OF, PF, SF, ZF};
use luneo_beam_pc486::{Bus, Cpu, Map};

/// 16 MB of memory and nothing at the ports.
struct Plain;

impl Bus for Plain {
    fn map(&self, page: u32) -> Map {
        Map::Ram((page & 0xFFF) << 12)
    }
    fn read(&mut self, _: &mut [u8], _: u32, _: u8, _: &mut u64) -> u32 {
        !0
    }
    fn write(&mut self, _: &mut [u8], _: u32, _: u8, _: u32, _: &mut u64) {}
    fn input(&mut self, _: u16, _: u8, _: &mut u64) -> u32 {
        !0
    }
    fn output(&mut self, _: &mut [u8], _: u16, _: u8, _: u32, _: &mut u64) -> bool {
        true
    }
    fn acknowledge(&mut self) -> u8 {
        0
    }
}

const NAMES: [&str; 20] = ["cr0", "cr3", "eax", "ebx", "ecx", "edx", "esi", "edi", "ebp", "esp", "cs", "ds", "es", "fs", "gs", "ss", "eip", "eflags", "dr6", "dr7"];
const EFLAGS: usize = 17;
/// EAX to ESP as the processor numbers them.
const GENERAL: [usize; 8] = [0, 3, 1, 2, 6, 7, 5, 4];
const SEGMENTS: [usize; 6] = [1, 3, 0, 4, 5, 2];

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// The parts of a file or of one of its parts.
fn chunks(mut b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        (b.len() >= 8).then(|| {
            let len = u32_at(b, 4) as usize;
            let (this, rest) = b.split_at(8 + len);
            b = rest;
            (&this[..4], &this[8..])
        })
    })
}

#[derive(Default)]
struct State {
    registers: [Option<u32>; 20],
    memory: Vec<(u32, u8)>,
}

fn state(b: &[u8]) -> State {
    let mut s = State::default();
    for (id, b) in chunks(b) {
        match id {
            b"RG32" => {
                let (mask, mut at) = (u32_at(b, 0), 4);
                for (i, r) in s.registers.iter_mut().enumerate() {
                    if mask >> i & 1 != 0 {
                        *r = Some(u32_at(b, at));
                        at += 4;
                    }
                }
            }
            b"RAM " => s.memory = b[4..].as_chunks::<5>().0.iter().map(|e| (u32_at(e, 0) & 0xFF_FFFF, e[4])).collect(),
            _ => {}
        }
    }
    s
}

/// Behind the prefixes: whether addresses have 32 bits, and the instruction.
fn without_prefixes(mut bytes: &[u8]) -> (bool, &[u8]) {
    let mut wide = false;
    while let [0x26 | 0x2E | 0x36 | 0x3E | 0x64..=0x67 | 0xF0 | 0xF2 | 0xF3, rest @ ..] = bytes {
        wide |= bytes[0] == 0x67;
        bytes = rest;
    }
    (wide, bytes)
}

/// An address without an index, but with a factor for it: Intel calls that undefined, and a 386 does something else than all after it.
fn is_odd_address(bytes: &[u8]) -> bool {
    let (wide, b) = without_prefixes(bytes);
    let (two, op) = if b[0] == 0x0F { (true, b[1]) } else { (false, b[0]) };
    let modes = if two { !matches!(op, 0x80..=0x8F | 0xA0..=0xA2 | 0xA8..=0xAA | 0xC8..=0xCF | 0x06) } else { matches!(op, 0x00..=0x3F if op & 7 < 4) || matches!(op, 0x62 | 0x63 | 0x69 | 0x6B | 0x80..=0x8F | 0xC0 | 0xC1 | 0xC4..=0xC7 | 0xD0..=0xD3 | 0xF6 | 0xF7 | 0xFE | 0xFF) };
    let at = 1 + two as usize;
    wide && modes && b[at] < 0xC0 && b[at] & 7 == 4 && b[at + 1] >> 3 & 7 == 4 && b[at + 1] >> 6 != 0
}

/// What the 386EX of the tests does and a PC needn't.
fn is_special(name: &str, bytes: &[u8], from: &State, to: &State, exception: bool) -> bool {
    let start = (from.registers[10].unwrap() << 4) + from.registers[16].unwrap();
    match name {
        // It has devices of its own at some ports.
        "E4" | "E5" | "66E5" => matches!(bytes[bytes.len() - 2], 0x1C..=0x23),
        // How far it comes with all registers before it notices the end of the stack.
        "60" | "6660" | "61" | "6661" if exception => true,
        // Some quotients that don't fit into a byte become 80h instead of an exception.
        "F6.7" | "67F6.7" if !exception && to.registers[2].is_some_and(|eax| eax & 0xFF == 0x80) => true,
        // Too long and wrong for a second reason.
        _ if bytes[0] == 0xF0 || bytes.len() > 16 => bytes.len() > 16,
        // It overwrites the HLT behind it, which is already in the processor.
        _ => name.ends_with(['5', 'B']) && bytes[0] == 0xF3 && to.memory.iter().any(|m| m.0 == start + bytes.len() as u32 - 1),
    }
}

/// Flags that no manual promises after this instruction.
fn open(bytes: &[u8], cl: u32) -> u32 {
    let (_, b) = without_prefixes(bytes);
    let narrow = !bytes[..bytes.len() - b.len()].contains(&0x66);
    let group = b[1] >> 3 & 7;
    let shift = |count: u32, size: u32| {
        let count = count & 31;
        let more = if count == 1 { 0 } else { OF };
        match group {
            _ if count == 0 => 0,
            0..=3 => more,
            7 => AF,
            // The last bit shifted out is one that never was there.
            _ => more | AF | if count > size { CF } else { 0 },
        }
    };
    let word = if narrow { 16 } else { 32 };
    match b[0] {
        0x08..=0x0D | 0x20..=0x25 | 0x30..=0x35 | 0x84 | 0x85 | 0xA8 | 0xA9 => AF,
        0x80..=0x83 if matches!(group, 1 | 4 | 6) => AF,
        0x27 | 0x2F => OF,
        0x37 | 0x3F => OF | SF | ZF | PF,
        0xD4 if b[1] == 0 => 0x8D5,
        0xD4 | 0xD5 => OF | AF | CF,
        0x69 | 0x6B => SF | ZF | AF | PF,
        0xC0 => shift(b[b.len() - 2] as u32, 8),
        0xC1 => shift(b[b.len() - 2] as u32, word),
        0xD0 | 0xD1 => shift(1, 8),
        0xD2 => shift(cl, 8),
        0xD3 => shift(cl, word),
        0xF6 | 0xF7 => [AF, AF, 0, 0, SF | ZF | AF | PF, SF | ZF | AF | PF, 0x8D5, 0x8D5][group as usize],
        0x0F => match b[1] {
            0xA3 | 0xAB | 0xB3 | 0xBB | 0xBA => OF | SF | AF | PF,
            0xAF => SF | ZF | AF | PF,
            0xBC | 0xBD => OF | SF | AF | PF | CF,
            0xA4 | 0xA5 | 0xAC | 0xAD => {
                let count = if b[1] & 1 == 0 { b[b.len() - 2] as u32 } else { cl } & 31;
                if count > word { 0x8D5 } else if count > 1 { OF | AF } else if count == 1 { AF } else { 0 }
            }
            _ => 0,
        },
        _ => 0,
    }
}

fn registers(cpu: &Cpu<Plain>) -> [u32; 20] {
    let mut r = [0; 20];
    r[..2].copy_from_slice(&[cpu.cr0, cpu.cr3]);
    for (i, &n) in GENERAL.iter().enumerate() {
        r[2 + i] = cpu.r[n];
    }
    for (i, &n) in SEGMENTS.iter().enumerate() {
        r[10 + i] = cpu.selector(n) as u32;
    }
    (r[16], r[17], r[18], r[19]) = (cpu.eip, cpu.eflags(), cpu.dr[6], cpu.dr[7]);
    r
}

fn unpack(path: &Path) -> Vec<u8> {
    let b = std::fs::read(path).unwrap();
    // Behind the head there may be the file's name.
    let mut at = 10;
    if b[3] & 8 != 0 {
        at += b[at..].iter().position(|&c| c == 0).unwrap() + 1;
    }
    miniz_oxide::inflate::decompress_to_vec(&b[at..]).unwrap()
}

/// How many were run, and what was wrong.
fn file(cpu: &mut Cpu<Plain>, path: &Path) -> (usize, Vec<String>) {
    let name = path.file_name().unwrap().to_str().unwrap().trim_end_matches(".MOO.gz");
    let data = unpack(path);
    let (mut run, mut wrong) = (0, Vec::new());
    for (id, test) in chunks(&data) {
        if id != b"TEST" {
            continue;
        }
        let (mut text, mut bytes, mut from, mut to, mut pushed) = (String::new(), &[][..], State::default(), State::default(), None);
        for (id, b) in chunks(&test[4..]) {
            match id {
                b"NAME" => text = String::from_utf8_lossy(&b[4..]).into_owned(),
                b"BYTS" => bytes = &b[4..],
                b"INIT" => from = state(b),
                b"FINA" => to = state(b),
                b"EXCP" => pushed = Some(u32_at(b, 1)),
                _ => {}
            }
        }
        if is_odd_address(bytes) || is_special(name, bytes, &from, &to, pushed.is_some()) {
            continue;
        }
        run += 1;
        let start = from.registers.map(|r| r.unwrap_or(0));
        cpu.reset();
        for (i, &n) in GENERAL.iter().enumerate() {
            cpu.r[n] = start[2 + i];
        }
        for (i, &n) in SEGMENTS.iter().enumerate() {
            cpu.set_real(n, start[10 + i] as u16);
        }
        cpu.eip = start[16];
        // A 386 has no flag above VM, but shows ones there.
        cpu.set_eflags(start[EFLAGS] & 0x3_FFFF);
        (cpu.cr0, cpu.cr3, cpu.dr[6], cpu.dr[7]) = (start[0], start[1], start[18], start[19]);
        for &(at, v) in &from.memory {
            cpu.mem[at as usize] = v;
        }
        // A HLT waits behind the instruction and at every place it may jump to.
        let until = cpu.count + 200_000;
        while !cpu.halted && !cpu.shut_down && cpu.count < until {
            cpu.run(until);
        }
        let open = open(bytes, start[4] & 0xFF);
        let mut found = String::new();
        let got = registers(cpu);
        for i in 2..18 {
            let mut want = to.registers[i].unwrap_or(start[i]);
            if name == "6661" && i == 9 {
                // It takes the upper half of ESP from the stack. No manual says so.
                want = want & 0xFFFF | start[i] & 0xFFFF_0000;
            }
            let differ = (want ^ got[i]) & if i == EFLAGS { 0xFFD7 & !open } else { !0 };
            if differ != 0 {
                found += &format!(" {} {:x} not {want:x}", NAMES[i], got[i]);
                if i == EFLAGS {
                    found += &format!(" (flags {differ:x})");
                }
            }
        }
        for &(at, v) in &to.memory {
            let mut mask = 0xFF;
            if let Some(p) = pushed
                && at.wrapping_sub(p) < 2
            {
                mask = !(open >> (8 * (at - p))) as u8;
            }
            let is = cpu.mem[at as usize];
            if (is ^ v) & mask != 0 {
                found += &format!(" [{at:x}] {is:x} not {v:x}{}", if pushed.is_some_and(|p| at.wrapping_sub(p) < 2) { " (pushed flags)" } else { "" });
            }
        }
        if !found.is_empty() {
            if std::env::var("SHOW").is_ok() {
                println!("{:x?}\n{:x?}\n{:x?}\n{:x?}", from.registers, from.memory, to.registers, to.memory);
            }
            wrong.push(format!("{name} {text} {bytes:02x?}{}:{found}", if pushed.is_some() { " exception" } else { "" }));
        }
        for &(at, _) in from.memory.iter().chain(&to.memory) {
            cpu.mem[at as usize] = 0;
        }
    }
    (run, wrong)
}

#[test]
fn vectors() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/80386-tests/vectors");
    let Ok(all) = std::fs::read_dir(folder) else {
        return println!("not there: scripts/80386-tests.sh fetches them");
    };
    let only = std::env::var("ONLY").unwrap_or_default();
    let mut paths: Vec<PathBuf> = all.map(|e| e.unwrap().path()).filter(|p| p.to_str().unwrap().ends_with(".MOO.gz")).filter(|p| only.is_empty() || p.file_name().unwrap().to_str().unwrap().starts_with(&only)).collect();
    paths.sort();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let mut results: Vec<(usize, usize, Vec<String>)> = std::thread::scope(|s| {
        let work = || {
            let mut cpu = Cpu::new(Plain, luneo_beam_pc486::memory(16 << 20));
            let mut done = Vec::new();
            while let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) {
                let (run, wrong) = file(&mut cpu, path);
                done.push((paths.iter().position(|p| p == path).unwrap(), run, wrong));
            }
            done
        };
        let all: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    results.sort_by_key(|r| r.0);
    let (run, wrong) = results.iter().fold((0, 0), |(a, b), r| (a + r.1, b + r.2.len()));
    for (_, run, wrong) in results.iter().filter(|r| !r.2.is_empty()) {
        println!("{:5} of {run:5} {}", wrong.len(), wrong[0]);
    }
    println!("{run} run, {wrong} wrong");
    assert!(run > 0 && wrong == 0);
}
