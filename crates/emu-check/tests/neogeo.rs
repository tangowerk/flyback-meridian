//! The Neo Geo with a board and a cartridge of our own, which reach it in pieces as on the Pi: loading, picture, states, batteries, and what it
//! says if something is wrong.

use luneo_beam_emu::{Core, Emulator, Error, Game, Input, Pad, Progress, Roms, System, Told, Wish};

fn crc(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, b| (0..8).fold(sum ^ *b as u32, |sum, _| if sum & 1 != 0 { sum >> 1 ^ 0xEDB8_8320 } else { sum >> 1 }))
}

/// A .zip whose files aren't packed.
fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let mut both = Vec::new();
        [20u16, 0, 0, 0, 0].iter().for_each(|n| both.extend(n.to_le_bytes()));
        [crc(data), data.len() as u32, data.len() as u32, name.len() as u32].iter().for_each(|n| both.extend(n.to_le_bytes()));
        list.extend(*b"PK\x01\x02\x14\0");
        list.extend(&both);
        list.extend([0; 10]);
        list.extend((out.len() as u32).to_le_bytes());
        list.extend(name.as_bytes());
        out.extend(*b"PK\x03\x04");
        out.extend(both);
        out.extend(name.as_bytes());
        out.extend(data);
    }
    let (at, count) = (out.len() as u32, files.len() as u16);
    out.extend(&list);
    out.extend(*b"PK\x05\x06\0\0\0\0");
    [count, count].iter().for_each(|n| out.extend(n.to_le_bytes()));
    [list.len() as u32, at].iter().for_each(|n| out.extend(n.to_le_bytes()));
    out.extend([0; 2]);
    out
}

/// Words as the chips have them, the lower half first.
fn chip(words: &[u16], size: usize) -> Vec<u8> {
    let mut out: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    out.resize(size, 0);
    out
}

/// `move.w #value, at`.
fn set(at: u32, value: u16) -> [u16; 4] {
    [0x33FC, value, (at >> 16) as u16, at as u16]
}

fn board() -> Vec<u8> {
    // Stack, start; from there into the cartridge.
    let program = [&[0x0010, 0xF300, 0x00C0, 0x0010, 0, 0, 0, 0][..], &[0x4EF9, 0x0000, 0x0122]].concat();
    let mut letters = vec![0; 0x2_0000];
    letters[32..64].fill(0x11);
    // Sprites are only used at their full size.
    let mut rows = vec![0; 0x2_0000];
    (0..256).for_each(|i| rows[0xFF00 + i] = i as u8);
    zip(&[("sp-s2.sp1", chip(&program, 0x2_0000)), ("sfix.sfix", letters), ("000-lo.lo", rows)])
}

/// Shows a sprite and a letter on red, notes something with the battery, and counts.
fn cartridge(sprites: fn(usize) -> u8) -> Vec<u8> {
    let mut program = vec![0u16; 0x91];
    program[0x80..0x84].copy_from_slice(&[0x4E45, 0x4F2D, 0x4745, 0x4F00]);
    let vram = |at: u16, value: u16| [set(0x3C_0000, at), set(0x3C_0002, value)].concat();
    let writes = [
        // Colours: behind all, of the sprite, of the letter.
        set(0x40_1FFE, 0x4F00).to_vec(), set(0x40_003E, 0x7FFF).to_vec(), set(0x40_0002, 0x20F0).to_vec(),
        vram(0x40, 1), vram(0x41, 0x0100), vram(0x8001, 0x0FFF), vram(0x8401, 20 << 7), vram(0x8201, (512 - 26) << 7 | 1), vram(0x70A4, 1),
        // The battery's memory is locked at first.
        set(0x3A_001C, 0).to_vec(), set(0xD0_0010, 0x1234).to_vec(), set(0x3A_000C, 0).to_vec(), set(0xD0_0012, 0x5678).to_vec(),
    ];
    writes.iter().for_each(|w| program.extend(w));
    // Again and again: a sign of life, and one more.
    program.extend(set(0x30_0000, 0));
    program.extend([0x5279, 0x0010, 0x0000, 0x60F0]);
    let c = |chip: usize| (0..0x1000).map(|i| sprites(2 * i + chip)).collect::<Vec<u8>>();
    // JR to itself.
    zip(&[("999-p1.p1", chip(&program, 0x8_0000)), ("999-s1.s1", vec![0; 0x2_0000]), ("999-m1.m1", vec![0x18, 0xFE]), ("999-c1.c1", c(0)), ("999-c2.c2", c(1)), ("read.me", vec![1; 5])])
}

