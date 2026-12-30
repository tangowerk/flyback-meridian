//! Xbox controllers by cable. The 360's protocol as Linux's xpad.c describes it; that of the One and Series is Microsoft's
//! "Gaming Input Protocol", [MS-GIPUSB].

use crate::{Buttons, Pad, Stick};

/// Something to send to a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    data: [u8; 16],
    len: usize,
}

impl Message {
    pub(crate) fn new(bytes: &[u8]) -> Self {
        let mut data = [0; 16];
        data[..bytes.len()].copy_from_slice(bytes);
        Self { data, len: bytes.len() }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
}

/// Two sticks as they come in both protocols: x and y each, 16 bits, up is positive.
fn sticks(data: &[u8; 8]) -> [Stick; 2] {
    let value = |at| i16::from_le_bytes([data[at], data[at + 1]]);
    // Not negated: -32768 has no counterpart.
    [0, 4].map(|at| Stick { x: value(at), y: !value(at + 2) })
}

/// A controller of the 360.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Xbox360 {
    /// Whose light it shows.
    light: Option<usize>,
}

impl Xbox360 {
    pub fn report(&self, data: &[u8]) -> Option<Pad> {
        // Kind 0 are the buttons; others tell of the lights and the like.
        let &[0, _, low, high, left, right, ref rest @ ..] = data else { return None };
        let [l, r] = sticks(rest.first_chunk()?);
        use Buttons as B;
        let buttons = B::pick(low, [B::UP, B::DOWN, B::LEFT, B::RIGHT, B::START, B::BACK, B::LEFT_STICK, B::RIGHT_STICK])
            | B::pick(high, [B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::GUIDE, B::NONE, B::A, B::B, B::X, B::Y]);
        Some(Pad::new(buttons, l, r, [left, right]))
    }

    /// The quarter of the ring that belongs to the player, or it blinks for ever.
    pub fn message(&mut self, player: Option<usize>) -> Option<Message> {
        let player = player.filter(|_| self.light != player)?;
        self.light = Some(player);
        Some(Message::new(&[1, 3, 6 + player as u8 % 4]))
    }
}

// Kinds of messages
const ACKNOWLEDGE: u8 = 0x01;
const HELLO: u8 = 0x02;
const METADATA: u8 = 0x04;
const SET_STATE: u8 = 0x05;
const SECURITY: u8 = 0x06;
const GUIDE: u8 = 0x07;
const RUMBLE: u8 = 0x09;
const LIGHT: u8 = 0x0A;
const INPUT: u8 = 0x20;

// Flags; the lowest three bits number what is plugged into the controller.
const WANTS_ANSWER: u8 = 0x10;
const SYSTEM: u8 = 0x20;
const FRAGMENT: u8 = 0x80;
const PART: u8 = 7;

/// The controller of the Xbox Series.
const SERIES: u16 = 0x0B12;

