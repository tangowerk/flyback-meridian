//! Whole ways: looking, pairing, playing, coming back.

mod chip;
mod house;

use chip::pad::{self, Pad, Trick, Way};
use house::{House, OURS};
use flyback_bluetooth::{Bond, Error, Kind, News, Use, Wish};

const PAD: [u8; 6] = [1, 2, 3, 4, 5, 6];

fn one(trick: Trick) -> Vec<Pad> {
    vec![Pad { address: PAD, calls: true, trick, ..Pad::default() }]
}

fn opened(news: News) -> u16 {
    let News::Opened { link, input, .. } = news else { panic!("not opened") };
    assert_eq!((input.name.as_bytes(), input.vendor, input.product), (pad::LE_NAME, 0x45E, 0xB13));
    assert!(input.description == pad::MAP && input.battery == Some(80));
    assert_eq!(input.reports, [(31, 1, Use::Input), (35, 3, Use::Output), (52, 0, Use::Battery)]);
    link
}

#[test]
fn pairs_plays_and_comes_back() {
    let mut h = House::with_pads(one(Trick::None));
    // Nobody is looked for as long as nobody is known.
    assert!(h.news(2000).is_none());
    assert!(!h.line.0.borrow().got.iter().any(|c| c.0 == 0x200C));
    assert!(matches!(h.pair(), News::Bonds));
    let link = opened(h.next());
    (0..100).for_each(|_| h.turn());
    {
        let desk = h.desk.borrow();
        assert_eq!((desk.found[0].kind, desk.found[0].name.as_bytes(), desk.found[0].strength), (Kind::Pad, pad::LE_NAME, -56));
        assert!(desk.bonds[0].key == pad::KEY && desk.bonds[0].name == pad::KEY_NAME);
        let chip = h.line.0.borrow();
        // It knows who we are, and has its rhythm.
        assert_eq!(chip.pads[0].ours, [0, 0x55, 0x44, 0x33, 0x22, 0x11, 2]);
        assert_eq!(chip.pads[0].granted, Some(0));
    }
    h.line.0.borrow_mut().press(0, &[1, 2, 3]);
    let News::Report { link: from, number: 1, data } = h.next() else { panic!() };
    assert_eq!((from, &data[..]), (link, &[1, 2, 3][..]));
    // Its battery was asked for, and it says when that changes.
    assert!(h.line.0.borrow().pads[0].written.contains(&(53, vec![1, 0])));
    h.line.0.borrow_mut().deliver(0, vec![(4, vec![0x1B, 52, 0, 79]), (4, vec![0x1B, 52, 0])]);
    assert!(matches!(h.next(), News::Battery { link: l, percent: 79 } if l == link));
    // Rumble goes the other way.
    h.desk.borrow_mut().messages.push((link, 35, vec![9; 8]));
    (0..20).for_each(|_| h.turn());
    assert_eq!(h.line.0.borrow().pads[0].written.last(), Some(&(35, vec![9; 8])));

    h.line.0.borrow_mut().lose(0);
    assert!(matches!(h.next(), News::Closed { link: l } if l == link));
    opened(h.next());
    // This time without pairing.
    assert!(h.line.0.borrow().got.iter().filter(|c| c.0 == 0x2019).count() == 2);

    h.desk.borrow_mut().wish = Some(Wish::Forget(0));
    assert!(matches!((h.next(), h.next()), (News::Bonds, News::Closed { .. })));
    assert!(h.news(50_000).is_none() && !h.line.0.borrow().pads[0].connected);
}

#[test]
fn silence_about_the_battery_costs_nobody_the_controller() {
    let mut h = House::with_pads(one(Trick::HidesBattery));
    assert!(matches!(h.pair(), News::Bonds));
    let News::Opened { input, link, .. } = h.next() else { panic!("not opened") };
    assert_eq!((input.battery, &input.reports[..]), (None, &[(31, 1, Use::Input), (35, 3, Use::Output)][..]));
    h.line.0.borrow_mut().press(0, &[1]);
    assert!(matches!(h.next(), News::Report { link: l, number: 1, .. } if l == link));
}

