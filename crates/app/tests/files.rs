//! Files that are whole, damaged, cut off, and made by somebody who means it.

use flyback_package::{ABOUT, App, BLOCK, Behind, CONTRACT, Error, HEAD, Head, KNOWN, LEAST_HEAP, MADE, MOST, NEEDS_OWN, OWN_BLOCK, Parts, PICTURES, Plan, ROOM, SMALL, SMALL_ROOM, contract, write};

const PICTURE: [u8; 4 * 2 * 3] = [7; 24];

fn parts() -> Parts<'static> {
    Parts {
        name: "RINGLET", title: "Ringlet", version: "0.1.0", build: 1_767_000_000, picture: &PICTURE, picture_size: (4, 2), licence: "GPL-3.0-only\n", about: "", code: &[1; 400], constants: &[2; 300],
        data: &[3; 50], zeros: 1000, entry: 16, makes_code: false, needs: 0, own: 0,
    }
}

/// The sum fits again: only damage is found by it.
fn mend(file: &mut [u8]) {
    let step = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let part = |h: u64, data: &[u8]| {
        let (words, rest) = data.as_chunks::<8>();
        let h = words.iter().fold(step(h, data.len() as u64), |h, w| step(h, u64::from_le_bytes(*w)));
        rest.iter().fold(h, |h, b| step(h, *b as u64))
    };
    let sum = part(part(0, &file[..48]), &file[56..]);
    file[48..56].copy_from_slice(&sum.to_le_bytes());
}

/// What the loader relies on, whatever was in the file.
fn is_safe(app: &App) {
    let (p, plan) = (&app.parts, app.plan);
    assert!(p.code.len() <= plan.code * BLOCK && p.constants.len() <= plan.constants * BLOCK);
    assert_eq!(plan.data, (plan.code + plan.constants) * BLOCK);
    assert!(plan.data + p.data.len() + p.zeros <= plan.heap && plan.heap + LEAST_HEAP <= plan.made().start * BLOCK && plan.made().end * BLOCK == PICTURES && plan.heap.is_multiple_of(16));
    assert!(p.entry.is_multiple_of(4) && p.entry + 4 <= p.code.len());
    assert!((1..=8).contains(&p.name.len()) && p.name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()), "{:?}", p.name);
    assert!(!p.title.chars().chain(p.version.chars()).any(char::is_control));
    assert_eq!(p.picture.len(), p.picture_size.0 as usize * p.picture_size.1 as usize * 3);
    if p.needs & SMALL != 0 {
        assert!(plan.heap + LEAST_HEAP <= plan.small_end() && plan.small_end() + plan.made * BLOCK == SMALL_ROOM);
    }
}

#[test]
fn what_is_written_is_read() {
    let file = write(&parts()).unwrap();
    let app = App::read(&file).unwrap();
    assert_eq!(app.parts, parts());
    assert_eq!(app.plan, Plan { code: 1, constants: 1, data: 2 * BLOCK, heap: 2 * BLOCK + 1056, made: 0 });
    assert!(app.plan.made().is_empty());
    is_safe(&app);
    let bare = Parts { picture: &[], picture_size: (0, 0), licence: "", constants: &[], data: &[], zeros: 0, ..parts() };
    is_safe(&App::read(&write(&bare).unwrap()).unwrap());
}

#[test]
fn any_damage_is_found() {
    let file = write(&parts()).unwrap();
    for len in 0..file.len() {
        assert!(App::read(&file[..len]).is_err(), "cut off at {len}");
    }
    for at in 0..file.len() {
        for bit in 0..8 {
            let mut file = file.clone();
            file[at] ^= 1 << bit;
            assert!(App::read(&file).is_err(), "bit {bit} of byte {at}");
        }
    }
    let longer = [&file[..], &[0]].concat();
    assert_eq!(App::read(&longer), Err(Error::Damaged));
}

