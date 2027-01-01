//! A made-up controller with LE: what it calls out, how it pairs, and its table of attributes.

use super::{points, typist};
use aes::{Aes128Enc, cipher::{BlockCipherEncrypt, KeyInit}};

pub const LE_NAME: &[u8] = b"Made-up Pad";
pub const MAP: [u8; 300] = {
    let mut map = [0; 300];
    let mut i = 0;
    while i < 300 {
        map[i] = (i * 7) as u8;
        i += 1;
    }
    map
};
pub const KEY: [u8; 16] = *b"the key we agree";
pub const KEY_NAME: [u8; 10] = *b"itsname\x01\x02\x03";

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Trick {
    #[default]
    None,
    /// The number isn't the promised one.
    Lies,
    /// Says no.
    Refuses,
    /// Takes the link, but never answers.
    Sulks,
    /// Doesn't answer any more after its confirmation.
    Stops,
    /// Has no reports.
    IsEmpty,
    /// Falls silent when it is asked for its battery.
    HidesBattery,
}

/// What it is, and how it pairs.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Way {
    #[default]
    Pad,
    /// A keyboard from before 4.2.
    Old,
    Newer,
    /// A keyboard that says that it has no keys.
    WantsNoCode,
    /// A mouse that knows the newer way.
    Mouse,
}

#[derive(Default)]
pub struct Pad {
    pub way: Way,
    /// Sent ours back as its own.
    pub mirrors: bool,
    pub typed: Option<u32>,
    /// What it heard while nobody had typed yet.
    pub held: Option<Vec<u8>>,
    /// How many rounds are over, and what it keeps from its proof for the end.
    pub round: u32,
    pub random_of_ours: [u8; 16],
    pub central: [u8; 6],
    pub new_key: Option<[u8; 16]>,
    pub address: [u8; 6],
    pub calls: bool,
    /// A random one under which it calls now.
    pub other: Option<[u8; 6]>,
    pub trick: Trick,
    /// So many links break before anything is heard on them.
    pub breaks: u32,
    /// Keeps the key; without, it has forgotten us.
    pub bonded: bool,
    pub connected: bool,
    pub encrypted: bool,
    /// Its switch is on.
    pub sends: bool,
    pub written: Vec<(u16, Vec<u8>)>,
    /// What we said of our identity.
    pub ours: Vec<u8>,
    /// The key for now, once it is known.
    pub first_key: [u8; 16],
    pub request: Vec<u8>,
    pub promised: Vec<u8>,
    /// Rhythm it was granted.
    pub granted: Option<u16>,
}

pub fn encrypt(key: [u8; 16], mut block: [u8; 16]) -> [u8; 16] {
    let mut key = key;
    key.reverse();
    block.reverse();
    let mut b = block.into();
    Aes128Enc::new(&key.into()).encrypt_block(&mut b);
    let mut out: [u8; 16] = b.into();
    out.reverse();
    out
}

/// Whether an address is a random one, and the address.
type Who = (bool, [u8; 6]);

pub fn promise(code: [u8; 16], (central_random, central): Who, (pad_random, pad): Who, random: &[u8], request: &[u8], response: &[u8]) -> Vec<u8> {
    let first = [&[central_random as u8, pad_random as u8], request, response].concat();
    let second = [&pad[..], &central, &[0; 4]].concat();
    let one = encrypt(code, std::array::from_fn(|i| random[i] ^ first[i]));
    encrypt(code, std::array::from_fn(|i| one[i] ^ second[i])).to_vec()
}

/// AES-CMAC with the highest byte first, as it is written down in RFC 4493.
fn cmac(key: [u8; 16], message: &[u8]) -> [u8; 16] {
    let aes = |block: [u8; 16]| -> [u8; 16] {
        let mut b = block.into();
        Aes128Enc::new(&key.into()).encrypt_block(&mut b);
        b.into()
    };
    let twice = |k: [u8; 16]| {
        let mut out: [u8; 16] = std::array::from_fn(|i| k[i] << 1 | k.get(i + 1).map_or(0, |n| n >> 7));
        out[15] ^= if k[0] & 0x80 != 0 { 0x87 } else { 0 };
        out
    };
    let one = twice(aes([0; 16]));
    let mut message = message.to_vec();
    let mask = if !message.is_empty() && message.len().is_multiple_of(16) {
        one
    } else {
        message.push(0x80);
        message.resize(message.len().next_multiple_of(16), 0);
        twice(one)
    };
    let at = message.len() - 16;
    message[at..].iter_mut().zip(mask).for_each(|(m, k)| *m ^= k);
    message.chunks(16).fold([0; 16], |state, c| aes(std::array::from_fn(|i| state[i] ^ c[i])))
}

