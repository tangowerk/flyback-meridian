//! The chips by their registers, without a ROM: what the systems do with them, and what nobody should.

use luneo_beam_m68040::Bus;
use luneo_beam_quadra::{Asked, Quadra, ROM, TICKS};

const VIA1: u32 = 0x50F0_0000;
const VIA2: u32 = 0x50F0_2000;
const SCSI: u32 = 0x50F1_0000;
const SOUND: u32 = 0x50F1_4000;
const VIDEO: u32 = 0xF980_0000;

struct Desk {
    q: Quadra,
    count: u64,
}

impl Desk {
    fn new() -> Self {
        // A ROM that does nothing: it begins behind its two first long words, and stays there.
        let mut rom = vec![0; ROM];
        rom[..12].copy_from_slice(&[0, 0, 0x20, 0, 0x40, 0, 0, 8, 0x60, 0xFE, 0, 0]);
        let q = Quadra::new(&rom, 8 << 20, 40).unwrap();
        let count = q.cpu.count;
        Self { q, count }
    }

    fn get(&mut self, at: u32) -> u8 {
        self.q.cpu.bus.read(&mut [], at, 0, &mut self.count).unwrap() as u8
    }

    fn put(&mut self, at: u32, v: u8) {
        self.q.cpu.bus.write(&mut [], at, 0, v as u32, &mut self.count).unwrap();
    }

    fn wait(&mut self, ticks: u64) {
        self.count += ticks * 40;
        self.q.cpu.bus.look(self.count);
    }

    fn scsi(&mut self, reg: u32) -> u8 {
        self.get(SCSI + reg * 16)
    }

    fn set(&mut self, reg: u32, v: u8) {
        self.put(SCSI + reg * 16, v);
    }

    /// Waits for the interrupt: status and what it is about.
    fn told(&mut self) -> (u8, u8) {
        for _ in 0..1000 {
            let status = self.scsi(4);
            if status & 0x80 != 0 {
                return (status & 7, self.scsi(5));
            }
        }
        panic!("the SCSI chip says nothing");
    }

    /// A command to a drive, until it wants something else than its bytes.
    fn command(&mut self, drive: u8, command: &[u8]) -> (u8, u8) {
        self.set(3, 1);
        self.set(4, drive);
        command.iter().for_each(|&b| self.set(2, b));
        self.set(3, 0x41);
        self.told()
    }

    /// So many bytes from the drive, the fast way.
    fn fetch(&mut self, n: usize) -> Vec<u8> {
        self.set(0, n as u8);
        self.set(1, (n >> 8) as u8);
        self.set(3, 0x90);
        let mut data = vec![];
        while data.len() < n {
            let Some(v) = self.q.cpu.bus.read(&mut [], SCSI + 0x100, 1, &mut self.count) else { break };
            data.extend((v as u16).to_be_bytes());
        }
        self.told();
        data
    }

    /// The status of the command, and the bus is free again.
    fn end(&mut self) -> u8 {
        self.set(3, 0x11);
        assert_eq!(self.told(), (7, 8));
        let result = (self.scsi(2), self.scsi(2));
        assert_eq!(result.1, 0);
        self.set(3, 0x12);
        assert_eq!(self.told().1, 0x20);
        result.0
    }
}

#[test]
fn drives_answer() {
    let mut d = Desk::new();
    d.q.attach(0, false, 1000);
    d.q.attach(3, true, 0);
    // Nobody there.
    assert_eq!(d.command(5, &[0; 6]).1, 0x20);
    // Who are you: a hard disk, a CD-ROM drive.
    for (drive, kind) in [(0, 0), (3, 5)] {
        assert_eq!(d.command(drive, &[0x12, 0, 0, 0, 36, 0]), (1, 0x18));
        let about = d.fetch(36);
        assert_eq!((about.len(), about[0]), (36, kind));
        assert_eq!(d.end(), 0);
    }
    // The CD-ROM drive is empty and says so, once it is asked why.
    assert_eq!(d.command(3, &[0; 6]).0, 3);
    assert_eq!(d.end(), 2);
    d.command(3, &[3, 0, 0, 0, 18, 0]);
    let why = d.fetch(18);
    assert_eq!((why[2], why[12]), (2, 0x3A));
    assert_eq!(d.end(), 0);
}

