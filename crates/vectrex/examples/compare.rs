//! Random programs for the processor and the timers, to compare with somebody else's machine: `compare BIOS SEED OUT` writes OUT.vec, a cartridge
//! with some hundred of them, and OUT.txt, all that it writes to memory here. `tools/vectrex/compare.py` runs it elsewhere and looks for differences.
//!
//! Each of them sets all registers, does one instruction, and writes the registers and a timer to memory. What would reach anything else than
//! memory and cartridge is left out: elsewhere there may be something else.

use std::fmt::Write;

use luneo_beam_vectrex::cpu::{Bus, Cpu};
use luneo_beam_vectrex::{Board, Vectrex};

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn byte(&mut self) -> u8 {
        // Those at the edges are worth more.
        match self.below(4) {
            0 => [0, 1, 0x7F, 0x80, 0x81, 0xFF, 0x0F, 0x10, 0x99, 0x9A][self.below(10) as usize],
            _ => self.next() as u8,
        }
    }
}

struct Watched<'a> {
    board: &'a mut Board,
    out: Option<&'a mut String>,
    strange: bool,
    /// What the cartridge has behind this isn't written yet.
    end: u16,
}

impl Bus for Watched<'_> {
    fn read(&mut self, at: u16) -> u8 {
        self.strange |= !matches!(at, 0xC800..0xCC00 | 0xD008 | 0xD009 | 0xE000..) && at >= self.end;
        self.board.read(at)
    }

    fn write(&mut self, at: u16, v: u8) {
        self.strange |= !matches!(at, 0..0x8000 | 0xC800..0xCBF2 | 0xD008 | 0xD009 | 0xD00E | 0xCBF2..0xCBFE);
        if let (Some(out), 0xC800..0xD000) = (&mut self.out, at) {
            writeln!(out, "{at:04x} {v:02x} {}", self.board.now()).unwrap();
        }
        self.board.write(at, v);
    }

    fn idle(&mut self) {
        self.board.idle();
    }

    fn irq(&mut self) -> bool {
        self.board.irq()
    }

    fn firq(&mut self) -> bool {
        self.board.firq()
    }
}

const SLED: usize = 24;

struct Trial {
    code: Vec<u8>,
    /// Where the instruction is.
    middle: usize,
}

