//! The coprocessor against the one of the PC that runs the test: the same state, one instruction, and everything must be the same after it.
#![cfg(target_arch = "x86_64")]

use std::arch::{asm, global_asm};
use std::sync::atomic::{AtomicUsize, Ordering};

use luneo_beam_pc486::{Bus, Cpu, DS, Map, SS};

struct Plain;

impl Bus for Plain {
    fn map(&self, page: u32) -> Map {
        Map::Ram((page & 15) << 12)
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

// Every instruction with registers, then every one with memory at RDI, each with a RET behind it.
global_asm!(
    "pc486_fpu_all:",
    ".set i, 0",
    ".rept 512",
    ".byte 0xD8 + (i >> 6), 0xC0 + (i & 63), 0xC3",
    ".set i, i + 1",
    ".endr",
    ".set i, 0",
    ".rept 64",
    ".byte 0xD8 + (i >> 3), 7 + ((i & 7) << 3), 0xC3",
    ".set i, i + 1",
    ".endr",
);

unsafe extern "C" {
    static pc486_fpu_all: u8;
}

const IMAGE: usize = 108;

/// Runs one on the real thing.
fn real(which: usize, image: &[u8; IMAGE], memory: &mut [u8; 16]) -> [u8; IMAGE] {
    let mut out = [0; IMAGE];
    // SAFETY: the stub is one instruction and a RET; it writes at most 10 bytes at RDI. The coprocessor is left as it is after FNSAVE.
    unsafe {
        let stub = (&raw const pc486_fpu_all).add(3 * which);
        asm!("frstor [{image}]", "call {stub}", "fnsave [{out}]", image = in(reg) image.as_ptr(), stub = in(reg) stub, out = in(reg) out.as_mut_ptr(), in("rdi") memory.as_mut_ptr(),
            out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _, out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _, out("rax") _, clobber_abi("C"));
    }
    out
}

fn ours(cpu: &mut Cpu<Plain>, which: usize, image: &[u8; IMAGE], memory: &mut [u8; 16]) -> [u8; IMAGE] {
    let mut code = vec![0x66, 0xDD, 0x26, 0x00, 0x10];
    if which < 512 {
        code.extend([0xD8 + (which >> 6) as u8, 0xC0 + (which & 63) as u8]);
    } else {
        code.extend([0xD8 + ((which - 512) >> 3) as u8, 6 + (((which - 512) & 7) << 3) as u8, 0x00, 0x20]);
    }
    code.extend([0x66, 0xDD, 0x36, 0x00, 0x30, 0xF4]);
    cpu.reset();
    (cpu.cr0, cpu.eip) = (0, 0x4000);
    cpu.set_real(DS, 0);
    cpu.set_real(SS, 0);
    cpu.set_real(1, 0);
    cpu.mem[0x4000..][..code.len()].copy_from_slice(&code);
    cpu.mem[0x1000..][..IMAGE].copy_from_slice(image);
    cpu.mem[0x2000..][..16].copy_from_slice(memory);
    cpu.run(cpu.count + 100);
    assert!(cpu.halted && cpu.eip == 0x4000 + code.len() as u32, "{which:x} stopped at {:x}", cpu.eip);
    memory.copy_from_slice(&cpu.mem[0x2000..][..16]);
    cpu.mem[0x3000..][..IMAGE].try_into().unwrap()
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 16) % n
    }

    fn mant(&mut self) -> u64 {
        match self.below(6) {
            0 => 1 << 63,
            1 => !0,
            2 => self.next() << 40 | 1 << 63,
            3 => self.next() << 11 | 1 << 63,
            4 => (1 << 63) | self.below(4) | self.next() & (1 << self.below(63)),
            _ => self.next() | 1 << 63,
        }
    }

