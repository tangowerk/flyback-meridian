//! The whole flow against a made-up chip: a good one, a bad one, and a line that damages what it carries.
mod chip;

use chip::{Chip, Line, NAME, PASSWORD};
use flyback_wifi::{Desk, Fault, Files, Known, Lock, News, Wish, run};
use std::{cell::RefCell, future::Future, pin::Pin, rc::Rc, task::{Context, Waker}};

struct Host {
    chip: Rc<RefCell<Chip>>,
    desk: Rc<RefCell<Desk>>,
    flow: Pin<Box<dyn Future<Output = ()>>>,
    is_over: bool,
}

fn files() -> Files {
    let mut firmware: Vec<u8> = (0..150_001u32).map(|i| (i * 7 + i / 256) as u8).collect();
    firmware[..4].copy_from_slice(&0xB8F0_1234u32.to_le_bytes());
    Files { firmware, board: b"# made up\nboardtype=0x1\nmacaddr=02:00:00:00:00:07\n".to_vec(), countries: vec![9; 2676] }
}

fn known(password: &str) -> Known {
    Known { name: NAME.into(), password: password.into() }
}

impl Host {
    fn new(files: Files) -> Self {
        let (chip, desk) = (Chip::new(), Rc::new(RefCell::new(Desk::default())));
        Self { flow: run(Box::new(Line(chip.clone())), files, desk.clone()), chip, desk, is_over: false }
    }

    fn turn(&mut self) {
        self.chip.borrow_mut().now += 100;
        if !self.is_over {
            self.is_over = self.flow.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_ready();
        }
    }

    /// What it says in the next seconds.
    fn news(&mut self, seconds: u64) -> Vec<String> {
        let (mut said, end) = (vec![], self.chip.borrow().now + seconds * 1_000_000);
        while self.chip.borrow().now < end && !self.is_over {
            self.turn();
            let all: Vec<News> = std::iter::from_fn(|| self.desk.borrow_mut().take_news()).collect();
            for news in all {
                said.push(match news {
                    News::Ready(about) => format!("ready {:?} {} {}", about.mac, about.version, about.has_keys),
                    News::Failed(why) => format!("failed: {why}"),
                    News::Step("rests beside the cable") => "rests".into(),
                    News::Step(_) => continue,
                    News::Scanned => "scanned".into(),
                    News::Joined(name) => format!("in {name}"),
                    News::Left => "left".into(),
                    News::NotJoined(name, why) => format!("not in {name}: {why}"),
                });
            }
        }
        said
    }

    fn wish(&mut self, wish: Wish) -> Vec<String> {
        self.desk.borrow_mut().wish = Some(wish);
        self.news(20)
    }

    fn started() -> Self {
        let mut host = Self::new(files());
        assert_eq!(host.news(2), ["ready [2, 0, 0, 0, 0, 7] wl0: 7 true"]);
        host
    }
}

#[test]
fn starts_and_looks_around() {
    let mut host = Host::started();
    {
        let (chip, files) = (host.chip.borrow(), files());
        assert!(chip.power == [false, true] && chip.memory.starts_with(&files.firmware) && chip.countries == files.countries);
    }
    assert_eq!(host.wish(Wish::Scan), ["scanned"]);
    let found: Vec<_> = host.desk.borrow().found.iter().map(|f| (f.name.clone(), f.strength, f.lock)).collect();
    assert_eq!(found, [(NAME.into(), -50, Lock::Wpa2), ("Harbour".into(), -70, Lock::Open)]);
}

#[test]
fn goes_into_a_network_and_carries_frames() {
    let mut host = Host::started();
    host.desk.borrow_mut().send(vec![1; 60]);
    assert_eq!(host.desk.borrow().lost[1], 1, "in no network");
    assert_eq!(host.wish(Wish::Join(known(PASSWORD))), [format!("in {NAME}")]);
    host.desk.borrow_mut().send((0..100).collect());
    host.chip.borrow_mut().network(&[7; 80]);
    host.news(1);
    assert_eq!(host.chip.borrow().sent, [(0..100).collect::<Vec<u8>>()]);
    assert_eq!(host.desk.borrow_mut().take(), Some(vec![7; 80]));
    // More than there is room for, both ways.
    for _ in 0..200 {
        host.chip.borrow_mut().network(&[8; 80]);
        host.desk.borrow_mut().send(vec![3; 1514]);
    }
    host.news(1);
    assert!(host.desk.borrow().lost.iter().all(|l| *l > 100));
    assert_eq!(host.wish(Wish::Leave), ["left"]);
    assert!(!host.desk.borrow().is_up() && !host.desk.borrow().has_frames());
}

