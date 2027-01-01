//! What a guest answers comes to the kernel as bytes: all that is put comes out again, and nothing that anybody writes there does any harm.

use core::task::Poll;

use luneo_beam_emu::answer::{Answer, Bytes, Facts, MOST_ENTRIES, MOST_NAME, MOST_SOUND, MOST_TEXT, Report};
use luneo_beam_emu::{Error, JOURNAL, MOST, PIECE, System, Video, WITHIN, Wish};
use luneo_beam_home::{Entry, Fault, Kind};

fn put(value: &impl Answer) -> Vec<u8> {
    let mut out = Vec::new();
    value.put(&mut out);
    out
}

fn there_and_back<T: Answer + PartialEq + core::fmt::Debug>(value: T) {
    let bytes = put(&value);
    assert_eq!(Bytes::new(&bytes).whole(), Some(value));
    // Whatever is missing is missed, and so is what is too much.
    for n in 0..bytes.len() {
        assert_eq!(Bytes::new(&bytes[..n]).whole::<T>(), None, "{n} of {}", bytes.len());
    }
    assert_eq!(Bytes::new(&[&bytes[..], &[0]].concat()).whole::<T>(), None);
}

type Asked<T> = Option<Poll<Result<T, Fault>>>;

fn entry(name: &str, kind: Kind) -> Entry {
    Entry { name: name.into(), kind, size: 1 << 33, time: 7 }
}

fn entries() -> Asked<Vec<Entry>> {
    let kinds = [Kind::Folder, Kind::File, Kind::Game, Kind::State, Kind::Value];
    Some(Poll::Ready(Ok(kinds.map(|k| entry("Grüße", k)).into())))
}

fn faults() -> Vec<Fault> {
    use Fault::*;
    vec![NotFound, NotAFolder, IsAFolder, Exists, NotEmpty, ReadOnly, Full, NoCard, BadName, NoGuest, Other("why".into()), Certificate("old".into()), Secure("no".into())]
}

fn wishes() -> Vec<Wish> {
    vec![
        Wish::Names, Wish::Journal, Wish::Time, Wish::Notes, Wish::Note("Grüße".into()), Wish::Call { host: "a.example".into(), port: 8000 }, Wish::Say { call: 3, data: vec![1; 9] },
        Wish::Take { call: 3, len: PIECE }, Wish::HangUp(u32::MAX), Wish::Secure { host: "a.example".into(), port: 443 }, Wish::Noise, Wish::Dial("bbs.example:6400".into()), Wish::Words, Wish::Give { file: "./load/Größe.d64".into(), from: "é".repeat(80) }, Wish::Knows, Wish::Colours,
        Wish::Read { file: "a.adf".into(), from: 5, len: MOST }, Wish::Write { file: JOURNAL.into(), from: 512, data: vec![3; 512] },
    ]
}

fn report(wish: Option<Wish>, done: Result<bool, Error>) -> Report {
    let mut options = [None; WITHIN];
    options[1] = Some(3);
    let facts = Facts { starting: true, failed: Some("no".into()), drives: 2, inside: Default::default(), has_disk: true, screen: Some("288p50".into()), over: false, stuck: true, file: Some("b".into()), options };
    Report { done: done.map_err(Into::into), video: Some(Video { width: 768, height: 576, clock: 50, ticks: 1 }), count: 1, sound: (0..960).map(|n| [n, -n]).collect(), wish, content: true, facts, used: 9 }
}

#[test]
fn all_that_is_put_comes_out() {
    there_and_back(entries());
    there_and_back::<Asked<()>>(Some(Poll::Pending));
    there_and_back::<Asked<(u64, u64)>>(Some(Poll::Ready(Ok((1, u64::MAX)))));
    there_and_back((true, [Some(1usize), None]));
    faults().into_iter().for_each(|f| there_and_back::<Asked<Entry>>(Some(Poll::Ready(Err(f)))));
    wishes().into_iter().filter(|w| !matches!(w, Wish::Write { .. })).for_each(|w| there_and_back(report(Some(w), Ok(true))));
    there_and_back(Wishes::from(wishes()));
    let roms: Vec<_> = System::ALL.iter().flat_map(|s| s.roms()).collect();
    [Error::Ending, Error::Roms(roms), Error::Game("why".into()), Error::Changes, Error::State, Error::OlderState, Error::NewerState].into_iter().for_each(|e| {
        let report = report(None, Err(e.clone()));
        there_and_back(report.clone());
        assert_eq!(report.done.map_err(Error::from), Err(e));
    });
}

/// Only for this test: more than one of them.
#[derive(Debug, PartialEq)]
struct Wishes(Vec<Wish>);

impl Answer for Wishes {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.iter().for_each(|w| w.put(out));
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        (0..wishes().len()).map(|_| Wish::get(from)).collect::<Option<_>>().map(Self)
    }
}

impl From<Vec<Wish>> for Wishes {
    fn from(all: Vec<Wish>) -> Self {
        Self(all)
    }
}

