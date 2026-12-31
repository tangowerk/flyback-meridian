//! From the modem of a machine to the network, and what is heard of it. It is no part of the machine: a state has only the modem, and whoever goes on from
//! one finds the line dead.

use alloc::{collections::VecDeque, string::String, vec::Vec};
use luneo_beam_home::{NO_ANSWER, REFUSED};
use luneo_beam_modem::{Event, Fail, Modem, Sounding, Speaker};
use luneo_beam_tty::telnet::Telnet;

use crate::{Calling, PIECE, Told, Wish};

/// Pictures until it is asked again whether something has come: while there is something, and while there is nothing. In between a machine is as free as any other.
const SOON: u32 = 1;
const LATER: u32 = 3;
/// The computer has sent it, and the network hasn't taken it yet.
const MOST_OUT: usize = 32 << 10;
/// The machine's sound.
const RATE: u32 = 48_000;

/// What Beam says of a number that leads nowhere.
pub const WRONG_NUMBER: &str = "there is no such number";

#[derive(Clone, Debug, Default, PartialEq)]
enum Step {
    #[default]
    Idle,
    Dials(String),
    Rings(u32),
    Open(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Dial,
    Look,
    Say,
    Take,
    HangUp,
}

#[derive(Clone, Default)]
pub struct Phone {
    step: Step,
    /// Calls that nobody wants any more.
    over: Vec<u32>,
    /// What was asked, and whether it still matters.
    asked: Option<(Asked, bool)>,
    /// Pictures until the next question.
    rest: u32,
    telnet: Option<Telnet>,
    out: VecDeque<u8>,
    speaker: Speaker,
}

impl Phone {
    /// A picture has passed.
    pub fn turn(&mut self) {
        self.rest = self.rest.saturating_sub(1);
    }

    /// The machine is another one now.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// It has asked, and its answer is to be told to nobody else.
    pub fn waits(&self) -> bool {
        self.asked.is_some()
    }

    fn end(&mut self) {
        if let Step::Rings(call) | Step::Open(call) = core::mem::take(&mut self.step) {
            self.over.push(call);
        }
        self.out.clear();
        self.telnet = None;
        if let Some((_, matters)) = &mut self.asked {
            *matters = false;
        }
    }

    /// At most one wish for each picture.
    pub fn wants(&mut self, modem: &mut Modem) -> Option<Wish> {
        for event in modem.events() {
            match event {
                Event::Dial(number) => {
                    self.end();
                    (self.step, self.rest) = (Step::Dials(number), 0);
                }
                Event::Hangup => self.end(),
                Event::Data(data) => {
                    if matches!(self.step, Step::Open(_)) && self.out.len() < MOST_OUT {
                        match &self.telnet {
                            Some(telnet) => self.out.extend(telnet.send(&data)),
                            None => self.out.extend(data),
                        }
                    }
                }
            }
        }
        if self.asked.is_some() || self.rest > 0 {
            return None;
        }
        let (asked, wish) = match &self.step {
            _ if let Some(call) = self.over.pop() => (Asked::HangUp, Wish::HangUp(call)),
            Step::Idle => return None,
            Step::Dials(number) => (Asked::Dial, Wish::Dial(number.clone())),
            Step::Rings(call) => (Asked::Look, Wish::Take { call: *call, len: 0 }),
            Step::Open(call) if !self.out.is_empty() => (Asked::Say, Wish::Say { call: *call, data: self.out.iter().take(PIECE).copied().collect() }),
            // It takes no more than the line can bring in a while: the other side waits then.
            Step::Open(call) => (Asked::Take, Wish::Take { call: *call, len: modem.room().min(PIECE) }),
        };
        self.asked = Some((asked, true));
        Some(wish)
    }