#[test]
fn says_why_it_stays_outside() {
    let mut host = Host::started();
    assert_eq!(host.wish(Wish::Join(known("another one"))), [format!("not in {NAME}: it doesn't let us in: is the password right?")]);
    assert_eq!(host.wish(Wish::Join(Known { name: "Elsewhere".into(), password: String::new() })), ["not in Elsewhere: it isn't here"]);
    assert_eq!(host.wish(Wish::Join(known("short"))), [format!("not in {NAME}: a password has 8 to 63 letters")]);
    // The chip hears nothing of a password that can't be one.
    assert_eq!(host.chip.borrow().asked.iter().filter(|a| *a == "268").count(), 1);
    host.chip.borrow_mut().lacks_keys = true;
    let mut host = Host::new(files());
    host.chip.borrow_mut().lacks_keys = true;
    assert_eq!(host.news(2), ["ready [2, 0, 0, 0, 0, 7] wl0: 7 false"]);
    assert_eq!(host.wish(Wish::Join(known(PASSWORD))), [format!("not in {NAME}: this firmware of the chip can't do WPA2 by itself")]);
}

#[test]
fn comes_back_by_itself() {
    let mut host = Host::started();
    host.desk.borrow_mut().known = vec![Known { name: "Not here".into(), password: String::new() }, known(PASSWORD)];
    assert_eq!(host.news(5), [format!("in {NAME}")]);
    // The access point is switched off for a moment.
    host.chip.borrow_mut().event(16, 0, 2, 0, &[]);
    assert_eq!(host.news(5), ["left".to_string(), format!("in {NAME}")]);
    // With a wrong password it doesn't try all the time.
    host.desk.borrow_mut().known = vec![known("another one")];
    host.chip.borrow_mut().event(6, 0, 2, 0, &[]);
    let said = host.news(300);
    assert!((4..10).contains(&said.iter().filter(|s| s.starts_with("not in")).count()), "{said:?}");
    // It never goes into an open one that calls itself like one with a password.
    host.desk.borrow_mut().known = vec![Known { name: "Harbour".into(), password: PASSWORD.into() }];
    assert_eq!(host.news(300), Vec::<String>::new());
}

/// One that doesn't let us in, because its password is another one now or somebody else took its name, doesn't keep us from the next one.
#[test]
fn tries_the_next_one_that_it_knows() {
    let mut host = Host::started();
    host.chip.borrow_mut().has_open = true;
    host.desk.borrow_mut().known = vec![known("another one"), Known { name: "Harbour".into(), password: String::new() }];
    let refused = format!("not in {NAME}: it doesn't let us in: is the password right?");
    assert_eq!(host.news(30), [refused.clone(), "in Harbour".into()]);
    // The first one is the first one again as soon as it was in one.
    host.chip.borrow_mut().event(16, 0, 2, 0, &[]);
    assert_eq!(host.news(30), ["left".into(), refused, "in Harbour".into()]);
}

/// Its firmware is dead without having said so, and the chip itself still answers. Without this it would be in its network for ever, and nothing would go through.
#[test]
fn notices_that_nothing_goes_out_any_more() {
    let mut host = Host::started();
    assert_eq!(host.wish(Wish::Join(known(PASSWORD))), [format!("in {NAME}")]);
    host.chip.borrow_mut().is_mute = true;
    let mut said = vec![];
    for _ in 0..600 {
        host.desk.borrow_mut().send(vec![3; 60]);
        said.extend(host.news(1));
    }
    assert_eq!(said, ["failed: the chip's firmware takes nothing any more"]);
    assert!(host.is_over && !host.desk.borrow().is_up());
}

/// The cable carries the network: nothing of Wi-Fi is on the air, where Bluetooth wants to be heard.
#[test]
fn rests_beside_the_cable() {
    let mut host = Host::new(files());
    (host.desk.borrow_mut().known, host.desk.borrow_mut().cable) = (vec![known(PASSWORD)], true);
    assert_eq!(host.news(120)[1..], ["rests"]);
    assert!(host.chip.borrow().is_down && !host.chip.borrow().asked.iter().any(|a| a == "escan" || a == "26"));
    // Pulled out: at once.
    host.desk.borrow_mut().cable = false;
    assert_eq!(host.news(1), [format!("in {NAME}")]);
    host.desk.borrow_mut().cable = true;
    assert_eq!(host.news(4), Vec::<String>::new(), "it may come and go");
    assert_eq!(host.news(120), ["left", "rests"]);
    assert!(host.chip.borrow().is_down && !host.desk.borrow().is_up());
}

#[test]
fn a_cable_that_comes_and_goes() {
    // At the start: its other end takes its time, and then starts over.
    let mut host = Host::new(files());
    host.desk.borrow_mut().known = vec![known(PASSWORD)];
    let mut said = host.news(2);
    for is_in in [true, false, true, false, true] {
        host.desk.borrow_mut().cable = is_in;
        said.extend(host.news(2));
    }
    said.extend(host.news(60));
    assert_eq!(said[1..], ["rests"]);
    // Later: once into the network, and back only when it stays.
    let mut said = vec![];
    for i in 0..31 {
        host.desk.borrow_mut().cable = i % 2 == 1;
        said.extend(host.news(2));
    }
    assert_eq!(said, [format!("in {NAME}")]);
    host.desk.borrow_mut().cable = true;
    assert_eq!(host.news(60), ["left", "rests"]);
}

