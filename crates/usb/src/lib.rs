//! What USB remotes and keyboards say about themselves and send, without any hardware.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod keys;

pub use keys::{Decoder, Key};

const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;
const HID: u8 = 3;
const INTERRUPT: u8 = 3;

/// An endpoint that sends key reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub interface: u8,
    pub protocol: Protocol,
    /// 1 to 15; the direction is always to the host.
    pub endpoint: u8,
    pub max_packet: u16,
    /// As the device says it: its unit depends on the speed.
    pub interval: u8,
}

/// What the interface promises for its simplest reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Keyboard,
    Mouse,
    Other,
}

/// The key sources in a configuration descriptor, complete with everything that follows it. Alternate settings are left
/// out: they would have to be chosen first.
pub fn sources(configuration: &[u8]) -> impl Iterator<Item = Source> + '_ {
    let mut interface = None;
    descriptors(configuration).filter_map(move |d| {
        match (d[1], d.len()) {
            (INTERFACE, 9..) => {
                let protocol = match d[7] {
                    1 => Protocol::Keyboard,
                    2 => Protocol::Mouse,
                    _ => Protocol::Other,
                };
                interface = (d[3] == 0 && d[5] == HID).then_some((d[2], protocol));
            }
            (ENDPOINT, 7..) if d[2] & 0x80 != 0 && d[2] & 0xF != 0 && d[3] & 3 == INTERRUPT => {
                let (interface, protocol) = interface?;
                let max_packet = u16::from_le_bytes([d[4], d[5]]) & 0x7FF;
                return Some(Source { interface, protocol, endpoint: d[2] & 0xF, max_packet, interval: d[6] });
            }
            _ => {}
        }
        None
    })
}

/// Every descriptor in turn, at least 2 bytes long; ends at the first one that makes no sense.
fn descriptors(mut data: &[u8]) -> impl Iterator<Item = &[u8]> {
    core::iter::from_fn(move || {
        let len = *data.first()? as usize;
        if len < 2 || len > data.len() {
            return None;
        }
        let (this, rest) = data.split_at(len);
        data = rest;
        Some(this)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Like the remote's: a microphone, a keyboard, a mouse with media keys.
    const REMOTE: &[u8] = &[
        9, 2, 84, 0, 4, 1, 0, 0xA0, 200, //
        9, 4, 0, 0, 0, 1, 1, 0, 0, //
        9, 4, 1, 0, 0, 1, 2, 0, 0, //
        9, 4, 1, 1, 1, 1, 2, 0, 0, //
        7, 5, 0x83, 1, 32, 0, 1, //
        9, 4, 2, 0, 1, 3, 1, 1, 0, //
        9, 0x21, 0x11, 1, 0, 1, 0x22, 65, 0, //
        7, 5, 0x81, 3, 8, 0, 10, //
        9, 4, 3, 0, 2, 3, 1, 2, 0, //
        7, 5, 0x82, 3, 16, 0, 4, //
        7, 5, 0x02, 3, 16, 0, 4,
    ];

    #[test]
    fn finds_the_key_sources() {
        let found: Vec<_> = sources(REMOTE).collect();
        let keyboard = Source { interface: 2, protocol: Protocol::Keyboard, endpoint: 1, max_packet: 8, interval: 10 };
        let mouse = Source { interface: 3, protocol: Protocol::Mouse, endpoint: 2, max_packet: 16, interval: 4 };
        assert_eq!(found, [keyboard, mouse]);
    }

    #[test]
    fn leaves_out_alternate_settings() {
        let data = [9, 4, 0, 1, 1, 3, 1, 1, 0, 7, 5, 0x81, 3, 8, 0, 10];
        assert_eq!(sources(&data).count(), 0);
    }

    #[test]
    fn survives_every_cut_and_every_wrong_byte() {
        for len in 0..REMOTE.len() {
            assert!(sources(&REMOTE[..len]).count() <= 2);
        }
        for at in 0..REMOTE.len() {
            for value in [0, 1, 2, 3, 5, 0x7F, 0xFF] {
                let mut data = REMOTE.to_vec();
                data[at] = value;
                let _ = sources(&data).count();
            }
        }
    }
}
