//! Compares both processors with the public tests of single instructions (SingleStepTests, MIT), which scripts/fetch-snes-tests.sh fetches and packs:
//! `cargo run --release -p luneo-beam-snes --example singles FOLDER/65816/*.bin FOLDER/spc700/*.bin`

use std::collections::HashMap;

use luneo_beam_snes::cpu::{Bus, Cpu};
use luneo_beam_snes::spc::Spc;

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn n<const N: usize>(&mut self) -> [u8; N] {
        let (now, rest) = self.0.split_first_chunk::<N>().expect("a whole file");
        self.0 = rest;
        *now
    }
    fn b(&mut self) -> u8 {
        self.n::<1>()[0]
    }
    fn w(&mut self) -> u16 {
        u16::from_le_bytes(self.n())
    }
    fn d(&mut self) -> u32 {
        u32::from_le_bytes(self.n())
    }
    fn ram(&mut self) -> Vec<(u32, u8)> {
        (0..self.w()).map(|_| (self.d(), self.b())).collect()
    }
    /// 0: nothing, 1: read, 2: written.
    fn cycles(&mut self) -> Vec<(u8, u32, u8)> {
        (0..self.w()).map(|_| (self.b(), self.d(), self.b())).collect()
    }
}

#[derive(Default)]
struct Log {
    ram: HashMap<u32, u8>,
    did: Vec<(u8, u32, u8)>,
}

impl Bus for Log {
    fn read(&mut self, at: u32) -> u8 {
        let value = self.ram.get(&at).copied().unwrap_or(0);
        self.did.push((1, at, value));
        value
    }
    fn write(&mut self, at: u32, value: u8) {
        self.ram.insert(at, value);
        self.did.push((2, at, value));
    }
    fn idle(&mut self) {
        self.did.push((0, 0, 0));
    }
}

/// Of both processors: the registers, and one instruction.
trait Processor: Clone + PartialEq + std::fmt::Debug {
    fn read(r: &mut Reader) -> Self;
    fn step(&mut self, log: &mut Log);
    /// Not in the tests.
    fn take(&mut self, other: &Self);
    /// Moves many bytes with one instruction, or waits: its tests go on.
    fn repeats(op: u8) -> bool;
}

impl Processor for Cpu {
    fn read(r: &mut Reader) -> Self {
        let mut cpu = Cpu { pc: r.w(), s: r.w(), a: r.w(), x: r.w(), y: r.w(), d: r.w(), ..Cpu::default() };
        let p = r.b();
        (cpu.db, cpu.pb, cpu.e) = (r.b(), r.b(), r.b() != 0);
        cpu.set_flags(p);
        cpu
    }
    fn step(&mut self, log: &mut Log) {
        self.step(log);
    }
    fn take(&mut self, other: &Self) {
        (self.i_then, self.waits, self.stopped) = (other.i_then, other.waits, other.stopped);
    }
    fn repeats(op: u8) -> bool {
        matches!(op, 0x44 | 0x54 | 0xCB | 0xDB)
    }
}

impl Processor for Spc {
    fn read(r: &mut Reader) -> Self {
        let mut spc = Spc { pc: r.w(), a: r.b(), x: r.b(), y: r.b(), sp: r.b(), ..Spc::default() };
        spc.set_flags(r.b());
        spc
    }
    fn step(&mut self, log: &mut Log) {
        self.step(log);
    }
    fn take(&mut self, other: &Self) {
        self.stopped = other.stopped;
    }
    fn repeats(op: u8) -> bool {
        matches!(op, 0xEF | 0xFF)
    }
}

/// How many are wrong, and how many there are.
fn check<P: Processor>(path: &str) -> (u32, u32) {
    let data = std::fs::read(path).expect("a file");
    let mut r = Reader(&data);
    let (mut wrong, mut late, mut first) = (0, 0, String::new());
    let count = r.d();
    for i in 0..count {
        let mut cpu = P::read(&mut r);
        let mut log = Log { ram: r.ram().into_iter().collect(), ..Log::default() };
        let before = cpu.clone();
        let mut want = P::read(&mut r);
        let ram = r.ram();
        let cycles = r.cycles();
        cpu.step(&mut log);
        while log.did.len() < cycles.len() && P::repeats(log.did[0].2) {
            cpu.step(&mut log);
        }
        want.take(&cpu);
        let same = cpu == want && ram.iter().all(|(at, v)| log.ram.get(at) == Some(v));
        // Reading what isn't needed, or writing the old value once more, is a pause here if nothing can notice it.
        let timed = log.did.len() == cycles.len() && log.did.iter().zip(&cycles).all(|(is, want)| is == want || is.0 == 0 || want.0 == 0 && is.0 == 1);
        wrong += !same as u32;
        late += (same && !timed) as u32;
        if (!same || !timed) && first.is_empty() {
            first = format!("test {i}\n  from {before:x?}\n  is   {cpu:x?}\n  want {want:x?}\n  did  {:x?}\n  want {cycles:x?}\n  ram {ram:x?}", log.did);
        }
    }
    if wrong + late > 0 {
        println!("{path}: {wrong} wrong, {late} with other cycles; {first}");
    }
    (wrong + late, count)
}

fn main() {
    let all: Vec<_> = std::env::args().skip(1).map(|path| if path.contains("700") { check::<Spc>(&path) } else { check::<Cpu>(&path) }).collect();
    let (bad, count) = all.iter().fold((0, 0), |(b, c), (bad, count)| (b + bad, c + count));
    println!("{bad} of {count} are not as they should be");
    std::process::exit((bad > 0) as i32);
}
