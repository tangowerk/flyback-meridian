//! A PC on the PC: runs with a disk image (which stays as it is) and tells what is on its screen.
//!
//! `pc IMAGE [SECONDS] [do ...]`; what is done after each other: `@N` wait N pictures, `=text` type it (`~` is Enter), `+XX` press the key with
//! this USB usage, `!file.ppm` write the picture, `?` say what stands in text mode, `m X Y B` as `mX,Y,B` move the mouse.

use std::io::Write;

use luneo_beam_pc::{Asked, Config, Pc, SECTOR};

struct Machine {
    pc: Pc,
    disk: Vec<u8>,
    pictures: u32,
    busy: std::time::Duration,
    worst: std::time::Duration,
}

impl Machine {
    fn picture(&mut self) {
        let start = std::time::Instant::now();
        while !self.pc.run() {
            let data = match self.pc.asked().unwrap() {
                Asked::Read { from, len } => self.disk[*from as usize * SECTOR..][..*len].to_vec(),
                Asked::Write { from, data } => {
                    let (at, data) = (*from as usize * SECTOR, data.clone());
                    self.disk[at..at + data.len()].copy_from_slice(&data);
                    Vec::new()
                }
            };
            self.pc.answer(Some(&data));
        }
        let took = start.elapsed();
        self.busy += took;
        self.worst = self.worst.max(took);
        self.pictures += 1;
    }

    fn wait(&mut self, n: u32) {
        (0..n).for_each(|_| self.picture());
    }

    fn press(&mut self, usage: u8, shift: bool) {
        for (key, down) in [(0xE1, true), (usage, true), (usage, false), (0xE1, false)] {
            if key != 0xE1 || shift {
                self.pc.key(key, down);
                self.wait(2);
            }
        }
    }

    fn text(&mut self) -> String {
        let mut all = String::new();
        let mem = &self.pc.cpu.mem;
        let columns = u16::from_le_bytes([mem[0x44A], mem[0x44B]]) as usize;
        let start = u16::from_le_bytes([mem[0x44E], mem[0x44F]]) as usize;
        for y in 0..mem[0x484] as usize + 1 {
            let line: String = (0..columns).map(|x| self.pc.letter(start + 2 * (y * columns + x))).map(|c| if (32..127).contains(&c) { c as char } else if c == 0 { ' ' } else { '#' }).collect();
            all += line.trim_end();
            all.push('\n');
        }
        all
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let disk = std::fs::read(&args[0]).expect("the image of a disk");
    let mut pc = Pc::new(&Config { sectors: (disk.len() / SECTOR) as u32, ..Config::default() });
    if std::env::var("LISTEN").is_ok() {
        *pc.listen() = Some(Vec::new());
    }
    let mut m = Machine { pc, disk, pictures: 0, busy: Default::default(), worst: Default::default() };
    for what in &args[1..] {
        let (kind, rest) = what.split_at(1);
        match kind {
            "@" => m.wait(rest.parse().unwrap()),
            "+" => m.press(u8::from_str_radix(rest, 16).unwrap(), false),
            "=" => {
                for c in rest.chars() {
                    const SIGNS: &str = "~\x1b\x08\t -=[]\\\0;'`,./";
                    const SHIFTED: &str = "!@#$%^&*()";
                    let (usage, shift) = match c {
                        'a'..='z' => (c as u8 - b'a' + 4, false),
                        'A'..='Z' => (c as u8 - b'A' + 4, true),
                        '1'..='9' => (c as u8 - b'1' + 0x1E, false),
                        '0' => (0x27, false),
                        ':' => (0x33, true),
                        '>' => (0x37, true),
                        '_' => (0x2D, true),
                        _ => match SHIFTED.find(c) {
                            Some(i) => (i as u8 + 0x1E, true),
                            None => (SIGNS.find(c).expect("a key") as u8 + 0x28, false),
                        },
                    };
                    m.press(usage, shift);
                }
            }
            "m" => {
                let n: Vec<i32> = rest.split(',').map(|n| n.parse().unwrap()).collect();
                m.pc.mouse(n[0], n[1], n[2] as u8);
                m.wait(1);
            }
            "!" => {
                let (w, h, pixels) = m.pc.picture();
                let mut f = std::io::BufWriter::new(std::fs::File::create(rest).unwrap());
                writeln!(f, "P6 {w} {h} 255").unwrap();
                pixels.iter().for_each(|p| f.write_all(&p.to_be_bytes()[1..]).unwrap());
            }
            "?" => print!("{}", m.text()),
            _ => panic!("{what}"),
        }
    }
    if let Some(said) = m.pc.listen() {
        eprintln!("BIOS:\n{}", String::from_utf8_lossy(said));
    }
    let count = m.pc.cpu.count;
    eprintln!("{} pictures, {:.2?} each, worst {:.2?}; {} M instructions, at {:x}:{:x}", m.pictures, m.busy / m.pictures.max(1), m.worst, count / 1_000_000, m.pc.cpu.selector(1), m.pc.cpu.eip);
}
