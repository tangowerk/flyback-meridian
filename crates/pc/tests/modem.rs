//! A program that dials with COM1 and shows what comes back: `modem.asm` is on the disk.

use luneo_beam_modem::{Event, Fail};
use luneo_beam_pc::{Asked, Config, Pc, SECTOR};

const SECTORS: usize = 4096;

struct Machine(Pc);

fn switched_on(modem: bool) -> Machine {
    let mut m = Machine(Pc::new(&Config { sectors: SECTORS as u32, modem, ..Config::default() }));
    m.run(90);
    m
}

impl Machine {
    fn run(&mut self, pictures: u32) {
        let mut disk = include_bytes!("modem.bin").to_vec();
        disk.resize(SECTORS * SECTOR, 0);
        for _ in 0..pictures {
            while !self.0.run() {
                let Asked::Read { from, len } = self.0.asked().unwrap().clone() else { panic!("it writes") };
                self.0.answer(Some(&disk[from as usize * SECTOR..][..len]));
            }
        }
    }

    fn text(&self) -> String {
        let line = |y: usize| (0..80).map(|x| self.0.letter(2 * (80 * y + x)) as char).collect::<String>().trim_end_matches([' ', '\0']).to_string();
        (0..25).map(line).collect::<Vec<_>>().join("\n").trim_end().into()
    }
}

#[test]
fn it_dials_and_talks() {
    let mut m = switched_on(true);
    let modem = |m: &mut Machine| m.0.serial().as_mut().unwrap().modem.clone();
    assert!(modem(&mut m).is_dialing(), "{}", m.text());
    let now = m.0.cpu.count;
    let serial = m.0.serial().as_mut().unwrap();
    assert_eq!(serial.modem.events(), [Event::Dial("bbs.example".into())]);
    serial.modem.connected(Ok(()), now);
    let long = (0..40).map(|i| format!("Line {i} of a BBS that has a lot to say.\r\n")).collect::<String>();
    serial.modem.receive(long.as_bytes(), now);
    serial.modem.receive(b"Your name? ", now);
    m.run(160);
    let text = m.text();
    assert!(text.ends_with("\nLine 38 of a BBS that has a lot to say.\nLine 39 of a BBS that has a lot to say.\nYour name?"), "{text}");
    // Typed, sent, and echoed by nobody.
    for key in [0x0E, 0x0C, 0x10, 0x28] {
        m.0.key(key, true);
        m.run(4);
        m.0.key(key, false);
        m.run(2);
    }
    let now = m.0.cpu.count;
    let serial = m.0.serial().as_mut().unwrap();
    assert_eq!(serial.modem.events(), [Event::Data(b"kim\r".into())]);
    serial.modem.carrier_lost(now);
    m.run(20);
    assert!(m.text().ends_with("Your name?\nNO CARRIER"), "{}", m.text());
}

#[test]
fn nobody_is_there() {
    let mut m = switched_on(true);
    let now = m.0.cpu.count;
    m.0.serial().as_mut().unwrap().modem.connected(Err(Fail::Busy), now);
    m.run(10);
    assert!(m.text().ends_with("ATM0DTbbs.example\nBUSY"), "{}", m.text());
}

#[test]
fn without_a_modem_there_is_no_port() {
    let m = switched_on(false);
    assert_eq!(m.text(), "No COM1");
}