#[test]
fn a_disk_is_read_and_written() {
    let mut d = Desk::new();
    d.q.attach(0, false, 1000);
    // Two sectors from 998 on. The chip says nothing before somebody has brought them.
    d.set(3, 1);
    d.set(4, 0);
    [0x28, 0, 0, 0, 3, 0xE6, 0, 0, 2, 0].iter().for_each(|&b| d.set(2, b));
    d.set(3, 0x41);
    d.wait(1000);
    assert_eq!(d.scsi(4) & 0x80, 0);
    assert_eq!(d.q.asked(), Some((0, &Asked::Read { from: 998, len: 1024 })));
    let sectors: Vec<u8> = (0..1024u32).map(|i| ((i * 7) >> 3) as u8).collect();
    d.q.answer(Some(sectors.clone()));
    assert_eq!(d.told(), (1, 0x18));
    assert_eq!(d.fetch(1024), sectors);
    assert_eq!(d.end(), 0);
    // One more would be behind its end.
    assert_eq!(d.command(0, &[0x28, 0, 0, 0, 3, 0xE6, 0, 0, 3, 0]).0, 3);
    assert_eq!(d.end(), 2);
    // Sector 5 is written.
    assert_eq!(d.command(0, &[0x0A, 0, 0, 5, 1, 0]), (0, 0x18));
    d.set(0, 0);
    d.set(1, 2);
    d.set(3, 0x90);
    for v in sectors[..512].chunks(2) {
        d.q.cpu.bus.write(&mut [], SCSI + 0x100, 1, u16::from_be_bytes([v[0], v[1]]) as u32, &mut d.count).unwrap();
    }
    assert_eq!(d.q.asked(), Some((0, &Asked::Write { from: 5, data: sectors[..512].to_vec() })));
    d.q.answer(Some(vec![]));
    assert_eq!(d.told(), (3, 0x10));
    assert_eq!(d.end(), 0);
    // A sector that can't be read.
    d.set(3, 1);
    [8, 0, 0, 1, 1, 0].iter().for_each(|&b| d.set(2, b));
    d.set(3, 0x41);
    d.q.answer(None);
    assert_eq!(d.told().0, 3);
    assert_eq!(d.end(), 2);
}

/// Whoever has the disks is asked for 64 KB at once, however much the machine wants.
#[test]
fn much_goes_in_pieces() {
    let mut d = Desk::new();
    d.q.attach(0, false, 1000);
    let sectors: Vec<u8> = (0..300u32 * 512).map(|i| (i ^ i >> 9) as u8).collect();
    let pieces = [(100, 0..65536), (228, 65536..131072), (356, 131072..153600)];
    d.set(3, 1);
    d.set(4, 0);
    [0x28, 0, 0, 0, 0, 100, 0, 1, 44, 0].iter().for_each(|&b| d.set(2, b));
    d.set(3, 0x41);
    for (from, part) in pieces.clone() {
        assert_eq!(d.scsi(4) & 0x80, 0);
        assert_eq!(d.q.asked(), Some((0, &Asked::Read { from, len: part.len() })));
        d.q.answer(Some(sectors[part].to_vec()));
    }
    assert_eq!(d.q.asked(), None);
    assert_eq!(d.told(), (1, 0x18));
    let read: Vec<u8> = [65536, 65536, 22528].into_iter().flat_map(|n| d.fetch(n)).collect();
    assert!(read == sectors);
    assert_eq!(d.end(), 0);

    assert_eq!(d.command(0, &[0x2A, 0, 0, 0, 0, 100, 0, 1, 44, 0]), (0, 0x18));
    for (_, part) in pieces.clone() {
        d.set(0, part.len() as u8);
        d.set(1, (part.len() >> 8) as u8);
        d.set(3, 0x90);
        for v in sectors[part].chunks(2) {
            d.q.cpu.bus.write(&mut [], SCSI + 0x100, 1, u16::from_be_bytes([v[0], v[1]]) as u32, &mut d.count).unwrap();
        }
    }
    for (from, part) in pieces {
        assert!(d.q.asked() == Some((0, &Asked::Write { from, data: sectors[part].to_vec() })));
        d.q.answer(Some(vec![]));
    }
    assert_eq!(d.told(), (3, 0x10));
    assert_eq!(d.end(), 0);

    // The second piece can't be read: the whole command fails, and nothing more is asked for.
    d.set(3, 1);
    [0x28, 0, 0, 0, 0, 100, 0, 1, 44, 0].iter().for_each(|&b| d.set(2, b));
    d.set(3, 0x41);
    d.q.answer(Some(vec![0; 65536]));
    d.q.answer(None);
    assert_eq!(d.q.asked(), None);
    assert_eq!(d.told().0, 3);
    assert_eq!(d.end(), 2);
}

