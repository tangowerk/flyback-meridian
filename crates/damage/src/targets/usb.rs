//! What a plug says of itself and sends.

use super::{Input, KB, pieces};
use crate::Target;
use luneo_beam_usb::{Battery, Decoder, Kind, Protocol, Reader, bulk, full_name, has_interface, interfaces, is_boot_keyboard, is_mouse, link, milliamperes, text};

pub const ALL: &[Target] = &[
    Target { name: "usb-config", seeds: configs, run: config, longest: 2 * KB, memory: 64 * KB, cases: 20_000 },
    Target { name: "usb-reports", seeds: reports, run: report, longest: 4 * KB, memory: 256 * KB, cases: 10_000 },
];

/// Those of `BOOT_MOUSE` and more, by hand: a pad with two sticks, buttons and a hat, a keyboard with a bit for each key.
const PAD: &[u8] = &[
    0x05, 1, 0x09, 5, 0xA1, 1, 0x85, 1, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 4, 0x81, 2, //
    0x09, 0x39, 0x15, 0, 0x25, 7, 0x35, 0, 0x46, 0x3B, 1, 0x65, 0x14, 0x75, 4, 0x95, 1, 0x81, 0x42, 0x65, 0, 0x05, 9, 0x19, 1, 0x29, 14, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 14, 0x81, 2, //
    0x06, 0, 0xFF, 0x09, 0x20, 0x75, 6, 0x95, 1, 0x81, 2, 0xA4, 0xB4, 0xC0,
];
const TYPES: &[u8] = &[
    0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 2, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x19, 0, 0x29, 0x65, 0x95, 0x66, 0x81, 2, //
    0x19, 0, 0x29, 0xFF, 0x26, 0xFF, 0, 0x75, 8, 0x95, 6, 0x81, 0, 0xC0, 0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 3, 0x19, 0, 0x2A, 0xFF, 3, 0x26, 0xFF, 3, 0x75, 16, 0x95, 2, 0x81, 0, 0xC0, //
    0x05, 6, 0x09, 0x20, 0x85, 4, 0x15, 0, 0x25, 100, 0x75, 8, 0x95, 1, 0x81, 2, 0x05, 0x85, 0x09, 0x66, 0xB1, 2,
];
const IDS: [(u16, u16); 9] = [(0, 0), (0x054C, 0x09CC), (0x054C, 0x0CE6), (0x2DC8, 0x6001), (0x0079, 0x0011), (0x057E, 0x2009), (0x057E, 0x2017), (0x0810, 0x0001), (0x045E, 0x0B13)];

fn configs() -> Vec<Vec<u8>> {
    let remote = [
        9, 2, 84, 0, 4, 1, 0, 0xA0, 200, 9, 4, 1, 1, 1, 1, 2, 0, 0, 7, 5, 0x83, 1, 32, 0, 1, 9, 4, 2, 0, 1, 3, 1, 1, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 65, 0, 7, 5, 0x81, 3, 8, 0, 10, //
        9, 4, 3, 0, 2, 3, 1, 2, 0, 7, 5, 0x82, 3, 16, 0, 4, 7, 5, 0x02, 3, 16, 0, 4,
    ];
    let stick = [9, 2, 44, 0, 1, 1, 0, 0x80, 112, 9, 4, 0, 0, 2, 8, 6, 0x50, 0, 7, 5, 0x81, 2, 0, 4, 0, 6, 0x30, 15, 0, 0, 0, 7, 5, 2, 2, 0, 4, 0, 6, 0x30, 15, 0, 0, 0];
    let pads = [9, 2, 41, 0, 2, 1, 0, 0xA0, 250, 9, 4, 0, 0, 2, 0xFF, 0x47, 0xD0, 0, 7, 5, 2, 3, 64, 0, 4, 7, 5, 0x82, 3, 64, 0, 4, 9, 4, 1, 0, 1, 0xFF, 0x5D, 1, 0];
    let name = [12, 3, b'S', 0, b't', 0, 0x3D, 0xD8, 0, 0xDE, 0, 0];
    vec![remote.to_vec(), stick.to_vec(), pads.to_vec(), name.to_vec()]
}

fn config(data: &[u8]) {
    for i in interfaces(data) {
        for high in [false, true] {
            assert!(i.input.interval_exponent(high) <= 15);
        }
        assert!((1..=1024).contains(&i.input.max_packet));
        i.takes_messages((0x057E, 0x2009));
    }
    has_interface(data, 1);
    _ = bulk(data, |c| c == [8, 6, 0x50]);
    _ = bulk(data, |_| true);
    assert!(milliamperes(data, true) <= 255 * 8 && milliamperes(data, false) <= 255 * 8);
    let (a, b) = data.split_at(data.len() / 2);
    let name = full_name(&text(a), &text(b));
    link(&name);
}

fn reports() -> Vec<Vec<u8>> {
    let some = |id: u8| [&[id][..], &[1, 2, 0x80, 0xFF, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]].concat();
    let mut all = Vec::new();
    for (i, d) in [PAD, TYPES, luneo_beam_usb::BOOT_MOUSE].iter().enumerate() {
        for id in 0..IDS.len() as u8 {
            all.push([&[id, i as u8][..], &pieces(&[d, &some(1), &some(2), &some(3), &some(4)])].concat());
        }
    }
    all
}

fn report(data: &[u8]) {
    let mut input = Input(data);
    let id = IDS[input.byte() as usize % IDS.len()];
    let how = input.byte();
    let descriptor = input.piece();
    let protocol = [Protocol::Keyboard, Protocol::Mouse, Protocol::Other][how as usize % 3];
    let hid = Kind::Hid { protocol, boot: how & 4 != 0, descriptor: descriptor.len() as u16, country: how >> 4 };
    let kinds = [hid, Kind::Xbox360, Kind::XboxOne];
    let mut readers: Vec<Reader> = kinds.iter().flat_map(|k| (0..3).filter_map(|n| Reader::new(*k, descriptor, id, n))).chain(Reader::by_radio(descriptor, id)).collect();
    let mut decoders: Vec<Decoder> = [Decoder::new(protocol, descriptor)].into_iter().chain(Decoder::described(descriptor, true)).chain(Decoder::described(descriptor, false)).collect();
    _ = (is_mouse(descriptor), is_boot_keyboard(descriptor));
    let battery = Battery::described(descriptor, id);
    readers.iter().for_each(|r| assert!((1..=1024).contains(&r.transfer_len(how as u16 * 257))));
    decoders.iter().for_each(|r| assert!((1..=1024).contains(&r.transfer_len(how as u16 * 257))));
    let mut now = 0;
    while !input.is_empty() {
        let report = input.piece();
        now += 1_000_000;
        for r in &mut readers {
            r.report(report);
            r.message(Some(how as usize % 4), now);
        }
        for d in &mut decoders {
            d.report(report, |_, _| {});
            d.held(report, |_, _| {});
        }
        battery.as_ref().map(|b| b.report(report));
    }
    decoders.iter_mut().for_each(|d| d.release(|_, _| {}));
}
