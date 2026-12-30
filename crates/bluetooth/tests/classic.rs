//! Classic devices, on whole ways: pairing with a code, typing, coming back; and what a stranger tries.

mod chip;
mod house;

use chip::{pad::Pad, typist::{self, Quirk, Typist}};
use house::House;
use luneo_beam_bluetooth::{Bond, Error, Kind, News, Wish};

const ADDRESS: [u8; 6] = [0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6];
const KEYBOARD: [u8; 3] = [0x40, 0x25, 0];
const GAMEPAD: [u8; 3] = [0x08, 0x25, 0];
const CODE: u32 = 7_042;
/// The letter A goes down.
const A: [u8; 9] = [1, 0, 0, 4, 0, 0, 0, 0, 0];

fn keyboard(quirk: Quirk) -> Vec<Typist> {
    vec![Typist { address: ADDRESS, class: KEYBOARD, visible: true, quirk, ..Typist::default() }]
}

fn code(news: News) -> u32 {
    let News::Code(Some(code)) = news else { panic!("no code") };
    code
}

/// Behind the code.
fn end(h: &mut House) -> News {
    match h.next() {
        News::Code(None) => h.next(),
        news => news,
    }
}

fn opened(news: News) -> (u16, bool, bool) {
    let News::Opened { link, is_new, types, input, .. } = news else { panic!("not opened") };
    assert_eq!((input.vendor, input.product), (0xABC, 0xDEF));
    assert!(input.description == typist::MAP);
    (link, is_new, types)
}

/// One that is paired and in use.
fn home(quirk: Quirk) -> House {
    let mut h = House::new(vec![], keyboard(quirk));
    let shown = code(h.pair());
    h.line.0.borrow_mut().enter(0, shown);
    assert!(matches!(end(&mut h), News::Bonds));
    assert_eq!(opened(h.next()), (0x80, true, true));
    h
}

fn reports(h: &mut House) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| match h.news(2_000)? {
        News::Report { number: 0, data, .. } => Some(data),
        _ => panic!("not a report"),
    }).collect()
}

fn asked(h: &House, command: u16) -> usize {
    h.line.0.borrow().got.iter().filter(|c| c.0 == command).count()
}

#[test]
fn pairs_types_and_comes_back() {
    let mut h = House::new(vec![], keyboard(Quirk::None));
    // Nobody may call as long as nobody is known.
    assert!(h.news(2_000).is_none() && !h.line.0.borrow().hears);
    let shown = code(h.pair());
    assert_eq!(shown, CODE);
    {
        let desk = h.desk.borrow();
        assert_eq!((desk.found[0].kind, desk.found[0].name.as_bytes(), desk.found[0].strength), (Kind::Keyboard, typist::NAME, -60));
    }
    // The person takes their time.
    assert!(h.news(150_000).is_none());
    h.line.0.borrow_mut().enter(0, shown);
    assert!(matches!((h.next(), h.next()), (News::Code(None), News::Bonds)));
    let (link, is_new, types) = opened(h.next());
    assert!(is_new && types);
    h.line.0.borrow_mut().type_on(0, &A);
    let News::Report { link: from, number: 0, data } = h.next() else { panic!() };
    assert_eq!((from, &data[..]), (link, &A[..]));

    for _ in 0..3 {
        h.line.0.borrow_mut().lose_classic(0);
        assert!(matches!(h.next(), News::Closed { link: l } if l == link));
        (0..100).for_each(|_| h.turn());
        assert!(h.line.0.borrow().hears);
        h.line.0.borrow_mut().call_us(0);
        assert_eq!(opened(h.next()), (link, false, true));
        (0..100).for_each(|_| h.turn());
        let chip = h.line.0.borrow();
        assert!(chip.typists[0].is_open() && !chip.hears);
    }
    // It had to wait each time until the link was encrypted. And nothing was asked anew.
    assert_eq!((h.line.0.borrow().typists[0].waited, asked(&h, 0x0405), asked(&h, 0x0409)), (3, 1, 3));

    h.desk.borrow_mut().wish = Some(Wish::Forget(0));
    assert!(matches!((h.next(), h.next()), (News::Bonds, News::Closed { .. })));
    (0..100).for_each(|_| h.turn());
    assert!(!h.line.0.borrow().hears && !h.line.0.borrow().typists[0].connected);
}

