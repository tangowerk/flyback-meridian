//! What an app says and understands is, byte by byte, what Flyback understands and says. Most types are the same ones; a question has systems and ROMs on
//! Flyback's side, and names and numbers here.

use core::task::Poll;

use flyback_app::answer::{self as ours, Answer, Bytes};
use flyback_app::{self as app, App, Flyback, Crew, Desk, Host, Size, Start};
use flyback_emu::{self as emu, System, ask};
use flyback_systems::Rom;

fn input() -> emu::Input {
    let mut keys = emu::Keys::default();
    [0x04, 0x29, 0xE1].into_iter().for_each(|k| keys.set(k, true));
    let mouse = emu::Mouse { x: -3, y: 300, wheel: -2, left: true, middle: true, ..Default::default() };
    emu::Input { pads: [emu::Pad::UP | emu::Pad::START, emu::Pad(0xFFFF)], keys, mouse, sticks: [[0; 2]; 2] }
}

fn all_told() -> Vec<emu::Told> {
    use emu::{Calling, Told};
    let calls = [Calling::Asks, Calling::Opening, Calling::Open, Calling::Ended, Calling::Failed("no".into())];
    let mut all = vec![
        Told::Names(vec![("Ä.PNG".into(), 7), (String::new(), u64::MAX)]), Told::Read(vec![1, 2, 3]), Told::Written, Told::Journal { size: 1, whose: 2, seed: 3, note: "x".into() },
        Told::Time { now: 1 << 40, zone: -3600 }, Told::Notes("a\nb".into()), Told::Call(9), Told::Said(16384), Told::HungUp, Told::Failed("why".into()),
    ];
    all.extend(calls.map(|c| Told::Taken(vec![0; 5], c)));
    all
}

#[test]
fn questions() {
    let rom = System::ALL.iter().flat_map(|s| s.roms()).nth(3).unwrap() as &'static Rom;
    let start = ask::Start { system: System::Weather, name: "a.txt", disks: vec![b"one", b""], first: 1, options: vec![0, 5], roms: vec![(rom, b"rom")], state: Some(b"state"), changes: None, words: "" };
    let run = ask::Run { input: input(), later: vec![input(), Default::default()], rate: 48_000, drive_sound: 2, side: 1, told: None, time: 20_000, fast: true, marks: true, back: 3, weave: true, ahead: 2 };
    let looks = [ask::Look::List(""), ask::Look::Entry("a/b"), ask::Look::Read { path: "x", from: 9, len: 100 }, ask::Look::Write { path: "x", from: 0, data: b"1" }, ask::Look::Remove("x"), ask::Look::Rename { from: "a", to: "b" }, ask::Look::Room("")];
    let mut all = vec![
        ask::Ask::Load(start), ask::Ask::Serve(None), ask::Ask::Keep(1, true), ask::Ask::Restore(b"abc"), ask::Ask::State, ask::Ask::Insert { drive: 1, disk: Some(3) }, ask::Ask::Changes { system: System::Weather, state: b"s" }, ask::Ask::Run(run),
    ];
    all.extend(looks.map(ask::Ask::Look));
    all.extend(all_told().into_iter().map(|told| ask::Ask::Picture { input: input(), rate: 1, drive_sound: 0, side: 1, told: Some(told) }));
    for ask in all {
        let (mut said, mut again) = (Vec::new(), Vec::new());
        ask.put(&mut said);
        app::ask::Ask::whole(&said).unwrap_or_else(|| panic!("not understood: {ask:?}")).put(&mut again);
        assert_eq!(said, again, "{ask:?}");
        assert_eq!(emu::ask::Ask::whole(&again), Some(ask));
    }
}

