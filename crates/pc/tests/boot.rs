//! From switching on to a program that draws, through the BIOS: `boot.asm` is on the disk.

use luneo_beam_pc::{Asked, Config, Pc, SECTOR};

const SECTORS: usize = 4096;

struct Machine {
    pc: Pc,
    disk: Vec<u8>,
}

fn switched_on() -> Machine {
    let mut disk = include_bytes!("boot.bin").to_vec();
    disk.resize(SECTORS * SECTOR, 0);
    (0..SECTOR).for_each(|i| disk[2 * SECTOR + i] = (i * 7) as u8);
    Machine { pc: Pc::new(&Config { sectors: SECTORS as u32, ..Config::default() }), disk }
}

impl Machine {
    fn run(&mut self, pictures: u32) {
        for _ in 0..pictures {
            while !self.pc.run() {
                let data = match self.pc.asked().unwrap().clone() {
                    Asked::Read { from, len } => self.disk[from as usize * SECTOR..][..len].to_vec(),
                    Asked::Write { from, data } => {
                        self.disk[from as usize * SECTOR..][..data.len()].copy_from_slice(&data);
                        Vec::new()
                    }
                };
                self.pc.answer(Some(&data));
            }
        }
    }

    fn press(&mut self, usage: u8) {
        self.pc.key(usage, true);
        self.run(3);
        self.pc.key(usage, false);
    }

    fn line(&self, y: usize) -> String {
        (0..80).map(|x| self.pc.letter(2 * (80 * y + x)) as char).collect::<String>().trim_end_matches([' ', '\0']).into()
    }
}

#[test]
fn from_the_bios_to_mode_x() {
    let mut m = switched_on();
    m.run(120);
    assert_eq!((m.line(0).as_str(), m.line(1).as_str()), ("Hello, 486", ""));
    let (w, h, pixels) = m.pc.picture();
    assert_eq!((w, h), (720, 400));
    // Light grey letters.
    assert!(pixels[..16 * 720].contains(&0xAA_AAAA) && !pixels[32 * 720..].contains(&0xAA_AAAA));

    // An x, by the BIOS and its interrupt.
    m.press(0x1B);
    assert_eq!(m.line(1), "x");
    assert!((0..SECTOR).all(|i| m.disk[3 * SECTOR + i] == !((i * 7) as u8)));

    // Nine ticks are half a second.
    m.run(20);
    assert_eq!(m.pc.picture().0, 720);
    m.run(25);
    let (w, h, pixels) = m.pc.picture();
    assert_eq!((w, h), (320, 200));
    assert_eq!((pixels[1], pixels[256 + 1], pixels[320]), (0xFF_0000, 0xFF_0000, pixels[64]));
    // The 256 colours.
    let first = pixels[..256].to_vec();

    m.press(0x2C);
    m.run(2);
    let (w, h, pixels) = m.pc.picture();
    assert_eq!((w, h), (320, 200));
    // Mode 13h has left its bytes at every fourth address, and plane 1 is 1 everywhere now. The picture begins at address 4000h, which
    // looks like 0, a line is 80 further, and line 100 begins at 0 again.
    let at = |x: usize, y: usize| pixels[y * 320 + x];
    let colour = |n: usize| first[n];
    for (y, address) in [(0, 0), (3, 240), (99, 7920), (100, 0), (101, 80)] {
        for x in (0..320).step_by(16) {
            let n = address + x / 4;
            assert_eq!([0, 1, 2, 3].map(|i| at(x + i, y)), [colour(n % 256), 0xFF_0000, colour((n + 2) % 256), colour((n + 3) % 256)], "{x} {y}");
        }
    }
}

const CHORD: [u8; 3] = [0xE0, 0xE2, 0x4C];

