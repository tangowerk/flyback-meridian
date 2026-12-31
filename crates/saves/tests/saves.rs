use luneo_beam_saves::*;

fn a_head(state: usize) -> Head {
    Head { game: 0x1234_5678_9ABC_DEF0, number: 7, time: 1_798_471_502, title: "Müllers Mühle".into(), state }
}

fn a_file(len: usize) -> (Vec<u8>, Vec<u8>) {
    let state: Vec<u8> = (0..len as u64).map(|i| (i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as u8 ^ (i * i / 7) as u8).collect();
    let picture: Vec<u32> = (0..384 * 272).map(|i| if i % 384 < 192 { 0xFF_0000 } else { 0x00_80FF }).collect();
    (pack(&a_head(len), &picture, 384, &state), state)
}

#[test]
fn a_state_comes_back() {
    for len in [0, 1, 511, 512, 100_000] {
        let (mut file, state) = a_file(len);
        assert_eq!(file.len(), a_head(len).blocks() * BLOCK);
        assert_eq!(head(&file[..BLOCK]), Some(a_head(len)));
        // What is left of a longer one doesn't count.
        file.extend([9; 1000]);
        assert_eq!(unpack(&file), Some((a_head(len), state.as_slice().into())));
        let small = thumb(&file[..HEAD * BLOCK]).unwrap();
        assert_eq!((small[0], small[95], small[96 * 67], small[96 * 68 - 1]), (0xFF_0000, 0x00_82FF, 0xFF_0000, 0x00_82FF));
    }
}

#[test]
fn what_packs_well_is_packed() {
    let state: Vec<u8> = (0..1 << 20).map(|i: u32| if i % 4096 < 600 { (i.wrapping_mul(0x9E37_79B1) >> 24) as u8 } else { 0 }).collect();
    let file = pack(&a_head(0), &[], 384, &state);
    assert!(file.len() < 300_000 && file.starts_with(b"LBSAVE2") && a_file(5000).0.starts_with(b"LBSAVE1"), "{}", file.len());
    let known = head(&file).unwrap();
    assert_eq!(known.blocks() * BLOCK, file.len());
    assert_eq!(unpack(&file), Some((known, state.into())));
    let mut bad = file.clone();
    bad[HEAD * BLOCK + 1000] ^= 1;
    assert!(unpack(&bad).is_none());
}

/// Written by the version before there were packed ones: 40 bytes of numbers, no title.
#[test]
fn files_from_before_are_read() {
    let mut old = a_file(5000).0;
    // It had zeros where the size of a packed one is now.
    assert_eq!(old[52..56], [0; 4]);
    old.truncate(HEAD * BLOCK + 5000);
    assert_eq!(unpack(&old).unwrap().1.len(), 5000);
}

#[test]
fn damage_is_found() {
    let (file, _) = a_file(5000);
    for at in [0, 20, 60, 300, 505] {
        let mut bad = file.clone();
        bad[at] ^= 4;
        assert!(head(&bad).is_none() && thumb(&bad).is_none() && unpack(&bad).is_none(), "{at}");
    }
    let mut bad = file.clone();
    bad[HEAD * BLOCK + 4999] ^= 1;
    assert!(unpack(&bad).is_none() && thumb(&bad).is_some());
    bad[BLOCK + 5] ^= 1;
    assert!(thumb(&bad).is_none() && head(&bad).is_some());
    for len in [0, 100, BLOCK, HEAD * BLOCK, file.len() - BLOCK] {
        assert!(unpack(&file[..len]).is_none());
    }
}

/// What the kernel does, which reads a large one over many turns.
fn is_whole(file: &[u8], piece: usize) -> bool {
    let mut check = Check::new(file).unwrap();
    file[HEAD * BLOCK..].chunks(piece).for_each(|p| check.add(p));
    check.is_whole()
}

#[test]
fn damage_is_found_in_pieces() {
    for file in [a_file(1).0, a_file(5000).0, a_file(70_000).0, pack(&a_head(0), &[], 384, &vec![7; 300_000])] {
        for piece in [BLOCK, 3 * BLOCK, 16 << 10, 1 << 20] {
            assert!(is_whole(&file, piece));
            let mut bad = file.clone();
            bad[HEAD * BLOCK] ^= 1;
            assert!(!is_whole(&bad, piece) && unpack(&bad).is_none());
        }
        assert!(file.len() == (HEAD + 1) * BLOCK || !is_whole(&file[..file.len() - BLOCK], BLOCK), "too short");
    }
}

#[test]
fn long_titles_are_cut_between_letters() {
    let long = Head { title: "ü".repeat(100), ..a_head(0) };
    assert_eq!(head(&pack(&Head { title: format!("x{}", long.title), ..long.clone() }, &[], 384, &[])).unwrap().title, format!("x{}", "ü".repeat(63)));
    assert_eq!(head(&pack(&long, &[], 384, &[])).unwrap().title, "ü".repeat(64));
}

#[test]
fn places_in_a_room() {
    let room = Room(vec![Run { start: 100, count: 3 }, Run { start: 50, count: 2 }]);
    assert_eq!([0, 2, 3, 4].map(|i| room.at(i).unwrap()), [(100, 3), (102, 1), (50, 2), (51, 1)].map(|(start, count)| Run { start, count }));
    assert_eq!(room.at(5), None);
}

#[test]
fn names() {
    assert_eq!(Slot::all().count(), 10);
    assert_eq!(Slot::Auto(1).file_name(0x0000_0001_0000_00F0), "000000F1.A1");
    assert_eq!(Slot::Own(8).file_name(0x12), "00000012.S8");
}

/// Of all kinds: nothing, zeros, noise, words that come again near and far.
fn kinds() -> Vec<Vec<u8>> {
    let mut seed = 1u64;
    let mut next = move || {
        seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        (seed >> 33) as usize
    };
    let noise: Vec<u8> = (0..70_000).map(|_| next() as u8).collect();
    let mut words = Vec::new();
    while words.len() < 300_000 {
        let from = next() % 60_000;
        match next() % 4 {
            0 => words.extend([0; 300]),
            1 => words.extend(&noise[from..from + next() % 700]),
            _ => words.extend(&noise[from % 50..][..next() % 40]),
        }
    }
    vec![vec![], vec![7], vec![0; 100_000], noise, words]
}

/// The kernel has little more memory than one large state takes.
#[test]
fn takes_no_more_memory_than_it_needs() {
    let noise = |n: usize| (0..n as u32).map(|i| (i.wrapping_mul(0x9E37_79B1) ^ i >> 3).wrapping_mul(0x85EB_CA6B).to_be_bytes()[0]).collect::<Vec<_>>();
    for state in [noise(5 << 20), [noise(3 << 20), vec![7; 3 << 20]].concat()] {
        let mut packer = Packer::new(&a_head(0), &[], 0, &state[..]);
        loop {
            let (before, most) = (packer.room(), packer.grows_to(1 << 20));
            let done = packer.step(1 << 20);
            assert!(packer.room() == before || packer.room() <= most, "{before} {most} {}", packer.room());
            if done {
                break;
            }
        }
        assert!(packer.room() < state.len() + (1 << 16));
        let file = packer.finish();
        assert!(file.capacity() < state.len() + (1 << 16));
        assert!(unpack(&file).unwrap().1 == state);
        assert!(matches!(unpacked_size(&file), 0) == (state.len() == 5 << 20));
    }
}

#[test]
fn packed_in_pieces() {
    let h = Head { game: 1, number: 2, time: 3, title: "Pieces".into(), state: 0 };
    for (kind, state) in kinds().into_iter().enumerate() {
        let whole = pack(&h, &[], 0, &state);
        // In one piece it is what LZ4 makes of it.
        if kind == 4 {
            let packed = lz4_flex::block::compress(&state);
            assert!(whole[HEAD * BLOCK..].starts_with(&packed) && head(&whole).unwrap().state == packed.len());
        }
        // A file that nobody has packed at all, or with pieces so short that nothing can come again in them, is one, too.
        for sizes in [&[1][..], &[13], &[4096], &[65_536], &[1 << 17], &[1, 5, 12, 13, 14, 100, 30_000], &[usize::MAX]] {
            let mut packer = Packer::new(&h, &[], 0, &state[..]);
            let mut turns = sizes.iter().cycle();
            while !packer.step(*turns.next().unwrap()) {}
            let file = packer.finish();
            let (back, inside) = unpack(&file).unwrap_or_else(|| panic!("{kind} {sizes:?}"));
            assert!(inside == state && back.title == "Pieces" && file.len().is_multiple_of(BLOCK), "{kind} {sizes:?}");
            // Nothing is found again across the border of a piece: large ones cost little.
            assert!(file.len() < whole.len() + whole.len() / 8 || sizes[0] < 1 << 17, "{kind} {sizes:?}: {} instead of {}", file.len(), whole.len());
        }
        let packer = Packer::new(&h, &[], 0, &state[..]);
        assert!(packer.finish() == whole, "{kind}");
    }
}