fn turned<const N: usize>(from: &[u8]) -> [u8; N] {
    let mut out: [u8; N] = from.try_into().unwrap();
    out.reverse();
    out
}

/// The first halves of the points, highest byte first: of the chip and of the keyboard.
fn halves() -> [[u8; 32]; 2] {
    [turned(&points::OF_CHIP[..32]), turned(&points::OF_KEYBOARD[..32])]
}

const NEWER: [u8; 7] = [2, 2, 0, 1 | 4 | 8, 16, 2, 2];
const RESPONSE: [u8; 7] = [2, 3, 0, 1, 16, 3, 3];
const RANDOM: [u8; 16] = [9; 16];
pub const IDENTITY: [u8; 16] = [3; 16];

type Message = (u16, Vec<u8>);

fn self_bit(code: Option<u32>, round: u32) -> u8 {
    code.map_or(0, |c| 0x80 | (c >> round & 1) as u8)
}

fn code_of(code: Option<u32>) -> [u8; 16] {
    let mut out = [0; 16];
    out[..4].copy_from_slice(&code.unwrap_or(0).to_le_bytes());
    out
}

impl Pad {
    pub fn call(&self) -> Vec<u8> {
        let kind = match self.way {
            Way::Pad => 0xC4,
            Way::Mouse => 0xC2,
            _ => 0xC1,
        };
        let parts = [&[3, 0x19, kind, 3, LE_NAME.len() as u8 + 1, 9], LE_NAME].concat();
        super::call_of(self.other.unwrap_or(self.address), 0, self.other.is_some(), &parts)
    }

    pub fn connect(&mut self) -> Vec<Message> {
        (self.connected, self.encrypted, self.sends) = (true, false, false);
        // It asks things itself: for the length, for its rhythm, and for pairing.
        vec![(4, vec![2, 23, 0]), (5, vec![0x12, 7, 8, 0, 6, 0, 8, 0, 0, 0, 0x2C, 1]), (6, vec![0x0B, 1])]
    }

    pub fn hear(&mut self, central: [u8; 6], channel: u16, m: &[u8]) -> Vec<Message> {
        match channel {
            6 => self.pairing(central, m).into_iter().map(|m| (6, m)).collect(),
            4 => self.attributes(m).into_iter().map(|m| (4, m)).collect(),
            5 => {
                assert_eq!(m[..4], [0x13, 7, 2, 0]);
                self.granted = Some(u16::from_le_bytes([m[4], m[5]]));
                vec![]
            }
            _ => panic!("channel {channel}"),
        }
    }

    fn response(&self) -> [u8; 7] {
        match self.way {
            Way::Pad => RESPONSE,
            Way::Old => [2, 2, 0, 1 | 4, 16, 3, 3],
            Way::Newer => NEWER,
            Way::WantsNoCode | Way::Mouse => [2, 3, 0, 1 | 8, 16, 2, 2],
        }
    }

    /// Goes on with what it heard before the code was there.
    pub fn enter(&mut self, code: u32) -> Vec<Message> {
        self.typed = Some(code);
        let held = self.held.take().expect("it was waiting");
        let mut out = vec![vec![0x0E, 0], vec![0x0E, 4]];
        out.extend(self.pairing([1; 6], &held));
        out.into_iter().map(|m| (6, m)).collect()
    }

    fn newer(&mut self, m: &[u8]) -> Vec<Vec<u8>> {
        let [ours, its] = halves();
        let bit = |c: &Self| self_bit(c.typed, c.round);
        match m[0] {
            0x0C => {
                assert_eq!(m[1..], points::OF_CHIP);
                self.round = 0;
                let point = if self.mirrors { points::OF_CHIP } else { points::OF_KEYBOARD };
                let mut out = vec![[&[0x0C][..], &point].concat()];
                // Without a code only it promises, and at once.
                if self.way != Way::Newer {
                    out.push([&[3][..], &turned::<16>(&cmac(turned(&RANDOM), &[&its[..], &ours, &[0]].concat()))].concat());
                }
                out
            }
            3 => {
                self.promised = m[1..].to_vec();
                vec![[&[3][..], &turned::<16>(&cmac(turned(&RANDOM), &[&its[..], &ours, &[bit(self)]].concat()))].concat()]
            }
            4 => {
                self.random_of_ours = m[1..].try_into().unwrap();
                if self.way == Way::Newer {
                    let right = turned::<16>(&cmac(turned(&m[1..]), &[&ours[..], &its, &[bit(self)]].concat()));
                    if right[..] != self.promised[..] {
                        return vec![vec![5, 4]];
                    }
                }
                self.round += 1;
                let mut random = RANDOM;
                random[3] ^= (self.trick == Trick::Lies) as u8;
                vec![[&[4][..], &random].concat()]
            }
            0x0D => {
                assert!(self.round == if self.way == Way::Newer { 20 } else { 1 });
                let salt = [0x6C, 0x88, 0x83, 0x91, 0xAA, 0xF5, 0xA5, 0x38, 0x60, 0x37, 0x0B, 0xDB, 0x5A, 0x60, 0x83, 0xBE];
                let t = cmac(salt, &turned::<32>(&points::SHARED));
                let who = |a: [u8; 6]| [&[0][..], &turned::<6>(&a)].concat();
                let (central, own) = (who(self.central), who(self.address));
                let (n1, n2) = (turned::<16>(&self.random_of_ours), turned::<16>(&RANDOM));
                let key = |n: u8| cmac(t, &[&[n][..], b"btle", &n1, &n2, &central, &own, &[1, 0]].concat());
                let mut code = [0; 16];
                code[12..].copy_from_slice(&self.typed.unwrap_or(0).to_be_bytes());
                let how = |of: &[u8]| [of[3], of[2], of[1]];
                let theirs = cmac(key(0), &[&n1[..], &n2, &code, &how(&self.request), &central, &own].concat());
                assert_eq!(turned::<16>(&theirs)[..], m[1..], "the proof");
                let its = cmac(key(0), &[&n2[..], &n1, &code, &how(&self.response()), &own, &central].concat());
                self.new_key = Some(turned(&key(1)));
                vec![[&[0x0D][..], &turned::<16>(&its)].concat()]
            }
            _ => unreachable!(),
        }
    }