/// The BIOS hears of the keys and starts anew, once for however long they are held.
#[test]
fn ctrl_alt_del_starts_it_again() {
    let mut m = switched_on();
    m.run(120);
    m.press(0x1B);
    assert_eq!((m.line(1).as_str(), m.pc.restarts), ("x", 0));
    // Where drivers for the memory above 1 MB say that they are there.
    m.pc.cpu.mem[0x10_0013..][..5].copy_from_slice(b"VDISK");
    CHORD.iter().for_each(|&k| m.pc.key(k, true));
    m.run(10);
    assert_eq!((m.pc.restarts, &m.pc.cpu.mem[0x10_0013..][..5]), (1, &[0; 5][..]));
    m.run(290);
    CHORD.iter().for_each(|&k| m.pc.key(k, false));
    m.run(120);
    assert_eq!((m.line(0).as_str(), m.line(1).as_str(), m.pc.restarts), ("Hello, 486", "", 1));
}

#[test]
fn a_copy_goes_the_same_way() {
    let mut m = switched_on();
    m.run(60);
    let mut other = Machine { pc: m.pc.clone(), disk: m.disk.clone() };
    for m in [&mut m, &mut other] {
        m.run(60);
        m.press(0x04);
        m.run(60);
    }
    assert_eq!((m.pc.cpu.count, m.pc.cpu.r, m.pc.cpu.eip), (other.pc.cpu.count, other.pc.cpu.r, other.pc.cpu.eip));
    assert!(m.pc.cpu.mem == other.pc.cpu.mem && m.pc.picture() == other.pc.picture());
}

#[test]
fn a_state_goes_the_same_way() {
    for pictures in [2, 15, 90, 200] {
        let mut m = switched_on();
        m.run(pictures / 2);
        m.press(0x04);
        m.run(pictures / 2);
        let state = m.pc.save(Vec::new());
        assert!(state.len() < 3 << 20 && state == m.pc.save(Vec::new()));
        let mut other = Machine { disk: m.disk.clone(), ..switched_on() };
        assert!(other.pc.restore(&state) && other.pc.save(Vec::new()) == state);
        for m in [&mut m, &mut other] {
            m.run(60);
            m.press(0x2C);
            m.run(60);
        }
        assert_eq!((m.pc.cpu.count, m.pc.cpu.r, m.pc.cpu.eip), (other.pc.cpu.count, other.pc.cpu.r, other.pc.cpu.eip), "{pictures}");
        let now = m.pc.save(Vec::new());
        assert!(now == other.pc.save(Vec::new()) && m.pc.picture() == other.pc.picture(), "{pictures}");
        // What isn't one changes nothing.
        for bad in [&state[1..], &state[..state.len() - 1], &[&state[..], &[0]].concat(), &[]] {
            assert!(!m.pc.restore(bad) && m.pc.save(Vec::new()) == now);
        }
    }
    let state = switched_on().pc.save(Vec::new());
    let mut other = Pc::new(&Config { sectors: 100, ..Config::default() });
    assert!(!other.restore(&state));
    other.start_again(&Config { sectors: SECTORS as u32, ..Config::default() });
    assert!(other.save(Vec::new()) == state && other.restore(&state));
}

/// The clock of the BIOS ticks on while the disk takes its time, and the program gets the same sectors in the end.
#[test]
fn goes_on_while_the_disk_is_busy() {
    let mut m = switched_on();
    let ticks = |m: &Machine| u32::from_le_bytes(m.pc.cpu.mem[0x46C..][..4].try_into().unwrap());
    while m.pc.run() {}
    for _ in 0..3 {
        // Half a second.
        let (from, asked) = (ticks(&m), m.pc.asked().cloned());
        for _ in 0..30 {
            assert!(m.pc.run_to(m.pc.cpu.count + 900_000, true));
        }
        assert!(ticks(&m) >= from + 8 && asked.is_some() && m.pc.asked() == asked.as_ref());
        m.run(1);
        for _ in 0..60 {
            if !m.pc.run() {
                break;
            }
        }
        if m.pc.asked().is_none() {
            break;
        }
    }
    m.run(120);
    assert_eq!(m.line(0), "Hello, 486");
}
