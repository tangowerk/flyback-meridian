//! What an app says and understands is, byte by byte, what Beam understands and says: both sides have these types.

use core::task::Poll;

use beam_app::answer::self as ours;
use beam_app::{self as app, App, Beam, Crew, Desk, Host, Size, Start};
use luneo_beam_emu::answer::{self as theirs, Bytes};
use luneo_beam_emu::{self as emu, System, ask};
use luneo_beam_systems::Rom;

fn input() -> emu::Input {
    let mut keys = emu::Keys::default();
    [0x04, 0x29, 0xE1].into_iter().for_each(|k| keys.set(k, true));
    let mouse = emu::Mouse { x: -3, y: 300, left: true, middle: true, ..Default::default() };
    emu::Input { pads: [emu::Pad::UP | emu::Pad::START, emu::Pad(0xFFFF)], keys, mouse }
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
    let start = ask::Start { system: System::Weather, name: "a.txt", disks: vec![b"one", b""], first: 1, options: vec![0, 5], roms: vec![(rom, b"rom")], state: Some(b"state"), changes: None };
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

/// What an app puts Beam gets.
fn goes<T: ours::Answer + core::fmt::Debug, U: theirs::Answer + core::fmt::Debug>(value: T) -> U {
    let (mut out, mut again) = (Vec::new(), Vec::new());
    value.put(&mut out);
    let got: U = Bytes::new(&out).whole().unwrap_or_else(|| panic!("not understood: {value:?}"));
    got.put(&mut again);
    assert_eq!(out, again, "{value:?}");
    assert_eq!(format!("{value:?}"), format!("{got:?}"));
    got
}

#[test]
fn answers() {
    use app::Wish::*;
    for wish in [
        Names, Read { file: "|".into(), from: 5, len: 7 }, Write { file: "x".into(), from: 1, data: vec![1] }, Journal, Time, Notes, Note("n".into()), Call { host: "example.org".into(), port: 443 }, Say { call: 1, data: vec![2] },
        Take { call: 1, len: 16 }, HangUp(3),
    ] {
        goes::<_, emu::Wish>(wish);
    }
    use app::Error;
    for error in [Error::Ending, Error::Game("why".into()), Error::Changes, Error::State, Error::OlderState, Error::NewerState] {
        goes::<_, emu::Error>(error);
    }
    use app::Fault;
    for fault in [Fault::NotFound, Fault::NotAFolder, Fault::IsAFolder, Fault::Exists, Fault::NotEmpty, Fault::ReadOnly, Fault::Full, Fault::NoCard, Fault::BadName, Fault::NoGuest, Fault::Other("x".into())] {
        goes::<_, luneo_beam_home::Fault>(fault);
    }
    for kind in [app::Kind::Folder, app::Kind::File, app::Kind::Game, app::Kind::State, app::Kind::Value] {
        goes::<_, Vec<luneo_beam_home::Entry>>(vec![app::Entry { name: "a".into(), kind, size: 1, time: 2 }]);
    }
}

/// Those that Beam's own apps don't have.
#[test]
fn wishes_of_others() {
    use app::Wish::*;
    for wish in [List("./a".into()), Save { file: "./b".into(), data: vec![1; 300] }, Append { file: "/c".into(), data: vec![] }, Remove("d".into()), Secure { host: "example.org".into(), port: 443 }, Noise] {
        let mut out = Vec::new();
        ours::Answer::put(&wish, &mut out);
        assert_eq!(ours::Bytes::new(&out).whole(), Some(wish));
        assert!((1..out.len()).all(|n| ours::Bytes::new(&out[..n]).whole::<app::Wish>().is_none()));
    }
}

#[test]
fn numbers() {
    use beam_app::{MOST, PIECE};
    use luneo_beam_app as file;
    assert_eq!((MOST, PIECE, app::DRAWS), (emu::MOST, emu::PIECE, emu::DRAWS));
    assert_eq!((app::OPTIONS, app::DRIVES, app::JOURNAL, app::DATA), (emu::OPTIONS, emu::DRIVES, emu::JOURNAL, emu::DATA));
    assert_eq!((ours::MOST_TEXT, ours::MOST_NAME, ours::MOST_ENTRIES, ours::MOST_SOUND, ours::MOST_STATE, ours::LARGEST_PICTURE), (theirs::MOST_TEXT, theirs::MOST_NAME, theirs::MOST_ENTRIES, theirs::MOST_SOUND, theirs::MOST_STATE, theirs::LARGEST_PICTURE));
    assert_eq!(app::ask::MOST_READ, ask::MOST_READ);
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
    fn start(start: &Start, beam: &mut Beam) -> Result<Self, String> {
        if start.name == "bad" {
            return Err("I don't like it".into());
        }
        beam.ask(app::Wish::Time);
        beam.ask(app::Wish::Notes);
        Ok(Self { n: start.option(0) as u32 + start.data.len() as u32, heard: Vec::new() })
    }

    fn size(&self) -> Size {
        Size { width: 4, height: 2, clock: 50, ticks: 1 }
    }

    fn run(&mut self, input: &app::Input, beam: &mut Beam) {
        self.n += 1;
        let n = beam.samples(self.size(), 0);
        beam.sound().resize(n, [1, -1]);
        if input.keys.has(0x29) {
            beam.leave();
        }
        if self.n == 100 {
            beam.fail("a hundred");
        }
    }

    fn draw(&mut self, picture: &mut [u32], _: &dyn Crew) {
        picture.fill(self.n);
    }

    fn told(&mut self, wish: app::Wish, told: app::Told, _: &mut Beam) {
        self.heard.push(format!("{wish:?}: {told:?}"));
    }

    fn keep(&mut self) -> Vec<u8> {
        self.n.to_le_bytes().to_vec()
    }

    fn restore(&mut self, kept: &[u8], _: &mut Beam) -> Result<(), ()> {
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

struct Beams(Desk<Counter>);

impl Beams {
    fn ask(&mut self, ask: ask::Ask) -> Vec<u8> {
        let (mut said, mut out) = (Vec::new(), Vec::new());
        ask.put(&mut said);
        self.0.answer(&said, &Pc, &mut out);
        out
    }

    fn report(&mut self, ask: ask::Ask) -> theirs::Report {
        Bytes::new(&self.ask(ask)).whole().unwrap()
    }

    fn picture(&mut self, input: emu::Input, told: Option<emu::Told>) -> theirs::Report {
        self.report(ask::Ask::Picture { input, rate: 48_000, drive_sound: 0, side: 1, told })
    }

    fn look<T: theirs::Answer>(&mut self, look: ask::Look) -> Result<T, luneo_beam_home::Fault> {
        let answer: Option<Poll<Result<T, luneo_beam_home::Fault>>> = Bytes::new(&self.ask(ask::Ask::Look(look))).whole().unwrap();
        match answer {
            Some(Poll::Ready(answer)) => answer,
            _ => panic!("no answer"),
        }
    }
}

fn start<'a>(name: &'a str, data: &'a [u8], state: Option<&'a [u8]>) -> ask::Ask<'a> {
    ask::Ask::Load(ask::Start { system: System::Weather, name, disks: vec![data], first: 0, options: vec![5], roms: vec![], state, changes: None })
}

#[test]
fn an_app_at_work() {
    let mut beam = Beams(Desk::new());
    assert!(matches!(beam.report(start("bad", b"", None)).done, Err(emu::Error::Game(why)) if why == "I don't like it"));
    assert_eq!(beam.ask(ask::Ask::State), [0]);
    let report = beam.report(start("", b"", None));
    assert_eq!((report.done, report.wish, report.used), (Ok(false), None, 1234));
    // One wish after the other, and each answer once.
    let report = beam.picture(Default::default(), None);
    assert_eq!((report.count, report.sound.len(), report.wish, report.content), (1, 960, Some(emu::Wish::Time), false));
    assert_eq!(report.video, Some(emu::Video { width: 4, height: 2, clock: 50, ticks: 1 }));
    assert_eq!((report.facts.screen, report.facts.options[0], report.facts.over), (Some("576i50"), Some(6), false));
    assert_eq!(SEEN.get(), (1, &[6u32; 8][..]));
    assert_eq!(beam.picture(Default::default(), None).wish, None);
    let report = beam.report(ask::Ask::Serve(Some(emu::Told::Time { now: 1, zone: 0 })));
    assert_eq!((report.wish, report.count), (Some(emu::Wish::Notes), 0));
    assert!(beam.report(ask::Ask::Serve(Some(emu::Told::Notes("x".into())))).content);
    let heard: Vec<u8> = beam.look(ask::Look::Read { path: "heard", from: 0, len: 1000 }).unwrap();
    assert_eq!(heard, b"Time: Time { now: 1, zone: 0 }\nNotes: Notes(\"x\")");
    // Its folder.
    let list: Vec<luneo_beam_home::Entry> = beam.look(ask::Look::List("")).unwrap();
    assert_eq!(list.iter().map(|e| (&*e.name, e.size)).collect::<Vec<_>>(), [("heard", 48), ("n", 1)]);
    assert_eq!(beam.look::<()>(ask::Look::Write { path: "n", from: 0, data: b"41\n" }), Ok(()));
    assert!(beam.look::<()>(ask::Look::Write { path: "n", from: 0, data: b"x" }).is_err());
    assert_eq!(beam.look::<Vec<u8>>(ask::Look::Read { path: "/N", from: 1, len: 9 }), Ok(b"1".to_vec()));
    assert_eq!(beam.look::<Vec<u8>>(ask::Look::Read { path: "n", from: 9, len: 9 }), Ok(vec![]));
    // Its state, with a picture and without.
    let kept = beam.ask(ask::Ask::Keep(0, true));
    assert_eq!(SEEN.get(), (0, &[41u32; 8][..]));
    let state: Option<Vec<u8>> = Bytes::new(&beam.ask(ask::Ask::State)).whole().unwrap();
    let state = state.unwrap();
    assert!(kept.ends_with(&state));
    assert_eq!(beam.picture(Default::default(), None).facts.options[0], Some(42));
    assert_eq!(beam.report(ask::Ask::Restore(&state)).facts.options[0], Some(41));
    assert!(beam.report(ask::Ask::Restore(b"no state at all, but long enough")).done.is_err());
    // It has left, and whoever goes on from there hasn't.
    let mut escape = emu::Input::default();
    escape.keys.set(0x29, true);
    assert!(beam.picture(escape, None).facts.over);
    let state: Option<Vec<u8>> = Bytes::new(&beam.ask(ask::Ask::State)).whole().unwrap();
    let mut beam = Beams(Desk::new());
    let report = beam.report(start("", b"", state.as_deref()));
    assert_eq!((report.done, report.facts.over, report.facts.options[0]), (Ok(true), false, Some(42)));
    // Of another file: anew.
    assert_eq!(beam.report(start("a", b"other", state.as_deref())).done, Ok(false));
    let run = ask::Run { rate: 48_000, marks: true, ahead: 2, ..Default::default() };
    let out = beam.ask(ask::Ask::Run(run));
    let ran: ask::Ran = Bytes::new(&out[out.len() - 52..]).whole().unwrap();
    assert_eq!(ran.can, ask::CanGoBack::Never);
}