/// Files of apps are there for years, so nothing of this may ever change while the contract is the same (`flyback_package::CONTRACT`): not one byte.
/// What is new comes behind, and in a list of its own here.
#[test]
fn bytes_stay_as_they_are() {
    use app::Wish::*;
    fn sum<T: Answer + core::fmt::Debug + PartialEq>(all: Vec<T>) -> u64 {
        all.iter().fold(0xcbf2_9ce4_8422_2325, |sum, value| {
            let mut out = Vec::new();
            value.put(&mut out);
            assert_eq!(Bytes::new(&out).whole::<T>().as_ref(), Some(value));
            assert!((0..out.len()).all(|n| Bytes::new(&out[..n]).whole::<T>().is_none()));
            out.iter().fold(sum, |sum, b| (sum ^ *b as u64).wrapping_mul(0x100_0000_01b3))
        })
    }
    let wishes = vec![
        Names, Read { file: "|".into(), from: 5, len: 7 }, Write { file: "x".into(), from: 1, data: vec![1] }, Journal, Time, Notes, Note("n".into()), Call { host: "example.org".into(), port: 443 }, Say { call: 1, data: vec![2] },
        Take { call: 1, len: 16 }, HangUp(3), Secure { host: "example.org".into(), port: 443 }, Noise, List("./a".into()), Save { file: "./b".into(), data: vec![1; 300] }, Append { file: "/c".into(), data: vec![] }, Remove("d".into()),
    ];
    let mut told = all_told();
    told.push(app::Told::Noise(core::array::from_fn(|i| i as u8)));
    use app::{Error, Fault, Kind};
    let errors = vec![Error::Ending, Error::Roms(vec![3, 1]), Error::Game("why".into()), Error::Changes, Error::State, Error::OlderState, Error::NewerState];
    let faults = vec![
        Fault::NotFound, Fault::NotAFolder, Fault::IsAFolder, Fault::Exists, Fault::NotEmpty, Fault::ReadOnly, Fault::Full, Fault::NoCard, Fault::BadName, Fault::NoGuest, Fault::Other("x".into()), Fault::Certificate("y".into()),
        Fault::Secure("z".into()),
    ];
    let entries = [Kind::Folder, Kind::File, Kind::Game, Kind::State, Kind::Value].map(|kind| app::Entry { name: "a".into(), kind, size: 1, time: 2 });
    let mut options = [None; app::OPTIONS];
    options[1] = Some(3);
    let facts = ours::Facts { failed: Some("no".into()), screen: Some("288p50".into()), stuck: true, file: Some("b".into()), options, ..Default::default() };
    let report = ours::Report { done: Ok(true), video: Some(Size::PAL), count: 1, sound: vec![[1, -1]; 9], wish: Some(Time), content: true, facts, used: 9 };
    let ran = ask::Ran { can: ask::CanGoBack::Never, ..Default::default() };
    assert_eq!([sum(wishes), sum(told), sum(errors), sum(faults), sum(vec![entries.to_vec()]), sum(vec![report]), sum(vec![input()]), sum(vec![ran])], [
        4988981382754134212, 5655873008931139236, 4288910713091074819, 13910658302312977293, 10603451210031038087, 3642691073287853191, 4857324585442205798, 11405438142946682455,
    ]);
    // What came later.
    let bytes = |one: &dyn Fn(&mut Vec<u8>)| {
        let mut out = Vec::new();
        one(&mut out);
        out
    };
    assert_eq!((bytes(&|out| Layout.put(out)), bytes(&|out| app::Told::Layout(app::Layout::Us).put(out))), (vec![20], vec![12, 1]));
    // Words lie behind all others: whoever gets none sees no difference.
    let start = |words| bytes(&|out| ask::Ask::Load(ask::Start { system: System::Weather, name: "a", disks: vec![b"b"], first: 0, options: vec![1], roms: vec![], state: Some(b"s"), changes: None, words }).put(out));
    let (without, with) = (start(""), start("ä b"));
    assert_eq!((&with[..without.len()], &with[without.len()..]), (&without[..], &b"\x04\0\0\0\0\0\0\0\xC3\xA4 b"[..]));
    let Some(app::ask::Ask::Load(came)) = app::ask::Ask::whole(&with) else { panic!() };
    assert_eq!((came.words, came.changes), ("ä b", None));
    assert_eq!((bytes(&|out| Words.put(out)), bytes(&|out| app::Told::Words("ä".into()).put(out))), (vec![21], [&[13, 2, 0, 0, 0, 0, 0, 0, 0][..], "ä".as_bytes()].concat()));
    let give = Give { file: "./a".into(), from: "b".into() };
    assert_eq!((bytes(&|out| give.put(out)), bytes(&|out| Knows.put(out))), ([&[22, 3, 0, 0, 0, 0, 0, 0, 0][..], b"./a", &[1, 0, 0, 0, 0, 0, 0, 0], b"b"].concat(), vec![23]));
    assert_eq!(bytes(&|out| app::Told::Given { path: "/a".into(), started: true }.put(out)), [&[14, 2, 0, 0, 0, 0, 0, 0, 0][..], b"/a", &[1]].concat());
    assert_eq!(bytes(&|out| app::Told::Knows(vec!["d64".into()]).put(out)), [&[15, 1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0][..], b"d64"].concat());
    let colours = app::Told::Colours { back: 1, text: 2, dim: 3, link: 4, accent: 5 };
    assert_eq!((bytes(&|out| Colours.put(out)), bytes(&|out| colours.put(out))), (vec![24], vec![16, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 5, 0, 0, 0]));
    // A bit where no button is, and four bytes behind all others: whoever gets none sees no difference.
    let (before, after) = (bytes(&|out| input().put(out)), bytes(&|out| emu::Input { sticks: [[-128, 127], [3, 0]], ..input() }.put(out)));
    assert_eq!((after[1], &after[2..before.len()], &after[before.len()..]), (before[1] | 0x80, &before[2..], &[0x80, 0x7F, 3, 0][..]));
}

