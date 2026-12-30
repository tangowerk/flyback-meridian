//! Channels of a connection to a classic device (L2CAP, Core Specification, volume 3, part A): how they are opened, agreed on and closed. Nothing here waits:
//! a message goes in, answers come out. What comes is a stranger's until the link is encrypted, and a machine's of unknown quality afterwards.

use alloc::vec::Vec;

/// Where channels are agreed on.
pub const SIGNALS: u16 = 1;
/// What a channel is for ("PSM").
pub const SDP: u16 = 1;
pub const CONTROL: u16 = 0x11;
pub const INTERRUPT: u16 = 0x13;

/// Numbers below are the specification's own.
const FIRST: u16 = 0x40;
const MOST: usize = 4;

const REJECT: u8 = 1;
const CONNECT: u8 = 2;
const CONNECTED: u8 = 3;
const CONFIGURE: u8 = 4;
const CONFIGURED: u8 = 5;
const DISCONNECT: u8 = 6;
const DISCONNECTED: u8 = 7;
const ECHO: u8 = 8;
const ECHOED: u8 = 9;
const INFORM: u8 = 0xA;
const INFORMED: u8 = 0xB;

// Answers to CONNECT
const WELCOME: u16 = 0;
const LATER: u16 = 1;
const NOT_HERE: u16 = 2;
const NO_ROOM: u16 = 4;

#[derive(Debug)]
struct Channel {
    what: u16,
    /// Its number here, and there. 0: they haven't said yes.
    ours: u16,
    theirs: u16,
    /// They asked for it with this message, and it has no answer: the link isn't encrypted.
    waits: Option<u8>,
    /// They accept what we want, and we what they want.
    agreed: [bool; 2],
}

#[derive(Debug)]
pub struct Channels {
    list: Vec<Channel>,
    /// Of the next message, never 0.
    number: u8,
    /// Of the next channel.
    next: u16,
}

type Out = Vec<Vec<u8>>;

fn message(code: u8, number: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    [&[code, number][..], &(body.len() as u16).to_le_bytes(), &body].concat()
}

