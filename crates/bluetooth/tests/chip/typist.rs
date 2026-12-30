//! A made-up classic device: how it calls, proves who it is, opens its channels and describes itself. It has its own idea of all of it, not that of the code under test.

pub const NAME: &[u8] = b"Made-up Keyboard";
pub const KEY: [u8; 16] = *b"the classic key.";
/// A list of six keys behind an id, and media keys.
pub const MAP: &[u8] = &[
    0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x95, 1, 0x75, 8, 0x81, 1, //
    0x95, 6, 0x75, 8, 0x15, 0, 0x26, 0xFF, 0, 0x05, 7, 0x19, 0, 0x29, 0xFF, 0x81, 0, 0xC0, //
    0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 2, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 2, 0x09, 0xE9, 0x09, 0xEA, 0x81, 2, 0x95, 6, 0x81, 1, 0xC0,
];
/// Its own reports have another number and another shape than the simple ones.
pub const OTHER_MAP: &[u8] = &[
    0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 0x20, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, //
    0x95, 6, 0x75, 8, 0x15, 0, 0x26, 0xFF, 0, 0x05, 7, 0x19, 0, 0x29, 0xFF, 0x81, 0, 0xC0,
];
pub const MAKER: [u16; 2] = [0xABC, 0xDEF];
pub const APPLE: [u16; 2] = [0x004C, 0x0321];

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Quirk {
    #[default]
    None,
    /// From before 2.1: any PIN that both have.
    Old,
    /// Says that it has neither keys nor a screen, whatever it calls itself.
    WantsNoCode,
    /// The same, and sends the simple reports until it is told to send its own.
    BeginsSimple,
    /// And doesn't do as it is told.
    StaysSimple,
    /// Has a screen, by its own word, or one with yes and no.
    HasScreen,
    SaysYesOrNo,
    /// The same, and wants nobody who asks for protection.
    WantsPlain,
    /// Nor anybody else.
    WantsNobody,
    /// Has keys, by its own word, but the chips agree on nothing to type.
    HasKeys,
    /// Its encryption is a joke.
    ShortKey,
    /// Knows nothing of SDP.
    Mute,
    /// Began to prove itself at the same moment.
    Collides,
    /// Opens no channel by itself.
    Waits,
    /// A key that everybody knows.
    PublicKey,
}

#[derive(Default)]
pub struct Typist {
    pub address: [u8; 6],
    pub class: [u8; 3],
    pub quirk: Quirk,
    pub country: u8,
    /// It wants to be found, and answers when it is paged.
    pub visible: bool,
    pub connected: bool,
    /// Never says that something has arrived.
    pub silent: bool,
    pub encrypted: bool,
    pub bonded: bool,
    /// What has to be typed on it now.
    pub code: Option<u32>,
    /// What we asked for, and the kind of key that comes of it, if not the usual one.
    pub asked: u8,
    pub worth: Option<u8>,
    /// It asked to be let in itself.
    pub called: bool,
    /// Ours and its numbers of the channels: for questions, control, reports.
    pub channels: [(u16, u16); 3],
    /// Agreed on in both directions.
    pub agreed: [u8; 3],
    /// What came on the control channel.
    pub told: Vec<Vec<u8>>,
    /// How often it was told to wait with its channels.
    pub waited: u32,
    pub answer: Vec<u8>,
}

const PSMS: [u16; 3] = [1, 0x11, 0x13];

type Message = (u16, Vec<u8>);

fn signal(code: u8, words: &[u16]) -> Message {
    let body: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    (1, [&[code, 9, body.len() as u8, 0][..], &body].concat())
}

/// A list of lists, as SDP has them.
fn list(body: &[u8]) -> Vec<u8> {
    [&[0x36, (body.len() >> 8) as u8, body.len() as u8][..], body].concat()
}

impl Typist {
    pub fn reset(&mut self) {
        (self.connected, self.encrypted, self.called, self.code, self.channels, self.agreed) = (false, false, false, None, Default::default(), [0; 3]);
    }

    /// Events are addressed the usual way round.
    pub fn around(&self) -> Vec<u8> {
        let mut words = vec![NAME.len() as u8 + 1, 9];
        words.extend(NAME);
        words.resize(240, 0);
        let [a, b, c] = self.class;
        [&[4, 0x2F, 255, 1][..], &self.address, &[1, 0, a, b, c, 0x34, 0x12, 0xC4], &words].concat()
    }

    /// Asks for its channels; both at once, although the first may still have to wait.
    pub fn open(&mut self) -> Vec<Message> {
        if self.quirk == Quirk::Waits {
            return vec![];
        }
        self.channels[1].1 = 0x71;
        vec![signal(0xA, &[2]), signal(2, &[0x11, 0x71])]
    }

    fn is_apples(&self) -> bool {
        matches!(self.quirk, Quirk::BeginsSimple | Quirk::StaysSimple)
    }

    pub fn has(&self) -> u8 {
        match self.quirk {
            Quirk::HasScreen => 0,
            Quirk::SaysYesOrNo | Quirk::WantsPlain | Quirk::WantsNobody => 1,
            Quirk::WantsNoCode | Quirk::BeginsSimple | Quirk::StaysSimple => 3,
            _ if self.class[0] & 0x40 != 0 => 2,
            _ => 3,
        }
    }