/// Kind, flags, and what follows the length.
type Start = (u8, u8, &'static [u8]);

/// What a controller is told until it sends, in this order: which vendor (0: all), which products (none: all), the message.
/// Only the first and the light are in the specification; the others are what some makes were found to wait for (xpad.c).
const START: [(u16, &[u16], Start); 8] = [
    (0x0E6F, &[0x0165], ACK_METADATA),
    (0x0F0D, &[0x0067], ACK_METADATA),
    (0, &[], (SET_STATE, SYSTEM, &[0])),
    // After a time with Bluetooth: 15 bytes long as it says, only one is sent.
    (0x045E, &[0x02EA, 0x0B00], (SET_STATE, SYSTEM, &[6])),
    (0, &[], (LIGHT, SYSTEM, &[0, 1, 20])),
    (0, &[], (SECURITY, SYSTEM, &[1, 0])),
    // Shake and stop at once.
    (0x24C6, SHAKEN, (RUMBLE, 0, &[0, 15, 0, 0, 29, 29, 255, 0, 0])),
    (0x24C6, SHAKEN, (RUMBLE, 0, &[0, 15, 0, 0, 0, 0, 0, 0, 0])),
];
const ACK_METADATA: Start = (ACKNOWLEDGE, SYSTEM, &[0, METADATA, SYSTEM, 0x3A, 0, 0, 0, 0x80, 0]);
const SHAKEN: &[u16] = &[0x541A, 0x542A, 0x543A];

/// A controller of the Xbox One or Series.
#[derive(Clone, Copy, Debug)]
pub(crate) struct XboxOne {
    vendor: u16,
    product: u16,
    /// The next of START.
    step: usize,
    /// Never 0 in a message.
    sequence: u8,
    answer: Option<Message>,
    pad: Pad,
}

impl XboxOne {
    pub fn new(vendor: u16, product: u16) -> Self {
        Self { vendor, product, step: 0, sequence: 0, answer: None, pad: Pad::default() }
    }

    /// The new state, if the report has one.
    pub fn report(&mut self, mut data: &[u8]) -> Option<Pad> {
        let mut new = None;
        while let &[kind, flags, sequence, ref rest @ ..] = data {
            let Some((len, rest)) = length(rest) else { break };
            // One that says it is longer than it is still has its start.
            let (payload, rest) = rest.split_at(len.min(rest.len()));
            data = rest;
            // Fragments are only sent on request.
            if kind == 0 || flags & FRAGMENT != 0 {
                break;
            }
            if flags & WANTS_ANSWER != 0 {
                let system = SYSTEM | flags & PART;
                let [low, high] = (len as u16).to_le_bytes();
                self.answer = Some(Message::new(&[ACKNOWLEDGE, system, sequence, 9, 0, kind, system, low, high, 0, 0, 0, 0]));
            }
            if flags & PART != 0 {
                continue; // a headset
            }
            match (kind, payload) {
                // It says so until it is started; if it was before, it began anew.
                (HELLO, _) if self.step == START.len() => {
                    self.step = 0;
                    self.pad = Pad::default();
                    new = Some(self.pad);
                }
                (GUIDE, &[state, ..]) => {
                    let others = Buttons(self.pad.buttons.0 & !Buttons::GUIDE.0);
                    self.pad.buttons = others | Buttons::GUIDE.when(state & 3 != 0);
                    new = Some(self.pad);
                }
                (INPUT, &[low, high, l0, l1, r0, r1, ref rest @ ..]) => {
                    let Some(rest) = rest.first_chunk() else { continue };
                    let [left, right] = sticks(rest);
                    use Buttons as B;
                    let buttons = B::pick(low, [B::NONE, B::NONE, B::START, B::BACK, B::A, B::B, B::X, B::Y])
                        | B::pick(high, [
                            B::UP, B::DOWN, B::LEFT, B::RIGHT, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::LEFT_STICK, B::RIGHT_STICK,
                        ]);
                    // 10 bits
                    let trigger = |low, high| (u16::from_le_bytes([low, high]) / 4).min(255) as u8;
                    let guide = self.pad.buttons & Buttons::GUIDE;
                    // Where the Series has it (xpad.c); no other one sends so much.
                    let share = payload.len().checked_sub(18).filter(|at| self.product == SERIES && *at >= 14).is_some_and(|at| payload[at] & 1 != 0);
                    self.pad = Pad::new(buttons | guide | Buttons::SHARE.when(share), left, right, [trigger(l0, l1), trigger(r0, r1)]);
                    new = Some(self.pad);
                }
                _ => {}
            }
        }
        new
    }

    pub fn message(&mut self) -> Option<Message> {
        if let Some(answer) = self.answer.take() {
            return Some(answer);
        }
        let (kind, flags, payload) = loop {
            let &(vendor, products, message) = START.get(self.step)?;
            self.step += 1;
            if vendor == 0 || vendor == self.vendor && products.contains(&self.product) {
                break message;
            }
        };
        self.sequence = self.sequence.checked_add(1).unwrap_or(1);
        let len = if (kind, payload) == (SET_STATE, &[6]) { 15 } else { payload.len() as u8 };
        let mut data = [0; 16];
        data[..4].copy_from_slice(&[kind, flags, self.sequence, len]);
        data[4..4 + payload.len()].copy_from_slice(payload);
        Some(Message { data, len: 4 + payload.len() })
    }
}

/// A length, 7 bits per byte, the lowest first; and what follows it.
fn length(data: &[u8]) -> Option<(usize, &[u8])> {
    let mut len = 0;
    for (i, &b) in data.iter().enumerate().take(3) {
        len |= (b as usize & 0x7F) << (7 * i);
        if b & 0x80 == 0 {
            return Some((len, &data[i + 1..]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use Buttons as B;

    #[test]
    fn a_360_report() {
        let mut data = [0; 20];
        data[1] = 20;
        data[2..14].copy_from_slice(&[0x11, 0x14, 0, 255, 0xFF, 0x7F, 0xFF, 0x7F, 0x00, 0x80, 0x00, 0x80]);
        let pad = Xbox360::default().report(&data).unwrap();
        assert_eq!(pad.buttons, B::UP | B::START | B::A | B::GUIDE | B::RIGHT_TRIGGER);
        assert_eq!((pad.left, pad.right), (Stick { x: 32767, y: -32768 }, Stick { x: -32768, y: 32767 }));
        assert_eq!(pad.triggers, [0, 255]);
        assert!(Xbox360::default().report(&data[..13]).is_none());
        data[0] = 1;
        assert!(Xbox360::default().report(&data).is_none());
    }

    #[test]
    fn a_360_shows_its_player_once() {
        let mut pad = Xbox360::default();
        assert_eq!(pad.message(None), None);
        assert_eq!(pad.message(Some(1)).unwrap().bytes(), [1, 3, 7]);
        assert_eq!(pad.message(Some(1)), None);
        assert_eq!(pad.message(Some(0)).unwrap().bytes(), [1, 3, 6]);
    }

    fn sent(pad: &mut XboxOne) -> Vec<Vec<u8>> {
        core::iter::from_fn(|| pad.message()).map(|m| m.bytes().to_vec()).collect()
    }

    /// A: 0x10, down: 0x02; the left trigger all the way, the left stick up.
    const HELD: [u8; 18] = [0x20, 0, 9, 14, 0x10, 0x02, 0xFF, 0x03, 0, 0, 0, 0, 0xFF, 0x7F, 0, 0, 0, 0];

    #[test]
    fn a_series_has_one_button_more() {
        let mut long = [0; 4 + 44];
        long[..18].copy_from_slice(&HELD);
        long[3] = 44;
        long[4 + 44 - 18] = 1;
        assert!(XboxOne::new(0x045E, SERIES).report(&long).unwrap().buttons.has(B::SHARE));
        assert!(!XboxOne::new(0x045E, 0x02DD).report(&long).unwrap().buttons.has(B::SHARE));
        assert!(!XboxOne::new(0x045E, SERIES).report(&HELD).unwrap().buttons.has(B::SHARE));
    }

    #[test]
    fn starts_an_xbox_one() {
        let mut pad = XboxOne::new(0x045E, 0x02DD);
        let start = [vec![5, 0x20, 1, 1, 0], vec![10, 0x20, 2, 3, 0, 1, 20], vec![6, 0x20, 3, 2, 1, 0]];
        assert_eq!(sent(&mut pad), start);
        assert_eq!(sent(&mut pad), Vec::<Vec<u8>>::new());
        // It began anew: whatever was held is let go, and it is started again.
        assert!(pad.report(&HELD).is_some());
        let mut hello = vec![2, 0x20, 1, 28];
        hello.extend([0; 28]);
        assert_eq!(pad.report(&hello), Some(Pad::default()));
        assert_eq!(sent(&mut pad).len(), 3);
        // While it is being started, one more changes nothing.
        pad.report(&hello);
        pad.message();
        assert_eq!(pad.report(&hello), None);
        assert_eq!(sent(&mut pad).len(), 2);
    }

    #[test]
    fn some_makes_need_more() {
        assert_eq!(sent(&mut XboxOne::new(0x045E, 0x02EA))[1], [5, 0x20, 2, 15, 6]);
        assert_eq!(sent(&mut XboxOne::new(0x0F0D, 0x0067))[0], [1, 0x20, 1, 9, 0, 4, 0x20, 0x3A, 0, 0, 0, 0x80, 0]);
        assert_eq!(sent(&mut XboxOne::new(0x24C6, 0x543A))[3], [9, 0, 4, 9, 0, 15, 0, 0, 29, 29, 255, 0, 0]);
    }

    #[test]
    fn an_xbox_one_report() {
        let mut pad = XboxOne::new(0, 0);
        let state = pad.report(&HELD).unwrap();
        assert_eq!(state.buttons, B::A | B::DOWN | B::LEFT_TRIGGER);
        assert_eq!((state.left, state.triggers), (Stick { x: 0, y: -32768 }, [255, 0]));
        // Too short, and one from a headset
        assert_eq!(pad.report(&HELD[..17]), None);
        let mut other = HELD;
        other[1] = 1;
        assert_eq!(pad.report(&other), None);
    }

    #[test]
    fn the_guide_button_is_answered_and_stays() {
        let mut pad = XboxOne::new(0, 0);
        sent(&mut pad);
        assert_eq!(pad.report(&[7, 0x30, 0x42, 2, 1, 0x5B]).unwrap().buttons, B::GUIDE);
        assert_eq!(sent(&mut pad), [[1, 0x20, 0x42, 9, 0, 7, 0x20, 2, 0, 0, 0, 0, 0]]);
        assert!(pad.report(&HELD).unwrap().buttons.has(B::GUIDE | B::A));
        // Without a wish for an answer, and two messages at once
        let mut two = vec![7, 0x20, 0x43, 2, 0, 0x5B];
        two.extend(HELD);
        assert_eq!(pad.report(&two).unwrap().buttons, B::A | B::DOWN | B::LEFT_TRIGGER);
        assert_eq!(sent(&mut pad), Vec::<Vec<u8>>::new());
    }

    #[test]
    fn the_sequence_leaves_out_zero() {
        let mut pad = XboxOne::new(0, 0);
        for _ in 0..200 {
            pad.step = 0;
            assert!(sent(&mut pad).iter().all(|m| m[2] != 0));
        }
    }
}
