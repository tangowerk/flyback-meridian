//! What a classic device says that it can (SDP, Core Specification, volume 3, part B): asked once, when it is paired. Numbers here have their highest byte first.

use alloc::vec::Vec;

/// "I am operated by a person": the country of its keys, and its description of the reports. And two between them that nobody needs.
pub const INPUT: (u16, [u16; 2]) = (0x1124, [0x0203, 0x0206]);
/// Who made it: vendor and product.
pub const MAKER: (u16, [u16; 2]) = (0x1200, [0x0201, 0x0202]);

const ASK: u8 = 6;
const ANSWER: u8 = 7;
/// Of one answer: with its frame it fits into the usual size of messages.
const PIECE: u16 = 600;
/// Of all together.
const MOST: usize = 4096;
/// Where to go on, as they say it.
const MOST_MARK: usize = 16;

/// Of elements
const NUMBER: u8 = 1;
const TEXT: u8 = 4;
const LIST: u8 = 6;

/// An answer that comes in pieces.
#[derive(Default)]
pub struct Answer {
    pub bytes: Vec<u8>,
    mark: Vec<u8>,
    number: u8,
}

impl Answer {
    /// The next question about a service (its number, and which attributes, from and to).
    pub fn ask(&mut self, (service, [from, to]): (u16, [u16; 2])) -> Vec<u8> {
        self.number += 1;
        let ([a, b], [c, d], [e, f], [g, h]) = (service.to_be_bytes(), PIECE.to_be_bytes(), from.to_be_bytes(), to.to_be_bytes());
        let body = [&[0x35, 3, 0x19, a, b, c, d, 0x35, 5, 0x0A, e, f, g, h, self.mark.len() as u8][..], &self.mark].concat();
        [&[ASK, 0, self.number, 0, body.len() as u8][..], &body].concat()
    }

    /// `None`: that isn't an answer, or there is no more of it than nonsense. True: there is more to ask for.
    pub fn take(&mut self, message: &[u8]) -> Option<bool> {
        let ([ANSWER, 0, number, _, _, a, b], rest) = message.split_first_chunk()? else { return None };
        let (piece, rest) = rest.split_at_checked(u16::from_be_bytes([*a, *b]).into())?;
        let (len, mark) = rest.split_first()?;
        if *number != self.number || self.bytes.len() + piece.len() > MOST || mark.len() != *len as usize || mark.len() > MOST_MARK || !mark.is_empty() && piece.is_empty() {
            return None;
        }
        self.bytes.extend(piece);
        self.mark = mark.to_vec();
        Some(!mark.is_empty())
    }
}

/// The first element: its kind, what is in it, and what is behind it.
fn element(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (head, rest) = data.split_first()?;
    let (len, rest) = match head & 7 {
        0 if *head == 0 => (0, rest),
        size @ 0..=4 => (1 << size, rest),
        size => {
            let (len, rest) = rest.split_at_checked(1 << (size - 5))?;
            (len.iter().fold(0usize, |all, b| all << 8 | *b as usize), rest)
        }
    };
    let (body, rest) = rest.split_at_checked(len)?;
    Some((head >> 3, body, rest))
}

fn elements(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        let (kind, body, rest) = element(data)?;
        data = rest;
        Some((kind, body))
    })
}

/// The value of an attribute, in the first service that has it.
fn value(answer: &[u8], wanted: u16) -> Option<(u8, &[u8])> {
    let (LIST, services, _) = element(answer)? else { return None };
    elements(services).filter(|s| s.0 == LIST).find_map(|(_, service)| {
        let mut all = elements(service);
        core::iter::from_fn(|| Some((all.next()?, all.next()?))).find(|(id, _)| *id == (NUMBER, &wanted.to_be_bytes()[..])).map(|(_, value)| value)
    })
}