#[test]
fn too_much_is_left_out_or_refused() {
    let get = |bytes: &[u8]| Bytes::new(bytes).whole::<Report>();
    let mut much = report(None, Ok(false));
    much.sound = vec![[1; 2]; 7_000_000];
    much.facts.failed = Some("ü".repeat(MOST_TEXT));
    let came = get(&put(&much)).expect("cut off");
    assert_eq!((came.sound.len(), came.facts.failed.map(|f| f.len())), (MOST_SOUND, Some(MOST_TEXT)));
    let all = vec![entry("a", Kind::File); MOST_ENTRIES + 5];
    assert_eq!(Bytes::new(&put(&all)).whole::<Vec<Entry>>().map(|v| v.len()), Some(MOST_ENTRIES));
    // Pictures that would be divided by, or are larger than what there is.
    for (width, height, clock, ticks) in [(0, 1, 1, 1), (1, 0, 1, 1), (769, 1, 1, 1), (1, 577, 1, 1), (1, 1, 0, 1), (1, 1, 1, 0), (usize::MAX, 2, 1, 1)] {
        assert_eq!(Bytes::new(&put(&Video { width, height, clock, ticks })).whole::<Video>(), None);
    }
    let read = |from, len| Bytes::new(&put(&Wish::Read { file: "a".into(), from, len })).whole::<Wish>();
    assert!(read(0, MOST).is_some() && read(0, MOST + 1).is_none() && read(u64::MAX, 1).is_none());
    // A length without anything behind it asks for no memory.
    let mut lies = vec![];
    usize::MAX.put(&mut lies);
    assert_eq!(Bytes::new(&lies).whole::<Vec<u8>>(), None);
    assert_eq!(Bytes::new(&lies).whole::<String>(), None);
}

#[test]
fn names_of_files_are_short() {
    let came = Bytes::new(&put(&entry(&"ü".repeat(200), Kind::File))).whole::<Entry>().unwrap();
    assert_eq!(came.name, "ü".repeat(MOST_NAME / 2));
    // As a guest may write it by itself.
    let mut long = vec![1];
    ("x".repeat(MOST_NAME + 1), (0u64, 0u64)).put(&mut long);
    assert_eq!(Bytes::new(&long).whole::<Entry>(), None);
}

#[test]
fn numbers_of_nothing_are_refused() {
    assert_eq!(Bytes::new(&[1, 1, 0, 200]).whole::<Asked<Entry>>(), None);
    assert_eq!(Bytes::new(&[90]).whole::<Kind>(), None);
    // Any byte is a yes, but 0.
    assert_eq!(Bytes::new(&[90]).whole::<bool>(), Some(true));
    // A guest says which ROMs are missing by their places in a list: one that isn't there is none.
    let mut strange = report(None, Err(Error::Roms(vec![])));
    let Err(why) = &mut strange.done else { panic!() };
    let mut bytes = vec![1];
    [1, usize::MAX].put(&mut bytes);
    *why = Bytes::new(&bytes).whole().unwrap();
    assert_eq!(strange.done.map_err(Error::from), Err(Error::Roms(vec![])));
}

#[test]
fn a_journal_goes_in_whole_blocks() {
    let read = |file: &str, from, len| Wish::Read { file: file.into(), from, len }.is_in_blocks();
    assert!(read(JOURNAL, 1024, 512) && read("a.hdf", 3, 100));
    assert!(!read(JOURNAL, 0, 0) && !read(JOURNAL, 0, 100) && !read(JOURNAL, 100, 512));
    let write = |n| Wish::Write { file: JOURNAL.into(), from: 0, data: vec![0; n] }.is_in_blocks();
    assert!(write(1024) && !write(0) && !write(100));
}

#[test]
fn any_bytes_do_no_harm() {
    let mut n = 0x2545_F491_4F6C_DD1Du64;
    let mut any = move || {
        n ^= n << 13;
        n ^= n >> 7;
        n ^= n << 17;
        n as usize
    };
    let mut good: Vec<Vec<u8>> = wishes().into_iter().map(|w| put(&report(Some(w), Err(Error::Game("x".into()))))).collect();
    good.iter_mut().for_each(|g| g.truncate(600));
    good.push(put(&entries()));
    good.extend(faults().iter().map(|f| put(&Some(Poll::Ready(Err::<Entry, _>(f.clone()))))));
    let mut taken = 0;
    for round in 0..300_000 {
        let mut bytes = good[any() % good.len()].clone();
        match round % 4 {
            0 => bytes.iter_mut().for_each(|b| *b = any() as u8),
            1 => bytes.truncate(any() % (bytes.len() + 1)),
            _ => (0..1 + any() % 4).for_each(|_| {
                let at = any() % bytes.len();
                bytes[at] = [any() as u8, 0, 1, 0xFF][any() % 4];
            }),
        }
        let b = || Bytes::new(&bytes);
        if let Some(r) = Report::get(&mut b()) {
            assert!(r.sound.len() <= MOST_SOUND && r.facts.drives <= 4);
            taken += 1;
        }
        // Whatever comes out can be put again, and shown.
        if let Some(all) = b().whole::<Asked<Vec<Entry>>>() {
            assert!(!put(&all).is_empty() && !format!("{all:?}").is_empty());
            taken += 1;
        }
        taken += b().whole::<Asked<Entry>>().is_some() as u32 + b().whole::<Asked<Vec<u8>>>().is_some() as u32 + b().whole::<(bool, [Option<usize>; 4])>().is_some() as u32;
    }
    assert!(taken > 1000, "only {taken} were ever taken: this tests nothing");
}