#[test]
fn numbers() {
    use flyback_package as file;
    assert_eq!((app::OPTIONS, app::DRIVES), (emu::WITHIN, emu::DRIVES));
    assert_eq!(file::about::MOST_OPTIONS, emu::WITHIN);
    // Those of src/guest.rs, which isn't there on a PC, and of the link script.
    let source = include_str!("../src/guest.rs");
    assert!(source.contains("BASE: usize = 0x2_0000_0000;") && source.contains("ROOM: usize = 128 << 20;") && source.contains("PICTURE: usize = 2 << 20;"));
    assert!(include_str!("../link.ld").contains(". = 0x200000000;"));
    assert_eq!((file::BASE, file::ROOM, file::PICTURE, file::PICTURES, file::BLOCK), (0x2_0000_0000, 128 << 20, 2 << 20, (128 << 20) - 2 * (2 << 20), 2 << 20));
}

struct Counter {
    n: u32,
    heard: Vec<String>,
}

impl App for Counter {
    fn start(start: &Start, flyback: &mut Flyback) -> Result<Self, String> {
        if start.name == "bad" {
            return Err("I don't like it".into());
        }
        flyback.ask(app::Wish::Time);
        flyback.ask(app::Wish::Notes);
        Ok(Self { n: start.option(0) as u32 + start.data.len() as u32, heard: Vec::from_iter((!start.words.is_empty()).then(|| start.words.into())) })
    }

    fn size(&self) -> Size {
        Size { width: 4, height: 2, clock: 50, ticks: 1 }
    }

    fn run(&mut self, input: &app::Input, flyback: &mut Flyback) {
        self.n += 1;
        let n = flyback.samples(self.size(), 0);
        flyback.sound().resize(n, [1, -1]);
        if input.keys.has(0x29) {
            flyback.leave();
        }
        if self.n == 100 {
            flyback.fail("a hundred");
        }
    }

    fn draw(&mut self, picture: &mut [u32], _: &dyn Crew) {
        picture.fill(self.n);
    }

    fn told(&mut self, wish: app::Wish, told: app::Told, _: &mut Flyback) {
        self.heard.push(format!("{wish:?}: {told:?}"));
    }

    fn keep(&mut self) -> Vec<u8> {
        self.n.to_le_bytes().to_vec()
    }

    fn restore(&mut self, kept: &[u8], _: &mut Flyback) -> Result<(), ()> {
        self.n = u32::from_le_bytes(kept.try_into().map_err(|_| ())?);
        Ok(())
    }

    fn mode(&self) -> Option<&str> {
        Some("576i50")
    }

    fn option(&self, i: usize) -> Option<usize> {
        (i == 0).then_some(self.n as usize)
    }

    fn values(&mut self) -> Vec<(&'static str, String)> {
        vec![("heard", self.heard.join("\n")), ("n", self.n.to_string())]
    }

    fn set_value(&mut self, name: &str, text: &str) -> bool {
        name == "n" && text.parse().map(|n| self.n = n).is_ok()
    }
}

struct Pc;