/// What somebody wants by hand works beside the cable, too, and it rests again after that.
#[test]
fn by_hand_beside_the_cable() {
    let mut host = Host::started();
    host.desk.borrow_mut().cable = true;
    assert_eq!(host.news(20), ["rests"]);
    assert_eq!(host.wish(Wish::Scan), ["scanned", "rests"]);
    assert_eq!(host.desk.borrow().found.len(), 2);
    assert_eq!(host.wish(Wish::Join(known(PASSWORD))), [format!("in {NAME}"), "left".into(), "rests".into()]);
    let refused = format!("not in {NAME}: it doesn't let us in: is the password right?");
    host.desk.borrow_mut().known = vec![known("another one")];
    // Once, and no more tries by itself.
    assert_eq!(host.wish(Wish::Join(known("another one"))), [refused, "rests".into()]);
    assert_eq!(host.news(200), Vec::<String>::new());
    assert!(host.chip.borrow().is_down);
}

/// Without the cable it leaves the air when nothing is to do, but only if somebody else wants to be there.
#[test]
fn leaves_room_for_bluetooth() {
    let mut host = Host::started();
    assert_eq!(host.wish(Wish::Join(known(PASSWORD))), [format!("in {NAME}")]);
    assert_eq!(host.chip.borrow().saves, Some(0));
    host.desk.borrow_mut().shares = true;
    assert_eq!(host.news(1), Vec::<String>::new());
    assert_eq!(host.chip.borrow().saves, Some(2));
    // Also after a rest, in which it forgets that.
    host.desk.borrow_mut().cable = true;
    assert_eq!(host.news(20), ["left", "rests"]);
    (host.chip.borrow_mut().saves, host.desk.borrow_mut().cable) = (None, false);
    host.news(1);
    assert_eq!(host.chip.borrow().saves, Some(2));
    host.desk.borrow_mut().shares = false;
    host.news(1);
    assert_eq!(host.chip.borrow().saves, Some(0));
}

#[test]
fn a_chip_that_does_not_start() {
    let first = |change: &dyn Fn(&mut Chip)| {
        let mut host = Host::new(files());
        change(&mut host.chip.borrow_mut());
        let said = host.news(60);
        assert!(host.is_over && said.len() == 1, "{said:?}");
        said[0].clone()
    };
    assert_eq!(first(&|c| c.revision = 9), "failed: unknown chip 4345, revision 9");
    assert_eq!(first(&|c| c.is_deaf = true), "failed: the chip's firmware doesn't answer (263)");
    assert_eq!(first(&|c| c.has_halted = true), "failed: the chip's firmware has stopped");
    for (at, fault) in [(0, Fault::Silent), (3, Fault::Stuck), (40, Fault::Damaged), (200, Fault::Silent)] {
        let said = first(&|c| c.fails = (0..at).map(|_| None).chain([Some(fault)]).collect());
        assert!(said.contains("the chip doesn't answer") || said.contains("the line to the chip"), "{at}: {said}");
    }
    for (change, want) in [(&(|f: &mut Files| f.firmware.truncate(3)) as &dyn Fn(&mut Files), "the firmware"), (&|f| f.firmware = vec![1; 900_000], "the firmware"), (&|f| f.board.clear(), "the board's file"), (&|f| f.countries.clear(), "the countries' file")] {
        let mut files = files();
        change(&mut files);
        assert_eq!(Host::new(files).news(5), [format!("failed: {want} is damaged")]);
    }
}

/// Whatever comes from the chip or the air: it goes on or says that it can't, and keeps its limits.
#[test]
fn damaged_frames() {
    for seed in 1..100u32 {
        let mut host = Host::started();
        let mut random = seed.wrapping_mul(0x9E37_79B9);
        let mut next = move || {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            random as usize
        };
        host.chip.borrow_mut().spoils = Some(Box::new(move |frame| {
            for _ in 0..next() % 4 {
                let at = if next() % 2 == 0 { next() % 64 } else { next() % frame.len() };
                frame[at] = next() as u8;
            }
        }));
        host.desk.borrow_mut().known = vec![known(PASSWORD)];
        for _ in 0..3 {
            host.desk.borrow_mut().wish = Some(Wish::Scan);
            host.chip.borrow_mut().network(&[seed as u8; 200]);
            host.news(3);
            let mut desk = host.desk.borrow_mut();
            assert!(desk.found.len() <= 64);
            while let Some(frame) = desk.take() {
                assert!((14..=1514).contains(&frame.len()));
            }
        }
    }
}