fn words(all: &[u16]) -> Vec<u8> {
    all.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn connected(number: u8, c: &Channel, how: u16) -> Vec<u8> {
    // Behind a "later": because of the encryption.
    message(CONNECTED, number, &[&words(&[c.ours, c.theirs, how, (how == LATER) as u16])])
}

impl Channels {
    pub fn new() -> Self {
        Self { list: Vec::new(), number: 0, next: FIRST }
    }

    fn number(&mut self) -> u8 {
        self.number = self.number.checked_add(1).unwrap_or(1);
        self.number
    }

    fn add(&mut self, what: u16, theirs: u16, waits: Option<u8>) -> &mut Channel {
        let ours = self.next;
        self.next = ours.checked_add(1).unwrap_or(FIRST);
        self.list.push(Channel { what, ours, theirs, waits, agreed: [false; 2] });
        self.list.last_mut().unwrap()
    }

    /// Nothing but the usual size.
    fn configure(&mut self, theirs: u16) -> Vec<u8> {
        message(CONFIGURE, self.number(), &[&words(&[theirs, 0])])
    }

    pub fn has(&self, what: u16) -> bool {
        self.list.iter().any(|c| c.what == what)
    }

    /// Where to send to, once it is open.
    pub fn open(&self, what: u16) -> Option<u16> {
        self.list.iter().find(|c| c.what == what && c.agreed == [true; 2]).map(|c| c.theirs)
    }

    /// What came on this channel is for. Some send before all is agreed.
    pub fn what(&self, ours: u16) -> Option<u16> {
        self.list.iter().find(|c| c.ours == ours && c.theirs != 0 && c.waits.is_none()).map(|c| c.what)
    }

    /// Its number here.
    pub fn here(&self, what: u16) -> Option<u16> {
        self.list.iter().find(|c| c.what == what).map(|c| c.ours)
    }

    pub fn ask(&mut self, what: u16) -> Vec<u8> {
        let ours = self.add(what, 0, None).ours;
        message(CONNECT, self.number(), &[&words(&[what, ours])])
    }

    pub fn close(&mut self, what: u16) -> Option<Vec<u8>> {
        let at = self.list.iter().position(|c| c.what == what)?;
        let c = self.list.remove(at);
        (c.theirs != 0).then(|| message(DISCONNECT, self.number(), &[&words(&[c.theirs, c.ours])]))
    }

    /// The link is encrypted now: whoever had to wait may come in.
    pub fn let_in(&mut self) -> Out {
        let mut out = Vec::new();
        for i in 0..self.list.len() {
            let c = &mut self.list[i];
            if let Some(number) = c.waits.take() {
                out.push(connected(number, c, WELCOME));
                let theirs = c.theirs;
                out.push(self.configure(theirs));
            }
        }
        out
    }

    /// What came on SIGNALS: one or several messages. `is_private`: the link is encrypted.
    pub fn take(&mut self, mut data: &[u8], is_private: bool) -> Out {
        let mut out = Vec::new();
        while let Some(([code, number, a, b], rest)) = data.split_first_chunk()
            && let Some((body, rest)) = rest.split_at_checked(u16::from_le_bytes([*a, *b]).into())
        {
            data = rest;
            self.one(*code, *number, body, is_private, &mut out);
        }
        out
    }

    fn one(&mut self, code: u8, number: u8, body: &[u8], is_private: bool, out: &mut Out) {
        let word = |at: usize| body.get(2 * at..2 * at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        match code {
            CONNECT => {
                let (what, theirs) = (word(0), word(1));
                let is_known = [CONTROL, INTERRUPT].contains(&what);
                let is_free = theirs >= FIRST && !self.list.iter().any(|c| c.what == what || c.theirs == theirs);
                // The one for the reports comes second.
                if !is_known || !is_free || self.list.len() >= MOST || what == INTERRUPT && !self.has(CONTROL) {
                    let why = if is_known { NO_ROOM } else { NOT_HERE };
                    return out.push(message(CONNECTED, number, &[&words(&[0, theirs, why, 0])]));
                }
                let c = self.add(what, theirs, (!is_private).then_some(number));
                out.push(connected(number, c, if is_private { WELCOME } else { LATER }));
                if is_private {
                    out.push(self.configure(theirs));
                }
            }
            CONNECTED => {
                let (theirs, ours, how) = (word(0), word(1), word(2));
                let Some(at) = self.list.iter().position(|c| c.ours == ours && c.theirs == 0) else { return };
                match how {
                    WELCOME if theirs >= FIRST => {
                        self.list[at].theirs = theirs;
                        out.push(self.configure(theirs));
                    }
                    LATER => {}
                    _ => _ = self.list.remove(at),
                }
            }
            CONFIGURE => {
                let (ours, flags) = (word(0), word(1));
                let Some(c) = self.list.iter_mut().find(|c| c.ours == ours && c.theirs != 0 && c.waits.is_none()) else {
                    // There is no such channel.
                    return out.push(message(REJECT, number, &[&words(&[2, ours, 0])]));
                };
                let (how, with) = judge(body.get(4..).unwrap_or(&[]));
                let more = flags & 1;
                out.push(message(CONFIGURED, number, &[&words(&[c.theirs, more, how]), &with]));
                c.agreed[1] |= how == 0 && more == 0;
            }
            CONFIGURED => {
                let (ours, how) = (word(0), word(2));
                if let Some(at) = self.list.iter().position(|c| c.ours == ours && c.theirs != 0) {
                    // "Later" is 4.
                    match how {
                        0 => self.list[at].agreed[0] = true,
                        4 => {}
                        _ => out.extend(self.close(self.list[at].what)),
                    }
                }
            }
            DISCONNECT => {
                let (ours, theirs) = (word(0), word(1));
                if let Some(at) = self.list.iter().position(|c| c.ours == ours && c.theirs == theirs) {
                    self.list.remove(at);
                    out.push(message(DISCONNECTED, number, &[&words(&[ours, theirs])]));
                } else {
                    out.push(message(REJECT, number, &[&words(&[2, ours, theirs])]));
                }
            }
            // A question that they don't understand: the only ones that could be are those for a channel.
            REJECT => self.list.retain(|c| c.theirs != 0),
            ECHO => out.push(message(ECHOED, number, &[&body[..body.len().min(44)]])),
            // The features beyond the first version: none. Everything else they ask for isn't there.
            INFORM if word(0) == 2 => out.push(message(INFORMED, number, &[&words(&[2, 0, 0, 0])])),
            INFORM => out.push(message(INFORMED, number, &[&words(&[word(0), 1])])),
            DISCONNECTED | ECHOED | INFORMED => {}
            _ => out.push(message(REJECT, number, &[&words(&[0])])),
        }
    }
}

/// What they want of a channel: our answer, and what goes with it.
fn judge(mut wanted: &[u8]) -> (u16, Vec<u8>) {
    const NOT_SO: u16 = 1;
    const UNKNOWN: u16 = 3;
    let mut unknown = Vec::new();
    while let Some(([kind, len], rest)) = wanted.split_first_chunk()
        && let Some((value, rest)) = rest.split_at_checked((*len).into())
    {
        wanted = rest;
        match kind {
            // The size of messages, when they are too old, their pace, and a check sum: as they like.
            1..=3 | 5 => {}
            // Sending again and the like: only the simple way.
            4 if value.first() == Some(&0) => {}
            4 => return (NOT_SO, [&[4, 9][..], &[0; 9]].concat()),
            // It isn't important.
            0x80.. => {}
            _ => unknown.extend([*kind, 0]),
        }
    }
    if unknown.is_empty() { (0, unknown) } else { (UNKNOWN, unknown) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens one of ours: number 0x40 here, 0x70 there.
    fn opened() -> Channels {
        let mut c = Channels::new();
        assert_eq!(c.ask(CONTROL), [2, 1, 4, 0, 0x11, 0, 0x40, 0]);
        assert!(c.take(&[3, 1, 8, 0, 0, 0, 0x40, 0, 1, 0, 2, 0], true).is_empty() && c.what(0x40).is_none());
        assert_eq!(c.take(&[3, 1, 8, 0, 0x70, 0, 0x40, 0, 0, 0, 0, 0], true), [[4, 2, 4, 0, 0x70, 0, 0, 0]]);
        // Both in one, and with their size.
        assert_eq!(c.take(&[5, 2, 6, 0, 0x40, 0, 0, 0, 0, 0, 4, 9, 8, 0, 0x40, 0, 0, 0, 1, 2, 48, 0], true), [[5, 9, 6, 0, 0x70, 0, 0, 0, 0, 0]]);
        assert_eq!((c.open(CONTROL), c.what(0x40), c.open(INTERRUPT)), (Some(0x70), Some(CONTROL), None));
        c
    }

    #[test]
    fn opens_and_closes() {
        let mut c = opened();
        // Nobody else's.
        assert_eq!(c.take(&[6, 5, 4, 0, 0x40, 0, 0x71, 0], true), [[1, 5, 6, 0, 2, 0, 0x40, 0, 0x71, 0]]);
        assert_eq!(c.take(&[6, 5, 4, 0, 0x40, 0, 0x70, 0], true), [[7, 5, 4, 0, 0x40, 0, 0x70, 0]]);
        assert!(!c.has(CONTROL));
        assert_eq!(opened().close(CONTROL).unwrap(), [6, 3, 4, 0, 0x70, 0, 0x40, 0]);
        // They say no.
        for no in [&[3, 1, 8, 0, 0, 0, 0x40, 0, 3, 0, 0, 0][..], &[1, 1, 2, 0, 0, 0]] {
            let mut c = Channels::new();
            c.ask(SDP);
            assert!(c.has(SDP) && c.take(no, true).is_empty() && !c.has(SDP));
        }
    }

    #[test]
    fn nobody_comes_in_before_the_link_is_encrypted() {
        let mut c = Channels::new();
        // Later; and in the meantime nothing is agreed on.
        assert_eq!(c.take(&[2, 1, 4, 0, 0x11, 0, 0x70, 0], false), [[3, 1, 8, 0, 0x40, 0, 0x70, 0, 1, 0, 1, 0]]);
        assert_eq!(c.take(&[4, 2, 4, 0, 0x40, 0, 0, 0], false)[0][0], REJECT);
        assert!(c.what(0x40).is_none() && c.open(CONTROL).is_none());
        assert_eq!(c.let_in(), [&[3, 1, 8, 0, 0x40, 0, 0x70, 0, 0, 0, 0, 0][..], &[4, 1, 4, 0, 0x70, 0, 0, 0]]);
        assert!(c.what(0x40) == Some(CONTROL) && c.let_in().is_empty());
        // Another one for the same, one with their same number, and others than the two.
        for (what, theirs, why) in [(0x11, 0x71, NO_ROOM), (0x13, 0x70, NO_ROOM), (0x13, 5, NO_ROOM), (1, 0x71, NOT_HERE), (3, 0x71, NOT_HERE), (0x17, 0x71, NOT_HERE)] {
            assert_eq!(c.take(&[2, 9, 4, 0, what, 0, theirs, 0], true), [message(CONNECTED, 9, &[&words(&[0, theirs.into(), why, 0])])], "{what}");
        }
        assert_eq!(c.take(&[2, 9, 4, 0, 0x13, 0, 0x71, 0], true).len(), 2);
        // The reports alone.
        assert_eq!(Channels::new().take(&[2, 9, 4, 0, 0x13, 0, 0x71, 0], true)[0][8..10], NO_ROOM.to_le_bytes());
    }

    #[test]
    fn says_what_it_cannot() {
        let mut c = opened();
        assert_eq!(c.take(&[8, 3, 2, 0, 7, 7], true), [[9, 3, 2, 0, 7, 7]]);
        assert_eq!(c.take(&[0xA, 3, 2, 0, 2, 0], true), [[0xB, 3, 8, 0, 2, 0, 0, 0, 0, 0, 0, 0]]);
        assert_eq!(c.take(&[0xA, 3, 2, 0, 3, 0], true), [[0xB, 3, 4, 0, 3, 0, 1, 0]]);
        assert_eq!(c.take(&[0x55, 3, 0, 0], true), [[1, 3, 2, 0, 0, 0]]);
        // Another way of sending, an unknown wish, and one that isn't important.
        let ask = |c: &mut Channels, wish: &[u8]| c.take(&message(CONFIGURE, 3, &[&words(&[0x40, 0]), wish]), true).remove(0)[8..].to_vec();
        assert_eq!(ask(&mut c, &[4, 9, 3, 0, 0, 0, 0, 0, 0, 0, 0]), [1, 0, 4, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(ask(&mut c, &[0x20, 1, 5]), [3, 0, 0x20, 0]);
        assert_eq!(ask(&mut c, &[0xA0, 1, 5]), [0, 0]);
    }

    #[test]
    fn no_nonsense_is_too_strange() {
        let mut value = 7u32;
        let mut dice = || {
            value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (value >> 24) as u8
        };
        let mut c = Channels::new();
        for round in 0..200_000u32 {
            // Mostly words that mean something.
            let mut data = [dice() % 13, dice(), dice() % 14, 0].to_vec();
            data.extend((0..dice() % 14).map(|i| if i % 2 == 1 { 0 } else { [0x11, 0x13, 0x40 + dice() % 4, 0x70 + dice() % 4, dice() % 6][dice() as usize % 5] }));
            assert!(c.take(&data, dice() % 4 != 0).len() <= 8);
            assert!(c.list.len() <= MOST && [CONTROL, INTERRUPT, SDP].iter().all(|w| c.list.iter().filter(|c| c.what == *w).count() <= 1));
            match round % 97 {
                0 => c = Channels::new(),
                1 if !c.has(SDP) && c.list.len() < MOST => _ = c.ask(SDP),
                2 => _ = c.close(CONTROL),
                3 => _ = c.let_in(),
                _ => {}
            }
        }
    }
}
