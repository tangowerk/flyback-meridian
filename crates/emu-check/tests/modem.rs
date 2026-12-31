//! Machines that dial with a modem at their serial port, each with a small program of ours, and a network that is made up.

use luneo_beam_emu::{Calling, Emulator, Game, Input, JOURNAL, System, Told, Wish};
use luneo_beam_emu_check::{amiga, roms};

/// As the Amiga hears it: its own command, then the call.
const CALL: &str = "ATE0DTbbs.example\r\r\nCONNECT 9600\r\nWelcome.\r\nYour name? ";
/// So long two modems take at most until they have come to terms.
const HANDSHAKE: usize = 1000;
const PC: &[u8] = include_bytes!("../../pc/tests/modem.bin");
const DISK: &str = "Calls.img";
/// `fast`, `33600` and so on in the list of options.
const OFF: usize = 0;
const SLOW: usize = 1;
const FAST: usize = 5;

struct Rig {
    e: Emulator,
    disk: Vec<u8>,
    journal: Vec<u8>,
    dialled: Vec<String>,
    /// What the other side still has to say, and what it has heard.
    says: Vec<u8>,
    heard: Vec<u8>,
    hung_up: usize,
    sound: Vec<[i16; 2]>,
}

fn start(system: System, modem: usize) -> Emulator {
    let place = system.options().iter().position(|o| o.name == "modem").unwrap();
    let mut options: Vec<usize> = system.options().iter().map(|o| o.standard).collect();
    options[place] = modem;
    let disk = amiga::caller();
    let (name, disks) = if system == System::Amiga { ("calls.adf", vec![&disk[..]]) } else { (DISK, vec![]) };
    Emulator::load_game(system, &Game { name, disks: &disks, first: 0, options: &options }, &roms(), 48_000, None).unwrap()
}

impl Rig {
    fn new(system: System, modem: usize) -> Self {
        let mut disk = PC.to_vec();
        disk.resize(1 << 20, 0);
        Self { e: start(system, modem), disk, journal: vec![0; 8 << 20], dialled: vec![], says: b"Welcome.\r\nYour name? ".into(), heard: vec![], hung_up: 0, sound: vec![] }
    }

    fn answer(&mut self, wish: Wish) -> Told {
        match wish {
            Wish::Dial(number) => {
                self.dialled.push(number);
                Told::Call(1)
            }
            Wish::Take { len: 0, .. } => Told::Taken(vec![], Calling::Open),
            Wish::Take { len, .. } => Told::Taken(self.says.drain(..len.min(self.says.len())).collect(), Calling::Open),
            Wish::Say { data, .. } => {
                self.heard.extend(&data);
                Told::Said(data.len())
            }
            Wish::HangUp(_) => {
                self.hung_up += 1;
                Told::HungUp
            }
            Wish::Names => Told::Names(vec![(DISK.into(), self.disk.len() as u64)]),
            Wish::Journal => Told::Journal { size: self.journal.len() as u64, whose: 1, seed: 1, note: String::new() },
            Wish::Read { file, from, len } => Told::Read(if file == JOURNAL { &self.journal } else { &self.disk }[from as usize..][..len].to_vec()),
            Wish::Write { file, from, data } => {
                (if file == JOURNAL { &mut self.journal } else { &mut self.disk })[from as usize..][..data.len()].copy_from_slice(&data);
                Told::Written
            }
            Wish::Notes => Told::Notes(String::new()),
            _ => Told::Written,
        }
    }

    fn run(&mut self, pictures: usize, input: &Input) {
        for _ in 0..pictures {
            self.sound.clear();
            self.e.run_frame(input, &mut self.sound);
            for _ in 0..8 {
                let Some(wish) = self.e.wants() else { break };
                let told = self.answer(wish);
                self.e.told(&told);
            }
        }
    }

    /// Up to a call, at most so many pictures.
    fn dials(&mut self, pictures: usize) {
        let done = (0..pictures).any(|_| {
            self.run(1, &Input::default());
            !self.dialled.is_empty()
        });
        assert!(done);
        assert_eq!(self.dialled, ["bbs.example"]);
    }

    /// In the Amiga: the lines DSR, CTS and CD, and what came.
    fn noted(&mut self) -> (u8, String) {
        let memory = self.e.memory().unwrap();
        let at = amiga::HEARD as usize / 2;
        let bytes: Vec<u8> = memory.words[at..].iter().flat_map(|w| w.to_be_bytes()).take_while(|b| *b != 0).collect();
        (memory.words[at - 1] as u8 & 0x38, String::from_utf8(bytes).unwrap())
    }
}

