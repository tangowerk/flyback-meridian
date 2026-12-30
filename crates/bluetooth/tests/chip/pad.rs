//! A made-up controller with LE: what it calls out, how it pairs, and its table of attributes.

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
    /// Doesn't answer any more after its confirmation.
    Stops,
    /// Has no reports.
    IsEmpty,
}

#[derive(Default)]
pub struct Pad {
    pub address: [u8; 6],
    pub calls: bool,
    /// A random one under which it calls now.
    pub other: Option<[u8; 6]>,
    pub trick: Trick,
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

pub fn promise((central_random, central): Who, (pad_random, pad): Who, random: &[u8], request: &[u8], response: &[u8]) -> Vec<u8> {
    let first = [&[central_random as u8, pad_random as u8], request, response].concat();
    let second = [&pad[..], &central, &[0; 4]].concat();
    let one = encrypt([0; 16], std::array::from_fn(|i| random[i] ^ first[i]));
    encrypt([0; 16], std::array::from_fn(|i| one[i] ^ second[i])).to_vec()
}

const RESPONSE: [u8; 7] = [2, 3, 0, 1, 16, 3, 3];
const RANDOM: [u8; 16] = [9; 16];
pub const IDENTITY: [u8; 16] = [3; 16];

type Message = (u16, Vec<u8>);

impl Pad {
    pub fn call(&self) -> Vec<u8> {
        let parts = [&[3, 0x19, 0xC4, 3, LE_NAME.len() as u8 + 1, 9], LE_NAME].concat();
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

    fn pairing(&mut self, central: [u8; 6], m: &[u8]) -> Vec<Vec<u8>> {
        match m[0] {
            1 if self.trick == Trick::Refuses => vec![vec![5, 5]],
            1 => {
                self.request = m.to_vec();
                vec![RESPONSE.to_vec()]
            }
            3 => {
                self.promised = m[1..].to_vec();
                vec![[&[3][..], &promise((false, central), (false, self.address), &RANDOM, &self.request, &RESPONSE)].concat()]
            }
            4 if self.trick == Trick::Stops => vec![],
            4 => {
                assert_eq!(promise((false, central), (false, self.address), &m[1..], &self.request, &RESPONSE), self.promised, "we keep ours");
                let mut both = [0; 16];
                both[..8].copy_from_slice(&m[1..9]);
                both[8..].copy_from_slice(&RANDOM[..8]);
                self.first_key = encrypt([0; 16], both);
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
        assert!(name == [0; 10] && key == self.first_key);
        self.encrypted = true;
        let mut identity = vec![9, 0];
        identity.extend(self.address);
        Some([[&[6][..], &KEY].concat(), [&[7][..], &KEY_NAME].concat(), [&[8][..], &IDENTITY].concat(), identity].map(|m| (6, m)).into())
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
                (26, 0x2A4B, MAP.to_vec()),
                (30, 0x2803, part(0x1A, 31, 0x2A4D)),
                (31, 0x2A4D, vec![0; 16]),
                (32, 0x2908, vec![1, 1]),
                (33, 0x2902, vec![0, 0]),
                (34, 0x2803, part(0x0E, 35, 0x2A4D)),
                (35, 0x2A4D, vec![0; 8]),
                (36, 0x2908, vec![3, 2]),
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
                assert_eq!(m[5..], [0x00, 0x28, 0x12, 0x18]);
                if self.trick == Trick::IsEmpty { no(0x0A) } else { vec![vec![7, 20, 0, 40, 0]] }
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