#[test]
fn four_play_at_once_and_nobody_waits() {
    let mut h = House::with_pads((0..5).map(|i| Pad { address: [i, 2, 3, 4, 5, 6], ..Pad::default() }).collect());
    for i in 0..4 {
        h.line.0.borrow_mut().pads[i].calls = true;
        assert!(matches!(h.pair(), News::Bonds));
        // While the next one is being asked about everything, the others play.
        for old in 0..i {
            h.line.0.borrow_mut().press(old, &[old as u8]);
        }
        let mut reports = 0;
        loop {
            match h.next() {
                News::Report { .. } => reports += 1,
                other => break assert_eq!((opened(other), reports), (0x40 + i as u16, i)),
            }
        }
    }
    // There is no place for a fifth.
    h.line.0.borrow_mut().pads[4].calls = true;
    h.desk.borrow_mut().wish = Some(Wish::Look(1));
    assert!(matches!(h.next(), News::Found) && h.news(20_000).is_none());
}

#[test]
fn what_goes_wrong_is_said_and_nothing_stays() {
    for (trick, why) in [
        (Trick::Lies, "it broke its promise"),
        (Trick::Refuses, "it says no"),
        (Trick::Stops, "it doesn't go on"),
        (Trick::Sulks, "it doesn't answer. Take the power from it for 10 seconds (battery out, cable off), hold its pairing button until the light blinks fast, and try again"),
    ] {
        let mut h = House::with_pads(one(trick));
        assert!(matches!(h.pair(), News::NotPaired(Error::Pairing(w)) if w == why), "{trick:?}");
        assert!(h.desk.borrow().bonds.is_empty() && !h.line.0.borrow().pads[0].connected);
    }
    let mut h = House::with_pads(one(Trick::IsEmpty));
    assert!(matches!((h.pair(), h.next()), (News::Bonds, News::NotPaired(Error::Pairing("it has no reports")))));
}

#[test]
fn a_device_that_has_forgotten_us_is_left_alone_for_a_while() {
    let mut h = House::with_pads(one(Trick::None));
    h.pair();
    opened(h.next());
    h.line.0.borrow_mut().pads[0].bonded = false;
    h.line.0.borrow_mut().lose(0);
    assert!(matches!(h.next(), News::Closed { .. }));
    assert!(h.news(100_000).is_none());
    let tries = h.line.0.borrow().got.iter().filter(|c| c.0 == 0x200D).count();
    assert!((2..=5).contains(&tries), "{tries} in 10 s");
    // The chip isn't started anew for that: a start has two resets.
    assert_eq!(h.line.0.borrow().got.iter().filter(|c| c.0 == 0x0C03).count(), 2);
}

/// With a bad radio link the first ones break after 70 ms. Each of them took 10 s: 5 until that was noticed, and 5 until the next one.
#[test]
fn links_that_break_at_once_are_made_again_at_once() {
    for (breaks, most_s) in [(1, 1), (8, 3), (14, 10)] {
        let mut h = House::with_pads(one(Trick::None));
        h.pair();
        opened(h.next());
        h.line.0.borrow_mut().pads[0].breaks = breaks;
        h.line.0.borrow_mut().lose(0);
        assert!(matches!(h.next(), News::Closed { .. }));
        let before = h.line.0.borrow().now;
        opened(h.next());
        let took = h.line.0.borrow().now - before;
        assert!(took < most_s * 1_000_000, "{breaks} links: {took} us");
        assert_eq!(h.line.0.borrow().pads[0].breaks, 0);
    }
}

#[test]
fn a_device_that_went_away_meanwhile() {
    let mut h = House::with_pads(one(Trick::None));
    h.desk.borrow_mut().wish = Some(Wish::Look(1));
    assert!(matches!(h.next(), News::Found));
    h.line.0.borrow_mut().pads[0].calls = false;
    h.desk.borrow_mut().wish = Some(Wish::Pair(0));
    assert!(matches!(h.next(), News::NotPaired(Error::Pairing(why)) if why.contains("another computer")));
}

