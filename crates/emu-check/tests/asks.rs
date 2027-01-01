//! What a guest is asked goes to it as bytes: all of it arrives, and a guest from a file, which nobody has checked, is asked nothing else than one
//! that is built in.

use luneo_beam_emu::answer::{Answer, Bytes, Report};
use luneo_beam_emu::ask::{Ask, CanGoBack, Look, Ran, Run, Start};
use luneo_beam_emu::desk::{Desk, Host};
use luneo_beam_emu::{Alone, Crew, Field, Input, Keys, Mouse, Pad, Roms, System, Told, all};
use luneo_beam_emu_check::{LAG, NES_LAG, amiga, roms};
use luneo_beam_home::{Calling, Entry, Fault};
use std::cell::{Cell, RefCell};
use std::task::Poll;

fn put(ask: &Ask) -> Vec<u8> {
    let mut out = Vec::new();
    ask.put(&mut out);
    out
}

fn start<'a>(system: System, state: Option<&'a [u8]>) -> Start<'a> {
    Start { system, name: "", disks: vec![], first: 0, options: vec![], roms: vec![], state, changes: None, words: "" }
}

fn tolds() -> Vec<Option<Told>> {
    let mut all: Vec<_> = [
        Told::Names(vec![("Größe.adf".into(), 7), ("b".into(), u64::MAX)]), Told::Names(vec![]), Told::Read(vec![1; 70_000]), Told::Written,
        Told::Journal { size: 512, whose: u64::MAX, seed: 3, note: "Grüße".into() }, Told::Time { now: 1 << 40, zone: -3600 }, Told::Notes("x".repeat(16 << 10)), Told::Call(9), Told::Noise([7; luneo_beam_emu::NOISE]),
        Told::Said(100), Told::HungUp, Told::Failed("why".into()), Told::Words("ä".repeat(1000)), Told::Given { path: "/games/c64/ä.d64".into(), started: true }, Told::Colours { back: 1, text: 2, dim: 3, link: 4, accent: 0xFF_FFFF }, Told::Knows(vec!["d64".into(), "zip".into()]), Told::Knows(vec!["ninechars".into(); 100]),
    ].map(Some).into();
    all.extend([Calling::Asks, Calling::Opening, Calling::Open, Calling::Ended, Calling::Failed("no".into())].map(|how| Some(Told::Taken(vec![2; 30], how))));
    all.push(None);
    all
}

fn asks() -> Vec<Ask<'static>> {
    let mut keys = Keys::default();
    [0, 4, 0x2C, 0xE1, 255].iter().for_each(|k| keys.set(*k, true));
    let input = Input { pads: [Pad::UP | Pad::FIRE, Pad::SELECT], keys, mouse: Mouse { x: -7, y: i16::MIN, wheel: -2, left: true, right: false, middle: true }, sticks: [[-128, 127], [3, 0]] };
    let rom = &System::C64.roms()[1];
    let full = Start {
        system: System::C64, name: "Größe.d64", disks: vec![&[1; 500], &[], &[2; 3]], first: 2, options: vec![1, 0], roms: vec![(rom, &[5; 0x2000])], state: Some(&[6; 9]), changes: Some(&[]), words: "ä you",
    };
    let mut all = vec![
        Ask::Load(full), Ask::Load(start(System::Ringlet, None)), Ask::Keep(1, false), Ask::Keep(0, true), Ask::Restore(&[3; 5]), Ask::State, Ask::Insert { drive: 1, disk: Some(4) }, Ask::Insert { drive: 0, disk: None },
        Ask::Changes { system: System::Amiga, state: &[4; 6] }, Ask::Look(Look::List("")), Ask::Look(Look::Entry("a/ö")), Ask::Look(Look::Read { path: "memory", from: 1 << 33, len: 16 << 10 }),
        Ask::Look(Look::Write { path: "memory", from: 5, data: &[1, 2] }), Ask::Look(Look::Remove("disk/a")), Ask::Look(Look::Rename { from: "disk/a", to: "disk/b" }), Ask::Look(Look::Room("disk")),
    ];
    all.extend(tolds().into_iter().flat_map(|told| [Ask::Serve(told.clone()), Ask::Picture { input, rate: 48_000, drive_sound: 3, side: 1, told: told.clone() }, Ask::Run(Run { input, later: vec![Input::default(), input], rate: 44_100, drive_sound: 2, side: 1, told, time: 17_000, fast: true, marks: false, back: 5, ahead: 2, weave: true })]));
    all
}