    pub fn told(&mut self, told: &Told, modem: &mut Modem, now: u64) {
        let Some((asked, matters)) = self.asked.take() else { return };
        self.rest = SOON;
        if !matters {
            // Whoever gave up while it was made doesn't know its number.
            if let (Asked::Dial, Told::Call(call)) = (asked, told) {
                self.over.push(*call);
            }
            return;
        }
        match (told, &self.step) {
            (Told::Call(call), Step::Dials(_)) => self.step = Step::Rings(*call),
            (Told::Failed(why), Step::Dials(_)) => {
                self.step = Step::Idle;
                modem.connected(Err(fail(why)), now);
            }
            (Told::Taken(_, how), Step::Rings(call)) => match how {
                Calling::Asks | Calling::Opening => self.rest = LATER,
                Calling::Open | Calling::Ended => {
                    self.step = Step::Open(*call);
                    // A terminal that nobody knows, with all eight bits.
                    self.telnet = modem.has_telnet().then(|| Telnet::new("", (80, 24)));
                    modem.connected(Ok(()), now);
                }
                Calling::Failed(why) => {
                    let why = fail(why);
                    self.end();
                    modem.connected(Err(why), now);
                }
            },
            (Told::Said(n), Step::Open(_)) => {
                self.out.drain(..(*n).min(self.out.len()));
                // What has come in the meantime is next, whoever sends without a pause.
                if asked == Asked::Say && *n == 0 {
                    self.rest = LATER;
                }
            }
            (Told::Taken(data, how), Step::Open(_)) => {
                match &mut self.telnet {
                    Some(telnet) => {
                        let spoke = telnet.speaks();
                        let text = telnet.feed(data);
                        if telnet.speaks() && !spoke {
                            telnet.binary();
                        }
                        self.out.extend(telnet.answers());
                        modem.receive(&text, now);
                    }
                    None => modem.receive(data, now),
                }
                if data.is_empty() {
                    self.rest = LATER;
                }
                if matches!(how, Calling::Ended | Calling::Failed(_)) {
                    self.end();
                    modem.carrier_lost(now);
                }
            }
            (Told::Failed(_), Step::Open(_) | Step::Rings(_)) => {
                let was_open = matches!(self.step, Step::Open(_));
                self.end();
                if was_open { modem.carrier_lost(now) } else { modem.connected(Err(Fail::NoCarrier), now) }
            }
            _ => (),
        }
    }