#[test]
fn a_chip_that_falls_silent_is_started_again() {
    let mut h = House::with_pads(one(Trick::None));
    h.pair();
    opened(h.next());
    h.line.0.borrow_mut().deaf_to = Some(0x200B);
    h.line.0.borrow_mut().lose(0);
    assert!(matches!((h.next(), h.next()), (News::Closed { .. }, News::Failed(Error::Silent(0x200B)))));
    assert!(!h.line.0.borrow().is_on);
    h.line.0.borrow_mut().deaf_to = None;
    assert!(matches!(h.news(700_000), Some(News::Ready(_))));
    opened(h.next());
}

#[test]
fn nonsense_from_a_device_does_no_harm() {
    let mut x = 77u32;
    let mut random = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    let mut h = House::with_pads(one(Trick::None));
    h.pair();
    opened(h.next());
    for _ in 0..3000 {
        let len = random() as usize % 40;
        let mut message: Vec<u8> = (0..len).map(|_| random()).collect();
        // Our answers go to a pad that knows no such questions.
        if let Some(first) = message.first_mut()
            && *first == 0x12
        {
            *first = 0x1B;
        }
        let channel = [4, 4, 5, 6, 9][random() as usize % 5];
        if channel != 5 {
            h.line.0.borrow_mut().deliver(0, vec![(channel, message)]);
        }
        h.turn();
    }
    while h.desk.borrow_mut().take_news().is_some() {}
    h.line.0.borrow_mut().press(0, &[5]);
    while !matches!(h.next(), News::Report { data, .. } if data == [5]) {}
}

// The examples of the specification (2.2.3, 2.2.4, D.7), as Linux has them in net/bluetooth/smp.c: our made-up pad has to compute as real ones do.
#[test]
fn the_pad_computes_as_the_specification_does() {
    let r = [0xe0, 0x2e, 0x70, 0xc6, 0x4e, 0x27, 0x88, 0x63, 0x0e, 0x6f, 0xad, 0x56, 0x21, 0xd5, 0x83, 0x57];
    let promised = pad::promise([0; 16], (true, [0xa6, 0xa5, 0xa4, 0xa3, 0xa2, 0xa1]), (false, [0xb6, 0xb5, 0xb4, 0xb3, 0xb2, 0xb1]), &r, &[1, 1, 0, 0, 0x10, 7, 7], &[2, 3, 0, 0, 8, 0, 5]);
    assert_eq!(promised, [0x86, 0x3b, 0xf1, 0xbe, 0xc5, 0x4d, 0xa7, 0xd2, 0xea, 0x88, 0x89, 0x87, 0xef, 0x3f, 0x1e, 0x1e]);
    let both = [0, 0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa, 0x99, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11];
    assert_eq!(pad::encrypt([0; 16], both), [0x62, 0xa0, 0x6d, 0x79, 0xae, 0x16, 0x42, 0x5b, 0x9b, 0xf4, 0xb0, 0xe8, 0xf0, 0xe1, 0x1f, 0x9a]);
}

#[test]
fn knows_a_changing_address() {
    let mut h = House::with_pads(one(Trick::None));
    h.pair();
    opened(h.next());
    // From here on it calls under others. Only the first is one that its key explains.
    let hash = |identity, r: [u8; 3]| {
        let mut block = [0; 16];
        block[..3].copy_from_slice(&r);
        let h = pad::encrypt(identity, block);
        [h[0], h[1], h[2], r[0], r[1], r[2]]
    };
    let r = [0x94, 0x81, 0x70];
    assert_eq!(hash([0x9b, 0x7d, 0x39, 0x0a, 0xa6, 0x10, 0x10, 0x34, 0x05, 0xad, 0xc8, 0x57, 0xa3, 0x34, 0x02, 0xec], r), [0xaa, 0xfb, 0x0d, 0x94, 0x81, 0x70]);
    for (identity, comes) in [([4; 16], false), (pad::IDENTITY, true)] {
        let mut chip = h.line.0.borrow_mut();
        if chip.pads[0].connected {
            chip.lose(0);
        }
        chip.pads[0].other = Some(hash(identity, r));
        drop(chip);
        while let Some(news) = h.news(50_000) {
            if let News::Opened { .. } = news {
                assert!(comes);
                return;
            }
        }
    }
    panic!("it never came");
}