#[test]
fn numbers_of_somebody_who_means_it() {
    let good = write(&parts()).unwrap();
    let evil = [0, 1, 2, 3, 4, 15, 255, 256, 257, 399, 400, 401, 0xFFFF, 0x1_0000, 0x2_0004, 0x0100_0100, 0x07F0_0000, 0x0800_0000, 0x7FFF_FFFF, 0x8000_0000, u32::MAX - 15, u32::MAX];
    let mut let_through = 0;
    // Two fields of the head at a time, with a sum that fits.
    for a in (12..128).step_by(4).filter(|a| !(48..56).contains(a)) {
        for b in (12..128).step_by(4).filter(|b| !(48..56).contains(b)) {
            for x in evil {
                for y in evil {
                    let mut file = good.clone();
                    file[a..a + 4].copy_from_slice(&x.to_le_bytes());
                    file[b..b + 4].copy_from_slice(&y.to_le_bytes());
                    mend(&mut file);
                    if let Ok(app) = App::read(&file) {
                        is_safe(&app);
                        let_through += 1;
                    }
                }
            }
        }
    }
    assert!(let_through > 0, "the sum was never right");
}

#[test]
fn names_of_somebody_who_means_it() {
    let good = write(&parts()).unwrap();
    let with = |at: usize, bytes: &[u8]| {
        let mut file = good.clone();
        file[at..at + bytes.len()].copy_from_slice(bytes);
        mend(&mut file);
        App::read(&file).map(|app| is_safe(&app))
    };
    // Paths, small letters, nothing at all, something behind the end, no text.
    for name in [b"../../AB", b"A/B\0\0\0\0\0", b"ringlet\0", b"\0\0\0\0\0\0\0\0", b"AB\0CD\0\0\0", b"\xFF\xFE\0\0\0\0\0\0", b"A B\0\0\0\0\0"] {
        assert_eq!(with(128, name), Err(Error::Damaged), "{name:?}");
    }
    for title in [&b"\x1b[2J"[..], b"a\nb\0\0\0\0", b" a\0\0\0\0\0", b"\0"] {
        assert_eq!(with(136, title), Err(Error::Damaged), "{title:?}");
    }
    assert_eq!(with(128, b"EIGHT888"), Ok(()));
}

#[test]
fn another_contract_is_said_before_anything_else() {
    // Of a later one nothing but the first twelve bytes is known.
    let mut file = write(&parts()).unwrap()[..12].to_vec();
    file[8] = CONTRACT as u8 + 1;
    assert_eq!((contract(&file), App::read(&file)), (Some(CONTRACT + 1), Err(Error::Contract(CONTRACT + 1))));
    assert_eq!(App::read(&file).unwrap_err().to_string(), "the app needs a newer Flyback");
    file[8] = 0;
    assert_eq!(App::read(&file).unwrap_err().to_string(), "the app is too old for this Flyback");
    assert_eq!(App::read(b"PRG").unwrap_err().to_string(), "not an app");
}

/// What it needs is said before its sum, too: files with such a need may look different behind the head.
#[test]
fn what_this_beam_doesnt_have() {
    let needs = KNOWN | 1 << 31;
    assert_eq!(write(&Parts { needs, ..parts() }), Err(Error::Needs(1 << 31)));
    let mut file = write(&parts()).unwrap()[..HEAD].to_vec();
    file[44..48].copy_from_slice(&needs.to_le_bytes());
    assert_eq!((App::read(&file), Head::read(&file)), (Err(Error::Needs(1 << 31)), Err(Error::Needs(1 << 31))));
    assert_eq!(App::read(&file).unwrap_err().to_string(), "the app needs a newer Flyback");
    // Another contract comes first: there the same bits may say something else.
    file[8] = CONTRACT as u8 + 1;
    assert_eq!(App::read(&file), Err(Error::Contract(CONTRACT + 1)));
}

