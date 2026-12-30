//! Controllers of several makers, by the reports that are publicly described: nobody had these devices in hand here.

use luneo_beam_usb::{Buttons as B, Kind, Pad, Protocol, Reader, Stick};

const HID: Kind = Kind::Hid { protocol: Protocol::Other, boot: false, descriptor: 0, country: 0 };

/// DualShock 4 (without its reports that nobody asks for)
const DUALSHOCK: &[u8] = &[
    0x05, 1, 0x09, 5, 0xA1, 1, 0x85, 1, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 4, 0x81, 2, //
    0x09, 0x39, 0x15, 0, 0x25, 7, 0x35, 0, 0x46, 0x3B, 1, 0x65, 0x14, 0x75, 4, 0x95, 1, 0x81, 0x42, 0x65, 0, //
    0x05, 9, 0x19, 1, 0x29, 14, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 14, 0x81, 2, //
    0x06, 0, 0xFF, 0x09, 0x20, 0x75, 6, 0x95, 1, 0x15, 0, 0x25, 0x7F, 0x81, 2, //
    0x05, 1, 0x09, 0x33, 0x09, 0x34, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 2, 0x81, 2, //
    0x06, 0, 0xFF, 0x09, 0x21, 0x95, 54, 0x81, 2, 0x85, 5, 0x09, 0x22, 0x95, 31, 0x91, 2, 0x85, 4, 0x09, 0x23, 0x95, 36, 0xB1, 2, 0xC0,
];

/// DualSense: the triggers before the buttons
const DUALSENSE: &[u8] = &[
    0x05, 1, 0x09, 5, 0xA1, 1, 0x85, 1, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x09, 0x33, 0x09, 0x34, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 6, 0x81, 2, //
    0x06, 0, 0xFF, 0x09, 0x20, 0x95, 1, 0x81, 2, //
    0x05, 1, 0x09, 0x39, 0x15, 0, 0x25, 7, 0x35, 0, 0x46, 0x3B, 1, 0x65, 0x14, 0x75, 4, 0x95, 1, 0x81, 0x42, 0x65, 0, //
    0x05, 9, 0x19, 1, 0x29, 15, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 15, 0x81, 2, //
    0x06, 0, 0xFF, 0x09, 0x21, 0x95, 13, 0x81, 2, 0x06, 0, 0xFF, 0x09, 0x22, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 52, 0x81, 2, //
    0x85, 2, 0x09, 0x23, 0x95, 47, 0x91, 2, 0xC0,
];

/// What is sold for the Switch by others, without its handshake: buttons, hat, four axes
const FOR_SWITCH: &[u8] = &[
    0x05, 1, 0x09, 5, 0xA1, 1, 0x15, 0, 0x25, 1, 0x35, 0, 0x45, 1, 0x75, 1, 0x95, 16, 0x05, 9, 0x19, 1, 0x29, 16, 0x81, 2, //
    0x05, 1, 0x25, 7, 0x46, 0x3B, 1, 0x75, 4, 0x95, 1, 0x65, 0x14, 0x09, 0x39, 0x81, 0x42, 0x65, 0, 0x95, 1, 0x81, 1, //
    0x26, 0xFF, 0, 0x46, 0xFF, 0, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x75, 8, 0x95, 4, 0x81, 2, //
    0x06, 0, 0xFF, 0x09, 0x20, 0x95, 1, 0x81, 2, 0xC0,
];

/// 15 buttons by number, hat, two sticks, the triggers as gas and brake: as 8BitDo's say it
const EIGHT_BIT_DO: &[u8] = &[
    0x05, 1, 0x09, 5, 0xA1, 1, 0x05, 9, 0x19, 1, 0x29, 15, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 15, 0x81, 2, 0x95, 1, 0x81, 1, //
    0x05, 1, 0x09, 0x39, 0x25, 7, 0x75, 4, 0x95, 1, 0x81, 0x42, 0x95, 1, 0x81, 1, //
    0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x26, 0xFF, 0, 0x75, 8, 0x95, 4, 0x81, 2, //
    0x05, 2, 0x09, 0xC4, 0x09, 0xC5, 0x95, 2, 0x81, 2, 0xC0,
];

/// 0079:0011, 081f:e401 and their many copies: 3 bytes that never change, two axes, 10 buttons
const LIKE_SNES: &[u8] = &[
    0x05, 1, 0x09, 4, 0xA1, 1, 0xA1, 2, 0x14, 0x75, 8, 0x95, 3, 0x81, 1, 0x26, 0xFF, 0, 0x95, 2, 0x09, 0x30, 0x09, 0x31, 0x81, 2, //
    0x75, 4, 0x95, 1, 0x81, 1, 0x25, 1, 0x95, 10, 0x05, 9, 0x19, 1, 0x29, 10, 0x75, 1, 0x81, 2, 0x95, 10, 0x81, 1, 0xC0, 0xC0,
];