#[test]
fn a_bond_comes_back_from_its_line() {
    let mut h = House::with_pads(one(Trick::None));
    h.pair();
    opened(h.next());
    let bond = h.desk.borrow().bonds[0].clone();
    let line = bond.write();
    assert!(line.lines().count() == 1 && line.ends_with(&format!(" {}", bond.title)) && !bond.title.is_empty());
    assert!(Bond::read(&line) == Some(bond.clone()));
    // Whatever stands there.
    for end in 0..line.len() - bond.title.len() - 1 {
        assert!(Bond::read(&line[..end]).is_none(), "{end}");
    }
    assert!(Bond::read(&line.replace('0', "+")).is_none() && Bond::read(&line.replace('0', "ä")).is_none());
}

/// The log of an attempt says at each step what went and what came, but nothing that somebody could pretend to be one of both with.
#[test]
fn the_log_has_every_step_and_no_secrets() {
    let mut h = House::with_pads(one(Trick::None));
    h.pair();
    opened(h.next());
    let bond = h.desk.borrow().bonds[0].clone();
    let log = h.log.join("\n");
    println!("{log}");
    for step in ["heard: 1 controllers", "connected: 0x0", "to it: 6, 7 bytes: [01, ", "from it: 6, 7 bytes: [02, ", "to it: 6, 17 bytes: [04]", "command 2019", "event 08", "from it: 4, "] {
        assert!(log.contains(step), "{step}");
    }
    for secret in [&bond.key[..], &bond.name, &bond.identity, &bond.peer.address, &PAD, &OURS] {
        // Four bytes in a row, wherever they are cut off.
        assert!(secret.windows(4).all(|w| w == [0; 4] || !log.contains(format!("{w:02x?}").trim_matches(['[', ']']))), "{secret:02x?}");
    }
    // The log of the system keeps the last 32 KB.
    assert!(h.log.len() < 150 && log.len() < 12 << 10, "{} lines, {} bytes", h.log.len(), log.len());
}

fn keyboard(way: Way) -> House {
    House::with_pads(vec![Pad { address: PAD, calls: true, way, ..Pad::default() }])
}

fn code(news: News) -> u32 {
    let News::Code(Some(code)) = news else { panic!("no code") };
    code
}

/// As soon as it waits for that.
fn enter(h: &mut House, code: u32) {
    while h.line.0.borrow().pads[0].held.is_none() {
        h.turn();
    }
    h.line.0.borrow_mut().enter_on(0, code);
}

#[test]
fn a_keyboard_types_its_code() {
    for (way, is_old) in [(Way::Old, false), (Way::Newer, false), (Way::Newer, true)] {
        let mut h = keyboard(way);
        h.line.0.borrow_mut().is_old = is_old;
        let shown = code(h.pair());
        assert!(shown < 1_000_000);
        assert_eq!(h.desk.borrow().found[0].kind, Kind::Keyboard);
        // Whoever has a chip that can't compute with points goes the old way.
        if is_old {
            h.line.0.borrow_mut().pads[0].way = Way::Old;
            h.desk.borrow_mut().wish = Some(Wish::Look(0));
            while !matches!(h.next(), News::NotPaired(_)) {}
            let again = code(h.pair());
            enter(&mut h, again);
        } else {
            assert!(h.news(150_000).is_none(), "the person takes their time");
            enter(&mut h, shown);
        }
        assert!(matches!((h.next(), h.next()), (News::Code(None), News::Bonds)), "{way:?}");
        assert!(matches!(h.next(), News::Opened { types: true, is_new: true, .. }), "{way:?}");
        h.line.0.borrow_mut().press(0, &[0, 0, 4]);
        assert!(matches!(h.next(), News::Report { number: 1, data, .. } if data == [0, 0, 4]));
        let line = h.desk.borrow().bonds[0].write();
        assert!(line.starts_with('P') && Bond::read(&line).unwrap() == h.desk.borrow().bonds[0]);

        h.line.0.borrow_mut().lose(0);
        assert!(matches!(h.next(), News::Closed { .. }));
        assert!(matches!(h.next(), News::Opened { types: true, is_new: false, .. }), "{way:?} comes back");
    }
}