    /// What it sends while these are down.
    pub fn report(&self, keys: &[u8]) -> Vec<u8> {
        let is_own = self.is_apples() && self.quirk != Quirk::StaysSimple && self.told.last().is_some_and(|t| t == &[0x71]);
        let mut report = if is_own { vec![0x20, 0] } else { vec![1, 0, 0] };
        report.extend(keys);
        report.resize(if is_own { 8 } else { 9 }, 0);
        report
    }

    pub fn is_open(&self) -> bool {
        self.agreed[1..] == [3, 3]
    }

    pub fn hear(&mut self, channel: u16, m: &[u8]) -> Vec<Message> {
        if channel == 1 {
            assert_eq!(m.len(), 4 + m[2] as usize);
            let words: Vec<u16> = m[4..].chunks(2).map(|w| u16::from_le_bytes([w[0], *w.get(1).unwrap_or(&0)])).collect();
            return self.signal(m[0], m[1], &words);
        }
        let which = self.channels.iter().position(|c| c.1 == channel).expect("one of its channels");
        assert_eq!(self.agreed[which], 3, "agreed first");
        match which {
            0 => vec![(self.channels[0].0, self.describe(m))],
            1 => {
                self.told.push(m.to_vec());
                vec![(self.channels[1].0, vec![if self.quirk == Quirk::StaysSimple { 3 } else { 0 }])]
            }
            _ => panic!("reports for it"),
        }
    }

    fn signal(&mut self, code: u8, id: u8, words: &[u16]) -> Vec<Message> {
        let which = |c: &Self, at: u16| c.channels.iter().position(|c| c.1 == at).unwrap();
        let mut out = match code {
            // It is asked for a channel.
            2 => {
                let i = PSMS.iter().position(|p| *p == words[0]).unwrap();
                if i == 0 && self.quirk == Quirk::Mute {
                    vec![signal(3, &[0, words[1], 2, 0])]
                } else {
                    assert!(self.encrypted || i == 0);
                    let its = 0x70 + i as u16;
                    (self.channels[i], self.agreed[i]) = ((words[1], its), 0);
                    vec![signal(3, &[its, words[1], 0, 0]), signal(4, &[words[1], 0])]
                }
            }
            3 if words[2] == 0 => {
                let i = which(self, words[1]);
                self.channels[i].0 = words[0];
                vec![signal(4, &[words[0], 0])]
            }
            3 => {
                assert_eq!(words[2], 1, "refused: {words:?}");
                self.waited += 1;
                vec![]
            }
            4 => {
                let i = which(self, words[0]);
                self.agreed[i] |= 1;
                vec![signal(5, &[self.channels[i].0, 0, 0])]
            }
            5 => {
                assert_eq!(words[2], 0);
                let i = which(self, self.channels.iter().find(|c| c.1 == words[0]).unwrap().1);
                self.agreed[i] |= 2;
                // Now the other one.
                if i == 1 && self.called && self.channels[2].1 == 0 {
                    self.channels[2].1 = 0x72;
                    vec![signal(2, &[0x13, 0x72])]
                } else {
                    vec![]
                }
            }
            6 => {
                let i = which(self, words[0]);
                (self.channels[i], self.agreed[i]) = Default::default();
                vec![signal(7, words)]
            }
            7 | 9 | 0xB => vec![],
            code => panic!("signal {code}"),
        };
        if [2, 4, 6].contains(&code) {
            out[0].1[1] = id;
        }
        out
    }

    /// Its answers, in small pieces.
    fn describe(&mut self, m: &[u8]) -> Vec<u8> {
        assert_eq!((m[0], m[4] as usize), (6, m.len() - 5));
        let service = u16::from_be_bytes([m[8], m[9]]);
        assert_eq!(m[5..8], [0x35, 3, 0x19]);
        let from = if m[19] == 0 { 0 } else { m[20] as usize };
        if from == 0 {
            let (map, [vendor, product]) = if self.is_apples() { (OTHER_MAP, APPLE) } else { (MAP, MAKER) };
            let report = list(&[&[0x08, 0x22, 0x25, map.len() as u8][..], map].concat());
            let ([a, b], [c, d]) = (vendor.to_be_bytes(), product.to_be_bytes());
            self.answer = list(&match service {
                0x1124 => list(&[&[0x09, 2, 3, 0x08, self.country, 0x09, 2, 4, 0x28, 1, 0x09, 2, 6][..], &list(&report)].concat()),
                0x1200 => list(&[0x09, 2, 1, 0x09, a, b, 0x09, 2, 2, 0x09, c, d]),
                _ => panic!("service {service:x}"),
            });
        }
        let to = self.answer.len().min(from + 48);
        let mark: &[u8] = if to == self.answer.len() { &[0] } else { &[1, to as u8] };
        let body = [&[0, (to - from) as u8][..], &self.answer[from..to], mark].concat();
        [&[7, m[1], m[2], 0, body.len() as u8][..], &body].concat()
    }
}