thread_local! { static SEEN: core::cell::Cell<(usize, &'static [u32])> = const { core::cell::Cell::new((0, &[])) } }

impl Host for Pc {
    fn canvas(&self, side: usize, pixels: usize) -> &'static mut [u32] {
        // Two views of one memory, but nobody writes while the other one is read.
        let canvas: &'static mut [u32] = vec![7; pixels].leak();
        let at = canvas.as_mut_ptr();
        // SAFETY: leaked, so it is there for good; read only after the desk has done its work.
        SEEN.set((side, unsafe { core::slice::from_raw_parts(at, pixels) }));
        canvas
    }

    fn micros(&self) -> u64 {
        0
    }

    fn used(&self) -> usize {
        1234
    }

    fn all(&self) -> usize {
        5678
    }

    fn crew(&self) -> &dyn Crew {
        &app::Alone
    }
}

struct Flybacks(Desk<Counter>);

impl Flybacks {
    fn ask(&mut self, ask: ask::Ask) -> Vec<u8> {
        let (mut said, mut out) = (Vec::new(), Vec::new());
        ask.put(&mut said);
        self.0.answer(&said, &Pc, &mut out);
        out
    }

    fn report(&mut self, ask: ask::Ask) -> ours::Report {
        Bytes::new(&self.ask(ask)).whole().unwrap()
    }

    fn picture(&mut self, input: emu::Input, told: Option<emu::Told>) -> ours::Report {
        self.report(ask::Ask::Picture { input, rate: 48_000, drive_sound: 0, side: 1, told })
    }

    fn look<T: Answer>(&mut self, look: ask::Look) -> Result<T, flyback_home::Fault> {
        let answer: Option<Poll<Result<T, flyback_home::Fault>>> = Bytes::new(&self.ask(ask::Ask::Look(look))).whole().unwrap();
        match answer {
            Some(Poll::Ready(answer)) => answer,
            _ => panic!("no answer"),
        }
    }
}

fn start<'a>(name: &'a str, data: &'a [u8], state: Option<&'a [u8]>) -> ask::Ask<'a> {
    ask::Ask::Load(ask::Start { system: System::Weather, name, disks: vec![data], first: 0, options: vec![5], roms: vec![], state, changes: None, words: "" })
}

#[test]
fn an_app_at_work() {
    let mut flyback = Flybacks(Desk::new());
    assert!(matches!(flyback.report(start("bad", b"", None)).done, Err(app::Error::Game(why)) if why == "I don't like it"));
    assert_eq!(flyback.ask(ask::Ask::State), [0]);
    let report = flyback.report(start("", b"", None));
    assert_eq!((report.done, report.wish, report.used), (Ok(false), None, 1234));
    // One wish after the other, and each answer once.
    let report = flyback.picture(Default::default(), None);
    assert_eq!((report.count, report.sound.len(), report.wish, report.content), (1, 960, Some(emu::Wish::Time), false));
    assert_eq!(report.video, Some(emu::Video { width: 4, height: 2, clock: 50, ticks: 1 }));
    assert_eq!((report.facts.screen, report.facts.options[0], report.facts.over), (Some("576i50".into()), Some(6), false));
    assert_eq!(SEEN.get(), (1, &[6u32; 8][..]));
    assert_eq!(flyback.picture(Default::default(), None).wish, None);
    let report = flyback.report(ask::Ask::Serve(Some(emu::Told::Time { now: 1, zone: 0 })));
    assert_eq!((report.wish, report.count), (Some(emu::Wish::Notes), 0));
    assert!(flyback.report(ask::Ask::Serve(Some(emu::Told::Notes("x".into())))).content);
    let heard: Vec<u8> = flyback.look(ask::Look::Read { path: "heard", from: 0, len: 1000 }).unwrap();
    assert_eq!(heard, b"Time: Time { now: 1, zone: 0 }\nNotes: Notes(\"x\")");
    // Its folder.
    let list: Vec<flyback_home::Entry> = flyback.look(ask::Look::List("")).unwrap();
    assert_eq!(list.iter().map(|e| (&*e.name, e.size)).collect::<Vec<_>>(), [("heard", 48), ("n", 1)]);
    assert_eq!(flyback.look::<()>(ask::Look::Write { path: "n", from: 0, data: b"41\n" }), Ok(()));
    assert!(flyback.look::<()>(ask::Look::Write { path: "n", from: 0, data: b"x" }).is_err());
    assert_eq!(flyback.look::<Vec<u8>>(ask::Look::Read { path: "/N", from: 1, len: 9 }), Ok(b"1".to_vec()));
    assert_eq!(flyback.look::<Vec<u8>>(ask::Look::Read { path: "n", from: 9, len: 9 }), Ok(vec![]));
    // Its state, with a picture and without.
    let kept = flyback.ask(ask::Ask::Keep(0, true));
    assert_eq!(SEEN.get(), (0, &[41u32; 8][..]));
    let state: Option<Vec<u8>> = Bytes::new(&flyback.ask(ask::Ask::State)).whole().unwrap();
    let state = state.unwrap();
    assert!(kept.ends_with(&state));
    assert_eq!(flyback.picture(Default::default(), None).facts.options[0], Some(42));
    assert_eq!(flyback.report(ask::Ask::Restore(&state)).facts.options[0], Some(41));
    assert!(flyback.report(ask::Ask::Restore(b"no state at all, but long enough")).done.is_err());
    // It has left, and whoever goes on from there hasn't.
    let mut escape = emu::Input::default();
    escape.keys.set(0x29, true);
    assert!(flyback.picture(escape, None).facts.over);
    let state: Option<Vec<u8>> = Bytes::new(&flyback.ask(ask::Ask::State)).whole().unwrap();
    let mut flyback = Flybacks(Desk::new());
    let report = flyback.report(start("", b"", state.as_deref()));
    assert_eq!((report.done, report.facts.over, report.facts.options[0]), (Ok(true), false, Some(42)));
    // Of another file: anew.
    assert_eq!(flyback.report(start("a", b"other", state.as_deref())).done, Ok(false));
    let run = ask::Run { rate: 48_000, marks: true, ahead: 2, ..Default::default() };
    let out = flyback.ask(ask::Ask::Run(run));
    let ran: ask::Ran = Bytes::new(&out[out.len() - 52..]).whole().unwrap();
    assert_eq!(ran.can, ask::CanGoBack::Never);
}