#[test]
fn a_cd_goes_out_and_comes_back() {
    let mut d = Desk::new();
    d.q.attach(3, true, 4000);
    assert_eq!((d.command(3, &[0; 6]).0, d.end()), (3, 0));
    // Thrown out, then the bus is reset: it is there again.
    assert_eq!((d.command(3, &[0x1B, 0, 0, 0, 2, 0]).0, d.end()), (3, 0));
    assert_eq!((d.command(3, &[0; 6]).0, d.end()), (3, 2));
    d.set(3, 3);
    d.told();
    assert_eq!((d.command(3, &[0; 6]).0, d.end()), (3, 0));
    // Another one: the first command says that, the next ones work.
    d.q.insert(3, 8000);
    assert_eq!((d.command(3, &[0; 6]).0, d.end()), (3, 2));
    d.command(3, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(d.fetch(8), [0, 0, 7, 0xCF, 0, 0, 8, 0]);
    assert_eq!(d.end(), 0);
}

/// Apple's driver only comes back to a drive that has said who has made it, also while it is empty.
#[test]
fn an_empty_drive_says_who_has_made_it() {
    let mut d = Desk::new();
    d.q.attach(3, true, 0);
    assert_eq!((d.command(3, &[0; 6]).0, d.end()), (3, 2));
    d.command(3, &[0x1A, 0, 0x30, 0, 36, 0]);
    assert_eq!(d.fetch(36)[14..36], *b"APPLE COMPUTER, INC   ");
    assert_eq!(d.end(), 0);
}

#[test]
fn what_is_kept_comes_back() {
    let mut d = Desk::new();
    // The way of a system: place 8A of the long kind, two bytes and then the value, bit by bit on the lines of the first VIA.
    d.put(VIA1 + 0x400, 0x07);
    let send = |d: &mut Desk, bytes: &[u8]| {
        for bit in bytes.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1)) {
            d.put(VIA1, bit);
            d.put(VIA1, bit | 2);
        }
    };
    let place = |at: u8| [0x38 | at >> 5, (at & 0x1F) << 2];
    let [a, b] = place(0x8A);
    send(&mut d, &[a, b, 0x5A]);
    d.put(VIA1, 6);
    assert_eq!(d.q.cpu.bus.clock.kept[0x8A], 0x5A);
    send(&mut d, &[a | 0x80, b]);
    d.put(VIA1 + 0x400, 0x06);
    let mut v = 0;
    for _ in 0..8 {
        d.put(VIA1, 0);
        v = v << 1 | d.get(VIA1) & 1;
        d.put(VIA1, 2);
    }
    assert_eq!(v, 0x5A);
}

