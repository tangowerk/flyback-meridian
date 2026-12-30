mod chip;

use chip::{Line, run};
use luneo_beam_bluetooth::{About, Around, Error, Kind, Packets, Radio, own_address, scan, start};

const ADDRESS: [u8; 6] = [2, 0x11, 0x22, 0x33, 0x44, 0x55];
/// Two pieces, and the command that starts it.
const PATCH: &[u8] = &[0x4C, 0xFC, 5, 1, 2, 3, 4, 5, 0x4C, 0xFC, 0, 0x4E, 0xFC, 4, 0xFF, 0xFF, 0xFF, 0xFF];

fn try_start(line: &Line, patch: Option<&[u8]>) -> Result<About, Error> {
    let mut radio = Radio::new(line.clone());
    run(line, start(&mut radio, patch, ADDRESS))
}

#[test]
fn starts_with_a_patch() {
    let line = Line::default();
    let about = try_start(&line, Some(PATCH)).unwrap();
    assert_eq!(about, About { version: 9, manufacturer: 0x131, firmware: 0x6119, build: 0x15A, curves: true, room: (1021, 8), le_room: (251, 8) });
    let chip = line.0.borrow();
    assert!(chip.patched && chip.ours == 3_000_000 && chip.its == 3_000_000);
    assert_eq!(chip.address, [0x55, 0x44, 0x33, 0x22, 0x11, 2]);
    let patch: Vec<_> = chip.got.iter().filter(|c| c.0 >> 8 == 0xFC && c.0 & 0xFF >= 0x2E).map(|c| (c.0, c.1.len())).collect();
    assert_eq!(patch, [(0xFC2E, 0), (0xFC4C, 5), (0xFC4C, 0), (0xFC4E, 4)]);
}

#[test]
fn starts_without_a_patch() {
    let line = Line::default();
    assert_eq!(try_start(&line, None).unwrap().build, 0x100);
}

#[test]
fn a_damaged_patch_never_gets_to_the_chip() {
    for len in (1..PATCH.len()).filter(|l| ![8, 11].contains(l)) {
        let line = Line::default();
        assert_eq!(try_start(&line, Some(&PATCH[..len])), Err(Error::Patch), "{len}");
        assert!(line.0.borrow().got.is_empty());
    }
}

#[test]
fn says_what_got_no_answer() {
    for command in [0x0C03, 0xFC18, 0xFC2E, 0xFC4C, 0xFC4E, 0xFC01, 0x1002, 0x2002] {
        let line = Line::default();
        line.0.borrow_mut().deaf_to = Some(command);
        assert_eq!(try_start(&line, Some(PATCH)), Err(Error::Silent(command)));
        assert!(line.0.borrow().now < 4_000_000);
    }
}

fn call(address: u8, kind: u8, parts: &[u8]) -> Vec<u8> {
    let body = [&[2, 1, kind, 1, address, 0, 0, 0, 0, 0xC0, parts.len() as u8], parts, &[0xC8]].concat();
    [&[4, 0x3E, body.len() as u8], &body[..]].concat()
}

fn look(around: Vec<Vec<u8>>) -> Around {
    let line = Line::default();
    line.0.borrow_mut().around = around;
    let mut radio = Radio::new(line.clone());
    run(&line, async {
        start(&mut radio, None, ADDRESS).await.unwrap();
        scan(&mut radio, 2).await.unwrap()
    })
}

#[test]
fn counts_what_is_around() {
    let pad = [3, 0x19, 0xC4, 3, 2, 1, 6];
    let found = look(vec![
        call(1, 0, &pad),
        // The same one again, saying less.
        call(1, 0, &[2, 1, 6]),
        call(2, 0, &[3, 3, 0x12, 0x18]),
        call(3, 0, &[3, 0x19, 0xC1, 3]),
        call(4, 0, &[5, 9, b'n', b'a', b'm', b'e']),
        // Parts that are longer than the whole.
        call(5, 0, &[200, 0x19, 0xC4, 3]),
        // Two classic ones in one event: a pad and a telephone.
        [&[4, 2, 29, 2][..], &[1, 0, 0, 0, 0, 9, 2, 0, 0, 0, 0, 9], &[1, 1, 0, 0, 0, 0], &[8, 5, 0, 0xC, 2, 0x5A], &[0; 4]].concat(),
        // It is over.
        vec![4, 1, 1, 0],
    ]);
    let count = |le| [Kind::Pad, Kind::Keyboard, Kind::Mouse, Kind::Input, Kind::Other].map(|k| found.count(le, k));
    assert_eq!(count(true), [1, 1, 0, 1, 2]);
    assert_eq!(count(false), [1, 0, 0, 0, 1]);
}

#[test]
fn nonsense_does_no_harm() {
    let mut x = 7u32;
    let mut random = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    for _ in 0..300 {
        look((0..20).map(|_| {
            let len = random() % 40;
            let mut packet = vec![4, [2, 0x3E, 0x3E, 0x22][random() as usize % 4], len];
            packet.extend((0..len).map(|i| if i == 0 { random() % 4 } else { random() }));
            packet
        }).collect());
    }
    let mut packets = Packets::default();
    (0..1_000_000).for_each(|_| _ = packets.take(random()));
}

#[test]
fn our_address_is_nobody_elses() {
    assert_eq!(own_address([0xDC, 1, 2, 3, 4, 5]), [0xDE, 1, 2, 3, 4, 5]);
}
