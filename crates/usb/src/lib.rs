//! What USB remotes, keyboards and game controllers say about themselves and send, without any hardware.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod battery;
mod bulk;
mod described;
mod events;
mod gauge;
mod name;
mod hid;
mod hotkeys;
mod keys;
mod nintendo;
mod pad;
mod path;
mod reader;
mod serial;
mod swap;
mod typed;
mod xbox;

pub use battery::{Battery, is_low, percent};
pub use bulk::{Bulk, STORAGE, bulk, milliamperes};
pub use described::{BOOT_MOUSE, Moved, is_mouse};
pub use name::{full_name, link, text};
pub use events::{Clicks, Events, Presses, Way};
pub use gauge::{Gauge, Link, Seat, Seats};
pub use hid::is_boot_keyboard;
pub use hotkeys::{Hotkeys, Whose};
pub use keys::{Decoder, Key, PadKey};
pub use pad::{Buttons, DEAD_ZONE, Look, PLAYERS, PULLED, Pad, Players, Stick, TILTED, Who};
pub use path::Path;
pub use reader::Reader;
pub use serial::{CLEAR, GREASEWEAZLE, SERIAL, Serial, Stands};
pub use swap::Swap;
pub use typed::Typed;
pub use xbox::Message;

const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;
const HID: u8 = 3;
const HID_DESCRIPTOR: u8 = 0x21;
const REPORT_DESCRIPTOR: u8 = 0x22;
const VENDOR: u8 = 0xFF;
const INTERRUPT: u8 = 3;

/// Room for a report. Also the largest packet that USB allows here.
pub const MAX_TRANSFER: usize = 1024;

/// An interface that sends reports: keys, a mouse, a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub kind: Kind,
    /// Where it sends to us.
    pub input: Endpoint,
    /// Where it takes messages, if it does.
    pub output: Option<Endpoint>,
}

impl Interface {
    /// Whether anything is ever sent there. `id`: vendor and product.
    pub fn takes_messages(&self, id: (u16, u16)) -> bool {
        self.output.is_some() && (!matches!(self.kind, Kind::Hid { .. }) || nintendo::is_known(id))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hid {
        protocol: Protocol,
        /// Whether it can be told to use the simple reports that `protocol` promises.
        boot: bool,
        /// Length of the report descriptor; 0 if it has none.
        descriptor: u16,
        /// Which form a keyboard has, by its own word: 13 ISO, 33 US, 0 it doesn't say.
        country: u8,
    },
    Xbox360,
    /// Also the Series.
    XboxOne,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// 1 to 15
    pub number: u8,
    pub max_packet: u16,
    /// As the device says it: its unit depends on the speed.
    pub interval: u8,
}

impl Endpoint {
    /// The time between two questions as the controller wants it: 2^n times 125 us. Never longer than the device asks for.
    pub fn interval_exponent(&self, high_speed: bool) -> u32 {
        let interval = self.interval.max(1) as u32;
        // Fast devices say it in this form already, the others in ms.
        if high_speed { interval.min(16) - 1 } else { 3 + interval.ilog2() }
    }
}

/// What a HID interface promises for its simplest reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Keyboard,
    Mouse,
    Other,
}

/// The interfaces of use here in a configuration descriptor, complete with everything that follows it. Alternate settings
/// are left out: they would have to be chosen first.
pub fn interfaces(configuration: &[u8]) -> impl Iterator<Item = Interface> + '_ {
    let mut all = descriptors(configuration);
    let mut next = None;
    core::iter::from_fn(move || {
        loop {
            // Everything up to the next interface belongs to this one.
            let mut this: Option<(u8, Kind)> = next.take();
            let (mut input, mut output) = (None, None);
            let end = loop {
                let Some(d) = all.next() else { break true };
                match (d[1], d.len()) {
                    (INTERFACE, 9..) => {
                        next = kind(d).map(|kind| (d[2], kind));
                        break false;
                    }
                    (HID_DESCRIPTOR, 9..) if d[6] == REPORT_DESCRIPTOR => {
                        if let Some((_, Kind::Hid { descriptor, country, .. })) = &mut this {
                            (*descriptor, *country) = (u16::from_le_bytes([d[7], d[8]]), d[4]);
                        }
                    }
                    (ENDPOINT, 7..) if d[2] & 0xF != 0 && d[3] & 3 == INTERRUPT => {
                        let max_packet = u16::from_le_bytes([d[4], d[5]]) & 0x7FF;
                        let to = if d[2] & 0x80 != 0 { &mut input } else { &mut output };
                        if (1..=MAX_TRANSFER).contains(&(max_packet as usize)) {
                            to.get_or_insert(Endpoint { number: d[2] & 0xF, max_packet, interval: d[6] });
                        }
                    }
                    _ => {}
                }
            };
            if let (Some((number, kind)), Some(input)) = (this, input) {
                return Some(Interface { number, kind, input, output });
            }
            if end {
                return None;
            }
        }
    })
}