#[test]
fn sound_of_both_kinds() {
    let mut d = Desk::new();
    d.put(SOUND + 0x806, 0xE0);
    (0..0x300).for_each(|_| d.put(SOUND, 0xC0));
    // 16 bits for the other side.
    for _ in 0..0x300 {
        d.put(SOUND + 0x1800, 0xE0);
        d.put(SOUND + 0x1801, 0);
    }
    assert_eq!(d.get(SOUND + 0x804), 0);
    d.put(SOUND + 0x801, 1);
    // Both interrupt, and one comes when half of the queue has gone.
    d.put(SOUND + 0xF09, 0);
    d.put(SOUND + 0xF29, 0);
    d.get(SOUND + 0x804);
    d.put(VIA2 + 0x1A00, 0x10);
    d.put(VIA2 + 0x1C00, 0x90);
    d.wait(0x90 * TICKS / 22_257);
    assert_eq!(d.get(VIA2 + 0x1A00) & 0x10, 0);
    d.wait(0x80 * TICKS / 22_257);
    assert_eq!(d.get(VIA2 + 0x1A00) & 0x10, 0x10);
    assert_eq!(d.get(SOUND + 0x804) & 5, 5);
    let out = &d.q.cpu.bus.sound.out;
    assert!(out.len() > 0x100 && out[1..0x100].iter().all(|&v| v == [0x4000, -0x2000]), "{:?}", &out[..4]);
}

#[test]
fn pictures_of_all_depths() {
    let mut d = Desk::new();
    let start = d.q.cpu.mem.len() - luneo_beam_quadra::VRAM;
    d.q.cpu.mem[start..start + 4].copy_from_slice(&[0x1B, 0x7F, 0x22, 0x33]);
    let long = |d: &mut Desk, at: u32, v: u32| d.q.cpu.bus.write(&mut [], VIDEO + at, 2, v, &mut d.count).unwrap();
    long(&mut d, 8, 0x100);
    long(&mut d, 0x200, 0);
    // Colour n is n, 2n, 3n.
    (0..=255u32).flat_map(|n| [n, (2 * n) & 255, (3 * n) & 255]).for_each(|v| long(&mut d, 0x210, v));
    let colour = |n: u32| n << 16 | ((2 * n) & 255) << 8 | ((3 * n) & 255);
    let five = |r: u32, g: u32, b: u32| (r * 255 / 31) << 16 | (g * 255 / 31) << 8 | (b * 255 / 31);
    for (depth, points) in [
        (0, [0, 0, 0, 1].map(colour)),
        (0x08, [0, 1, 2, 3].map(colour)),
        (0x10, [1, 0xB, 7, 0xF].map(colour)),
        (0x18, [0x1B, 0x7F, 0x22, 0x33].map(colour)),
        (0x14, [five(6, 27, 31), five(8, 17, 19), 0, 0]),
        (0x1C, [0x7F2233, 0, 0, 0]),
    ] {
        long(&mut d, 0x220, depth);
        let (w, h, p) = d.q.picture();
        assert_eq!((w, h, p.len()), (640, 480, 640 * 480));
        assert_eq!(p[..4], points, "{depth:x}");
    }
}

