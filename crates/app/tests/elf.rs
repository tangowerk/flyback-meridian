//! What the linker writes becomes the parts of an app, or there is a reason why not.

use flyback_package::{App, BASE, BLOCK, Parts, elf, write};

/// Flags, address, bytes in the file, bytes in memory.
type Piece = (u32, usize, usize, usize);
const GOOD: [Piece; 3] = [(5, BASE, 64, 64), (4, BASE + BLOCK, 9, 9), (6, BASE + 2 * BLOCK, 5, 100)];

fn program(entry: usize, pieces: &[Piece]) -> Vec<u8> {
    let mut file = b"\x7fELF\x02\x01\x01".to_vec();
    file.resize(16, 0);
    file.extend([2, 0, 183, 0, 1, 0, 0, 0]);
    file.extend((entry as u64).to_le_bytes());
    file.extend(64u64.to_le_bytes());
    file.resize(54, 0);
    file.extend([56, 0, pieces.len() as u8, 0]);
    file.resize(64, 0);
    let mut at = 64 + 56 * pieces.len();
    for (flags, address, len, all) in pieces {
        [1, *flags].iter().for_each(|n: &u32| file.extend(n.to_le_bytes()));
        [at, *address, *address, *len, *all, BLOCK].iter().for_each(|n| file.extend((*n as u64).to_le_bytes()));
        at += len;
    }
    for (i, (_, _, len, _)) in pieces.iter().enumerate() {
        file.extend(vec![i as u8 + 1; *len]);
    }
    file
}

const REST: Parts = Parts { name: "TEST", title: "Test", version: "1", build: 0, picture: &[], picture_size: (0, 0), licence: "", about: "", code: &[], constants: &[], data: &[], zeros: 0, entry: 0, makes_code: false, needs: 0, own: 0 };

#[test]
fn a_program_becomes_an_app() {
    let file = program(BASE + 8, &GOOD);
    let parts = elf::parts(&file, REST).unwrap();
    assert_eq!((parts.code, parts.constants, parts.data, parts.zeros, parts.entry), (&[1; 64][..], &[2; 9][..], &[3; 5][..], 95, 8));
    // Everything is where the program believes it to be.
    let app = write(&parts).unwrap();
    let plan = App::read(&app).unwrap().plan;
    assert_eq!((plan.code, plan.constants, BASE + plan.data), (1, 1, GOOD[2].1));

    // Without constants the data is in the second block.
    let file = program(BASE, &[GOOD[0], (6, BASE + BLOCK, 5, 5)]);
    assert_eq!(elf::parts(&file, REST).unwrap().data, [2; 5]);
}

#[test]
fn others_dont() {
    let [code, constants, data] = GOOD;
    let bad: [(usize, &[Piece]); 9] = [
        (BASE + 64, &GOOD), (BASE - 4, &GOOD), (BASE, &[(7, BASE, 64, 64)]), (BASE, &[code, data, constants]), (BASE, &[code, (4, BASE + 4096, 9, 9), data]),
        (BASE, &[code, constants, constants]), (BASE, &[(5, BASE, 64, 65)]), (BASE, &[(5, BASE, 64, 63)]), (BASE, &[]),
    ];
    for (entry, pieces) in bad {
        assert!(elf::parts(&program(entry, pieces), REST).is_err(), "{pieces:x?}");
    }
    let good = program(BASE, &GOOD);
    for n in 0..good.len() {
        assert!(elf::parts(&good[..n], REST).is_err(), "{n}");
    }
    for at in 0..64 + 56 * 3 {
        for value in [0, 1, 0x7F, 0xFF] {
            let mut file = good.clone();
            file[at] = value;
            let _ = elf::parts(&file, REST);
        }
    }
}