#[test]
fn what_is_typed_while_it_comes_back_is_not_lost() {
    let mut h = home(Quirk::None);
    h.line.0.borrow_mut().lose_classic(0);
    assert!(matches!(h.next(), News::Closed { .. }));
    (0..100).for_each(|_| h.turn());
    h.line.0.borrow_mut().call_us(0);
    // As soon as its channel is there on its side.
    while h.line.0.borrow().typists[0].channels[2].0 == 0 {
        h.turn();
    }
    for key in 4..10 {
        h.line.0.borrow_mut().type_on(0, &[1, 0, 0, key]);
    }
    assert!(!opened(h.next()).1);
    assert_eq!(reports(&mut h), (4..10).map(|key| vec![1, 0, 0, key]).collect::<Vec<_>>());
}

#[test]
fn a_code_goes_wrong() {
    // Another one is typed.
    let mut h = House::new(vec![], keyboard(Quirk::None));
    code(h.pair());
    h.line.0.borrow_mut().enter(0, 1);
    assert!(matches!(end(&mut h), News::NotPaired(Error::Pairing("the code wasn't the right one"))));
    // Nobody types.
    code(h.pair());
    assert!(matches!(h.news(500_000), Some(News::Code(None))));
    assert!(matches!(h.next(), News::NotPaired(Error::Pairing("nobody typed the code"))));
    // Somebody thinks better of it.
    code(h.pair());
    h.desk.borrow_mut().wish = Some(Wish::Look(0));
    assert!(matches!(end(&mut h), News::NotPaired(Error::Pairing("given up"))));
    // It goes away.
    code(h.pair());
    h.line.0.borrow_mut().lose_classic(0);
    assert!(matches!(end(&mut h), News::NotPaired(Error::Pairing("nobody typed the code"))));
    assert!(h.desk.borrow().bonds.is_empty() && !h.line.0.borrow().typists[0].connected);
    // It isn't there any more.
    h.desk.borrow_mut().wish = Some(Wish::Look(1));
    while !matches!(h.next(), News::Found) {}
    h.line.0.borrow_mut().typists[0].visible = false;
    h.desk.borrow_mut().wish = Some(Wish::Pair(0));
    assert!(matches!(h.next(), News::NotPaired(Error::Pairing(why)) if why.starts_with("it doesn't answer")));
}

#[test]
fn keys_only_count_from_the_one_in_hand() {
    // It calls itself a keyboard and wants no code.
    let mut h = House::new(vec![], keyboard(Quirk::WantsNoCode));
    assert!(matches!(h.pair(), News::NotPaired(Error::Pairing(why)) if why.contains("no code")));
    // Somebody between the two talks them into a short key.
    let mut h = House::new(vec![], keyboard(Quirk::ShortKey));
    let shown = code(h.pair());
    h.line.0.borrow_mut().enter(0, shown);
    assert!(matches!(end(&mut h), News::NotPaired(Error::Pairing("it wants a short key"))));
    assert!(h.desk.borrow().bonds.is_empty() && !h.line.0.borrow().typists[0].connected);

    // A controller needs none, but whatever it says of itself, it may not type. The key that is the same everywhere is none.
    let pad = |quirk| vec![Typist { address: ADDRESS, class: GAMEPAD, visible: true, quirk, ..Typist::default() }];
    let mut h = House::new(vec![], pad(Quirk::None));
    assert!(matches!(h.pair(), News::Bonds));
    assert_eq!(opened(h.next()), (0x80, true, false));
    let line = h.desk.borrow().bonds[0].write();
    assert!(line.starts_with('c') && !Bond::read(&line).unwrap().with_code);
    let mut h = House::new(vec![], pad(Quirk::PublicKey));
    assert!(matches!(h.pair(), News::NotPaired(_)));
}

