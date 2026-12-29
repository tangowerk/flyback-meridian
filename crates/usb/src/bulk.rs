//! Interfaces that move much data: storage, and adapters of all kinds.

use crate::{ENDPOINT, INTERFACE, descriptors};

/// Class, subclass and protocol of sticks, disks and card readers: SCSI commands over Bulk-Only Transport.
pub const STORAGE: [u8; 3] = [8, 6, 0x50];

const BULK: u8 = 2;
/// Behind each endpoint of a SuperSpeed device.
const COMPANION: u8 = 0x30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// 1 to 15
    pub number: u8,
    pub max_packet: u16,
    /// So many packets more it takes or gives without a pause; only SuperSpeed.
    pub burst: u8,
}

/// An interface with one endpoint in each direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bulk {
    pub number: u8,
    pub input: Line,
    pub output: Line,
}

/// The first interface of a kind in a configuration descriptor, as it is before another setting is chosen.
pub fn bulk(configuration: &[u8], is_wanted: impl Fn([u8; 3]) -> bool) -> Option<Bulk> {
    let mut number = None;
    let (mut lines, mut last) = ([None; 2], None);
    for d in descriptors(configuration) {
        match (d[1], d.len()) {
            (INTERFACE, 9..) => {
                if let (Some(number), [Some(input), Some(output)]) = (number, lines) {
                    return Some(Bulk { number, input, output });
                }
                number = (d[3] == 0 && is_wanted([d[5], d[6], d[7]])).then_some(d[2]);
                (lines, last) = ([None; 2], None);
            }
            (ENDPOINT, 7..) => {
                last = None;
                let max_packet = u16::from_le_bytes([d[4], d[5]]) & 0x7FF;
                let to = (d[2] & 0x80 == 0) as usize;
                if d[3] & 3 == BULK && d[2] & 0xF != 0 && matches!(max_packet, 8 | 16 | 32 | 64 | 512 | 1024) && lines[to].is_none() {
                    lines[to] = Some(Line { number: d[2] & 0xF, max_packet, burst: 0 });
                    last = Some(to);
                }
            }
            (COMPANION, 6..) => {
                if let Some(line) = last.take().and_then(|to: usize| lines[to].as_mut()) {
                    line.burst = d[2].min(15);
                }
            }
            _ => {}
        }
    }
    match (number, lines) {
        (Some(number), [Some(input), Some(output)]) => Some(Bulk { number, input, output }),
        _ => None,
    }
}

/// What a device may take from its socket, by its configuration descriptor. 0: it has a supply of its own, or doesn't say.
pub fn milliamperes(configuration: &[u8], superspeed: bool) -> u32 {
    match configuration {
        [_, 2, _, _, _, _, _, kind, power, ..] if kind & 0x40 == 0 => *power as u32 * if superspeed { 8 } else { 2 },
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A USB 3 stick that knows UAS, too, as its second setting.
    const STICK: &[u8] = &[
        9, 2, 85, 0, 1, 1, 0, 0x80, 112, //
        9, 4, 0, 0, 2, 8, 6, 0x50, 0, //
        7, 5, 0x81, 2, 0, 4, 0, 6, 0x30, 15, 0, 0, 0, //
        7, 5, 0x02, 2, 0, 4, 0, 6, 0x30, 3, 0, 0, 0, //
        9, 4, 0, 1, 2, 8, 6, 0x62, 0, //
        7, 5, 0x83, 2, 0, 4, 0, 6, 0x30, 1, 0, 0, 0, //
        7, 5, 0x04, 2, 0, 4, 0,
    ];

    /// The two interfaces of a serial adapter.
    const SERIAL: &[u8] = &[
        9, 2, 48, 0, 2, 1, 0, 0xC0, 50, //
        9, 4, 0, 0, 1, 2, 2, 1, 0, 7, 5, 0x81, 3, 8, 0, 16, //
        9, 4, 1, 0, 2, 10, 0, 0, 0, 7, 5, 0x02, 2, 64, 0, 0, 7, 5, 0x83, 2, 64, 0, 0,
    ];

    #[test]
    fn finds_the_two_directions() {
        let line = |number, max_packet, burst| Line { number, max_packet, burst };
        assert_eq!(bulk(STICK, |k| k == STORAGE), Some(Bulk { number: 0, input: line(1, 1024, 15), output: line(2, 1024, 3) }));
        assert_eq!(bulk(SERIAL, |k| k[0] == 10), Some(Bulk { number: 1, input: line(3, 64, 0), output: line(2, 64, 0) }));
        assert_eq!((bulk(SERIAL, |k| k == STORAGE), bulk(SERIAL, |k| k[0] == 2)), (None, None));
        assert_eq!((milliamperes(STICK, true), milliamperes(STICK, false), milliamperes(SERIAL, false)), (896, 224, 0));
    }

    #[test]
    fn survives_every_cut_and_every_wrong_byte() {
        for all in [STICK, SERIAL] {
            for len in 0..all.len() {
                let _ = (bulk(&all[..len], |_| true), milliamperes(&all[..len], true));
                for value in [0, 1, 2, 4, 5, 9, 0x7F, 0xFF] {
                    let mut data = all.to_vec();
                    data[len] = value;
                    if let Some(b) = bulk(&data, |_| true) {
                        assert!([b.input, b.output].iter().all(|l| (1..16).contains(&l.number) && l.max_packet >= 8 && l.burst < 16));
                    }
                }
            }
        }
    }
}