/// Xbox Series over Bluetooth, as xpadneo's docs/descriptors/xbxs.md shows it.
const XBOX_BY_RADIO: &[u8] = &[
    5, 1, 9, 5, 0xA1, 1, 0x85, 1, 9, 1, 0xA1, 0, 9, 0x30, 9, 0x31, 0x15, 0, 0x27, 0xFF, 0xFF, 0, 0, 0x95, 2, 0x75, 0x10, 0x81, 2, 0xC0, 9, 1, 0xA1, 0, 9, 0x32, 9, 0x35, 0x15, 0, 0x27, 0xFF, 0xFF, 0, 0, 0x95, 2, 0x75, 0x10, 0x81, 2, 0xC0, //
    5, 2, 9, 0xC5, 0x15, 0, 0x26, 0xFF, 3, 0x95, 1, 0x75, 0x0A, 0x81, 2, 0x15, 0, 0x25, 0, 0x75, 6, 0x95, 1, 0x81, 3, 5, 2, 9, 0xC4, 0x15, 0, 0x26, 0xFF, 3, 0x95, 1, 0x75, 0x0A, 0x81, 2, 0x15, 0, 0x25, 0, 0x75, 6, 0x95, 1, 0x81, 3, //
    5, 1, 9, 0x39, 0x15, 1, 0x25, 8, 0x35, 0, 0x46, 0x3B, 1, 0x66, 0x14, 0, 0x75, 4, 0x95, 1, 0x81, 0x42, 0x75, 4, 0x95, 1, 0x15, 0, 0x25, 0, 0x35, 0, 0x45, 0, 0x65, 0, 0x81, 3, //
    5, 9, 0x19, 1, 0x29, 0x0F, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 0x0F, 0x81, 2, 0x15, 0, 0x25, 0, 0x75, 1, 0x95, 1, 0x81, 3, 5, 0x0C, 0x0A, 0xB2, 0, 0x15, 0, 0x25, 1, 0x95, 1, 0x75, 1, 0x81, 2, 0x15, 0, 0x25, 0, 0x75, 7, 0x95, 1, 0x81, 3, //
    5, 0x0F, 9, 0x21, 0x85, 3, 0xA1, 2, 9, 0x97, 0x15, 0, 0x25, 1, 0x75, 4, 0x95, 1, 0x91, 2, 0x15, 0, 0x25, 0, 0x75, 4, 0x95, 1, 0x91, 3, 9, 0x70, 0x15, 0, 0x25, 0x64, 0x75, 8, 0x95, 4, 0x91, 2, 9, 0x50, 0x66, 1, 0x10, 0x55, 0x0E, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 1, 0x91, 2, 9, 0xA7, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 1, 0x91, 2, 0x65, 0, 0x55, 0, 9, 0x7C, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 1, 0x91, 2, 0xC0, 0xC0, //
];

/// Two sockets for old controllers in one plug: the same twice, under the ids 1 and 2
fn twin() -> Vec<u8> {
    (1..=2)
        .flat_map(|id| {
            let mut one = vec![0x05, 1, 0x09, 4, 0xA1, 1, 0x85, id, 0x09, 0x30, 0x09, 0x31, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 2, 0x81, 2];
            one.extend([0x05, 9, 0x19, 1, 0x29, 12, 0x25, 1, 0x75, 1, 0x95, 12, 0x81, 2, 0x95, 4, 0x81, 1, 0xC0]);
            one
        })
        .collect()
}

fn reader(descriptor: &[u8], id: (u16, u16)) -> Reader {
    Reader::new(HID, descriptor, id, 0).expect("a controller")
}

/// The buttons that are held when only this one is, for each of them in turn; `at`: the bit of the first one, `rest`: a report with nothing held.
fn each(descriptor: &[u8], id: (u16, u16), rest: &[u8], at: usize, count: usize) -> Vec<B> {
    let mut reader = reader(descriptor, id);
    assert_eq!(reader.report(rest).unwrap().buttons, B::NONE, "{id:04x?}");
    (at..at + count)
        .map(|bit| {
            let mut data = rest.to_vec();
            data[bit / 8] |= 1 << (bit % 8);
            reader.report(&data).unwrap().buttons
        })
        .collect()
}

fn near_middle(pad: &Pad) -> bool {
    [pad.left, pad.right].iter().all(|s: &Stick| s.x.unsigned_abs() < 300 && s.y.unsigned_abs() < 300)
}