    fn pairing(&mut self, central: [u8; 6], m: &[u8]) -> Vec<Vec<u8>> {
        // It waits for the person.
        if m[0] == 3 && [Way::Old, Way::Newer].contains(&self.way) && self.typed.is_none() {
            (self.held, self.central) = (Some(m.to_vec()), central);
            return vec![];
        }
        let central = if [Way::Old, Way::Newer].contains(&self.way) && self.typed.is_some() { self.central } else { central };
        self.central = central;
        if ![Way::Pad, Way::Old].contains(&self.way) && [0x0C, 3, 4, 0x0D].contains(&m[0]) {
            return self.newer(m);
        }
        let (code, response) = (code_of(self.typed), self.response());
        match m[0] {
            1 if self.trick == Trick::Sulks => vec![],
            1 if self.trick == Trick::Refuses => vec![vec![5, 5]],
            1 => {
                (self.request, self.typed) = (m.to_vec(), None);
                vec![response.to_vec()]
            }
            3 => {
                self.promised = m[1..].to_vec();
                vec![[&[3][..], &promise(code, (false, central), (false, self.address), &RANDOM, &self.request, &response)].concat()]
            }
            4 if self.trick == Trick::Stops => vec![],
            4 => {
                if promise(code, (false, central), (false, self.address), &m[1..], &self.request, &response) != self.promised {
                    // Only a wrong code can do that.
                    assert_eq!(self.way, Way::Old);
                    return vec![vec![5, 4]];
                }
                let mut both = [0; 16];
                both[..8].copy_from_slice(&m[1..9]);
                both[8..].copy_from_slice(&RANDOM[..8]);
                self.first_key = encrypt(code, both);
                let mut random = RANDOM;
                random[3] ^= (self.trick == Trick::Lies) as u8;
                vec![[&[4][..], &random].concat()]
            }
            6..=9 => {
                assert!(self.encrypted);
                if m[0] == 9 {
                    self.ours = m[1..].to_vec();
                    self.bonded = true;
                }
                vec![]
            }
            5 => vec![],
            kind => panic!("pairing message {kind}"),
        }
    }

    /// Whether this is the right key, and what it says then.
    pub fn encrypt(&mut self, key: &[u8], name: &[u8]) -> Option<Vec<Message>> {
        if name == KEY_NAME {
            self.encrypted = self.bonded && key == KEY;
            return self.encrypted.then(Vec::new);
        }
        assert!(name == [0; 10]);
        if let Some(new) = self.new_key {
            self.encrypted = key == new;
            if self.bonded {
                return self.encrypted.then(Vec::new);
            }
        } else {
            assert!(key == self.first_key);
            self.encrypted = true;
        }
        let mut identity = vec![9, 0];
        identity.extend(self.address);
        let all = [[&[6][..], &KEY].concat(), [&[7][..], &KEY_NAME].concat(), [&[8][..], &IDENTITY].concat(), identity];
        Some(all.into_iter().skip(if self.new_key.is_some() { 2 } else { 0 }).map(|m| (6, m)).collect())
    }