fn trial(r: &mut Random, at: usize) -> Trial {
    let mut code = Vec::new();
    let ram = |r: &mut Random| 0xC890 + r.below(0x2E0) as u16;
    let word = |code: &mut Vec<u8>, v: u16| code.extend(v.to_be_bytes());
    // Data first, jumped over.
    let mut data: Vec<u8> = (0..14).map(|_| r.byte()).collect();
    // CC A B DP X Y other PC
    let on_user = r.below(2) == 0;
    let irq = r.below(5) == 0;
    let interrupts = if irq { 0 } else { 0x50 };
    data[0] = data[0] & 0xAF | interrupts;
    data[3] = 0xC8 + r.below(4) as u8;
    let (x, y, other) = (ram(r), ram(r), ram(r));
    data[4..6].copy_from_slice(&x.to_be_bytes());
    data[6..8].copy_from_slice(&y.to_be_bytes());
    data[8..10].copy_from_slice(&other.to_be_bytes());
    let data_at = at + 2;
    let kind = r.below(100);
    let mut op: Vec<u8> = Vec::new();
    // The instruction, whose bytes behind the first ones may be anything.
    let prefix = match r.below(6) {
        0 => Some(0x10),
        1 => Some(0x11),
        _ => None,
    };
    // Only what is in the data sheet: for the rest there is more than one opinion.
    let opcode = loop {
        let opcode = r.next() as u8;
        let in_sheet = match (prefix, opcode) {
            (None, 0x10 | 0x11 | 0x01 | 0x02 | 0x05 | 0x0B | 0x14 | 0x15 | 0x18 | 0x1B | 0x38 | 0x3E | 0x87 | 0x8F | 0xC7 | 0xCD | 0xCF) => false,
            (None, 0x40..0x80) => !matches!(opcode & 15, 1 | 2 | 5 | 11) && !matches!(opcode, 0x4E | 0x5E),
            (None, _) => true,
            (Some(0x10), 0x21..0x30 | 0x3F) => true,
            (Some(0x10), 0x80..) => matches!(opcode & 0x4F, 3 | 12 | 14 | 15 | 0x4E | 0x4F) && !matches!(opcode, 0x8F | 0xCF),
            (Some(0x11), 0x3F) => true,
            (Some(0x11), 0x80..) => matches!(opcode & 0x4F, 3 | 12),
            _ => false,
        };
        if in_sheet {
            break opcode;
        }
    };
    op.extend(prefix);
    op.push(opcode);
    code.extend([0x20, data.len() as u8]);
    let set = 3 + 3 + 2 + 5 + 5 + if irq { 5 } else { 0 };
    let middle = 2 + data.len() + set;
    let pointer = match kind {
        0..60 => ram(r),
        _ => (at + middle) as u16 + 6 + r.below(8) as u16,
    };
    match opcode >> 4 {
        2 if prefix.is_some() => op.extend([0, r.below(12) as u8]),
        2 => op.push(r.below(12) as u8),
        1 | 8 if matches!(opcode, 0x16 | 0x17) => op.extend([0, r.below(12) as u8]),
        8 if opcode == 0x8D => op.push(r.below(12) as u8),
        0x3 if matches!(opcode, 0x34..=0x37) => op.push(r.next() as u8),
        0x3 if opcode == 0x3C => op.push(0xEF & r.byte()),
        6 | 0xA | 0xE | 3 if !(0x34..0x60).contains(&opcode) => {
            let post = loop {
                let post = r.next() as u8;
                if post & 0x80 == 0 || !matches!(post & 0x1F, 7 | 10 | 14 | 15 | 16 | 18 | 23 | 26 | 30) && (post & 0x1F != 0x1F || post == 0x9F) {
                    break post;
                }
            };
            op.push(post);
            match post & 0x8F {
                0x8F => op.extend(pointer.to_be_bytes()),
                0x88 | 0x8C => op.push(r.byte()),
                0x89 | 0x8D => op.extend([r.byte(), r.byte()]),
                _ => {}
            }
        }
        7 | 0xB | 0xF => op.extend(pointer.to_be_bytes()),
        4 | 5 => {}
        1 if !matches!(opcode, 0x1A | 0x1C | 0x1E | 0x1F) => {}
        3 => {}
        8 | 0xC if matches!(opcode & 15, 3 | 12 | 14) => op.extend([r.byte(), r.byte()]),
        _ => op.push(r.byte()),
    }
    let back = (at + middle + op.len() + 2) as u16;
    data[10..12].copy_from_slice(&back.to_be_bytes());
    if r.below(4) == 0 {
        // For those that come back from somewhere.
        data[1..3].copy_from_slice(&back.to_be_bytes());
    }
    code.extend(&data);
    // Timer 2: how long all of it takes.
    let t = if irq { 30 + r.below(60) as u8 } else { 0xFF };
    if irq {
        code.extend([0x86, 0xA0, 0xB7, 0xD0, 0x0E]);
    }
    code.extend([0x86, t, 0xB7, 0xD0, 0x08, 0x7F, 0xD0, 0x09]);
    if on_user {
        code.extend([0x10, 0xCE]);
        word(&mut code, data_at as u16);
        code.extend([0x35, if r.below(4) == 0 { 0x3F } else { 0x7F }]);
        code.extend([0x12; 2]);
    } else {
        code.push(0xCE);
        word(&mut code, data_at as u16);
        code.extend([0x37, 0x7F]);
        code.extend([0x12; 3]);
    }
    while code.len() < middle {
        code.push(0x12);
    }
    let middle = code.len();
    code.extend(op);
    code.extend([0x12; SLED]);
    Trial { code, middle }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bios = std::fs::read(&args[0]).unwrap();
    let mut r = Random(args[1].parse::<u64>().unwrap() * 0x9E37_79B9 + 88172645463325252);
    let mut cart = b"g GCE 1983\x80\xFD\x0D\xF8\x50\x20\xC0TEST\x80\0".to_vec();
    // The handler of all interrupts, then the beginning: no interrupts, vectors, memory of which each two bytes are an address in it.
    cart.extend([0x7E, 0, 0]);
    let handler = cart.len() as u16;
    cart.extend([0x34, 0x02, 0xB6, 0xD0, 0x08, 0x35, 0x02, 0x3B]);
    let start = cart.len() as u16;
    let jump = handler as usize - 2;
    cart[jump..jump + 2].copy_from_slice(&start.to_be_bytes());
    cart.extend([0x1A, 0x50, 0x86, 0x7F, 0xB7, 0xD0, 0x0E]);
    for vector in [0xCBF2u16, 0xCBF5, 0xCBF8, 0xCBFB] {
        cart.extend([0x86, 0x7E, 0xB7]);
        cart.extend(vector.to_be_bytes());
        cart.push(0xCC);
        cart.extend(handler.to_be_bytes());
        cart.push(0xFD);
        cart.extend((vector + 1).to_be_bytes());
    }
    // LDX #C800; loop: TFR X,D; ANDA..: bytes C8 to CB by a small sum.
    cart.extend([0x8E, 0xC8, 0x00, 0x1F, 0x10, 0x5C, 0x3D, 0x84, 0x03, 0x8B, 0xC8, 0xA7, 0x80, 0x8C, 0xCB, 0xF2, 0x26, 0xF1]);
    let first = cart.len();
    let (mut done, mut left_out) = (0, 0);
    let mut machine = Vectrex::new(&bios, &[&cart[..], &[0; 0x8000][..]].concat()[..0x8000]).unwrap();
    machine.cpu = Cpu::default();
    (machine.cpu.pc, machine.cpu.s, machine.cpu.cc) = (start, 0xCBEA, 0x50);
    let mut out = String::new();
    let run = |machine: &mut Vectrex, until: u16, most: u32, out: &mut String| {
        let mut bus = Watched { board: &mut machine.board, out: Some(out), strange: false, end: until };
        for _ in 0..most {
            if machine.cpu.pc == until {
                return !bus.strange;
            }
            machine.cpu.step(&mut bus);
        }
        false
    };
    assert!(run(&mut machine, first as u16, 100_000, &mut out));
    out.clear();
    let mut at = first;
    while at < 0x7F00 {
        let trial = trial(&mut r, at);
        let mut whole = cart.clone();
        whole.extend(&trial.code);
        let end = whole.len();
        whole.resize(0x8000, 0xFF);
        let mut with = Vectrex::new(&bios, &whole).unwrap();
        with.go_on(&machine);
        let mut more = String::new();
        let is_good = run(&mut with, end as u16, 90, &mut more) && !with.cpu.waits();
        let is_ram = |at: u16| (0xC8A0..0xCBE8).contains(&at);
        let (s, u) = (is_ram(with.cpu.s), is_ram(with.cpu.u));
        if !is_good || !s && !u {
            left_out += 1;
            continue;
        }
        // The registers, the timer, and no more interrupts.
        let mut code = trial.code.clone();
        code.extend(if s { [0x34, 0xFF] } else { [0x36, 0xFF] });
        code.extend([0xB6, 0xD0, 0x08, 0xB7, 0xC8, 0x80, 0x1A, 0x50, 0x86, 0x7F, 0xB7, 0xD0, 0x0E, 0x10, 0xCE, 0xCB, 0xE0]);
        let place = cart.len();
        cart.extend(&code);
        whole = cart.clone();
        let end = whole.len();
        whole.resize(0x8000, 0xFF);
        let mut with = Vectrex::new(&bios, &whole).unwrap();
        with.go_on(&machine);
        let mut more = String::new();
        if !run(&mut with, end as u16, 110, &mut more) {
            cart.truncate(place);
            left_out += 1;
            continue;
        }
        let op = &trial.code[trial.middle..trial.middle + 5];
        writeln!(out, "# {place:04x} {op:02x?}").unwrap();
        out += &more;
        machine = with;
        at = cart.len();
        done += 1;
    }
    // It is over: a sign, and nothing more.
    cart.extend([0x86, 0xAA, 0xB7, 0xC8, 0x80, 0x20, 0xFE]);
    cart.resize(0x8000, 0xFF);
    std::fs::write(format!("{}.vec", args[2]), cart).unwrap();
    std::fs::write(format!("{}.txt", args[2]), out).unwrap();
    println!("{done} programs, {left_out} left out");
}