    /// Adds what its speaker plays to the sound of a picture that ends now.
    pub fn add(&mut self, sounding: Option<Sounding>, rate: u32, sound: &mut [[i16; 2]]) {
        if rate != RATE || sounding.is_none() && self.speaker.is_silent() {
            return;
        }
        let (len, mut heard, mut until) = (sound.len() as u64, None, 0);
        for (i, sample) in sound.iter_mut().enumerate() {
            let left = (len - i as u64) * 125 / 6;
            if let Some(s) = &sounding
                && let now = s.now.saturating_sub(left)
                && now >= until
            {
                heard = s.at(now);
                until = heard.map_or(u64::MAX, |h| h.until);
            }
            let loud = sounding.map_or(1.0, |s| s.loud);
            let more = self.speaker.next(&heard.unwrap_or_default(), heard.is_some()) * loud * 32_767.0;
            *sample = sample.map(|s| s.saturating_add(more as i16));
        }
    }
}

/// In the words of a modem.
fn fail(why: &str) -> Fail {
    match why {
        REFUSED => Fail::Busy,
        NO_ANSWER => Fail::NoAnswer,
        WRONG_NUMBER => Fail::Wrong,
        // Of a name in the network.
        _ if why.starts_with("there is no ") => Fail::Wrong,
        _ => Fail::NoCarrier,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::ToString, vec};

    /// A modem at 38400, and pictures of 20 ms.
    struct Rig {
        phone: Phone,
        modem: Modem,
        now: u64,
        wishes: Vec<Wish>,
    }

    impl Rig {
        fn new() -> Self {
            let mut rig = Self { phone: Phone::default(), modem: Modem::new(1_000_000, 38_400), now: 0, wishes: vec![] };
            rig.types(b"ATE0\r");
            rig.run(2, |_| None);
            rig
        }

        fn types(&mut self, text: &[u8]) {
            for b in text {
                self.now += 300;
                self.modem.put(*b, self.now);
            }
        }

        /// So many pictures with this network; what the modem says.
        fn run(&mut self, pictures: usize, mut net: impl FnMut(&Wish) -> Option<Told>) -> String {
            let mut said = vec![];
            for _ in 0..pictures {
                self.now += 20_000;
                self.modem.poll(self.now);
                self.phone.turn();
                while let Some(b) = self.modem.take(self.now) {
                    said.push(b);
                }
                if let Some(wish) = self.phone.wants(&mut self.modem) {
                    let told = net(&wish);
                    self.wishes.push(wish);
                    if let Some(told) = told {
                        self.phone.told(&told, &mut self.modem, self.now);
                    }
                }
                // The kernel asks once more when it has answered: nothing until the next picture.
                assert!(self.phone.wants(&mut self.modem).is_none());
            }
            String::from_utf8_lossy(&said).into_owned()
        }
    }

    #[test]
    fn a_bbs_that_speaks_telnet() {
        let mut r = Rig::new();
        r.types(b"ATDTbbs.example\r");
        let (heard, mut looks) = (core::cell::RefCell::new(Vec::<u8>::new()), 0);
        let mut says: VecDeque<&[u8]> = [&b"\xFF\xFB\x01\xFF\xFD\x18Hel"[..], b"lo \xFF\xFF"].into();
        let mut net = |w: &Wish| Some(match w {
            Wish::Dial(number) => {
                assert_eq!(number, "bbs.example");
                Told::Call(7)
            }
            Wish::Take { call: 7, len: 0 } => {
                looks += 1;
                Told::Taken(vec![], [Calling::Asks, Calling::Opening, Calling::Open][looks.min(3) - 1].clone())
            }
            Wish::Take { call: 7, .. } => Told::Taken(says.pop_front().unwrap_or_default().to_vec(), Calling::Open),
            Wish::Say { call: 7, data } => {
                let n = data.len().min(4);
                heard.borrow_mut().extend(&data[..n]);
                Told::Said(n)
            }
            _ => panic!("{w:?}"),
        });
        assert_eq!(r.run(40, &mut net), "\r\nCONNECT 38400\r\nHello \u{FFFD}");
        r.types(b"a\r\xFF");
        r.run(20, &mut net);
        // It takes the echo, says nothing of a terminal, and wants eight bits both ways.
        assert_eq!(*heard.borrow(), b"\xFF\xFD\x01\xFF\xFC\x18\xFF\xFB\0\xFF\xFD\0a\r\xFF\xFF");
        // Nothing comes: most pictures have no question.
        r.wishes.clear();
        r.run(80, &mut net);
        assert!((15..30).contains(&r.wishes.len()), "{}", r.wishes.len());
    }

    #[test]
    fn who_isnt_there() {
        for (why, says) in [(REFUSED, "BUSY"), (NO_ANSWER, "NO ANSWER"), ("there is no a.example", "NO CARRIER"), (WRONG_NUMBER, "NO CARRIER"), ("this isn't allowed", "NO CARRIER")] {
            for at_once in [true, false] {
                let mut r = Rig::new();
                r.types(b"ATDTa.example\r");
                let said = r.run(20, |w| Some(match w {
                    Wish::Dial(_) if at_once => Told::Failed(why.to_string()),
                    Wish::Dial(_) => Told::Call(1),
                    Wish::Take { .. } => Told::Taken(vec![], Calling::Failed(why.to_string())),
                    Wish::HangUp(1) => Told::HungUp,
                    _ => panic!(),
                }));
                assert_eq!(said, alloc::format!("\r\n{says}\r\n"));
                assert_eq!(r.wishes.last() == Some(&Wish::HangUp(1)), !at_once);
            }
        }
    }

    #[test]
    fn who_gives_up_leaves_no_call_behind() {
        let mut r = Rig::new();
        r.types(b"ATDTa.example\r");
        // The question is on its way.
        r.run(1, |_| None);
        r.types(b"x");
        assert_eq!(r.run(2, |_| None), "\r\nNO CARRIER\r\n");
        r.types(b"ATDTb.example\r");
        r.run(1, |_| None);
        r.phone.told(&Told::Call(1), &mut r.modem, r.now);
        r.wishes.clear();
        r.run(6, |w| Some(match w {
            Wish::HangUp(_) => Told::HungUp,
            Wish::Dial(_) => Told::Call(2),
            _ => Told::Taken(vec![], Calling::Opening),
        }));
        assert_eq!(r.wishes[..2], [Wish::HangUp(1), Wish::Dial("b.example".into())]);
        assert!(r.modem.is_dialing());
    }

    #[test]
    fn the_other_side_hangs_up_or_all_is_forgotten() {
        let connect = || {
            let mut r = Rig::new();
            r.types(b"ATNET0DTa.example\r");
            r.run(12, |w| Some(match w {
                Wish::Dial(_) => Told::Call(3),
                Wish::Take { .. } => Told::Taken(vec![], Calling::Open),
                _ => panic!(),
            }));
            assert!(r.modem.carrier());
            r
        };
        let mut r = connect();
        let mut last = Some(b"bye\xFF".to_vec());
        let said = r.run(20, |w| Some(match w {
            Wish::Take { .. } => Told::Taken(last.take().unwrap(), Calling::Ended),
            Wish::HangUp(3) => Told::HungUp,
            _ => panic!(),
        }));
        assert_eq!(said, "bye\u{FFFD}\r\nNO CARRIER\r\n");
        // Out of a state: the modem was online, and no such call is there.
        let mut r = connect();
        r.phone.forget();
        r.modem.forget_call(r.now);
        assert_eq!(r.run(20, |_| panic!()), "\r\nNO CARRIER\r\n");
        // Frozen for a while.
        let mut r = connect();
        assert_eq!(r.run(9, |w| Some(if matches!(w, Wish::HangUp(_)) { Told::HungUp } else { Told::Failed("the call is over".to_string()) })), "\r\nNO CARRIER\r\n");
    }
}
