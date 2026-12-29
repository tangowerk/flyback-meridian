//! One reader for all controllers.

use crate::hid::Hid;
use crate::xbox::{Message, Xbox360, XboxOne};
use crate::{Kind, MAX_TRANSFER, Pad};

/// Understands the reports of one controller and knows what has to be sent to it.
#[derive(Clone, Copy, Debug)]
pub struct Reader(Make);

#[derive(Clone, Copy, Debug)]
#[allow(clippy::large_enum_variant)] // there are only a few, and no heap
enum Make {
    Xbox360(Xbox360),
    XboxOne(XboxOne),
    Hid(Hid),
}

pub(crate) fn whole_packets(len: usize, packet: usize) -> usize {
    let packet = packet.clamp(1, MAX_TRANSFER);
    len.clamp(1, MAX_TRANSFER).next_multiple_of(packet).min(MAX_TRANSFER / packet * packet)
}

impl Reader {
    /// None if it isn't a controller. `descriptor`: the report descriptor of a HID device.
    pub fn new(kind: Kind, descriptor: &[u8], (vendor, product): (u16, u16)) -> Option<Self> {
        Some(Self(match kind {
            Kind::Xbox360 => Make::Xbox360(Xbox360::default()),
            Kind::XboxOne => Make::XboxOne(XboxOne::new(vendor, product)),
            Kind::Hid { .. } => Make::Hid(Hid::new(descriptor, vendor, product)?),
        }))
    }

    /// Bytes to ask for at once: whole packets, as many as the longest report needs. A shorter packet ends it before.
    pub fn transfer_len(&self, max_packet: u16) -> usize {
        let packet = max_packet as usize;
        whole_packets(if let Make::Hid(hid) = &self.0 { hid.report_len() } else { packet }, packet)
    }

    /// The state after a report; None if it says nothing about it.
    pub fn report(&mut self, data: &[u8]) -> Option<Pad> {
        match &mut self.0 {
            Make::Xbox360(pad) => pad.report(data),
            Make::XboxOne(pad) => pad.report(data),
            Make::Hid(pad) => pad.report(data),
        }
    }

    /// What to send next, one at a time. `player`: its number, if it has one.
    pub fn message(&mut self, player: Option<usize>) -> Option<Message> {
        match &mut self.0 {
            Make::Xbox360(pad) => pad.message(player),
            Make::XboxOne(pad) => pad.message(),
            Make::Hid(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_whole_packets() {
        // 8 buttons with 8 bits each and an id: 9 bytes
        let descriptor = [0x05, 1, 0x09, 5, 0xA1, 1, 0x85, 1, 0x05, 9, 0x19, 1, 0x29, 8, 0x25, 1, 0x75, 8, 0x95, 8, 0x81, 2, 0xC0];
        let kind = Kind::Hid { protocol: crate::Protocol::Other, boot: false, descriptor: 0 };
        let reader = Reader::new(kind, &descriptor, (0, 0)).unwrap();
        assert_eq!([8, 64, 1000, 0].map(|packet| reader.transfer_len(packet)), [16, 64, 1000, 9]);
        assert_eq!(Reader::new(Kind::Xbox360, &[], (0, 0)).unwrap().transfer_len(32), 32);
    }

    #[test]
    fn no_report_is_too_strange() {
        let mut value = 1u32;
        for kind in [Kind::Xbox360, Kind::XboxOne] {
            let mut reader = Reader::new(kind, &[], (0x045E, 0x02EA)).unwrap();
            for round in 0..50_000 {
                let mut data = [0; 64];
                for b in &mut data {
                    value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    *b = (value >> 24) as u8;
                }
                data[0] = [0, 2, 7, 0x20][round % 4];
                reader.report(&data[..round % 65]);
                reader.message(Some(round % 2));
            }
        }
    }
}