#[test]
fn data_of_its_own() {
    let own = [7; 1000];
    let program = write(&Parts { own: own.len() as u64, ..parts() }).unwrap();
    let head = Head::read(&program).unwrap();
    assert_eq!((head.size, head.own, head.whole()), (program.len(), 1000, head.own_at() + 1000));
    assert!(head.own_at().is_multiple_of(OWN_BLOCK as u64) && (0..OWN_BLOCK as u64).contains(&(head.own_at() - program.len() as u64)));
    let mut whole = program.clone();
    whole.resize(head.own_at() as usize, 0);
    whole.extend(own);
    // The program alone is enough to load it, and with the data it is the same.
    assert_eq!(App::read(&program), App::read(&whole));
    assert_eq!(App::read(&whole).unwrap().parts, Parts { own: 1000, needs: NEEDS_OWN, ..parts() });
    // Its data is its own business, the length isn't.
    *whole.last_mut().unwrap() ^= 1;
    assert!(App::read(&whole).is_ok());
    (program.len() + 1..whole.len()).chain([program.len() - 1]).for_each(|n| assert_eq!(App::read(&whole[..n]), Err(Error::Damaged), "cut off at {n}"));
    assert_eq!(App::read(&[&whole[..], &[0]].concat()), Err(Error::Damaged));
    if head.own_at() as usize > program.len() {
        whole[program.len()] = 1;
        assert_eq!(App::read(&whole), Err(Error::Damaged));
    }
    // More than any file has, and a length without the need or the other way round.
    for (own, needs) in [(u64::MAX, 1u32), (1 << 40 | 1, 1), (1000, 0), (0, 1)] {
        let mut file = program.clone();
        file[64..72].copy_from_slice(&own.to_le_bytes());
        file[44..48].copy_from_slice(&needs.to_le_bytes());
        mend(&mut file);
        assert_eq!((Head::read(&file), App::read(&file)), (Err(Error::Damaged), Err(Error::Damaged)), "{own} {needs}");
    }
}

#[test]
fn the_head_alone() {
    let file = write(&parts()).unwrap();
    let head = Head::read(&file[..HEAD]).unwrap();
    assert_eq!(head, Head { name: "RINGLET", title: "Ringlet", version: "0.1.0", build: 1_767_000_000, size: file.len(), own: 0, small: false, about: (192 + 4 * 2 * 3 + 13, 0) });
    assert_eq!(Head::read(&file), Ok(head));
    (0..HEAD).for_each(|n| assert!(Head::read(&file[..n]).is_err(), "cut off at {n}"));
    // Files from before the number have zeros there.
    let old = write(&Parts { build: 0, ..parts() }).unwrap();
    assert!(old[56..128].iter().all(|b| *b == 0) && Head::read(&old).unwrap().build == 0);
    // Any numbers at all: an error or a head, never a panic.
    for at in (12..HEAD).step_by(4) {
        for n in [0, 1, 0xFFFF, 0x7FFF_FFFF, u32::MAX] {
            let mut file = file[..HEAD].to_vec();
            file[at..at + 4].copy_from_slice(&n.to_le_bytes());
            let _ = Head::read(&file);
        }
    }
    let mut other = file[..HEAD].to_vec();
    other[8] = CONTRACT as u8 + 1;
    assert_eq!(Head::read(&other), Err(Error::Contract(CONTRACT + 1)));
}

#[test]
fn what_doesnt_fit() {
    assert_eq!(write(&Parts { zeros: ROOM, ..parts() }), Err(Error::TooLarge));
    let most = PICTURES - LEAST_HEAP - 2 * BLOCK - 64;
    assert!(write(&Parts { zeros: most, ..parts() }).is_ok());
    assert_eq!(write(&Parts { zeros: most + 64, ..parts() }), Err(Error::TooLarge));
    assert_eq!(write(&Parts { code: &vec![0; MOST], ..parts() }), Err(Error::TooLarge));
    for (entry, good) in [(0, true), (396, true), (400, false), (2, false), (usize::MAX, false)] {
        assert_eq!(write(&Parts { entry, ..parts() }).is_ok(), good, "{entry}");
    }
    assert!(Plan::new(usize::MAX, 1, 1, 1, false).is_none() && Plan::new(1, 1, usize::MAX, usize::MAX, true).is_none());
    for bad in [Parts { name: "TOOLONGNAME", ..parts() }, Parts { version: "0123456789abcdefg", ..parts() }, Parts { picture_size: (4, 3), ..parts() }, Parts { title: "", ..parts() }] {
        assert_eq!(write(&bad), Err(Error::Damaged));
    }
}

