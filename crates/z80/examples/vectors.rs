//! Compares the processor with published test vectors, a file of 1000 cases for each instruction (`scripts/fetch-z80-tests.sh FOLDER`):
//! `cargo run --release -p flyback-z80 --example vectors FILE.json ...`

use flyback_z80::{Bus, Z80};
use std::collections::BTreeMap;

/// As much of JSON as is in there.
#[derive(Debug, PartialEq)]
enum Json {
    Null,
    Number(u32),
    Text(String),
    List(Vec<Json>),
    Map(BTreeMap<String, Json>),
}

struct Reader<'a>(&'a [u8], usize);

impl Reader<'_> {
    fn next(&mut self) -> u8 {
        while self.0[self.1].is_ascii_whitespace() || matches!(self.0[self.1], b',' | b':') {
            self.1 += 1;
        }
        self.0[self.1]
    }

    fn value(&mut self) -> Json {
        match self.next() {
            b'{' => {
                self.1 += 1;
                let mut map = BTreeMap::new();
                while self.next() != b'}' {
                    let Json::Text(name) = self.value() else { panic!("a name") };
                    map.insert(name, self.value());
                }
                self.1 += 1;
                Json::Map(map)
            }
            b'[' => {
                self.1 += 1;
                let mut list = Vec::new();
                while self.next() != b']' {
                    list.push(self.value());
                }
                self.1 += 1;
                Json::List(list)
            }
            b'"' => {
                let from = self.1 + 1;
                self.1 = from + self.0[from..].iter().position(|b| *b == b'"').unwrap() + 1;
                Json::Text(String::from_utf8_lossy(&self.0[from..self.1 - 1]).into())
            }
            b'n' => {
                self.1 += 4;
                Json::Null
            }
            _ => {
                let from = self.1;
                while self.0[self.1].is_ascii_digit() {
                    self.1 += 1;
                }
                Json::Number(std::str::from_utf8(&self.0[from..self.1]).unwrap().parse().unwrap())
            }
        }
    }
}

impl Json {
    fn at(&self, name: &str) -> &Json {
        let Json::Map(map) = self else { panic!("{name} of {self:?}") };
        map.get(name).unwrap_or(&Json::Null)
    }

    fn number(&self) -> u32 {
        if let Json::Number(n) = self { *n } else { 0 }
    }

    fn list(&self) -> &[Json] {
        if let Json::List(all) = self { all } else { &[] }
    }
}

struct Memory {
    ram: Vec<u8>,
    ports: Vec<(u32, u32, bool)>,
    inputs: Vec<u8>,
    /// What was on the address lines in each clock.
    lines: Vec<u32>,
}

impl Memory {
    fn pass(&mut self, at: u16, clocks: usize) {
        self.lines.resize(self.lines.len() + clocks, at.into());
    }
}

impl Bus for Memory {
    fn read(&mut self, at: u16) -> u8 {
        self.pass(at, 3);
        self.ram[at as usize]
    }
    fn write(&mut self, at: u16, value: u8) {
        self.pass(at, 3);
        self.ram[at as usize] = value;
    }
    fn fetch(&mut self, at: u16) -> u8 {
        self.pass(at, 2);
        // The refresh, which isn't told.
        self.lines.extend([REFRESH; 2]);
        self.ram[at as usize]
    }
    fn idle(&mut self, at: u16, clocks: u32) {
        self.pass(at, clocks as usize);
    }
    fn halt(&mut self, at: u16) {
        self.pass(at, 4);
    }
    fn input(&mut self, port: u16) -> u8 {
        self.pass(port, 4);
        let value = self.inputs.pop().unwrap_or(0xFF);
        self.ports.push((port.into(), value.into(), false));
        value
    }
    fn output(&mut self, port: u16, value: u8) {
        self.pass(port, 4);
        self.ports.push((port.into(), value.into(), true));
    }
}

const REFRESH: u32 = 1 << 16;

fn state(s: &Json) -> Z80 {
    let n = |name| s.at(name).number();
    Z80 {
        a: n("a") as u8,
        f: n("f") as u8,
        r: ["b", "c", "d", "e", "h", "l"].map(|r| n(r) as u8),
        ix: n("ix") as u16,
        iy: n("iy") as u16,
        sp: n("sp") as u16,
        pc: n("pc") as u16,
        i: n("i") as u8,
        refresh: n("r") as u8,
        other: ["af_", "bc_", "de_", "hl_"].map(|r| n(r) as u16),
        wz: n("wz") as u16,
        iff1: n("iff1") == 1,
        iff2: n("iff2") == 1,
        mode: n("im") as u8,
        halted: false,
        after_ei: n("ei") == 1,
        q: n("q") as u8,
    }
}

fn main() {
    let (mut files, mut wrong) = (0, 0);
    for file in std::env::args().skip(1) {
        let data = std::fs::read(&file).expect("a file");
        let all = Reader(&data, 0).value();
        let (mut bad, mut first) = (0, None);
        for case in all.list() {
            let (before, after) = (case.at("initial"), case.at("final"));
            let mut memory = Memory { ram: vec![0; 1 << 16], ports: Vec::new(), inputs: Vec::new(), lines: Vec::new() };
            before.at("ram").list().iter().for_each(|b| memory.ram[b.list()[0].number() as usize] = b.list()[1].number() as u8);
            let ports: Vec<_> = case.at("ports").list().iter().map(|p| (p.list()[0].number(), p.list()[1].number(), p.list()[2] == Json::Text("w".into()))).collect();
            memory.inputs = ports.iter().rev().filter(|p| !p.2).map(|p| p.1 as u8).collect();
            let mut z80 = state(before);
            let clocks = z80.step(&mut memory);
            let halted = std::mem::take(&mut z80.halted);
            let want = state(after);
            // The vectors stay on the HALT itself, this one is behind it.
            if halted && want.pc == z80.pc.wrapping_sub(1) {
                z80.pc = want.pc;
            }
            let ram = after.at("ram").list().iter().all(|b| memory.ram[b.list()[0].number() as usize] == b.list()[1].number() as u8);
            let time = case.at("cycles").list().len() as u32;
            // In each clock the address that is on the lines: that is what a machine whose memory isn't always free goes by.
            let lines = case.at("cycles").list().iter().zip(&memory.lines).all(|(want, is)| *is == REFRESH || want.list()[0] == Json::Null || want.list()[0].number() == *is);
            if !lines || memory.lines.len() != clocks as usize || z80 != want || !ram || clocks != time || ports != memory.ports {
                bad += 1;
                first.get_or_insert_with(|| format!("{:?}: {clocks} clocks of {time}, ram {ram}, lines {lines} ({}), ports {}\n  is   {z80:X?}\n  want {want:X?}\n  from {:X?}", case.at("name"), memory.lines.len(), ports == memory.ports, state(before)));
            }
        }
        files += 1;
        if let Some(first) = first {
            wrong += 1;
            println!("{file}: {bad} of {} wrong. {first}", all.list().len());
        }
    }
    println!("{wrong} of {files} files with something wrong");
    std::process::exit((wrong > 0) as i32);
}