#[test]
fn a_keyboard_without_its_code() {
    for way in [Way::Old, Way::Newer] {
        let mut h = keyboard(way);
        let shown = code(h.pair());
        enter(&mut h, shown ^ 1);
        assert!(matches!((h.next(), h.next()), (News::Code(None), News::NotPaired(Error::Pairing("the code wasn't the right one")))), "{way:?}");
        code(h.pair());
        assert!(matches!(h.news(400_000), Some(News::Code(None))));
        assert!(matches!(h.next(), News::NotPaired(Error::Pairing("nobody typed the code"))));
        code(h.pair());
        h.desk.borrow_mut().wish = Some(Wish::Look(0));
        assert!(matches!((h.next(), h.next()), (News::Code(None), News::NotPaired(Error::Pairing("given up")))));
        assert!(h.desk.borrow().bonds.is_empty() && !h.line.0.borrow().pads[0].connected);
    }
    // One that wants none, one that lies in the end, and somebody who only sends back what we say.
    let mut h = keyboard(Way::WantsNoCode);
    assert!(matches!(h.pair(), News::NotPaired(Error::Pairing(why)) if why.contains("no code")));
    let mut h = keyboard(Way::Newer);
    h.line.0.borrow_mut().pads[0].trick = Trick::Lies;
    let shown = code(h.pair());
    enter(&mut h, shown);
    assert!(matches!((h.next(), h.next()), (News::Code(None), News::NotPaired(_))));
    let mut h = keyboard(Way::Newer);
    h.line.0.borrow_mut().pads[0].mirrors = true;
    code(h.pair());
    assert!(matches!((h.next(), h.next()), (News::Code(None), News::NotPaired(Error::Pairing("it sent no good key")))));
    assert!(h.desk.borrow().bonds.is_empty());
}

#[test]
fn a_mouse_needs_no_code_and_may_not_type() {
    let mut h = keyboard(Way::Mouse);
    assert!(matches!(h.pair(), News::Bonds));
    assert!(matches!(h.next(), News::Opened { types: false, .. }));
    assert!(h.desk.borrow().bonds[0].write().starts_with('p'));
}

#[test]
fn keys_that_come_early_are_not_lost() {
    let mut h = keyboard(Way::Newer);
    let shown = code(h.pair());
    enter(&mut h, shown);
    while !matches!(h.next(), News::Opened { .. }) {}
    h.line.0.borrow_mut().lose(0);
    assert!(matches!(h.next(), News::Closed { .. }));
    // It still knows that we want its reports, and doesn't wait until we have asked for everything.
    while !h.line.0.borrow().pads[0].encrypted || !h.line.0.borrow().pads[0].connected {
        h.turn();
    }
    (0..20).for_each(|_| h.turn());
    h.line.0.borrow_mut().pads[0].sends = true;
    for key in 4..8 {
        h.line.0.borrow_mut().press(0, &[0, 0, key]);
    }
    assert!(matches!(h.next(), News::Opened { .. }));
    for key in 4..8 {
        assert!(matches!(h.next(), News::Report { data, .. } if data == [0, 0, key]), "{key}");
    }
}
