//! Compares the processor with the public tests of single instructions (SingleStepTests/65x02, MIT), the files of `6502/v1`, which may be cut off:
//! `cargo run --release -p flyback-a2600 --example singles FOLDER/*.json`

use std::collections::HashMap;

use flyback_a2600::cpu::{Bus, Cpu};

#[derive(Default)]
struct Log {
    ram: HashMap<u16, u8>,
    did: Vec<(u16, u8, bool)>,
}

impl Bus for Log {
    fn read(&mut self, at: u16) -> u8 {
        let value = self.ram.get(&at).copied().unwrap_or(0);
        self.did.push((at, value, false));
        value
    }
    fn write(&mut self, at: u16, value: u8) {
        self.ram.insert(at, value);
        self.did.push((at, value, true));
    }
}

/// All numbers of a part, in their order, and whether "write" comes behind each.
fn numbers(part: &str) -> Vec<u32> {
    part.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).map(|n| n.parse().expect("a number")).collect()
}

fn state(part: &str) -> (Cpu, Vec<(u16, u8)>) {
    let n = numbers(part);
    let mut cpu = Cpu::default();
    (cpu.pc, cpu.s, cpu.a, cpu.x, cpu.y) = (n[0] as u16, n[1] as u8, n[2] as u8, n[3] as u8, n[4] as u8);
    cpu.set_flags(n[5] as u8);
    (cpu, n[6..].as_chunks::<2>().0.iter().map(|[at, v]| (*at as u16, *v as u8)).collect())
}

fn main() {
    let (mut bad, mut all) = (0, 0);
    for path in std::env::args().skip(1) {
        let text = String::from_utf8_lossy(&std::fs::read(&path).expect("a file")).into_owned();
        let (mut wrong, mut count, mut first) = (0, 0, String::new());
        for line in text.lines().filter(|l| l.contains("\"cycles\"") && l.trim_end().trim_end_matches(',').ends_with("}")) {
            let (_, rest) = line.split_once("\"initial\"").expect("a test");
            let (initial, rest) = rest.split_once("\"final\"").expect("a test");
            let (last, cycles) = rest.split_once("\"cycles\"").expect("a test");
            let ((mut cpu, ram), (want, after)) = (state(initial), state(last));
            let before = cpu.clone();
            let mut log = Log { ram: ram.into_iter().collect(), ..Log::default() };
            cpu.step(&mut log);
            let writes = cycles.matches("\"read\"").count() + cycles.matches("\"write\"").count();
            let kinds = cycles.split('"').filter(|w| *w == "read" || *w == "write").map(|w| w == "write");
            let want_did: Vec<_> = numbers(cycles).as_chunks::<2>().0.iter().zip(kinds).map(|([at, v], w)| (*at as u16, *v as u8, w)).collect();
            assert_eq!(writes, want_did.len());
            let same = if cpu.jammed { true } else { cpu.flags() == want.flags() && (cpu.a, cpu.x, cpu.y, cpu.s, cpu.pc) == (want.a, want.x, want.y, want.s, want.pc) && log.did == want_did && after.iter().all(|(at, v)| log.ram.get(at) == Some(v)) };
            count += 1;
            wrong += !same as u32;
            if !same && first.is_empty() {
                first = format!("\n  from {before:x?}\n  is   {cpu:x?}\n  want {want:x?}\n  did  {:x?}\n  want {want_did:x?}", log.did);
            }
        }
        if wrong > 0 {
            println!("{path}: {wrong} of {count} wrong{first}");
        }
        (bad, all) = (bad + wrong, all + count);
    }
    println!("{bad} of {all} are not as they should be");
    std::process::exit((bad > 0) as i32);
}