#[test]
fn all_that_is_asked_arrives() {
    for ask in asks() {
        let bytes = put(&ask);
        assert_eq!(Ask::whole(&bytes).as_ref(), Some(&ask));
        // The tray has room for it from the beginning.
        assert!(bytes.len() <= ask.len(), "{} of {}: {ask:?}", bytes.len(), ask.len());
        for n in (0..bytes.len()).step_by(1 + bytes.len() / 300) {
            assert_eq!(Ask::whole(&bytes[..n]), None, "{n} of {}", bytes.len());
        }
        assert_eq!(Ask::whole(&[&bytes[..], &[0]].concat()), None);
    }
}

/// Apps from files were built with these bytes in mind, and a kernel asks them just like its own guests. Whoever changes them needs a new
/// `CONTRACT`, or a bit in `KNOWN` if apps that don't know of it notice nothing.
#[test]
fn files_understand_pictures_of_another_kind() {
    let run = Run { later: vec![], rate: 48_000, drive_sound: 3, side: 1, told: None, time: 17_000, fast: true, marks: false, back: 5, weave: true, ahead: 2, ..Run::default() };
    let (all, input) = (put(&Ask::Run(run)), put(&Ask::Picture { input: Input::default(), rate: 0, drive_sound: 0, side: 0, told: None }));
    // Behind which question it is, and the input, which is the same for one picture.
    let same = all.iter().zip(&input).skip(1).take_while(|(a, b)| a == b).count();
    assert_eq!((all[0], same, &all[1 + same..]), (9, 55, &[128, 187, 0, 0, 104, 66, 0, 0, 5, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0][..]));
    let mut ran = Vec::new();
    let field = Some(Field::Lower);
    Ran { can: CanGoBack::Yes, pictures: 1, marks: 2, bytes: 3, back: 4, mark_us: 5, back_us: 6, quiet_us: 7, loud_us: 8, field, ahead: 9, ahead_us: 10, is_short: true }.put(&mut ran);
    assert_eq!(ran, [1, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 5, 0, 0, 0, 6, 0, 0, 0, 7, 0, 0, 0, 8, 0, 0, 0, 9, 0, 0, 0, 10, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
}

#[test]
fn nothing_panics() {
    for ask in asks() {
        let good = put(&ask);
        for at in 0..good.len().min(200) {
            for value in [0, 1, 7, 127, 128, 255] {
                let mut bytes = good.clone();
                bytes[at] = value;
                let _ = Ask::whole(&bytes);
            }
        }
    }
}

/// As on the Pi, but for the canvas, which lives as long as the test.
struct Here {
    clock: Cell<u64>,
    /// After so many looks a third of a second is gone at once.
    stall: Cell<u32>,
    canvas: RefCell<Vec<*const [u32]>>,
}

impl Host for Here {
    fn canvas(&self, side: usize, pixels: usize) -> Option<&'static mut [u32]> {
        let new = vec![0; pixels].leak();
        let mut all = self.canvas.borrow_mut();
        assert!(side < 2);
        all.push(new);
        Some(new)
    }

    fn micros(&self) -> u64 {
        let stall = self.stall.get();
        self.stall.set(stall.saturating_sub(1));
        self.clock.set(self.clock.get() + if stall == 1 { 300_000 } else { 1000 });
        self.clock.get()
    }

    fn used(&self) -> usize {
        7
    }

    fn free(&self) -> usize {
        32 << 20
    }

    fn crew(&self) -> &dyn Crew {
        &Alone
    }
}

#[test]
fn a_game_is_played_with_nothing_but_bytes() {
    let (mut desk, host) = (Desk::new(all), Here { clock: Cell::new(0), stall: Cell::new(0), canvas: RefCell::default() });
    let say = |desk: &mut Desk, ask: Ask| {
        let mut out = Vec::new();
        desk.answer(&put(&ask), &host, &mut out);
        out
    };
    let whole = |bytes: Vec<u8>| Bytes::new(&bytes).whole::<Report>().unwrap();
    let picture = Ask::Picture { input: Input::default(), rate: 48_000, drive_sound: 0, side: 0, told: None };
    // Before there is a machine.
    assert_eq!(say(&mut desk, Ask::State), [0]);
    assert_eq!(whole(say(&mut desk, picture.clone())).video, None);

    let begun = whole(say(&mut desk, Ask::Load(start(System::Ringlet, None))));
    assert_eq!(begun.done, Ok(false));
    for _ in 0..100 {
        let report = whole(say(&mut desk, picture.clone()));
        assert!(report.count == 1 && !report.sound.is_empty() && report.video.is_some() && report.content);
    }
    let bytes = say(&mut desk, Ask::State);
    let state = Bytes::new(&bytes).whole::<Option<Vec<u8>>>().unwrap().unwrap();
    assert!(state.len() > 100);
    let list = Bytes::new(&say(&mut desk, Ask::Look(Look::List("")))).whole::<Option<Poll<Result<Vec<Entry>, Fault>>>>().unwrap();
    assert!(matches!(list, Some(Poll::Ready(Ok(all))) if all.iter().any(|e| e.name == "memory")));
    let read = Bytes::new(&say(&mut desk, Ask::Look(Look::Read { path: "memory", from: 0, len: 16 }))).whole::<Option<Poll<Result<Vec<u8>, Fault>>>>().unwrap();
    assert!(matches!(read, Some(Poll::Ready(Ok(data))) if data.len() == 16));

    // Another one goes on from there, and is the same from then on.
    let mut other = Desk::new(all);
    assert_eq!(whole(say(&mut other, Ask::Load(start(System::Ringlet, Some(&state))))).done, Ok(true));
    // The first one, too: that it goes on from a state is a part of its next state, for the scores.
    assert_eq!(whole(say(&mut desk, Ask::Restore(&state))).done, Ok(false));
    for _ in 0..50 {
        assert_eq!(whole(say(&mut desk, picture.clone())), whole(say(&mut other, picture.clone())));
    }
    assert_eq!(say(&mut desk, Ask::State), say(&mut other, Ask::State));
    // Damage is no crash.
    assert!(whole(say(&mut other, Ask::Restore(&state[..50]))).done.is_err());
    assert_eq!(whole(say(&mut other, Ask::Load(start(System::Ringlet, Some(&state[..50]))))).done, Ok(false));
}

#[test]
fn what_is_said_of_a_run_arrives() {
    for (can, field) in [(CanGoBack::Unknown, None), (CanGoBack::Yes, Some(Field::Upper)), (CanGoBack::Never, Some(Field::Lower)), (CanGoBack::NoRoom, None)] {
        let ran = Ran { can, pictures: 1, marks: 2, bytes: 3, back: 4, mark_us: 5, back_us: 6, quiet_us: 7, loud_us: u32::MAX, ahead: 8, ahead_us: 9, is_short: true, field };
        let mut bytes = Vec::new();
        ran.put(&mut bytes);
        assert_eq!(Bytes::new(&bytes).whole::<Ran>(), Some(ran));
        // There are only two fields.
        *bytes.last_mut().unwrap() = 1;
        assert_eq!(Bytes::new(&bytes).whole::<Ran>(), None);
    }
}

/// Its clock goes on by a millisecond whenever somebody looks.
#[test]
fn it_goes_fast_and_back() {
    const RATE: u32 = 48_000;
    let (mut desk, host) = (Desk::new(all), Here { clock: Cell::new(0), stall: Cell::new(0), canvas: RefCell::default() });
    let say = |desk: &mut Desk, ask: Ask| {
        let mut out = Vec::new();
        desk.answer(&put(&ask), &host, &mut out);
        out
    };
    let run = |desk: &mut Desk, run: Run| {
        let bytes = say(desk, Ask::Run(Run { rate: RATE, time: 60_000, ..run }));
        let mut from = Bytes::new(&bytes);
        let (report, ran) = (Report::get(&mut from).unwrap(), Ran::get(&mut from).unwrap());
        assert!(from.is_empty());
        (report, ran)
    };
    let shown = || host.canvas.borrow().last().map(|p| unsafe { &**p }.to_vec()).unwrap();
    // Nothing there is no crash.
    assert_eq!(run(&mut desk, Run { back: 3, marks: true, ..Run::default() }).0.video, None);
    say(&mut desk, Ask::Load(start(System::Ringlet, None)));

    // The same pictures as one after the other, and the sound of one of them.
    let mut slow = Desk::new(all);
    say(&mut slow, Ask::Load(start(System::Ringlet, None)));
    let picture = Ask::Picture { input: Input::default(), rate: RATE, drive_sound: 0, side: 0, told: None };
    // 10 ms of it are given in advance, as long as it goes fast.
    let (mut samples, mut wanted, mut last, mut most) = (0, RATE as f64 / 100.0, [0; 2], 0);
    for _ in 0..200 {
        let (report, _) = run(&mut desk, Run { fast: true, ..Run::default() });
        most = most.max(report.count);
        let fast = shown();
        (0..report.count).for_each(|_| _ = say(&mut slow, picture.clone()));
        assert!(fast == shown());
        let video = report.video.unwrap();
        samples += report.sound.len();
        wanted += RATE as f64 * video.ticks as f64 / video.clock as f64;
        assert!((samples as f64 - wanted).abs() < 2.0, "{samples}, not {wanted}");
        // It goes on where it was.
        assert!((0..2).all(|i| report.sound[0][i].abs_diff(last[i]) < 400), "{last:?} {:?}", report.sound[0]);
        last = *report.sound.last().unwrap();
    }
    assert!(most > 3, "{most}");
    // As before at once.
    let (report, ran) = run(&mut desk, Run::default());
    assert_eq!((report.count, ran.can), (1, CanGoBack::Unknown));
    let (video, more) = (report.video.unwrap(), run(&mut desk, Run::default()).0.sound.len());
    let one = RATE as f64 * video.ticks as f64 / video.clock as f64;
    samples += report.sound.len() + more;
    assert!((samples as f64 - (wanted - RATE as f64 / 100.0 + 2.0 * one)).abs() < 4.0, "{samples} at the end");

    // Forward with marks, and back again.
    let mut seen = Vec::new();
    for i in 0..300 {
        let input = Input { pads: [Pad(1 << (i / 9 % 5)), Pad(0)], ..Input::default() };
        let (report, ran) = run(&mut desk, Run { input, marks: true, ..Run::default() });
        assert_eq!((report.count, ran.can), (1, if i < 3 { ran.can } else { CanGoBack::Yes }));
        seen.push(shown());
    }
    let (_, ran) = run(&mut desk, Run { marks: true, ..Run::default() });
    assert!(ran.marks > 140 && ran.pictures > 290 && ran.bytes > 0 && ran.mark_us > 0, "{ran:?}");
    let (mut there, mut last) = (ran.pictures, None);
    for _ in 0..200 {
        let (report, ran) = run(&mut desk, Run { back: 2, marks: true, ..Run::default() });
        assert_eq!(report.count, 1);
        // Quiet, but for the end of what was heard.
        assert!(report.sound.iter().skip(300).all(|s| *s == [0, 0]) && report.sound.len() > 500);
        assert!(ran.pictures <= there);
        there = ran.pictures;
        let now = shown();
        let at = (0..last.unwrap_or(seen.len())).rev().find(|&i| seen[i] == now);
        last = at.or(last);
    }
    // At the beginning, where it stays.
    assert_eq!(there, 0);
    assert!(last.is_some_and(|at| at < 6), "{last:?}");
    let first = shown();
    assert_eq!(run(&mut desk, Run { back: 2, ..Run::default() }).1.pictures, 0);
    assert!(first == shown());
    // And on from there, with marks again.
    for i in 1..50 {
        let (_, ran) = run(&mut desk, Run { marks: true, ..Run::default() });
        assert!(ran.pictures <= i + 1 && ran.pictures + 4 > i, "{i}: {ran:?}");
    }
    // Another machine doesn't go back into this one.
    say(&mut desk, Ask::Load(start(System::Ringlet, None)));
    let (_, ran) = run(&mut desk, Run { back: 2, ..Run::default() });
    assert_eq!(ran, Ran { loud_us: ran.loud_us, ..Ran::default() });
}

/// A game that answers after two pictures seems to do so after one, or at once; what is heard and what is kept are of the machine that isn't ahead.
#[test]
fn a_button_is_seen_sooner() {
    const RATE: u32 = 48_000;
    const LONG: u32 = 1 << 30;
    let roms = roms();
    let begin = |system: System, name, disk| {
        let (mut desk, host) = (Desk::new(all), Here { clock: Cell::new(0), stall: Cell::new(0), canvas: RefCell::default() });
        let start = Start { name, disks: vec![disk], roms: system.roms().iter().filter_map(|r| Some((r, roms.get(r)?))).collect(), ..start(system, None) };
        desk.answer(&put(&Ask::Load(start)), &host, &mut Vec::new());
        (desk, host)
    };
    let run = |(desk, host): &mut (Desk, Here), run: Run| {
        let mut out = Vec::new();
        desk.answer(&put(&Ask::Run(Run { rate: RATE, ..run })), host, &mut out);
        let mut from = Bytes::new(&out);
        let (report, ran) = (Report::get(&mut from).unwrap(), Ran::get(&mut from).unwrap());
        // The top left corner.
        let red = host.canvas.borrow().last().map(|p| unsafe { &**p }[0]).unwrap();
        host.canvas.borrow_mut().drain(..).for_each(|p| drop(unsafe { Box::from_raw(p as *mut [u32]) }));
        (report, ran, red >> 16 > 0x40)
    };
    let fire = |down: bool| Input { pads: [if down { Pad::FIRE } else { Pad(0) }, Pad(0)], ..Input::default() };
    let state = |(desk, host): &mut (Desk, Here)| {
        let mut out = Vec::new();
        desk.answer(&put(&Ask::State), host, &mut out);
        out
    };
    let disk = amiga::lag();
    // A picture of the NES begins where games read the controller, those of the others end there.
    for (system, name, disk, own) in [(System::C64, "lag.prg", LAG, 2), (System::Amiga, "lag.adf", &disk[..], 2), (System::Nes, "lag.nes", NES_LAG, 1)] {
        let mut heard: Vec<(Vec<_>, Vec<u8>)> = Vec::new();
        for ahead in 0..=2 {
            let mut it = begin(system, name, disk);
            // Until it is loaded.
            (0..100).for_each(|_| _ = run(&mut it, Run { time: LONG, marks: false, ..Run::default() }));
            while run(&mut it, Run { ahead, time: LONG, ..Run::default() }).0.facts.starting {}
            let mut sound = Vec::new();
            let (mut before, mut late) = (false, Vec::new());
            for i in 0..200u32 {
                let down = i / 20 % 2 == 1;
                let (report, ran, red) = run(&mut it, Run { input: fire(down), ahead, time: LONG, marks: true, ..Run::default() });
                assert_eq!((report.count, ran.is_short), (1, false));
                assert!(i < 3 || ran.ahead == ahead, "{i}: {ran:?}");
                sound.extend(report.sound);
                if red != before {
                    (before, late) = (red, [late, vec![i % 20]].concat());
                }
            }
            assert_eq!(late, [u32::saturating_sub(own, ahead); 9], "{name}, {ahead} ahead");
            // The last two pictures are in a state, too.
            (0..2).for_each(|_| _ = run(&mut it, Run { marks: false, time: LONG, ..Run::default() }));
            heard.push((sound, state(&mut it)));

            // Forward and back there is nothing ahead, and with no time for it the picture is that of now.
            let (report, ran, _) = run(&mut it, Run { ahead, fast: true, time: 60_000, ..Run::default() });
            assert!(report.count > 1 && ran.ahead == 0 && !ran.is_short, "{ran:?}");
            let (report, ran, _) = run(&mut it, Run { ahead, back: 10, time: LONG, ..Run::default() });
            assert!(report.count == 1 && ran.back >= 10 && ran.ahead == 0, "{ran:?}");
            // There it was held.
            for i in 0..12 {
                let (_, ran, red) = run(&mut it, Run { input: fire(i >= 6), ahead, time: 1, ..Run::default() });
                assert_eq!((ran.ahead, ran.is_short), (0, ahead > 0));
                assert!(i < 3 || red == (i >= 6 + own), "{name}: {i}");
            }
        }
        assert!(heard.iter().all(|h| *h == heard[0]), "{name}: it isn't the same machine");
    }
}

/// One picture that takes very long, as on a busy computer or with a slow card, slows it down for a moment, not for good.
#[test]
fn it_goes_fast_again_after_a_stall() {
    let (mut desk, host) = (Desk::new(all), Here { clock: Cell::new(0), stall: Cell::new(0), canvas: RefCell::default() });
    desk.answer(&put(&Ask::Load(start(System::Ringlet, None))), &host, &mut Vec::new());
    let mut run = || {
        let mut out = Vec::new();
        desk.answer(&put(&Ask::Run(Run { rate: 48_000, time: 20_000, fast: true, ..Run::default() })), &host, &mut out);
        Report::get(&mut Bytes::new(&out)).unwrap().count
    };
    let usual = (0..20).map(|_| run()).last().unwrap();
    assert!(usual > 2, "{usual}");
    // The look at the end of its first picture.
    host.stall.set(3);
    run();
    assert_eq!(host.stall.get(), 0);
    let slow = (0..200).take_while(|_| run() < usual).count();
    assert!((1..100).contains(&slow), "{slow} pictures until it is as fast as before");
}

#[test]
fn roms_are_known_by_their_places() {
    let mut roms = Roms::default();
    System::C64.roms().iter().for_each(|rom| roms.put(rom, &vec![1; rom.size]));
    let ask = Ask::Load(Start { roms: roms.iter().collect(), ..start(System::C64, None) });
    let bytes = put(&ask);
    let Some(Ask::Load(got)) = Ask::whole(&bytes) else { panic!() };
    let got = got.roms();
    assert!(System::C64.roms().iter().all(|rom| got.get(rom) == roms.get(rom) && got.get(rom).is_some()));
}

/// A state whose sum comes later, in pieces, is the same as one that is made at once.
#[test]
fn a_sum_made_later() {
    use luneo_beam_emu::state::{Sealing, begin, finish};
    for len in [0, 1, 7, 8, 100, 4096, 10_001] {
        let mut state = begin(b"TEST", 99);
        state.extend((0..len).map(|i| (i * 7) as u8));
        let whole = finish(state.clone());
        for piece in [8, 64, 1 << 20, usize::MAX] {
            let (mut later, mut sealing) = (state.clone(), Sealing::default());
            while !sealing.step(&mut later, piece) {}
            assert!(later == whole, "{len} in pieces of {piece}");
        }
    }
    assert!(Sealing::default().step(&mut [0; 5], 8), "of something shorter than any state");
}