/// Of an interface descriptor. None: of no use here.
fn kind(d: &[u8]) -> Option<Kind> {
    if d[3] != 0 {
        return None;
    }
    match (d[5], d[6], d[7]) {
        (HID, subclass, protocol) => {
            let protocol = match protocol {
                1 => Protocol::Keyboard,
                2 => Protocol::Mouse,
                _ => Protocol::Other,
            };
            Some(Kind::Hid { protocol, boot: subclass == 1, descriptor: 0, country: 0 })
        }
        (VENDOR, 0x5D, 1) => Some(Kind::Xbox360),
        // Its other interfaces look the same and are for sound.
        (VENDOR, 0x47, 0xD0) if d[2] == 0 => Some(Kind::XboxOne),
        _ => None,
    }
}

/// Whether a configuration has an interface with this number.
pub fn has_interface(configuration: &[u8], number: u8) -> bool {
    descriptors(configuration).any(|d| d[1] == INTERFACE && d.get(2) == Some(&number))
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

    /// An Xbox One controller with sound, as [MS-GIPUSB] describes it.
    const XBOX_ONE: &[u8] = &[
        9, 2, 64, 0, 2, 1, 0, 0xA0, 250, //
        9, 4, 0, 0, 2, 0xFF, 0x47, 0xD0, 0, //
        7, 5, 0x02, 3, 64, 0, 4, //
        7, 5, 0x82, 3, 64, 0, 4, //
        9, 4, 1, 0, 0, 0xFF, 0x47, 0xD0, 0, //
        9, 4, 1, 1, 2, 0xFF, 0x47, 0xD0, 0, //
        7, 5, 0x03, 1, 228, 0, 1, //
        7, 5, 0x83, 1, 64, 0, 1,
    ];

    fn endpoint(number: u8, max_packet: u16, interval: u8) -> Endpoint {
        Endpoint { number, max_packet, interval }
    }

    #[test]
    fn finds_keyboard_and_mouse() {
        let found: Vec<_> = interfaces(REMOTE).collect();
        let hid = |protocol, descriptor| Kind::Hid { protocol, boot: true, descriptor, country: 0 };
        let keyboard = Interface { number: 2, kind: hid(Protocol::Keyboard, 65), input: endpoint(1, 8, 10), output: None };
        let mouse = Interface { number: 3, kind: hid(Protocol::Mouse, 0), input: endpoint(2, 16, 4), output: Some(endpoint(2, 16, 4)) };
        assert_eq!(found, [keyboard, mouse]);
    }

    #[test]
    fn finds_controllers() {
        let found: Vec<_> = interfaces(XBOX_ONE).collect();
        let one = Interface { number: 0, kind: Kind::XboxOne, input: endpoint(2, 64, 4), output: Some(endpoint(2, 64, 4)) };
        assert_eq!(found, [one]);
        assert!(has_interface(XBOX_ONE, 1) && !has_interface(XBOX_ONE, 2));
        // The 360 has a descriptor of its own between, and more interfaces.
        let data = [
            &[9, 4, 0, 0, 2, 0xFF, 0x5D, 1, 0, 17, 0x21, 0, 1, 1, 0x25, 0x81, 0x14, 0, 0, 0, 0, 0x13, 1, 8, 0, 0][..],
            &[7, 5, 0x81, 3, 32, 0, 4, 7, 5, 1, 3, 32, 0, 8, 9, 4, 1, 0, 1, 0xFF, 0x5D, 3, 0, 7, 5, 0x82, 3, 32, 0, 2],
        ]
        .concat();
        let found: Vec<_> = interfaces(&data).collect();
        assert_eq!(found, [Interface { number: 0, kind: Kind::Xbox360, input: endpoint(1, 32, 4), output: Some(endpoint(1, 32, 8)) }]);
    }

    #[test]
    fn leaves_out_alternate_settings() {
        let data = [9, 4, 0, 1, 1, 3, 1, 1, 0, 7, 5, 0x81, 3, 8, 0, 10];
        assert_eq!(interfaces(&data).count(), 0);
    }

    #[test]
    fn intervals_are_powers_of_two() {
        let exponent = |interval, high| endpoint(1, 8, interval).interval_exponent(high);
        // 125 us times 2^n: slow devices from 1 to 128 ms, fast ones from 125 us to 4 s
        assert_eq!([0, 1, 4, 8, 10, 255].map(|i| exponent(i, false)), [3, 3, 5, 6, 6, 10]);
        assert_eq!([0, 1, 4, 16, 255].map(|i| exponent(i, true)), [0, 0, 3, 15, 15]);
    }

    #[test]
    fn survives_every_cut_and_every_wrong_byte() {
        for all in [REMOTE, XBOX_ONE] {
            for len in 0..all.len() {
                assert!(interfaces(&all[..len]).count() <= 2);
                has_interface(&all[..len], 1);
            }
            for at in 0..all.len() {
                for value in [0, 1, 2, 3, 5, 0x7F, 0xFF] {
                    let mut data = all.to_vec();
                    data[at] = value;
                    let _ = interfaces(&data).count();
                    has_interface(&data, 1);
                }
            }
        }
    }
}