    /// Handle, type and value.
    fn table(&self) -> Vec<(u16, u16, Vec<u8>)> {
        let part = |can: u8, value: u16, kind: u16| [&[can][..], &value.to_le_bytes(), &kind.to_le_bytes()].concat();
        let mut all = vec![
            (1, 0x2800, vec![0x00, 0x18]),
            (2, 0x2803, part(2, 3, 0x2A00)),
            (3, 0x2A00, LE_NAME.to_vec()),
            (9, 0x2800, vec![0x0A, 0x18]),
            (10, 0x2803, part(2, 11, 0x2A50)),
            (11, 0x2A50, vec![2, 0x5E, 0x04, 0x13, 0x0B, 9, 5]),
        ];
        if self.trick != Trick::IsEmpty {
            all.extend([
                (20, 0x2800, vec![0x12, 0x18]),
                (21, 0x2803, part(2, 22, 0x2A4A)),
                (22, 0x2A4A, vec![0x11, 1, 0, 3]),
                // Its type has 16 bytes: nobody knows it.
                (23, 0x2803, [&[2, 24, 0][..], &[0xAA; 16]].concat()),
                (24, 0xAAAA, vec![1]),
                (25, 0x2803, part(2, 26, 0x2A4B)),
                (26, 0x2A4B, if self.way == Way::Pad { MAP.to_vec() } else { typist::MAP.to_vec() }),
                (30, 0x2803, part(0x1A, 31, 0x2A4D)),
                (31, 0x2A4D, vec![0; 16]),
                (32, 0x2908, vec![1, 1]),
                (33, 0x2902, vec![0, 0]),
                (34, 0x2803, part(0x0E, 35, 0x2A4D)),
                (35, 0x2A4D, vec![0; 8]),
                (36, 0x2908, vec![3, 2]),
                (50, 0x2800, vec![0x0F, 0x18]),
                (51, 0x2803, part(0x12, 52, 0x2A19)),
                (52, 0x2A19, vec![80]),
                (53, 0x2902, vec![0, 0]),
            ]);
        }
        all
    }

    fn attributes(&mut self, m: &[u8]) -> Vec<Vec<u8>> {
        let at = u16::from_le_bytes([m[1], m[2]]);
        let no = |why: u8| vec![vec![1, m[0], m[1], m[2], why]];
        let table = self.table();
        // At most so much fits into an answer.
        let most = 180;
        let range = || (at, u16::from_le_bytes([m[3], m[4]]));
        if m[0] & 1 == 0 && m[0] != 2 && !self.encrypted {
            return no(0x0F);
        }
        match m[0] {
            2 => vec![vec![3, 180, 0]],
            // Our answer to its question.
            3 => vec![],
            1 => vec![],
            4 => {
                let (from, to) = range();
                let list: Vec<u8> = table.iter().filter(|a| (from..=to).contains(&a.0)).flat_map(|a| [a.0.to_le_bytes(), a.1.to_le_bytes()].concat()).collect();
                if list.is_empty() { no(0x0A) } else { vec![[&[5, 1], &list[..]].concat()] }
            }
            6 => {
                assert_eq!((&m[5..7], m[8]), (&[0x00, 0x28][..], 0x18));
                match m[7] {
                    _ if self.trick == Trick::IsEmpty => no(0x0A),
                    0x12 => vec![vec![7, 20, 0, 40, 0]],
                    0x0F if self.trick == Trick::HidesBattery => vec![],
                    0x0F => vec![vec![7, 50, 0, 53, 0]],
                    kind => panic!("service {kind:#x}"),
                }
            }
            8 => {
                let ((from, to), kind) = (range(), u16::from_le_bytes([m[5], m[6]]));
                let mut found = table.iter().filter(|a| (from..=to).contains(&a.0) && a.1 == kind).peekable();
                let Some(len) = found.peek().map(|a| a.2.len()) else { return no(0x0A) };
                // Only those of the same length, and as many as there is room for.
                let list: Vec<u8> = found.take_while(|a| a.2.len() == len).take(2).flat_map(|a| [&a.0.to_le_bytes(), &a.2[..]].concat()).collect();
                vec![[&[9, len as u8 + 2], &list[..]].concat()]
            }
            0x0A | 0x0C => {
                let Some((.., value)) = table.into_iter().find(|a| a.0 == at) else { return no(1) };
                let from = if m[0] == 0x0A { 0 } else { u16::from_le_bytes([m[3], m[4]]) as usize };
                if from > value.len() {
                    return no(7);
                }
                vec![[&[m[0] + 1], &value[from..value.len().min(from + most - 1)]].concat()]
            }
            0x12 => {
                self.written.push((at, m[3..].to_vec()));
                self.sends |= (at, &m[3..]) == (33, &[1, 0]);
                vec![vec![0x13]]
            }
            0x52 => {
                self.written.push((at, m[3..].to_vec()));
                vec![]
            }
            kind => panic!("question {kind:#x}"),
        }
    }
}