#[test]
fn an_old_keyboard_and_one_that_says_little() {
    let mut h = House::new(vec![], keyboard(Quirk::Old));
    let shown = code(h.pair());
    assert!(shown < 1_000_000);
    // First the chip has to hear it.
    (0..100).for_each(|_| h.turn());
    h.line.0.borrow_mut().enter(0, shown);
    assert!(matches!(end(&mut h), News::Bonds));
    assert!(opened(h.next()).2);

    let mut h = House::new(vec![], keyboard(Quirk::Mute));
    let shown = code(h.pair());
    h.line.0.borrow_mut().enter(0, shown);
    assert!(matches!(end(&mut h), News::Bonds));
    let News::Opened { input, .. } = h.next() else { panic!() };
    // Its simple reports, which it is told to use each time.
    assert!(!input.description.is_empty() && input.description != typist::MAP);
    h.line.0.borrow_mut().lose_classic(0);
    assert!(matches!(h.next(), News::Closed { .. }));
    (0..100).for_each(|_| h.turn());
    h.line.0.borrow_mut().call_us(0);
    assert!(matches!(h.next(), News::Opened { .. }));
    assert_eq!(h.line.0.borrow().typists[0].told, [[0x70], [0x70]]);
}

#[test]
fn others_ways_of_coming_back() {
    for quirk in [Quirk::Waits, Quirk::Collides] {
        let mut h = home(quirk);
        h.line.0.borrow_mut().lose_classic(0);
        assert!(matches!(h.next(), News::Closed { .. }));
        (0..100).for_each(|_| h.turn());
        h.line.0.borrow_mut().call_us(0);
        assert!(!opened(h.next()).1, "{quirk:?}");
    }
}

#[test]
fn strangers_stay_outside() {
    let mut typists = keyboard(Quirk::None);
    typists.push(Typist { address: [9; 6], class: KEYBOARD, ..Typist::default() });
    let mut h = House::new(vec![], typists);
    let shown = code(h.pair());
    // Another one calls while somebody types the code, and asks the chip for this and that.
    h.line.0.borrow_mut().hears = true;
    h.line.0.borrow_mut().call_us(1);
    for ask in [0x16, 0x17, 0x31, 0x33, 0x34] {
        h.line.0.borrow_mut().say(&[4, ask, 10, 9, 9, 9, 9, 9, 9, 1, 2, 3, 4]);
    }
    assert!(h.news(3_000).is_none());
    for no in [0x040E, 0x040C, 0x0434, 0x042D, 0x042F] {
        assert!(h.line.0.borrow().got.iter().any(|c| c.0 == no && c.1[..6] == [9; 6]), "{no:x}");
    }
    // Neither the code nor a key of somebody else is believed.
    h.line.0.borrow_mut().say(&[4, 0x3B, 10, 9, 9, 9, 9, 9, 9, 1, 2, 3, 0]);
    h.line.0.borrow_mut().say(&[&[4, 0x18, 23][..], &[9; 22], &[5]].concat());
    assert!(h.news(1_000).is_none());
    h.line.0.borrow_mut().enter(0, shown);
    assert!(matches!(end(&mut h), News::Bonds));
    opened(h.next());
    assert!(h.desk.borrow().bonds[0].key == typist::KEY);
    assert!(h.line.0.borrow().got.iter().all(|c| c.0 != 0x0409) && !h.line.0.borrow().typists[1].connected);

    // Somebody with the address of the keyboard, but without its key.
    h.line.0.borrow_mut().lose_classic(0);
    assert!(matches!(h.next(), News::Closed { .. }));
    h.line.0.borrow_mut().typists[0].bonded = false;
    (0..100).for_each(|_| h.turn());
    for _ in 0..5 {
        h.line.0.borrow_mut().call_us(0);
        assert!(h.news(5_000).is_none() && !h.line.0.borrow().typists[0].connected);
    }
    // Once in five seconds it may try.
    assert_eq!(asked(&h, 0x0409), 1);
    // The key of the real one is still there.
    assert!(h.desk.borrow().bonds[0].key == typist::KEY);
}

