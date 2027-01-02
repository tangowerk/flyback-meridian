//! Real floppy disks: what the device at the cable says, and files with the flux or the cells of a disk.

use super::{KB, MB};
use crate::Target;
use flyback_floppy::{Bits, Code, Reading, Sectors, Turn, format::{AMIGA, C1541, Seen, pc_disk, recognise, seam}, g64, gw, scp};

pub const ALL: &[Target] = &[
    Target { name: "flux", seeds: streams, run: stream, longest: 24 * KB, memory: 24 * MB, cases: 1500 },
    Target { name: "scp", seeds: files, run: file, longest: 48 * KB, memory: 32 * MB, cases: 1500 },
    Target { name: "g64", seeds: cells, run: cell, longest: 24 * KB, memory: 16 * MB, cases: 3000 },
];

/// A turn of a disk that is smaller than any, so that there are many cases.
fn turn(code: Code) -> Turn {
    let f = if code == Code::Commodore { C1541 } else { AMIGA };
    let bits = f.lay(0, 0, &vec![0x5A; f.place(0, 0).len()], *b"AB");
    let all = Turn::of(&bits, 8_000_000, 0);
    Turn { ticks: 400_000, gaps: all.gaps[..2000].to_vec() }
}

fn streams() -> Vec<Vec<u8>> {
    let index = [255, 1, 9, 1, 1, 1];
    [Code::Amiga, Code::Commodore].into_iter().map(|code| {
        let track: Vec<u8> = turn(code).gaps.iter().flat_map(|g| if *g < 250 { vec![*g as u8] } else { vec![(250 + (g - 250) / 255) as u8, ((g - 250) % 255 + 1) as u8] }).collect();
        [&index[..], &track, &index, &track, &index, &[255, 2, 3, 5, 7, 1], &[0]].concat()
    }).collect()
}

/// Whatever was heard: what it is, where its seam goes, and its cells.
fn look(heard: &Reading) {
    let known = recognise(heard);
    for code in [Code::Ibm, Code::Amiga, Code::Commodore] {
        _ = seam(heard, code, 100_000).map(|by| heard.turns[0].turned(by));
        let mut all = Sectors::default();
        all.add(code, heard, 100_000, true);
        _ = all.bytes(&AMIGA, 0);
        _ = all.missing(&C1541, 0);
    }
    let round = heard.round(&[heard.hz / 200, heard.hz / 180]);
    assert!(!round.turns.is_empty());
    _ = recognise(&round.backwards());
    if let Some((_, cells, all)) = known {
        _ = (all.cylinder(), all.lost(Some(&AMIGA), 0, 1), all.lost(Some(&C1541), 41, 0), all.strange(&C1541, 41));
        _ = pc_disk(&[Seen { cylinder: 0, head: 0, cells, all }], None);
    }
    _ = g64::turn(heard, 3);
    _ = heard.at(scp::HZ);
    _ = heard.turns.first().map(|t| t.scaled(14_400_000, t.ticks.max(1).into()));
}

fn stream(data: &[u8]) {
    for turns in [true, false] {
        // Its end is a zero, and nobody asks before that has come.
        if let Ok(heard) = gw::heard(data.strip_suffix(&[0]).unwrap_or(data), 72_000_000, turns) {
            look(&heard);
        }
    }
}

fn files() -> Vec<Vec<u8>> {
    [Code::Amiga, Code::Commodore].into_iter().map(|code| {
        let mut file = scp::File::default();
        file.add(0, 0, &Reading { hz: scp::HZ, turns: vec![turn(code); 2], index: true });
        file.add(1, 0, &Reading { hz: scp::HZ, turns: vec![turn(code); 2], index: true });
        file.pieces(false).flatten().collect()
    }).collect()
}

fn file(data: &[u8]) {
    let Some(head) = scp::Head::read(data) else { return };
    assert!(head.cylinders() <= 84);
    for (cylinder, side) in [(0, 0), (0, 1), (1, 0), (83, 1), (255, 1)] {
        let Some((at, len)) = head.track(cylinder, side) else { continue };
        let Some(track) = data.get(at as usize..) else { continue };
        if let Some(n) = track.get(..len).and_then(|start| head.len(start)) {
            assert!(n <= 8 * MB);
        }
        if let Some(heard) = head.reading(track) {
            look(&heard);
        }
    }
}

fn cells() -> Vec<Vec<u8>> {
    let bits = Bits::of(C1541.lay(0, 0, &[7; 21 * 256], *b"AB").bytes);
    vec![g64::write(&[(0, bits.clone(), 3), (1, bits, 3)])]
}

fn cell(data: &[u8]) {
    let Some(file) = g64::File::read(data) else { return };
    assert!(file.cylinders() <= 42);
    for cylinder in [0, 1, 41, 200] {
        if let Some((bits, _)) = file.track(cylinder) {
            look(&Reading { hz: scp::HZ, turns: vec![Turn::of(&bits, 8_000_000, 0)], index: true });
        }
    }
}