const SONY: [B; 13] = [
    B::X, B::A, B::B, B::Y, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::LEFT_TRIGGER, B::RIGHT_TRIGGER, B::BACK, B::START, B::LEFT_STICK, B::RIGHT_STICK, B::GUIDE,
];

#[test]
fn a_dualshock_4() {
    let mut rest = [0; 64];
    rest[..6].copy_from_slice(&[1, 128, 128, 128, 128, 8]);
    for product in [0x05C4, 0x09CC, 0x0BA0] {
        assert_eq!(each(DUALSHOCK, (0x054C, product), &rest, 44, 13), SONY);
    }
    let mut r = reader(DUALSHOCK, (0x054C, 0x09CC));
    assert_eq!(r.transfer_len(64), 64);
    assert!(near_middle(&r.report(&rest).unwrap()));
    // Left stick up, right one to the right, down and left on the cross, a trigger half way
    let mut data = rest;
    (data[2], data[3], data[5], data[8]) = (0, 255, 5, 130);
    let pad = r.report(&data).unwrap();
    assert_eq!((pad.left.y, pad.right.x, pad.triggers), (-32768, 32767, [130, 0]));
    assert!(pad.buttons.has(B::DOWN) && pad.buttons.has(B::LEFT));
}

#[test]
fn a_dualsense() {
    let mut rest = [0; 64];
    (rest[0], rest[8]) = (1, 8);
    rest[1..5].fill(128);
    for product in [0x0CE6, 0x0DF2] {
        assert_eq!(each(DUALSENSE, (0x054C, product), &rest, 8 * 8 + 4, 13), SONY);
    }
    let mut data = rest;
    (data[1], data[4], data[6], data[8]) = (255, 0, 255, 2);
    let pad = reader(DUALSENSE, (0x054C, 0x0CE6)).report(&data).unwrap();
    assert_eq!((pad.left.x, pad.right.y, pad.triggers), (32767, -32768, [0, 255]));
    assert!(pad.buttons.has(B::RIGHT));
}

#[test]
fn others_for_the_switch() {
    let rest = [0, 0, 8, 128, 128, 128, 128, 0];
    for id in [(0x0F0D, 0x00C1), (0x0F0D, 0x0092), (0x20D6, 0xA711)] {
        assert_eq!(each(FOR_SWITCH, id, &rest, 0, 13), SONY);
    }
}

#[test]
fn eight_bit_do_by_place() {
    let rest = [0, 0, 8, 128, 128, 128, 128, 0, 0];
    let after = [
        B::NONE, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::LEFT_TRIGGER, B::RIGHT_TRIGGER, B::BACK, B::START, B::GUIDE, B::LEFT_STICK, B::RIGHT_STICK,
    ];
    // Letters as Nintendo has them: A on the right.
    let held = each(EIGHT_BIT_DO, (0x2DC8, 0x6001), &rest, 0, 15);
    assert_eq!((&held[..5], &held[5..]), (&[B::B, B::A, B::GUIDE, B::Y, B::X][..], &after[..]));
    // As Xbox has them.
    let held = each(EIGHT_BIT_DO, (0x2DC8, 0x3100), &rest, 0, 15);
    assert_eq!((&held[..5], &held[5..]), (&[B::A, B::B, B::GUIDE, B::X, B::Y][..], &after[..]));
    let pad = reader(EIGHT_BIT_DO, (0x2DC8, 0x6001)).report(&[0, 0, 8, 128, 128, 128, 128, 255, 0]).unwrap();
    assert_eq!(pad.triggers, [0, 255]);
    // With its switch at X it is an Xbox controller, whatever its number says.
    let mut x = Reader::new(Kind::Xbox360, &[], (0x2DC8, 0x3106), 0).unwrap();
    let mut data = [0; 20];
    (data[1], data[3]) = (20, 0x10);
    assert_eq!(x.report(&data).unwrap().buttons, B::A);
}

#[test]
fn cheap_ones_like_a_snes_pad() {
    let rest = [1, 128, 128, 127, 127, 0, 0, 0];
    let wanted = [B::Y, B::B, B::A, B::X, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::LEFT_TRIGGER, B::RIGHT_TRIGGER, B::BACK, B::START];
    for id in [(0x0079, 0x0011), (0x081F, 0xE401)] {
        assert_eq!(each(LIKE_SNES, id, &rest, 44, 10), wanted, "{id:04x?}");
        let pad = reader(LIKE_SNES, id).report(&[1, 128, 128, 0, 255, 0, 0, 0]).unwrap();
        assert_eq!(pad.left.directions(B::NONE), B::LEFT | B::DOWN);
    }
}