#[test]
fn without_encryption_nothing_counts() {
    let mut h = home(Quirk::None);
    h.line.0.borrow_mut().say(&[4, 8, 4, 0, 0x80, 0, 0]);
    h.line.0.borrow_mut().type_on(0, &A);
    assert!(matches!(h.next(), News::Closed { .. }));
    assert!(h.news(1_000).is_none() && !h.line.0.borrow().typists[0].connected);
}

/// Answers that nobody takes don't pile up, and the others go on.
#[test]
fn one_that_only_asks() {
    let mut typists = keyboard(Quirk::None);
    typists.push(Typist { address: [9; 6], class: GAMEPAD, visible: true, ..Typist::default() });
    let mut h = House::new(vec![], typists);
    let shown = code(h.pair());
    h.line.0.borrow_mut().enter(0, shown);
    assert!(matches!(end(&mut h), News::Bonds));
    opened(h.next());
    h.line.0.borrow_mut().typists[0].silent = true;
    let before = h.line.0.borrow().got.len();
    for _ in 0..3_000 {
        h.line.0.borrow_mut().deliver_classic(0, vec![(1, vec![8, 3, 0, 0])]);
        h.turn();
    }
    while !h.line.0.borrow().is_heard() {
        h.turn();
    }
    h.line.0.borrow_mut().type_on(0, &A);
    assert!(matches!(h.next(), News::Report { data, .. } if data == A));
    assert!(h.line.0.borrow().got.len() < before + 100);
}

#[test]
fn it_says_goodbye() {
    // By closing its channel, and by "unplugging" itself.
    for goodbye in [(1, vec![6, 9, 4, 0, 0, 0, 0x72, 0]), (0, vec![0x15])] {
        let mut h = home(Quirk::None);
        let (mut channel, mut message) = goodbye;
        {
            let chip = h.line.0.borrow();
            let channels = &chip.typists[0].channels;
            if channel == 1 { message[4..6].copy_from_slice(&channels[2].0.to_le_bytes()) } else { channel = channels[1].0 }
        }
        h.line.0.borrow_mut().deliver_classic(0, vec![(channel, message)]);
        assert!(matches!(h.next(), News::Closed { .. }), "{channel}");
        (0..100).for_each(|_| h.turn());
        assert!(h.line.0.borrow().hears);
    }
}

#[test]
fn a_controller_and_a_keyboard_together() {
    let pad = Pad { address: [1, 2, 3, 4, 5, 6], calls: true, ..Pad::default() };
    let mut h = House::new(vec![pad], vec![]);
    assert!(matches!(h.pair(), News::Bonds));
    assert!(matches!(h.next(), News::Opened { link: 0x40, types: false, .. }));
    h.line.0.borrow_mut().typists = keyboard(Quirk::None);
    let shown = code(h.pair());
    // The pad plays on while the code is typed, and rumbles.
    h.line.0.borrow_mut().press(0, &[1]);
    assert!(matches!(h.next(), News::Report { link: 0x40, .. }));
    h.desk.borrow_mut().messages.push((0x40, 35, vec![9; 8]));
    (0..100).for_each(|_| h.turn());
    assert_eq!(h.line.0.borrow().pads[0].written.last(), Some(&(35, vec![9; 8])));
    h.line.0.borrow_mut().enter(0, shown);
    assert!(matches!(end(&mut h), News::Bonds));
    assert_eq!(opened(h.next()).0, 0x80);
    for _ in 0..50 {
        h.line.0.borrow_mut().press(0, &[2]);
        h.line.0.borrow_mut().type_on(0, &A);
        let both = [h.next(), h.next()].map(|n| if let News::Report { link, .. } = n { link } else { 0 });
        assert_eq!(both, [0x40, 0x80]);
    }
    // Both go and come back.
    h.line.0.borrow_mut().lose(0);
    h.line.0.borrow_mut().lose_classic(0);
    assert!(matches!((h.next(), h.next()), (News::Closed { .. }, News::Closed { .. })));
    (0..20).for_each(|_| h.turn());
    h.line.0.borrow_mut().call_us(0);
    assert!(matches!((h.next(), h.next()), (News::Opened { .. }, News::Opened { .. })));
}