/// The first sprite is empty, the second one full.
fn plain(at: usize) -> u8 {
    if (128..256).contains(&at) { 0xFF } else { 0 }
}

fn start(changes: Option<&[u8]>) -> Emulator {
    start_as(changes, &[])
}

fn start_as(changes: Option<&[u8]>, options: &[usize]) -> Emulator {
    let known = |system| (system == System::NeoGeo).then_some(Core::NEOGEO);
    Emulator::load_known(known, System::NeoGeo, &Game { name: "a.zip", disks: &[], first: 0, options }, &Roms::default(), 48_000, changes).expect("it starts")
}

/// So many pictures; whatever it wants comes from these.
fn run(e: &mut Emulator, pictures: usize, board: Option<&[u8]>, game: &[u8]) {
    for _ in 0..pictures {
        e.run_frame(&Input::default(), &mut Vec::new());
        let Some(wish) = e.wants() else { continue };
        let read = |from: &[u8], at: u64, len: usize| Told::Read(from[from.len().min(at as usize)..from.len().min(at as usize + len)].to_vec());
        e.told(&match &wish {
            Wish::Names => Told::Names(vec![("other.zip".into(), 1), ("A.ZIP".into(), game.len() as u64)]),
            Wish::Read { file, from, len } if file == "/roms/neogeo/neogeo.zip" => board.map_or(Told::Failed("no such file".into()), |b| read(b, *from, *len)),
            Wish::Read { file, from, len } if file == "a.zip" => read(game, *from, *len),
            Wish::Read { .. } => Told::Failed("no such file".into()),
            Wish::Time => Told::Time { now: 1_000_000_000, zone: 0 },
            _ => panic!("{wish:?}"),
        });
    }
}

fn counter(e: &mut Emulator) -> u16 {
    word(e, 0x10_0000)
}

fn word(e: &mut Emulator, at: usize) -> u16 {
    let mut bytes = [0; 2];
    while e.inside().read("memory", at as u64, &mut bytes) != std::task::Poll::Ready(Ok(2)) {}
    u16::from_be_bytes(bytes)
}

fn dot(e: &Emulator, x: usize, y: usize) -> u32 {
    let mut line = [0; 320];
    e.line(y, &mut line);
    line[x]
}