#[test]
fn two_in_one_plug() {
    let descriptor = twin();
    let mut both = [0, 1].map(|n| Reader::new(HID, &descriptor, (0x0810, 0x0001), n).expect("two of them"));
    assert!(Reader::new(HID, &descriptor, (0x0810, 0x0001), 2).is_none());
    // Each reads its own reports only.
    let [first, second] = [[1, 0, 127, 0, 0], [2, 255, 127, 4, 0]].map(|data| both.each_mut().map(|r| r.report(&data)));
    assert!(first[1].is_none() && second[0].is_none());
    assert_eq!((first[0].unwrap().left.x, second[1].unwrap().left.x), (-32768, 32767));
    assert_eq!((first[0].unwrap().buttons, second[1].unwrap().buttons), (B::NONE, B::A));
}

#[test]
fn an_xbox_controller_is_one_only() {
    for kind in [Kind::Xbox360, Kind::XboxOne] {
        assert!(Reader::new(kind, &[], (0x045E, 0x0B12), 0).is_some() && Reader::new(kind, &[], (0x045E, 0x0B12), 1).is_none());
    }
}

/// Nothing that comes from a plug is believed: cut, longer and changed descriptors, and reports of every length, for each maker's ids.
#[test]
fn broken_ones_do_no_harm() {
    let ids = [(0x054C, 0x09CC), (0x054C, 0x0CE6), (0x2DC8, 0x6001), (0x2DC8, 0x3100), (0x0079, 0x0011), (0x057E, 0x2009), (0x057E, 0x2017), (0x0810, 0x0001), (0, 0)];
    let twin = twin();
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for descriptor in [DUALSHOCK, DUALSENSE, FOR_SWITCH, EIGHT_BIT_DO, LIKE_SNES, &twin, &[]] {
        for round in 0..400 {
            let mut data = descriptor.to_vec();
            match round % 4 {
                0 => data.truncate(random() as usize % (data.len() + 1)),
                1 => data.extend((0..random() % 40).map(|n| n as u8 ^ 0xA5)),
                _ => (0..random() % 6).for_each(|_| {
                    let at = random() as usize % data.len().max(1);
                    data.iter_mut().skip(at).take(1).for_each(|b| *b = random() as u8);
                }),
            }
            for number in 0..3 {
                let Some(mut r) = Reader::new(HID, &data, ids[random() as usize % ids.len()], number) else { continue };
                assert!((1..=1024).contains(&r.transfer_len(random() as u16)));
                for len in (0..=70).chain([1024]) {
                    let report: Vec<u8> = (0..len).map(|i| if i == 0 { [1, 2, 0x30, 0x21, 0x81][len % 5] } else { random() as u8 }).collect();
                    r.report(&report);
                    r.message(Some(round % 2), random() % 10_000_000);
                }
            }
        }
    }
}

#[test]
fn an_xbox_controller_by_radio() {
    let mut r = reader(XBOX_BY_RADIO, (0x045E, 0x0B13));
    // Two real reports of that page: the menu button and the one with the two windows; the sticks nearly in the middle.
    let real = |low, high| [1, 0xEB, 0x7E, 0x5F, 0x80, 0xEB, 0x7F, 0x85, 0x80, 0, 0, 0, 0, 0, low, high, 0];
    let pad = r.report(&real(0, 8)).unwrap();
    assert_eq!(pad.buttons, B::START);
    assert!([pad.left.x, pad.left.y, pad.right.x, pad.right.y].iter().all(|v| v.unsigned_abs() < 600));
    assert_eq!(r.report(&real(0, 4)).unwrap().buttons, B::BACK);
    for (low, high, button) in [(1, 0, B::A), (2, 0, B::B), (8, 0, B::X), (16, 0, B::Y), (64, 0, B::LEFT_SHOULDER), (128, 0, B::RIGHT_SHOULDER), (0, 16, B::GUIDE), (0, 32, B::LEFT_STICK), (0, 64, B::RIGHT_STICK)] {
        assert_eq!(r.report(&real(low, high)).unwrap().buttons, button);
    }
    let mut share = real(1, 0);
    share[16] = 1;
    assert_eq!(r.report(&share).unwrap().buttons, B::A | B::SHARE);
    // The left stick up and left, the right trigger, the cross to the right.
    let pad = r.report(&[1, 0, 0, 0, 0, 0, 0x80, 0, 0x80, 0, 0, 0xFF, 3, 3, 0, 0, 0]).unwrap();
    assert!(pad.left.x < -32000 && pad.left.y < -32000 && pad.buttons.has(B::RIGHT) && !pad.buttons.has(B::LEFT_TRIGGER), "{pad:?}");
    assert!(pad.buttons.has(B::RIGHT_TRIGGER) && pad.triggers[1] == 255, "{pad:?}");
}