#[test]
fn a_bond_comes_back_from_its_line() {
    let h = home(Quirk::None);
    let bond = h.desk.borrow().bonds[0].clone();
    let line = bond.write();
    assert!(line.starts_with('C') && line.lines().count() == 1 && line.split(' ').count() == 4 + bond.title.split(' ').count());
    assert!(Bond::read(&line) == Some(bond.clone()) && bond.with_code && bond.key == typist::KEY);
    for end in 0..line.len() - bond.title.len() - 1 {
        assert!(Bond::read(&line[..end]).is_none(), "{end}");
    }
    assert!(Bond::read(&line.replace("0abc", "0ab")).is_none() && Bond::read(&line.replacen('C', "x", 1)).is_none() && Bond::read("").is_none() && Bond::read("ä").is_none());
}

#[test]
fn nonsense_does_no_harm() {
    let mut x = 77u32;
    let mut random = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    let mut h = home(Quirk::None);
    let mut goodbyes = 0;
    for _ in 0..5_000 {
        let len = random() as usize % 40;
        let message: Vec<u8> = (0..len).map(|_| random()).collect();
        if random() % 4 == 0 {
            // Events with the right name and nonsense in them; not those that say that the chip is broken, or that the link is gone.
            let code = [1, 2, 3, 4, 6, 0x16, 0x17, 0x18, 0x22, 0x2F, 0x31, 0x33, 0x34, 0x3B, 0x3E][random() as usize % 15];
            h.line.0.borrow_mut().say(&[&[4, code, len as u8][..], &message].concat());
        } else {
            let channels = h.line.0.borrow().typists[0].channels;
            let channel = [channels[1].0, channels[2].0, 9, 0x40][random() as usize % 4];
            // Answers to signals would have to make sense to the made-up one, too: those are tested in channels.rs.
            h.line.0.borrow_mut().deliver_classic(0, vec![(channel, message)]);
        }
        h.turn();
        while !h.line.0.borrow().is_heard() {
            h.turn();
        }
        (0..10).for_each(|_| h.turn());
        while h.desk.borrow_mut().take_news().is_some() {}
        if !h.line.0.borrow().typists[0].connected {
            // It was taken at its word.
            goodbyes += 1;
            (0..100).for_each(|_| h.turn());
            h.line.0.borrow_mut().call_us(0);
            while !matches!(h.next(), News::Opened { .. }) {}
        }
    }
    assert!((1..20).contains(&goodbyes), "{goodbyes}");
    h.line.0.borrow_mut().type_on(0, &A);
    assert!(matches!(h.next(), News::Report { data, .. } if data == A));
    assert_eq!(h.desk.borrow().bonds.len(), 1);
}

/// Neither who it is, nor its key, nor the code, nor what is typed.
#[test]
fn the_log_has_every_step_and_no_secrets() {
    let mut h = home(Quirk::None);
    h.line.0.borrow_mut().type_on(0, &[1, 0, 0, 0x1C, 0x12, 0x18, 0, 0, 0]);
    h.next();
    let log = h.log.join("\n");
    println!("{log}");
    for step in ["connected: 0x0", "a key of the kind 5", "to it: 1, 8 bytes: [02, ", "from it: 1, 12 bytes: [03, ", "of the maker 0abc:0def, describes itself with ", "command 0411", "event 06", "event 08", "from it: 66, 10 bytes: [a1]"] {
        assert!(log.contains(step), "{step}");
    }
    let code = CODE.to_le_bytes();
    for secret in [&typist::KEY[..], &ADDRESS, typist::NAME, &[0x1C, 0x12, 0x18], &code[..2], b"7042"] {
        let most = secret.len().min(4);
        assert!(secret.windows(most).all(|w| !log.contains(format!("{w:02x?}").trim_matches(['[', ']']))), "{secret:02x?}");
    }
    assert!(!log.contains("7042") && !log.contains("Made-up"));
    assert!(h.log.len() < 150 && log.len() < 12 << 10, "{} lines, {} bytes", h.log.len(), log.len());
}