    /// `wild`: also what is no number, or nearly none.
    fn float(&mut self, wild: bool) -> [u8; 10] {
        let sign = (self.next() as u16) & 0x8000;
        let (head, mant) = match self.below(if wild { 20 } else { 10 }) {
            0..=3 => (0x3FFF + self.below(8) as u16 - 4, self.mant()),
            4..=6 => (0x3FFF + self.below(140) as u16 - 70, self.mant()),
            7 => {
                let up = self.below(63) as u32;
                (0x403E - up as u16, (self.next() >> up | 1) << up | 1 << 63)
            }
            8 => (0, 0),
            9 => (0x3FFF, 1 << 63),
            10 => (0, self.next() >> self.below(60)),
            11 => (0x7FFF, 1 << 63),
            12 => (0x7FFF, self.next() | 3 << 62),
            13 => (0x7FFF, (self.next() | 1 << 63 | 1) & !(1 << 62)),
            14 => (self.next() as u16 & 0x7FFF, self.next()),
            15 => (1 + self.below(70) as u16, self.mant()),
            16 => (0x7FFE - self.below(70) as u16, self.mant()),
            17 => (0x3FFF - 1022 - self.below(60) as u16, self.mant()),
            18 => (0x3FFF - 126 - self.below(30) as u16, self.mant()),
            _ => (0x3FFF + [127, 128, 1023, 1024][self.below(4) as usize], self.mant()),
        };
        let mut b = [0; 10];
        b[..8].copy_from_slice(&mant.to_le_bytes());
        b[8..].copy_from_slice(&(head | sign).to_le_bytes());
        b
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn value(b: &[u8]) -> f64 {
    let m = u64::from_le_bytes(b[..8].try_into().unwrap());
    let head = u16_at(b, 8);
    let v = m as f64 * 2f64.powi((head & 0x7FFF) as i32 - 0x3FFF - 63);
    if head & 0x8000 != 0 { -v } else { v }
}

#[test]
fn like_a_real_one() {
    // More: ROUNDS=100000.
    let rounds: usize = std::env::var("ROUNDS").map_or(4000, |r| r.parse().unwrap());
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let (wrong, worst) = std::thread::scope(|s| {
        let all: Vec<_> = (0..threads).map(|_| s.spawn(|| some(&next, rounds))).collect();
        all.into_iter().map(|t| t.join().unwrap()).fold((0, 0f64), |a, b| (a.0 + b.0, a.1.max(b.1)))
    });
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    println!("compared with {}", info.lines().find(|l| l.starts_with("model name")).unwrap_or("an unknown processor"));
    println!("{wrong} wrong; functions differ by at most {worst:e}");
    assert_eq!(wrong, 0);
}

fn some(next: &AtomicUsize, rounds: usize) -> (usize, f64) {
    let mut cpu = Cpu::new(Plain, luneo_beam_pc486::memory(1 << 16));
    let (mut wrong, mut worst) = (0, 0f64);
    loop {
        let which = next.fetch_add(1, Ordering::Relaxed);
        if which >= 576 {
            return (wrong, worst);
        }
        let mut dice = Dice(0x1234_5678_9ABC_DEF1 + 0x1_0001 * which as u64);
        let (op, n) = if which < 512 { (which >> 6, which & 63) } else { ((which - 512) >> 3, 64 + ((which - 512) & 7)) };
        // Of later processors: FCMOV, FCOMI, FISTTP; no instruction; other codes that aren't in the manuals; and what changes the whole state.
        let known = match (op, n) {
            (0 | 4 | 6, 0..=63) => op != 6 || n >> 3 != 3 || n == 25,
            (1, 0..=63) => !matches!(n, 17..=31 | 0x22 | 0x23 | 0x26 | 0x27 | 0x2F),
            (2, 0..=63) => n == 0x29,
            (3, 0..=63) => matches!(n, 0x22 | 0x23),
            (5, 0..=63) => n < 0x30,
            (7, 0..=63) => n < 32,
            (1, _) => !matches!(n, 65 | 68..=71),
            (3, _) => !matches!(n, 65 | 68 | 70),
            (5, _) => !matches!(n, 65 | 68..=71),
            (7, _) => n != 65,
            _ => true,
        };
        if !known {
            continue;
        }
        let near = op == 1 && matches!(n, 0x30..=0x33 | 0x39 | 0x3B | 0x3E | 0x3F);
        let mut shown = 0;
        for round in 0..rounds {
            let mut image = [0; IMAGE];
            let control = if near { 0x37F } else { 0x40 | (dice.next() as u16 & 0xF00) | if round % 4 == 0 { dice.next() as u16 & 0x3F } else { 0x3F } };
            let control = if control >> 8 & 3 == 1 { control | 0x200 } else { control };
            let top = dice.below(8) as u16;
            let tags = if near || round % 8 != 0 { 0 } else { dice.next() as u16 };
            // No exception that waits.
            let status = (dice.next() as u16 & 0x477F & (0x40 | control & 0x3F | 0x4700)) | top << 11;
            image[..2].copy_from_slice(&control.to_le_bytes());
            image[4..6].copy_from_slice(&status.to_le_bytes());
            image[8..10].copy_from_slice(&tags.to_le_bytes());
            for i in 0..8 {
                image[28 + 10 * i..][..10].copy_from_slice(&dice.float(!near));
            }
            if near && matches!(n, 0x31 | 0x39) {
                image[37] &= 0x7F;
            }
            if near && matches!(n, 0x30 | 0x39) {
                // Only from -0.29 to 0.29 are they defined.
                let head = (0x3FFD - dice.below(70) as u16) | (dice.next() as u16 & 0x8000);
                image[36..38].copy_from_slice(&head.to_le_bytes());
            }
            if matches!(n, 0x32 | 0x3B) && near {
                // Room for the second result.
                let last = (top + 7) & 7;
                image[8..10].copy_from_slice(&(3u16 << (2 * last)).to_le_bytes());
            }
            let mut memory = [0; 16];
            memory[..8].copy_from_slice(&dice.next().to_le_bytes());
            match op {
                5 if n >= 64 => {
                    let v = value(&dice.float(false)) * if dice.below(9) == 0 { 0.0 } else { 1.0 };
                    if dice.below(4) != 0 { memory[..8].copy_from_slice(&v.to_le_bytes()) }
                }
                0 | 1 if n >= 64 => {
                    let v = value(&dice.float(false)) as f32 * if dice.below(9) == 0 { 0.0 } else { 1.0 };
                    if dice.below(4) != 0 { memory[..4].copy_from_slice(&v.to_le_bytes()) }
                }
                3 if n == 69 => memory[..10].copy_from_slice(&dice.float(true)),
                7 if n == 68 => (0..10).for_each(|i| memory[i] = (dice.below(10) << 4 | dice.below(10)) as u8),
                _ => {}
            }
            // How far FPREM comes at once is its own business.
            if op == 1 && matches!(n, 0x35 | 0x38) && (u16_at(&image, 36) & 0x7FFF) > (u16_at(&image, 46) & 0x7FFF) + 50 {
                continue;
            }
            // Processors differ here: something below the smallest normal number, by infinity, with the exception for underflow on. Some report it, others don't.
            let head = |at: usize| u16_at(&image, at + 8) & 0x7FFF;
            if op == 1 && matches!(n, 0x35 | 0x38) && head(28) == 0 && head(38) == 0x7FFF && image[45] == 0x80 && image[38..45] == [0; 7] && control & 0x10 == 0 {
                continue;
            }
            let (mut a, mut b) = (memory, memory);
            let want = real(which, &image, &mut a);
            let got = ours(&mut cpu, which, &image, &mut b);
            let same = if near {
                let far = |i: usize| {
                    let (x, y) = (value(&got[28 + 10 * i..]), value(&want[28 + 10 * i..]));
                    if x == y || x.is_nan() && y.is_nan() { 0.0 } else { ((x - y) / y).abs() }
                };
                worst = worst.max(far(0)).max(far(1));
                far(0) < 3e-15 && far(1) < 3e-15 && got[8..10] == want[8..10] && (u16_at(&got, 4) ^ u16_at(&want, 4)) & 0x3C00 == 0
            } else {
                got[..2] == want[..2] && got[4..6] == want[4..6] && got[8..10] == want[8..10] && got[28..] == want[28..] && a == b
            };
            if !same {
                wrong += 1;
                shown += 1;
                if shown <= 3 {
                    println!("{:02X} {} control {control:04x} status {status:04x} tags {tags:04x}", 0xD8 + op, if n < 64 { format!("{:02X}", 0xC0 + n) } else { format!("/{}", n - 64) });
                    println!("  from {:02x?} {:02x?} memory {memory:02x?}", &image[28..38], &image[38..48]);
                    for (what, r, m) in [("want", want, a), ("got ", got, b)] {
                        println!("  {what} {:02x?} {:02x?} status {:04x} tags {:04x} memory {:02x?}", &r[28..38], &r[38..48], u16_at(&r, 4), u16_at(&r, 8), &m[..10]);
                    }
                }
            }
        }
        if shown > 0 {
            println!("{:02X} {n:02x}: {shown} wrong", 0xD8 + op);
        }
    }
}