/// The description of the reports.
pub fn description(answer: &[u8]) -> Option<&[u8]> {
    const REPORTS: u8 = 0x22;
    let (LIST, all) = value(answer, INPUT.1[1])? else { return None };
    elements(all).filter(|e| e.0 == LIST).find_map(|(_, one)| {
        let mut parts = elements(one);
        match (parts.next()?, parts.next()?) {
            ((NUMBER, [REPORTS]), (TEXT, text)) => Some(text),
            _ => None,
        }
    })
}

/// The form of its keys, as USB numbers it; 0: it doesn't say.
pub fn country(answer: &[u8]) -> u8 {
    if let Some((NUMBER, [country])) = value(answer, INPUT.1[0]) { *country } else { 0 }
}

/// Vendor and product; 0: it doesn't say.
pub fn maker(answer: &[u8]) -> [u16; 2] {
    MAKER.1.map(|id| match value(answer, id) {
        Some((NUMBER, [a, b])) => u16::from_be_bytes([*a, *b]),
        _ => 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As a keyboard has it: lists of lists, in all three sizes.
    fn answer(text: &[u8]) -> Vec<u8> {
        let one = [&[0x35, text.len() as u8 + 4, 0x08, 0x22, 0x25, text.len() as u8][..], text].concat();
        let service = [&[0x09, 0, 0, 0x0A, 0, 1, 0, 0, 0x09, 2, 6, 0x36, 0, one.len() as u8][..], &one].concat();
        [&[0x37, 0, 0, 0, service.len() as u8 + 2, 0x35, service.len() as u8][..], &service].concat()
    }

    #[test]
    fn finds_the_description() {
        let all = answer(b"\x05\x01\x09\x06");
        assert_eq!(description(&all), Some(&b"\x05\x01\x09\x06"[..]));
        assert_eq!((maker(&all), country(&all)), ([0, 0], 0));
        assert_eq!(country(&[0x35, 9, 0x35, 7, 0x09, 2, 3, 0x08, 13, 0x28, 1]), 13);
        // Of another size it is something else.
        assert_eq!(country(&[0x35, 8, 0x35, 6, 0x09, 2, 3, 0x09, 0, 13]), 0);
        for len in 0..all.len() {
            assert_eq!(description(&all[..len]), None, "{len}");
        }
        assert_eq!(maker(&[0x35, 14, 0x35, 12, 0x09, 2, 1, 0x09, 0, 0x4C, 0x09, 2, 2, 0x09, 3, 0x21]), [0x4C, 0x321]);
    }

    #[test]
    fn puts_the_pieces_together() {
        let mut a = Answer::default();
        assert_eq!(a.ask(INPUT), [6, 0, 1, 0, 15, 0x35, 3, 0x19, 0x11, 0x24, 2, 88, 0x35, 5, 0x0A, 2, 3, 2, 6, 0]);
        assert_eq!(a.take(&[7, 0, 1, 0, 8, 0, 3, 1, 2, 3, 2, 8, 9]), Some(true));
        assert_eq!(a.ask(INPUT)[..5], [6, 0, 2, 0, 17]);
        assert_eq!(a.ask(INPUT)[19..], [2, 8, 9]);
        assert_eq!(a.take(&[7, 0, 3, 0, 4, 0, 1, 4, 0]), Some(false));
        assert_eq!(a.bytes, [1, 2, 3, 4]);
        // An old one, an error, one that promises more forever, and those that are cut off.
        for bad in [&[7, 0, 2, 0, 4, 0, 1, 4, 0][..], &[1, 0, 3, 0, 2, 0, 3], &[7, 0, 3, 0, 4, 0, 0, 1, 1], &[7, 0, 3, 0, 4, 0, 9, 4, 0], &[7, 0, 3, 0, 4, 0, 1, 4, 9], &[7, 0, 3], &[]] {
            assert_eq!(a.take(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn no_nonsense_is_too_strange() {
        let mut value = 7u32;
        let mut dice = || {
            value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (value >> 24) as u8
        };
        for _ in 0..100_000 {
            let mut all = answer(b"\x05\x01\x09\x06");
            for _ in 0..dice() % 6 {
                let at = dice() as usize % all.len();
                all[at] = dice();
            }
            description(&all);
            maker(&all);
        }
    }
}