#[test]
fn plays_from_pieces() {
    let (board, game) = (board(), cartridge(plain));
    let mut e = start(None);
    assert_eq!(*e.progress(), Progress::Starting);
    run(&mut e, 40, Some(&board), &game);
    assert_eq!(*e.progress(), Progress::Running);
    // Colours that are not dark have the lowest of their six bits set. Red, the sprite from 20 and 10 on, the letter in the sixth column of the fifth row, of which two aren't seen.
    assert_eq!([(19, 10), (20, 9), (20, 10), (35, 25), (36, 25), (40, 16), (47, 23), (48, 23)].map(|(x, y)| dot(&e, x, y)), [0xFF_0404, 0xFF_0404, 0xFF_FFFF, 0xFF_FFFF, 0xFF_0404, 0x04_FF04, 0x04_FF04, 0xFF_0404]);
    assert_eq!((word(&mut e, 0xD0_0010), word(&mut e, 0xD0_0012)), (0x1234, 0));

    // A state goes on in this one, and in one that has yet to load its game.
    let (state, then) = (e.save_state(), counter(&mut e));
    run(&mut e, 5, None, &game);
    let later = counter(&mut e);
    assert!(later > then + 1000, "{then} {later}");
    e.load_state(&state).unwrap();
    assert_eq!(counter(&mut e), then);
    let mut other = start(None);
    other.load_state(&state).unwrap();
    assert_eq!(other.save_state(), state);
    while *other.progress() == Progress::Starting {
        run(&mut other, 1, Some(&board), &game);
    }
    assert_eq!(*other.progress(), Progress::Running);
    assert_eq!(counter(&mut other), then);
    assert_eq!(e.load_state(b"LBN1 nonsense, and long enough"), Err(Error::State));

    // What the battery keeps comes back without a state, but not into another game.
    let changes = e.save_changes().expect("something was written");
    assert_eq!(e.save_changes(), None);
    assert_eq!(Emulator::changes_known(|_| Some(Core::NEOGEO), System::NeoGeo, &state), Some(&changes[..]));
    let quiet = cartridge(|_| 0);
    let mut other = start(Some(&changes));
    run(&mut other, 40, Some(&board), &quiet);
    assert_eq!(*other.progress(), Progress::Running);
}

/// The same input gives the same picture, sound and state, with every setting; going back to a mark, too.
#[test]
fn goes_the_same_way() {
    let (board, game) = (board(), cartridge(plain));
    let on = |e: &mut Emulator, sound: &mut Vec<[i16; 2]>| {
        for i in 0..20 {
            let mut input = Input::default();
            input.pads[0] = Pad(1 << (i % 12));
            e.run_frame(&input, sound);
        }
        ((0..224).map(|y| dot(e, 30, y)).collect::<Vec<_>>(), e.save_state())
    };
    for option in 0..System::NeoGeo.options()[0].values.len() {
        let [mut one, mut other] = [(); 2].map(|_| start_as(None, &[option]));
        [&mut one, &mut other].into_iter().for_each(|e| run(e, 40, Some(&board), &game));
        assert_eq!(*one.progress(), Progress::Running);
        let (mut sounds, mut mark) = ([Vec::new(), Vec::new()], Vec::new());
        one.mark(&mut mark);
        let first = on(&mut one, &mut sounds[0]);
        assert!(first == on(&mut other, &mut sounds[1]) && sounds[0] == sounds[1], "{option}");
        // 20 pictures at 59.185 Hz.
        assert!((16_200..16_240).contains(&sounds[0].len()), "{}", sounds[0].len());
        one.back_to(&mark).unwrap();
        assert!(first == on(&mut one, &mut Vec::new()), "{option}: another way from a mark");
    }
}

#[test]
fn says_what_is_wrong() {
    let (board, game) = (board(), cartridge(plain));
    let failed = |board: Option<&[u8]>, game: &[u8]| {
        let mut e = start(None);
        run(&mut e, 40, board, game);
        // It can be read, too.
        assert!((0..224).any(|y| (0..320).any(|x| dot(&e, x, y) != 0)));
        let Progress::Failed(why) = e.progress() else { panic!("{:?}", e.progress()) };
        why.clone()
    };
    assert!(failed(None, &game).contains("/roms/neogeo/neogeo.zip"));
    assert!(failed(Some(&zip(&[("sfix.sfix", vec![0; 9])])), &game).starts_with("sp-s2.sp1 is missing"));
    assert!(failed(Some(&board), &zip(&[("readme.txt", vec![0; 9])])).starts_with("Not a game for the Neo Geo"));
    assert!(failed(Some(&board), &cartridge(|i| (i.wrapping_mul(0x9E37_79B9) >> 13) as u8)).contains("encrypted"));
    assert!(failed(Some(&board), &game[..game.len() - 30]).contains(".zip"));
    // Without its own program there is only this.
    let why = Emulator::load(System::NeoGeo, "a.zip", &[], &Roms::default(), 48_000, None).err().expect("not built in");
    assert!(why.to_string().contains("/apps/neogeo.app"));
}
