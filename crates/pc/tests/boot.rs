//! From switching on to a program that draws, through the BIOS: `boot.asm` is on the disk.

use flyback_pc::{Asked, Config, Pc, SECTOR};

const SECTORS: usize = 4096;

struct Machine {
    pc: Pc,
    disk: Vec<u8>,
}

fn switched_on() -> Machine {
    with(include_bytes!("boot.bin"))
}

fn with(program: &[u8]) -> Machine {
    let mut disk = program.to_vec();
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
        assert!(other.pc.restore(&state, false) && other.pc.save(Vec::new()) == state);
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
            assert!(!m.pc.restore(bad, false) && m.pc.save(Vec::new()) == now);
        }
    }
    let state = switched_on().pc.save(Vec::new());
    let mut other = Pc::new(&Config { sectors: 100, ..Config::default() });
    assert!(!other.restore(&state, false));
    other.start_again(&Config { sectors: SECTORS as u32, ..Config::default() });
    assert!(other.save(Vec::new()) == state && other.restore(&state, false));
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

/// `high.asm`: 640 by 480 with 256 colours, as VESA's BIOS does it. Each time it waits for a key a state goes the same way.
#[test]
fn a_large_picture_by_vesas_bios() {
    let mut m = with(include_bytes!("high.bin"));
    m.run(120);
    let word = |m: &Machine, at: usize| u16::from_le_bytes([m.pc.cpu.mem[at], m.pc.cpu.mem[at + 1]]);
    // VESA's signature, 1 MB; the mode is there, in a row, too: 640 bytes a line, 640 by 480, 8 bits. All worked, and bank 3 was read again.
    assert_eq!((&m.pc.cpu.mem[0x8000..0x8004], word(&m, 0x8012)), (&b"VESA"[..], 16));
    assert_eq!((word(&m, 0x8200) & 0x91, [0x10, 0x12, 0x14].map(|at| word(&m, 0x8200 + at)), m.pc.cpu.mem[0x8219]), (0x91, [640, 640, 480], 8));
    assert_eq!((word(&m, 0x8400), word(&m, 0x8402) >> 8, m.pc.cpu.mem[0x8404]), (0x4F, 8, 12));
    // No mode is offered that a TV set can't show.
    let list = word(&m, 0x800E) as usize;
    let modes: Vec<u16> = (0..).map(|i| word(&m, list + 2 * i)).take_while(|n| *n != 0xFFFF).collect();
    assert!(modes.contains(&0x101) && modes.iter().all(|n| ![0x103, 0x105, 0x111, 0x112].contains(n)), "{modes:x?}");

    let check = |m: &Machine, from: usize| {
        let (w, h, pixels) = m.pc.picture();
        assert_eq!((w, h), (640, 480));
        // By the numbers of its colours; of one of them the colour is known.
        let of = |at: usize| ((at >> 8) + (at >> 16)) as u8;
        let mut colours = [None; 256];
        for (i, p) in pixels.iter().enumerate() {
            assert_eq!(*colours[of(from + i) as usize].get_or_insert(*p), *p, "{i}");
        }
        assert_eq!(colours[1], Some(0x56_3412));
    };
    let same = |m: &mut Machine| {
        let state = m.pc.save(Vec::new());
        assert!(m.pc.is_high());
        // One that has shown nothing yet, and one that has other things in this memory.
        let mut others = [with(&m.disk), with(include_bytes!("high.bin"))];
        others[1].run(120);
        for mut other in others {
            assert!(!other.pc.restore(&state, false) && !other.pc.restore(&state[..state.len() - 1], true));
            assert!(other.pc.restore(&state, true) && other.pc.save(Vec::new()) == state);
            let mut one = Machine { pc: m.pc.clone(), disk: m.disk.clone() };
            for m in [&mut one, &mut other] {
                m.run(3);
                m.press(0x2C);
                m.run(30);
            }
            assert!(one.pc.save(Vec::new()) == other.pc.save(Vec::new()) && one.pc.picture() == other.pc.picture());
        }
    };
    check(&m, 0);
    same(&mut m);
    m.press(0x2C);
    m.run(3);
    // The second line, and 16 pixels: what is behind the last line that was written is empty.
    let (_, _, pixels) = m.pc.picture();
    let pixels = pixels.to_vec();
    assert!(pixels[..640 * 400].iter().zip(640 * 2 + 16..).all(|(p, at): (_, usize)| (*p == 0x56_3412) == (((at >> 8) + (at >> 16)) as u8 == 1)));
    same(&mut m);
    m.press(0x2C);
    m.run(3);
    let (w, h, pixels) = m.pc.picture();
    assert_eq!((w, h, m.pc.cpu.mem[0x8405]), (640, 480, 77));
    let other = (0..640 * 480 - 1).find(|i| pixels[*i] != 0);
    assert_eq!((other, pixels[640 * 480 - 1]), (None, 0xFF_FFFF));
    same(&mut m);
    // A state from before there was such a thing: nothing of it is left.
    let old = switched_on().pc.save(Vec::new());
    let mut other = m.pc.clone();
    assert!(other.restore(&old, false) && !other.is_high() && other.save(Vec::new()) == old);
    m.press(0x2C);
    m.run(10);
    assert_eq!((m.pc.picture().0, m.line(0).as_str()), (720, "3"));
}