/// Anything into all registers of all chips, and any answers: nothing panics, and nothing grows without an end.
fn anything(part: u64) {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(part + 1);
    let mut random = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 32) as u32 % n
    };
    for _ in 0..20 {
        let mut d = Desk::new();
        d.q.attach(0, false, 100_000);
        d.q.attach(3, true, 40_000);
        for _ in 0..50_000 {
            // Mostly the SCSI chip, with commands that it knows.
            let (at, v) = match random(10) {
                0..=4 => {
                    let reg = [2, 2, 2, 2, 2, 2, 3, 3, 4, 5, 0, 1][random(12) as usize];
                    let v = match reg {
                        2 => [0, 1, 2, 3, 8, 0x0A, 0x12, 0x15, 0x1A, 0x1B, 0x25, 0x28, 0x2A, 0x42, 0x43, 0xA8, 0xFF, random(256)][random(18) as usize],
                        3 => [0, 1, 2, 3, 0x10, 0x11, 0x12, 0x18, 0x41, 0x42, 0x43, 0x46, 0x90, 0x90, 0x98, 0xC1, 0xC1, 0xC2, random(256)][random(19) as usize],
                        4 => [0, 3, random(256)][random(3) as usize],
                        _ => random(256),
                    };
                    (SCSI + reg * 16, v)
                }
                5 => (SCSI + 0x100, random(0x1_0000)),
                6 => (0x50F0_0000 + random(0x10) * 0x200 + random(2) * 0x2000, random(256)),
                7 => (0x50F0_0000 + random(0x2_0000), random(256)),
                8 => (SOUND + random(0x2000), random(256)),
                _ => (VIDEO + random(0x400) * 4, random(1 << 31)),
            };
            let size = if at == SCSI + 0x100 { random(3) as u8 } else if at >= VIDEO { 2 } else { 0 };
            let at = at & !((1 << size) - 1);
            if random(3) == 0 {
                d.q.cpu.bus.read(&mut [], at, size, &mut d.count);
            } else {
                d.q.cpu.bus.write(&mut [], at, size, v, &mut d.count);
            }
            d.count += random(40_000) as u64;
            d.q.cpu.bus.look(d.count);
            match random(400) {
                0 => d.q.insert(3, random(3) as u64 * 20_000),
                1 => d.q.cpu.bus.adb.key(random(256) as u8, random(2) == 0),
                2 => d.q.cpu.bus.adb.mouse(random(1 << 31) as i32, -(random(1 << 31) as i32), random(2) == 0),
                _ => {}
            }
            if random(4) == 0 {
                let answer = d.q.asked().map(|(_, asked)| match asked {
                    Asked::Read { len, .. } => vec![0x55; *len],
                    Asked::Write { .. } => vec![],
                });
                // Also when nobody has asked, and too much or too little.
                d.q.answer(match random(8) {
                    0 => None,
                    1 => Some(vec![1; random(5000) as usize]),
                    _ => answer,
                });
            }
        }
        assert!(d.q.cpu.bus.sound.out.len() < 22_257);
        d.q.picture();
        states(d, &mut random);
    }
}

/// Another machine goes on from a state as this one does, and damaged ones are refused or do no harm.
fn states(mut d: Desk, random: &mut impl FnMut(u32) -> u32) {
    // The registers were asked without the processor, whose count is behind.
    d.q.cpu.count = d.count;
    let state = saved(&mut d.q);
    let kinds = d.q.cpu.bus.scsi.drives.each_ref().map(|d| d.as_ref().map(|d| d.kind()));
    let mut other = Desk::new();
    assert!(kinds == [None; 7] || !other.q.restore(&state, &[None; 7]));
    assert!(other.q.restore(&state, &kinds));
    assert!(saved(&mut other.q) == state);
    for _ in 0..std::env::var("QUADRA_DAMAGED").map_or(10, |n| n.parse().unwrap()) {
        let mut damaged = state.clone();
        // What isn't memory is at the beginning.
        for _ in 0..1 + random(3) {
            let at = random(damaged.len().min(12_000) as u32) as usize;
            damaged[at] = [0, 0xFF, 0x80, random(256) as u8][random(4) as usize];
        }
        if random(20) == 0 {
            damaged.truncate(random(state.len() as u32) as usize);
        }
        if other.q.restore(&damaged, &kinds) {
            other.q.run(TICKS / 100);
            if other.q.asked().is_some() {
                other.q.answer(Some(vec![7; 512]));
            }
            other.q.run(TICKS / 100);
            other.q.picture();
            saved(&mut other.q);
            assert!(other.q.restore(&state, &kinds));
        } else {
            assert!(saved(&mut other.q) == state, "changed, though refused");
        }
    }
}

#[test]
fn anything_1() {
    anything(1);
}

#[test]
fn anything_2() {
    anything(2);
}

#[test]
fn anything_3() {
    anything(3);
}

#[test]
fn anything_4() {
    anything(4);
}

fn saved(q: &mut Quadra) -> Vec<u8> {
    let mut out = vec![1, 2, 3];
    assert!(!q.save(&mut out, 40) && out == [1, 2, 3], "too much for this");
    assert!(q.save(&mut out, usize::MAX));
    out.split_off(3)
}