#[test]
fn memory_for_code_of_its_own() {
    let file = write(&Parts { makes_code: true, ..parts() }).unwrap();
    let app = App::read(&file).unwrap();
    is_safe(&app);
    assert!(app.parts.makes_code);
    assert_eq!(app.plan.made(), (PICTURES - MADE) / BLOCK..PICTURES / BLOCK);
    // That much less is left for the rest.
    let most = PICTURES - MADE - LEAST_HEAP - 2 * BLOCK - 64;
    assert!(write(&Parts { zeros: most, makes_code: true, ..parts() }).is_ok());
    assert_eq!(write(&Parts { zeros: most + 64, makes_code: true, ..parts() }), Err(Error::TooLarge));
    // Yes or no.
    for (at, byte) in [(40, 2), (41, 1)] {
        let mut file = file.clone();
        file[at] = byte;
        mend(&mut file);
        assert_eq!(App::read(&file), Err(Error::Damaged), "{at}");
    }
}

const SAID: &str = "name: ringlet\ntitle: Ringlet\nversion: 0.1.0\nauthor: Somebody\nlicence: MIT\nuses: internet\n";

/// What an app says about itself is in the file once more, and Flyback only takes it if both are the same.
#[test]
fn an_app_of_somebody_else() {
    let app = Parts { about: SAID, ..parts() };
    let file = write(&app).unwrap();
    assert_eq!(App::read(&file).unwrap().parts, Parts { needs: ABOUT, ..app });
    assert_eq!(Head::read(&file[..HEAD]).unwrap().size, file.len());
    let (chip, small) = (format!("{SAID}uses: chip"), format!("{SAID}memory: 32"));
    let other = [SAID.replace("ringlet", "player"), SAID.replace("Ringlet", "Other"), SAID.replace("0.1", "0.2"), SAID.replace("author", "x"), chip.replace("uses: internet\n", ""), small.clone(), "x".into(), "y: ".repeat(2000)];
    for about in &other {
        assert_eq!(write(&Parts { about, ..app }), Err(Error::Damaged), "{about}");
    }
    assert!(write(&Parts { about: &small, needs: SMALL, ..app }).is_ok());
    // One for a later Flyback, and one that lies about whether there is something.
    assert_eq!(write(&Parts { about: &SAID.replace("internet", "wings"), ..app }), Err(Error::Needs(ABOUT)));
    for file in [file, write(&parts()).unwrap()] {
        let mut file = file;
        file[44] ^= ABOUT as u8;
        mend(&mut file);
        assert_eq!(App::read(&file), Err(Error::Damaged));
    }
}

/// Each block of RAM is seen once, or a guest could reach another one's.
#[test]
fn a_small_room() {
    for makes_code in [false, true] {
        let app = Parts { needs: SMALL, makes_code, ..parts() };
        let file = write(&app).unwrap();
        assert!(Head::read(&file).unwrap().small);
        let plan = App::read(&file).unwrap().plan;
        let seen: Vec<_> = (0..512).filter_map(|i| plan.behind(i, true).map(|b| (i, b))).collect();
        let (room, pictures): (Vec<_>, Vec<_>) = seen.iter().partition(|(_, b)| matches!(b, Behind::Room(_)));
        assert_eq!(room.iter().map(|(_, b)| *b).collect::<Vec<_>>(), (0..SMALL_ROOM / BLOCK).map(Behind::Room).collect::<Vec<_>>());
        assert_eq!(pictures, [(PICTURES / BLOCK, Behind::Pictures(0)), (PICTURES / BLOCK + 1, Behind::Pictures(1))]);
        // Its heap goes on without a gap, and the code that it makes is where it is in a large one.
        assert!((0..plan.small_end() / BLOCK).all(|i| plan.behind(i, true) == Some(Behind::Room(i))));
        assert!(plan.made().all(|i| matches!(plan.behind(i, true), Some(Behind::Room(n)) if n >= plan.small_end() / BLOCK)));
        assert_eq!((0..512).filter_map(|i| plan.behind(i, false)).collect::<Vec<_>>(), (0..ROOM / BLOCK).map(Behind::Room).collect::<Vec<_>>());
        // It has to keep its word.
        let most = plan.small_end() - LEAST_HEAP - 2 * BLOCK - 64;
        assert!(write(&Parts { zeros: most, ..app }).is_ok());
        assert_eq!(write(&Parts { zeros: most + 64, ..app }), Err(Error::TooLarge));
        assert!(write(&Parts { zeros: most + 64, needs: 0, ..app }).is_ok());
    }
}