/// Words come with the start, also when it goes on from a state, and later between a wish and its answer.
#[test]
fn an_app_hears_words() {
    let mut flyback = Flybacks(Desk::new());
    let with = |state| {
        let ask::Ask::Load(start) = start("", b"", state) else { panic!() };
        ask::Ask::Load(ask::Start { words: "hello you", ..start })
    };
    let heard = |flyback: &mut Flybacks| String::from_utf8(flyback.look::<Vec<u8>>(ask::Look::Read { path: "heard", from: 0, len: 1000 }).unwrap()).unwrap();
    assert_eq!(flyback.report(with(None)).done, Ok(false));
    assert_eq!(heard(&mut flyback), "hello you");
    let state: Option<Vec<u8>> = Bytes::new(&flyback.ask(ask::Ask::State)).whole().unwrap();
    assert_eq!(flyback.picture(Default::default(), None).wish, Some(emu::Wish::Time));
    // It still waits for the time, and asks for nothing twice.
    let report = flyback.picture(Default::default(), Some(emu::Told::Words("more".into())));
    assert_eq!((report.wish, report.content), (None, false));
    assert_eq!(heard(&mut flyback), "hello you\nWords: Words(\"more\")");
    assert_eq!(flyback.report(ask::Ask::Serve(Some(emu::Told::Time { now: 1, zone: 0 }))).wish, Some(emu::Wish::Notes));
    assert!(flyback.report(ask::Ask::Serve(Some(emu::Told::Notes(String::new())))).content);
    // And one that waits for nothing.
    assert!(flyback.report(ask::Ask::Serve(Some(emu::Told::Words("again".into())))).content);
    assert!(heard(&mut flyback).ends_with("Words: Words(\"again\")"));
    let mut flyback = Flybacks(Desk::new());
    assert_eq!(flyback.report(with(state.as_deref())).done, Ok(true));
    assert_eq!(heard(&mut flyback), "hello you");
    // It was written to the card while somebody was asked about a file: what became of that comes without a question.
    flyback.report(ask::Ask::Serve(Some(emu::Told::Given { path: "/games/a".into(), started: true })));
    assert!(heard(&mut flyback).ends_with("Give { file: \"\", from: \"\" }: Given { path: \"/games/a\", started: true }"), "{}", heard(&mut flyback));
}