#[test]
fn an_amiga_dials() {
    let mut r = Rig::new(System::Amiga, FAST);
    r.dials(200);
    r.run(HANDSHAKE, &Input::default());
    assert_eq!(r.noted(), (0, CALL.into()));
    assert!(r.heard.ends_with(b"Welcome.\r\nYour name? "), "{:?}", r.heard);
    // Whoever goes on from a state finds the line dead.
    let state = r.e.save_state();
    let mut other = Rig::new(System::Amiga, FAST);
    other.e.load_state(&state).unwrap();
    other.run(20, &Input::default());
    let (lines, said) = other.noted();
    assert!(lines == 0x20 && said.ends_with("Your name? \r\nNO CARRIER\r\n"), "{lines:x} {said:?}");
    // One without a modem goes on as well, and the other way round.
    let mut without = Rig::new(System::Amiga, OFF);
    without.e.load_state(&state).unwrap();
    without.run(20, &Input::default());
    assert_eq!(without.noted().0, 0x38);
    let state = without.e.save_state();
    other.e.load_state(&state).unwrap();
    other.run(20, &Input::default());
    assert_eq!(other.noted().0, 0x20);
}

#[test]
fn an_amiga_without_a_modem_sends_to_nobody() {
    let mut r = Rig::new(System::Amiga, OFF);
    r.run(200, &Input::default());
    assert_eq!((r.dialled.len(), r.noted()), (0, (0x38, String::new())));
}

/// What a machine keeps for a moment, to go back to, has the bytes that are on their way.
#[test]
fn going_back_a_few_pictures_loses_nothing() {
    let mut r = Rig::new(System::Amiga, FAST);
    r.dials(200);
    r.run(4, &Input::default());
    let mut mark = Vec::new();
    for _ in 0..HANDSHAKE {
        mark.clear();
        assert!(r.e.mark(&mut mark));
        let memory = r.e.memory().unwrap().words.to_vec();
        (0..2).for_each(|_| r.e.run_frame(&Input::default(), &mut Vec::new()));
        r.e.memory().unwrap().words.copy_from_slice(&memory);
        r.e.back_to(&mark).unwrap();
        r.run(1, &Input::default());
    }
    assert_eq!(r.noted().1, CALL);
}

#[test]
fn a_pc_dials_and_types() {
    let mut r = Rig::new(System::Pc, FAST);
    r.dials(300);
    r.run(30, &Input::default());
    for usage in [0x0E, 0x0C, 0x10, 0x28] {
        let mut input = Input::default();
        input.keys.set(usage, true);
        r.run(4, &input);
        r.run(4, &Input::default());
    }
    r.run(20, &Input::default());
    assert!(r.says.is_empty() && r.heard.ends_with(b"kim\r"), "{:?}", r.heard);
    let state = r.e.save_state();
    assert_eq!(&state[..4], b"LBP4");
    for modem in [OFF, SLOW, FAST] {
        let mut other = Rig::new(System::Pc, modem);
        other.run(30, &Input::default());
        other.e.load_state(&state).unwrap();
        other.dialled.clear();
        other.heard.clear();
        other.run(30, &Input::default());
        // It goes on without the call, and nobody dials again.
        assert_eq!((other.dialled.len(), other.heard.len()), (0, 0));
        assert_eq!(&other.e.save_state()[..4], if modem == OFF { b"LBP3" } else { b"LBP4" });
    }
}

#[test]
fn a_pc_without_a_modem_calls_nobody() {
    let mut r = Rig::new(System::Pc, OFF);
    r.run(300, &Input::default());
    assert!(r.dialled.is_empty());
}

/// The program of the PC says ATM0; that of the Amiga says nothing, and is heard as long as the number is dialled and the modems shake hands.
#[test]
fn the_speaker_is_heard_until_there_is_a_connection() {
    let loud = |r: &Rig| r.sound.iter().any(|s| s[0].unsigned_abs() > 200);
    let mut r = Rig::new(System::Amiga, SLOW);
    r.dials(200);
    r.run(20, &Input::default());
    assert!(loud(&r));
    r.run(HANDSHAKE, &Input::default());
    assert!(!loud(&r), "{:?}", r.noted());
    assert!(r.noted().1.ends_with("\r\nCONNECT\r\nWelcome.\r\nYour name? "), "{:?}", r.noted());
}
