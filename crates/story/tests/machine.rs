//! The instructions: two free test programs, and small stories for what those don't have.

mod common;
use common::{CODE, FREE, ROUTINE, Table, story, zork};
use luneo_beam_story::{Fault, Key, Machine, Memory, Player, Want, story_of};

#[test]
fn czech_finds_nothing() {
    for (name, file) in [("z3", &include_bytes!("czech.z3")[..]), ("z4", include_bytes!("czech.z4")), ("z5", include_bytes!("czech.z5")), ("z8", include_bytes!("czech.z8"))] {
        let table = Table::new(file.to_vec(), 80, 200);
        assert_eq!(table.over, Some(Want::Over(None)), "{name}");
        table.has("Failed: 0, Print tests: 19");
        table.has("Didn't crash: hooray!");
        // What it prints for a person to look at.
        table.has("print_paddr (A long string that Inform will put in high memory):\nA long string that Inform will put in high memory");
        table.has("Abbreviations (I love 'xyzzy' [two times]): I love 'xyzzy'  I love 'xyzzy'");
        table.has("print_num (0, 1, -1, 32767,-32768, -1): 0, 1, -1, 32767, -32768, -1");
    }
}

#[test]
fn praxix_finds_nothing() {
    let mut table = Table::new(include_bytes!("praxix.z5").to_vec(), 80, 200);
    let mut all = String::new();
    table.say("all");
    for _ in 0..20 {
        all += &table.text();
        if table.text().contains("All tests passed") {
            break;
        }
        table.key(Key::Enter);
    }
    assert!(all.contains("All tests passed.") && !all.contains("ERROR"), "{all}");
}

#[test]
fn time_runs_while_somebody_types() {
    // A buffer of 20, "ab" is there already; read with a routine every half second.
    let [high, low] = FREE.to_be_bytes();
    let code = [
        0xE2, 0x17, high, low, 0, 20, 0xE2, 0x17, high, low, 1, 2, 0xE2, 0x17, high, low, 2, b'a', 0xE2, 0x17, high, low, 3, b'b', // storeb
        0xE5, 0x7F, b'a', 0xE5, 0x7F, b'b', // print_char: what is there already stands on the screen
        0xE4, 0x14, high, low, 0, 5, ((ROUTINE / 4) >> 8) as u8, (ROUTINE / 4) as u8, 0x10, // read -> g0
        0xE6, 0xBF, 0x10, 0xBA, // print_num g0, quit
    ];
    // It counts, says so with a star, and the third time it has had enough.
    let routine = [0, 0x95, 0x11, 0xE5, 0x7F, b'*', 0x41, 0x11, 3, 0xC1, 0xB1];
    let mut table = Table::new(story(5, &code, &routine), 40, 24);
    table.has("ab");
    table.key(Key::Char('c'));
    assert_eq!(table.rows[0], "abc");
    let begun = table.now;
    while table.over.is_none() {
        table.turn();
        assert!(table.now < 3_000_000);
    }
    assert!((1_490_000..1_600_000).contains(&(table.now - begun)), "{}", table.now - begun);
    table.look();
    assert_eq!(table.rows[0], "***abc0");
    // Whoever is quicker types a line as always.
    let mut table = Table::new(story(5, &code, &routine), 40, 24);
    table.key(Key::Enter);
    assert_eq!(table.text(), "ab\n13");
}

#[test]
fn what_is_no_story_says_so() {
    let new = |file: Vec<u8>| Player::new(file, 80, 25, 1, 0).err();
    assert_eq!(new(Vec::new()), Some(Fault::NoStory));
    assert_eq!(new(vec![5; 63]), Some(Fault::NoStory));
    assert_eq!(new(b"PK\x03\x04".repeat(40)), Some(Fault::NoStory));
    assert_eq!(new(story(6, &[], &[])), Some(Fault::Version6));
    assert!(Fault::Version6.to_string().contains("only versions 1 to 5, 7 and 8"));
    assert_eq!(new(vec![3; (512 << 10) + 1]), Some(Fault::TooLarge));
    assert_eq!(story_of(&story(3, &[], &[])), Some(3));
    assert_eq!(story_of(&[0; 64]), None);
    assert_eq!(story_of(b"3"), None);
}

/// Runs this, and what becomes of it within a million instructions.
fn end_of(version: u8, code: &[u8], routine: &[u8]) -> Option<Fault> {
    let mut table = Table::new(story(version, code, routine), 40, 24);
    for _ in 0..200 {
        table.turn();
    }
    match table.over {
        Some(Want::Over(fault)) => fault,
        _ => None,
    }
}

#[test]
fn nothing_goes_beyond_its_bounds() {
    let at = CODE as u32;
    // Writing behind what can be changed, dividing by zero, an instruction that isn't one, an empty stack.
    assert_eq!(end_of(5, &[0xE2, 0x17, 0x04, 0x00, 0, 1], &[]), Some(Fault::ReadOnly(0x400)));
    assert_eq!(end_of(5, &[0x17, 1, 0, 0x10], &[]), Some(Fault::Divided(at)));
    assert_eq!(end_of(3, &[0xBE], &[]), Some(Fault::Instruction(0xBE, at)));
    assert_eq!(end_of(5, &[0xB8], &[]), Some(Fault::Stack(at)));
    // The first routine has no end to come back from.
    assert_eq!(end_of(5, &[0xB0], &[]), Some(Fault::Stack(at)));
    // Reading behind the file.
    assert_eq!(end_of(5, &[0xD0, 0x0F, 0xFF, 0xFF, 0x00, 0x00, 0x10], &[]), Some(Fault::Address(0xFFFF)));
    // Calls without end, and values.
    let [high, low] = ((ROUTINE / 4) as u16).to_be_bytes();
    assert!(matches!(end_of(5, &[0x8F, high, low], &[0, 0x8F, high, low]), Some(Fault::Stack(_))));
    let mut pushes = vec![0xE8, 0x7F, 1];
    // jump back to the beginning
    pushes.extend([0x8C, 0xFF, 0xFC]);
    assert!(matches!(end_of(5, &pushes, &[]), Some(Fault::Stack(_))));
}

#[test]
fn a_circle_costs_only_time() {
    let mut machine = Machine::new(story(5, &[0x8C, 0xFF, 0xFF], &[]), 80, 25, 1, true).unwrap();
    for _ in 0..100 {
        assert_eq!(machine.run(1000), luneo_beam_story::Stop::Fuel);
    }
}

#[test]
fn words_are_found_as_a_story_writes_them() {
    let memory = Memory::new(include_bytes!("czech.z5").to_vec()).unwrap();
    // German letters are there, and get small.
    for (big, small) in [('Ä', 'ä'), ('Ö', 'ö'), ('Ü', 'ü')] {
        let code = memory.code(big).unwrap() as u8;
        assert_eq!(memory.unicode(memory.small(code).into()), Some(small));
    }
    assert_eq!(memory.code('ß'), Some(161));
    assert_eq!(memory.unicode(223), Some('¿'));
    assert_eq!(memory.code('Ж'), None);
}

/// Numbers that are the same every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }
}

#[test]
fn damaged_stories_end_quietly() {
    let mut dice = Dice(1);
    let mut files = vec![include_bytes!("czech.z3").to_vec(), include_bytes!("czech.z5").to_vec(), include_bytes!("praxix.z5").to_vec()];
    files.extend((1..=3).filter_map(zork));
    let (rounds, mut faults) = (if cfg!(debug_assertions) { 150 } else { 6000 }, 0);
    let mut longest = std::time::Duration::ZERO;
    for round in 0..rounds {
        let mut file = files[round % files.len()].clone();
        for _ in 0..1 + dice.below(30) {
            // Mostly where tables are.
            let end = if dice.below(3) == 0 { file.len() } else { file.len().min(12 << 10) };
            let at = dice.below(end);
            file[at] = dice.below(256) as u8;
        }
        if dice.below(4) == 0 {
            file.truncate(dice.below(file.len()));
        }
        let Ok(mut player) = Player::new(file, 20 + dice.below(80), 5 + dice.below(40), round as u32, dice.below(4)) else { continue };
        for turn in 0..60 {
            let begun = std::time::Instant::now();
            let want = player.turn(turn * 50_000, 2000);
            longest = longest.max(begun.elapsed());
            match want {
                Some(Want::Over(fault)) => {
                    faults += fault.is_some() as usize;
                    break;
                }
                Some(Want::Store { name, .. }) => player.stored(&name, Ok(())),
                Some(Want::Fetch { .. }) => player.fetched(Err("no".into())),
                None => (),
            }
            if player.is_waiting() {
                let words = ["all", "open mailbox", "undo", "save", "restore", "ü$%", "restart", "y"];
                words[dice.below(words.len())].chars().for_each(|c| _ = player.key(Key::Char(c)));
                let key = [Key::Enter, Key::Escape, Key::Up, Key::PageUp, Key::F(1)][dice.below(5)];
                match player.key(key) {
                    Some(Want::Store { name, .. }) => player.stored(&name, Ok(())),
                    Some(Want::Fetch { .. }) => player.fetched(Err("no".into())),
                    _ => (),
                }
            }
            if dice.below(10) == 0 {
                player.resize(20 + dice.below(80), 5 + dice.below(40));
            }
            player.look();
            if let Some(state) = player.keep(dice.below(2) == 0) {
                player.go_on(&state);
            }
        }
    }
    println!("{faults} faults in {rounds}, longest turn {longest:?}");
    assert!(faults > rounds / 20, "only {faults} of {rounds} came to a bad end: is anything damaged?");
}
