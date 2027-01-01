//! A tool as the kernel has it, without a processor: the test sets the registers, says that it asked, and looks at what became of it.

use flyback_process::*;
use std::collections::BTreeMap;

struct Memory {
    units: Vec<Option<Vec<u8>>>,
    places: BTreeMap<usize, (u16, Rights)>,
    now: u64,
    spare: usize,
}

impl Memory {
    fn new(units: usize) -> Self {
        Self { units: vec![None; units], places: BTreeMap::new(), now: 5_000_000, spare: 64 << 20 }
    }

    fn at(&mut self, at: u64) -> &mut u8 {
        let from = at as usize - BASE;
        let unit = self.places[&(from / UNIT)].0;
        &mut self.bytes(unit)[from % UNIT]
    }

    fn see(&mut self, at: u64, len: usize) -> Vec<u8> {
        (at..at + len as u64).map(|a| *self.at(a)).collect()
    }
}

impl Host for Memory {
    fn take(&mut self) -> Option<u16> {
        let i = self.units.iter().position(Option::is_none)?;
        self.units[i] = Some(vec![0; UNIT]);
        Some(i as u16)
    }
    fn give(&mut self, unit: u16) {
        assert!(self.places.values().all(|p| p.0 != unit), "given back, but still to be seen");
        assert!(self.units[unit as usize].take().is_some(), "given back twice");
    }
    fn room(&self) -> usize {
        self.units.iter().filter(|u| u.is_none()).count()
    }
    fn all(&self) -> usize {
        self.units.len()
    }
    fn bytes(&mut self, unit: u16) -> &mut [u8] {
        self.units[unit as usize].as_mut().unwrap()
    }
    fn map(&mut self, place: usize, unit: u16, rights: Rights) -> bool {
        assert!(place < PLACES && !(rights.write && rights.run) && self.units[unit as usize].is_some());
        self.places.insert(place, (unit, rights));
        true
    }
    fn unmap(&mut self, place: usize) {
        self.places.remove(&place).expect("wasn't there");
    }
    fn micros(&self) -> u64 {
        self.now
    }
    fn spare(&self) -> usize {
        self.spare
    }
}

/// Where the test puts what it wants to ask about: the zeros behind the data.
const SPARE: u64 = (BASE + 64 * UNIT + 0x20400) as u64;

/// Code at 0x1000, data at 0x20000 with 1 MB of zeros behind it.
fn program(kind: u16) -> Vec<u8> {
    let mut f = b"\x7fELF\x02\x01\x01".to_vec();
    f.resize(16, 0);
    let base = if kind == 2 { BASE as u64 + 0x10000 } else { 0 };
    for (n, len) in [(kind as u64, 2), (183, 2), (1, 4), (base + 0x1000, 8), (64, 8), (0, 8), (0, 4), (64, 2), (56, 2), (2, 2), (0, 2), (0, 2), (0, 2)] {
        f.extend(&n.to_le_bytes()[..len]);
    }
    for (flags, from, at, len, all) in [(5u32, 0u64, 0u64, 0x1100u64, 0x1100u64), (6, 0x1100, 0x20000, 0x100, 0x100000)] {
        f.extend(1u32.to_le_bytes());
        f.extend(flags.to_le_bytes());
        for n in [from, base + at, base + at, len, all, 0x10000] {
            f.extend(n.to_le_bytes());
        }
    }
    f.resize(0x1200, 0);
    f[0x1100..0x1105].copy_from_slice(b"data!");
    f
}

struct Bench {
    m: Memory,
    p: Process,
}

impl Bench {
    fn person(person: [bool; 3]) -> Self {
        let mut m = Memory::new(400);
        let begin = Begin { words: vec!["tool".into(), "a b".into()], values: vec!["HOME=/home".into()], folder: "/home".into(), person, size: (80, 25), now: 1_800_000_000, seed: [7; 32] };
        let p = Process::start(&mut m, &program(3), begin).unwrap();
        Self { m, p }
    }

    fn new() -> Self {
        Self::person([false; 3])
    }

    fn put(&mut self, at: u64, bytes: &[u8]) -> u64 {
        for (i, b) in bytes.iter().enumerate() {
            let at = at + i as u64;
            if !self.m.places.contains_key(&((at as usize - BASE) / UNIT)) {
                assert_eq!(self.p.trap(&mut self.m, Trap::Memory { at, write: true, run: false }), Next::Go);
            }
            *self.m.at(at) = *b;
        }
        at
    }

    fn begin(&mut self, n: u64, words: &[u64]) -> Next {
        self.p.registers.x[..words.len()].copy_from_slice(words);
        self.p.registers.x[8] = n;
        self.p.trap(&mut self.m, Trap::Call)
    }

    /// Asks, with these answers from outside.
    fn with(&mut self, n: u64, words: &[u64], replies: impl IntoIterator<Item = Reply>) -> (i64, Vec<Want>) {
        let mut wants = Vec::new();
        let mut replies = replies.into_iter();
        let mut next = self.begin(n, words);
        while next == Next::Stop {
            wants.push(self.p.want().unwrap_or_else(|| panic!("{n} stops without a want: {:?}", self.p.end())));
            assert!(!self.p.is_ready());
            self.p.reply(replies.next().unwrap_or_else(|| panic!("no answer to {wants:?}")));
            assert!(self.p.is_ready());
            next = self.p.resume(&mut self.m);
        }
        assert!(replies.next().is_none(), "an answer that nobody wanted: {wants:?}");
        (self.p.registers.x[0] as i64, wants)
    }

    fn ask(&mut self, n: u64, words: &[u64]) -> i64 {
        self.with(n, words, []).0
    }

    fn open(&mut self, name: &str, flags: u64, replies: impl IntoIterator<Item = Reply>) -> i64 {
        let at = self.put(SPARE, format!("{name}\0").as_bytes());
        self.with(56, &[-100i64 as u64, at, flags, 0], replies).0
    }

    fn write(&mut self, n: i64, bytes: &[u8]) -> i64 {
        let at = self.put(SPARE + 0x1000, bytes);
        self.ask(64, &[n as u64, at, bytes.len() as u64])
    }
}

const HERE: u64 = -100i64 as u64;

fn file(size: u64) -> Reply {
    Reply::Entry(Entry { name: "a".into(), kind: Kind::File, size, time: 9 })
}

fn no(errno: i32) -> Reply {
    Reply::No(errno)
}

#[test]
fn it_begins_as_on_linux() {
    let mut b = Bench::new();
    let r = b.p.registers.clone();
    assert_eq!((r.pc, r.sp % 16), ((BASE + 64 * UNIT + 0x1000) as u64, 0));
    let number = |b: &mut Bench, i: u64| u64::from_le_bytes(b.m.see(r.sp + 8 * i, 8).try_into().unwrap());
    assert_eq!((number(&mut b, 0), number(&mut b, 3), number(&mut b, 5)), (2, 0, 0));
    for (i, text) in [(1, "tool\0"), (2, "a b\0"), (4, "HOME=/home\0")] {
        let at = number(&mut b, i);
        assert_eq!(b.m.see(at, text.len()), text.as_bytes());
    }
    // Its own table of parts, for the libc.
    let facts: BTreeMap<u64, u64> = (0..16).map(|i| (number(&mut b, 6 + 2 * i), number(&mut b, 7 + 2 * i))).collect();
    assert_eq!((facts[&3], facts[&5], facts[&6], facts[&9]), ((BASE + 64 * UNIT + 64) as u64, 2, UNIT as u64, r.pc));
    assert_eq!(b.m.see(SPARE - 0x400, 6), b"data!\0");
    // The program, its data and the top of the stack: the rest comes when it is needed.
    assert_eq!(b.p.used(), 3 * UNIT);
    let at = b.m.places[&64];
    assert_eq!(at.1, Rights { read: true, write: false, run: true });
}

#[test]
fn files_that_are_no_tools() {
    let start = |f: &[u8]| Process::start(&mut Memory::new(400), f, Begin::default()).err();
    assert_eq!((start(&program(3)), start(&program(2))), (None, None));
    let change = |at: usize, bytes: &[u8]| {
        let mut f = program(3);
        f[at..at + bytes.len()].copy_from_slice(bytes);
        start(&f)
    };
    for (at, bytes, why) in [
        (0, &b"#!/b"[..], Error::NoProgram), (18, &[62], Error::Other), (4, &[1], Error::Other), (64, &[3], Error::Shared), (64 + 4, &[7], Error::Both), (24, &[0xFF, 0xFF], Error::Damaged),
        (54, &[1], Error::Damaged), (56, &[200], Error::Damaged), (64 + 32, &[0xFF; 4], Error::Damaged), (120 + 40, &[0xFF; 8], Error::TooLarge), (16, &[2], Error::Fixed), (32, &[0xFF; 8], Error::Damaged),
    ] {
        assert_eq!(change(at, bytes), Some(why), "{at}");
    }
    // Two parts in one unit, side by side and one over the other.
    let second = |at: u64| change(120 + 4, &[&5u32.to_le_bytes()[..], &0x1100u64.to_le_bytes(), &at.to_le_bytes()].concat());
    assert_eq!([0x1100, 0x10FF, 0x1000, 0].map(second), [None, Some(Error::Damaged), Some(Error::Damaged), Some(Error::Damaged)]);
    let f = program(3);
    assert!((0..f.len()).step_by(7).all(|n| start(&f[..n]).is_some()));
    assert_eq!(Process::start(&mut Memory::new(2), &f, Begin::default()).err(), Some(Error::Full));
    // Whatever is in there: an error, or a program that only hurts itself.
    let mut random = 1u32;
    let mut next = || {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        random >> 8
    };
    for _ in 0..3000 {
        let mut f = f.clone();
        for _ in 0..1 + next() % 4 {
            let at = next() as usize % 0xB0;
            f[at] = next() as u8;
        }
        let _ = Process::start(&mut Memory::new(100), &f, Begin::default());
    }
}

#[test]
fn it_says_and_hears() {
    let mut b = Bench::new();
    assert_eq!(b.write(1, b"hello\n"), 6);
    assert_eq!(b.write(2, b"oh"), 2);
    assert_eq!(b.write(1, b"!"), 1);
    assert_eq!([b.p.news(), b.p.news(), b.p.news(), b.p.news()], [Some(News::Out(b"hello\n".into())), Some(News::Errors(b"oh".into())), Some(News::Out(b"!".into())), None]);
    let input = |data: &[u8], end| Reply::Input { data: data.into(), end };
    let read = [0, SPARE, 4];
    assert_eq!(b.with(63, &read, [input(b"abcdef", false)]), (4, vec![Want::Input { us: None, keys: true, lines: vec![] }]));
    assert_eq!((b.m.see(SPARE, 4), b.ask(63, &read)), (b"abcd".to_vec(), 2));
    assert_eq!((b.with(63, &read, [input(b"", true)]).0, b.ask(63, &read)), (0, 0));
    // Nobody listens: it waits, and says all of it in the end.
    let all = vec![b'x'; 70_000];
    assert_eq!(b.write(1, &all), 65_536);
    let at = SPARE + 0x1000;
    assert_eq!((b.begin(64, &[1, at, 10]), b.p.want(), b.p.is_ready()), (Next::Stop, None, false));
    assert!(b.p.news().is_some() && b.p.is_ready());
    assert_eq!((b.p.resume(&mut b.m), b.p.registers.x[0]), (Next::Go, 10));
}

/// Whoever hears it takes all of it in one turn, so it can't be many small things.
#[test]
fn it_says_little_at_once() {
    let mut b = Bench::person([true; 3]);
    let (dot, mode) = (b.put(SPARE, b"."), SPARE + 0x100);
    assert_eq!(b.ask(29, &[0, 0x5401, mode]), 0);
    let before = b.m.see(mode, 36);
    let mut raw = before.clone();
    // ICANON
    raw[12] ^= 2;
    for says in [false, true] {
        for i in 0..200_000 {
            b.put(mode, if i % 2 == 0 { &raw } else { &before });
            assert_eq!(b.ask(29, &[0, 0x5402, mode]), 0);
            if says && b.begin(64, &[1 + i % 2, dot, 1]) == Next::Stop {
                break;
            }
        }
        let n = std::iter::from_fn(|| b.p.news()).count();
        assert!(n < 3000, "{n}");
    }
}

#[test]
fn files_are_read_in_large_pieces() {
    let mut b = Bench::new();
    let n = b.open("list.txt", 0, [file(100_000)]);
    assert_eq!(n, 3);
    let (got, wants) = b.with(63, &[3, SPARE, 1000], [Reply::Bytes(vec![1; 65536])]);
    assert_eq!((got, &wants[..]), (1000, &[Want::Read { path: "/home/list.txt".into(), from: 0, len: 65536 }][..]));
    assert_eq!(b.ask(63, &[3, SPARE, 1000]), 1000);
    assert_eq!((b.ask(62, &[3, -10i64 as u64, 2]), b.with(63, &[3, SPARE, 1000], [Reply::Bytes(vec![2; 100_000 - 65536])]).0), (99_990, 10));
    assert_eq!((b.ask(63, &[3, SPARE, 1000]), b.ask(64, &[3, SPARE, 1])), (0, -9));
    // The same through another number, which has the same place in it.
    assert_eq!((b.ask(23, &[3]), b.ask(62, &[4, 5, 0]), b.ask(62, &[3, 0, 1])), (4, 5, 5));
    assert_eq!((b.ask(57, &[3]), b.ask(57, &[4]), b.ask(57, &[4])), (0, 0, -9));
    assert_eq!((b.open("x", 0, [no(errno::NOENT)]), b.open("/home", 1, [Reply::Entry(Entry { name: "home".into(), kind: Kind::Folder, size: 0, time: 0 })])), (-2, -21));
}

const CREATE: u64 = 0x40;
const EMPTY: u64 = 0x200;
const APPEND: u64 = 0x400;

#[test]
fn a_file_is_stored_as_a_whole() {
    let mut b = Bench::new();
    let n = b.open("new", 1 | CREATE | EMPTY, [Reply::Done]);
    b.write(n, b"0123456789");
    b.ask(62, &[n as u64, 2, 0]);
    b.write(n, b"ab");
    // It finds its own file, though it isn't there yet.
    let at = b.put(SPARE, b"new\0");
    assert_eq!(b.ask(79, &[HERE, at, SPARE + 512, 0]), 0);
    assert_eq!(b.m.see(SPARE + 512 + 48, 1), [10]);
    let m = b.open("NEW", 0, []);
    assert_eq!((b.ask(63, &[m as u64, SPARE, 20]), b.m.see(SPARE, 10)), (10, b"01ab456789".to_vec()));
    assert_eq!(b.ask(57, &[n as u64]), 0);
    assert_eq!(b.with(57, &[m as u64], [Reply::Done]), (0, vec![Want::Save { path: "/home/new".into(), data: b"01ab456789".into() }]));
    // One that is there: something in the middle of it, and at its end.
    let n = b.open("old", 2, [file(5), Reply::Bytes(b"abcde".into())]);
    b.write(n, b"X");
    let m = b.open("old", 1 | APPEND, []);
    b.write(m, b"Y");
    // Only the last number that is closed stores it, or `fsync` before.
    assert_eq!((b.with(82, &[n as u64], [Reply::Done]).1.len(), b.ask(82, &[n as u64])), (1, 0));
    b.write(m, b"Z");
    assert_eq!(b.ask(57, &[n as u64]), 0);
    assert_eq!(b.with(57, &[m as u64], [no(errno::NOSPC)]), (-28, vec![Want::Save { path: "/home/old".into(), data: b"XbcdeYZ".into() }]));
    // Nothing changed, nothing stored; and one that is new has to be new.
    let n = b.open("old", 2, [file(1), Reply::Bytes(b"a".into())]);
    assert_eq!((b.ask(57, &[n as u64]), b.open("old", 1 | CREATE | 0x80, [file(1)])), (0, -17));
    // Removed while it is open: nobody else ever sees it.
    let n = b.open("tmp", 2 | CREATE | EMPTY, [Reply::Done]);
    let at = b.put(SPARE, b"tmp\0");
    b.write(n, b"secret");
    assert_eq!((b.with(35, &[HERE, at, 0], [no(errno::NOENT)]).0, b.ask(57, &[n as u64])), (0, 0));
}

#[test]
fn large_files_go_in_pieces() {
    let mut b = Bench::new();
    let n = b.open("big", 1 | CREATE | EMPTY, [Reply::Done]) as u64;
    let at = b.put(SPARE, &[5; 0x8000]);
    let (mut stored, mut from) = (0, 0);
    let mut look = |wants: Vec<Want>| {
        for want in wants {
            let Want::More { from: at, data, behind, .. } = want else { panic!() };
            assert!(at == stored && !behind && data.iter().all(|b| *b == 5));
            stored += data.len() as u64;
        }
    };
    while from < 9 << 20 {
        let next = b.begin(64, &[n, at, 0x8000]);
        if next == Next::Stop {
            look(vec![b.p.want().unwrap()]);
            b.p.reply(Reply::Done);
            assert_eq!(b.p.resume(&mut b.m), Next::Go);
        }
        assert_eq!(b.p.registers.x[0], 0x8000);
        from += 0x8000;
    }
    // Back isn't possible any more.
    assert_eq!((b.ask(62, &[n, 0, 0]), b.ask(64, &[n, at, 1]), b.ask(62, &[n, 0, 2])), (0, -27, from as i64));
    let (done, wants) = b.with(57, &[n], [Reply::Done]);
    assert!(done == 0 && matches!(wants[0], Want::More { last: true, .. }));
    look(wants);
    assert_eq!(stored, from);
    // A long one that only grows.
    let n = b.open("log", 1 | APPEND, [file(50 << 20)]);
    b.write(n, b"line\n");
    assert_eq!(b.with(57, &[n as u64], [Reply::Done]).1, [Want::More { path: "/home/log".into(), from: 50 << 20, behind: true, data: b"line\n".into(), last: true }]);
    assert_eq!(b.open("log", 2, [file(50 << 20)]), -27);
}

/// What is kept for it is the kernel's memory, which must never run out.
#[test]
fn what_is_kept_for_it_has_an_end() {
    let folder = || Reply::Entry(Entry { name: "d".into(), kind: Kind::Folder, size: 0, time: 0 });
    let names = |n: usize| Reply::Entries((0..n).map(|i| Entry { name: format!("{i}"), kind: Kind::File, size: 0, time: 0 }).collect());
    let list = |b: &mut Bench, n: i64, names: Vec<Reply>| {
        b.put(SPARE + 0x2000, &[0]);
        b.with(61, &[n as u64, SPARE + 0x2000, 1000], names).0
    };
    // One folder may be large, and several small ones may be open, but not many large ones.
    let mut b = Bench::new();
    let all: Vec<i64> = (0..6).map(|_| b.open("d", 0x4000, [folder()])).collect();
    assert!(list(&mut b, all[0], vec![names(10)]) > 0 && list(&mut b, all[1], vec![names(30_000)]) > 0);
    assert_eq!(list(&mut b, all[2], vec![]), -12);
    assert!(list(&mut b, all[1], vec![]) > 0);
    assert_eq!(b.ask(57, &[all[1] as u64]), 0);
    assert!(list(&mut b, all[2], vec![names(10)]) > 0);
    b.m.spare = 0;
    assert_eq!(list(&mut b, all[3], vec![]), -12);
    // Of the files that it reads only so many have their last piece here: the others are asked for again.
    let mut b = Bench::new();
    let n: Vec<i64> = (0..100).map(|i| b.open(&format!("f{i}"), 0, [file(1 << 20)])).collect();
    let piece = || [Reply::Bytes(vec![1; 64 << 10])];
    for n in &n {
        assert_eq!(b.with(63, &[*n as u64, SPARE, 10], piece()).0, 10);
    }
    assert_eq!((b.ask(63, &[n[99] as u64, SPARE, 10]), b.with(63, &[n[0] as u64, SPARE, 10], piece()).0), (10, 10));
    // No new file grows while the kernel has too little itself.
    let mut b = Bench::new();
    let n = b.open("new", 1 | CREATE | EMPTY, [Reply::Done]);
    assert_eq!(b.write(n, b"some"), 4);
    b.m.spare = 1000;
    assert_eq!((b.ask(46, &[n as u64, 2000]), b.ask(46, &[n as u64, 500])), (-28, 0));
}

#[test]
fn its_end_stores_what_is_open() {
    let mut b = Bench::new();
    for name in ["a", "b"] {
        let n = b.open(name, 1 | CREATE | EMPTY, [Reply::Done]);
        b.write(n, name.as_bytes());
    }
    assert_eq!(b.begin(94, &[300]), Next::Stop);
    for (path, reply) in [("/home/a", no(errno::NOSPC)), ("/home/b", Reply::Done)] {
        assert_eq!((b.p.want(), b.p.end()), (Some(Want::Save { path: path.into(), data: path.as_bytes()[6..].into() }), None));
        b.p.reply(reply);
        b.p.resume(&mut b.m);
    }
    assert_eq!((b.p.news(), b.p.end(), b.p.is_ready()), (Some(News::Errors(b"tool: /home/a couldn't be stored\n".into())), Some(&End { code: 44, why: None }), false));
}

#[test]
fn faults_end_only_the_tool() {
    for (trap, code, why) in [
        (Trap::Memory { at: 8, write: false, run: false }, 139, "read at 0x8, an address that is empty (at 0x1000)"),
        (Trap::Memory { at: BASE as u64 + 0x400000, write: true, run: false }, 139, "wrote at 0x200400000, what isn't its own (at 0x1000)"),
        (Trap::Memory { at: 0x80000, write: false, run: true }, 139, "went on at 0x80000, what isn't its own (at 0x1000)"),
        (Trap::Code, 132, "an instruction that it can't use (at 0x1000)"),
        (Trap::Gives, 133, "gave up (at 0x1000)"),
    ] {
        let mut b = Bench::new();
        assert_eq!(b.p.trap(&mut b.m, trap), Next::Stop);
        assert_eq!(b.p.end(), Some(&End { code, why: Some(why.into()) }));
        assert!(!b.p.is_ready());
    }
    // `abort`, unless it says that it does something itself.
    let mut b = Bench::new();
    let at = b.put(SPARE, &BASE.to_le_bytes());
    assert_eq!((b.ask(134, &[15, at, 0, 8]), b.ask(129, &[1, 15])), (0, 0));
    assert_eq!((b.begin(131, &[1, 1, 6]), b.p.end().unwrap().code), (Next::Stop, 134));
}

#[test]
fn memory_comes_when_it_is_touched() {
    let mut b = Bench::new();
    let used = b.p.used();
    let start = b.ask(214, &[0]) as u64;
    assert_eq!(b.ask(214, &[start + 100_000]) as u64, start + 100_000);
    assert_eq!(b.ask(214, &[u64::MAX]) as u64, start + 100_000);
    let map = |b: &mut Bench, len: u64| b.ask(222, &[0, len, 3, 0x22, u64::MAX, 0]);
    let a = map(&mut b, 1 << 20) as u64;
    let c = map(&mut b, 1 << 20) as u64;
    assert_eq!((c - a, b.p.used()), (1 << 20, used));
    b.put(a + 5, b"keep");
    assert_eq!(b.p.used(), used + UNIT);
    // Larger: it has to move, and its bytes come along.
    assert_eq!(b.ask(216, &[a, 1 << 20, 2 << 20, 0]), -12);
    let d = b.ask(216, &[a, 1 << 20, 2 << 20, 1]) as u64;
    assert!(d > c);
    assert_eq!((b.m.see(d + 5, 4), b.p.used()), (b"keep".to_vec(), used + UNIT));
    assert_eq!((b.ask(215, &[d, 2 << 20]), b.p.used()), (0, used));
    assert_eq!(b.p.trap(&mut b.m, Trap::Memory { at: d, write: false, run: false }), Next::Stop);
    // No code of its own, no files, more than there is.
    let mut b = Bench::new();
    assert_eq!((b.ask(222, &[0, 4096, 7, 0x22, 0, 0]), b.ask(222, &[0, 4096, 1, 2, 3, 0]), map(&mut b, 1 << 40), map(&mut b, 0)), (-13, -19, -12, -22));
    // It hears at once that there isn't enough: also with what it has only been promised, and what it only wants to write to later.
    assert_eq!(map(&mut b, 256 << 20), -12);
    let none = b.ask(222, &[0, 256 << 20, 0, 0x22, u64::MAX, 0]);
    assert!(none > 0);
    assert_eq!((b.ask(226, &[none as u64, 256 << 20, 3]), b.ask(226, &[none as u64, 1 << 20, 3])), (-12, 0));
    let a = map(&mut b, 15 << 20) as u64;
    assert_eq!(map(&mut b, 15 << 20), -12);
    let top = b.ask(214, &[0]);
    assert_eq!(b.ask(214, &[top as u64 + (15 << 20)]), top);
    // Others may be quicker: then it ends.
    while b.m.room() > 10 {
        b.m.take();
    }
    let mut at = a;
    while b.p.trap(&mut b.m, Trap::Memory { at, write: true, run: false }) == Next::Go {
        at += UNIT as u64;
    }
    assert_eq!(b.p.end().unwrap(), &End { code: 137, why: Some("there is no more memory".into()) });
}

/// `sysinfo`: what all tools share, and what is left of it for this one.
#[test]
fn how_much_memory_there_is() {
    let mut b = Bench::new();
    let look = |b: &mut Bench| {
        assert_eq!(b.ask(179, &[SPARE]), 0);
        let all = b.m.see(SPARE, 112);
        assert_eq!((all[0], all[104]), (5, 1));
        [32, 40].map(|at| u64::from_le_bytes(all[at..at + 8].try_into().unwrap()) as usize / UNIT)
    };
    b.put(SPARE, &[7; 112]);
    let [whole, free] = look(&mut b);
    // Its own data that it has not touched yet is taken already.
    assert!(whole == b.m.units.len() && free <= b.m.room() && free > b.m.room() - 32, "{whole} {free}");
    // What it has ordered counts, touched or not, and it gets no more than that.
    let map = |b: &mut Bench, units: usize| b.ask(222, &[0, (units * UNIT) as u64, 3, 0x22, u64::MAX, 0]);
    assert!(map(&mut b, 20) > 0);
    assert_eq!(look(&mut b), [whole, free - 20]);
    assert!(map(&mut b, free - 19) == -12 && map(&mut b, free - 20) > 0);
    assert_eq!(look(&mut b), [whole, 0]);
    assert_eq!(b.ask(179, &[1]), -14);
}

/// What was code once, or is now, never becomes memory to write to, however its places are taken again.
#[test]
fn nothing_can_be_written_and_run() {
    let run = Rights { read: true, write: false, run: true };
    let mut m = Memory::new(400);
    // Only the part with code, so that the heap begins right behind it.
    let mut f = program(3);
    f[56] = 1;
    let p = Process::start(&mut m, &f, Begin::default()).unwrap();
    let mut b = Bench { m, p };
    let (code, unit) = ((BASE + 64 * UNIT) as u64, UNIT as u64);
    assert_eq!(b.m.places[&64].1, run);
    let start = b.ask(214, &[0]) as u64;
    assert_eq!(start, code + unit);
    let larger = b.ask(216, &[code, unit, 3 * unit, 0]);
    let end = b.ask(214, &[start + 2 * unit]) as u64;
    for at in [start, start + unit] {
        for (write, run) in [(true, false), (false, true)] {
            if b.p.end().is_none() {
                b.p.trap(&mut b.m, Trap::Memory { at, write, run });
            }
        }
    }
    assert!(b.m.places.values().all(|p| !(p.1.write && p.1.run)), "{larger} {end:#x}");
}

#[test]
fn a_terminal() {
    let mut b = Bench::person([true, true, true]);
    assert_eq!((b.ask(29, &[1, 0x5413, SPARE]), b.m.see(SPARE, 4)), (0, vec![25, 0, 80, 0]));
    assert_eq!(b.ask(29, &[0, 0x5401, SPARE]), 0);
    // A line at a time, though there are more.
    let lines = Reply::Input { data: b"one\ntwo\n".into(), end: false };
    assert_eq!((b.with(63, &[0, SPARE + 100, 50], [lines]).0, b.ask(63, &[0, SPARE + 100, 50])), (4, 4));
    // Ctrl+D ends only this reading.
    let end = || Reply::Input { data: vec![], end: true };
    assert_eq!((b.with(63, &[0, SPARE + 100, 50], [end()]).0, b.with(63, &[0, SPARE + 100, 50], [end()]).0), (0, 0));
    let local = SPARE + 12;
    let before = *b.m.at(local);
    b.put(local, &[before & !(2 | 8)]);
    assert_eq!(b.ask(29, &[0, 0x5402, SPARE]), 0);
    assert_eq!(b.p.news(), Some(News::Mode(Mode { raw: true, echo: false, ..Mode::default() })));
    assert_eq!((b.with(63, &[0, SPARE + 100, 50], [Reply::Input { data: b"\r".into(), end: false }]).0, b.m.see(SPARE + 100, 1)), (1, b"\n".to_vec()));
    // The newer calls, as glibc has them: the same, and speeds behind it.
    b.put(SPARE, &[0xFF; 48]);
    assert_eq!((b.ask(29, &[0, 0x802C_542A, SPARE]), b.m.see(SPARE + 36, 12)), (0, [&38400u32.to_le_bytes()[..], &38400u32.to_le_bytes(), &[0xFF; 4]].concat()));
    for (call, raw) in [(0x402C_542B, false), (0x402C_542C, true), (0x402C_542D, false), (0x402C_542B, true)] {
        b.put(local, &[if raw { before & !(2 | 8) } else { before }]);
        assert_eq!((b.ask(29, &[0, call, SPARE]), b.p.news()), (0, Some(News::Mode(Mode { raw, echo: !raw, ..Mode::default() }))));
    }
    // `poll` for a tenth of a second.
    b.put(SPARE + 200, &[0, 0, 0, 0, 1, 0, 0, 0]);
    b.put(SPARE + 208, &[0u64.to_le_bytes(), 100_000_000u64.to_le_bytes()].concat());
    let poll = [SPARE + 200, 1, SPARE + 208, 0];
    assert_eq!(b.with(73, &poll, [Reply::Input { data: vec![], end: false }]), (0, vec![Want::Input { us: Some(100_000), keys: true, lines: vec![] }]));
    assert_eq!((b.with(73, &poll, [Reply::Input { data: b"q".into(), end: false }]).0, b.m.see(SPARE + 206, 1), b.ask(63, &[0, SPARE, 1])), (1, vec![1], 1));
    assert_eq!(b.with(101, &[SPARE + 208, 0], [Reply::Done]).1, [Want::Wait { us: 100_000 }]);
    let mut b = Bench::new();
    assert_eq!((b.ask(29, &[1, 0x5413, SPARE]), b.open("/dev/tty", 2, [no(errno::NOENT)])), (-25, -2));
}

#[test]
fn folders_and_clocks() {
    let mut b = Bench::new();
    let folder = |name: &str| Entry { name: name.into(), kind: Kind::Folder, size: 0, time: 0 };
    let n = b.open(".", 0x4000, [Reply::Entry(folder("home"))]) as u64;
    let (len, wants) = b.with(61, &[n, SPARE, 4096], [Reply::Entries(vec![folder("bin"), Entry { name: "a long name.txt".into(), kind: Kind::File, size: 1, time: 1 }])]);
    assert_eq!(wants, [Want::List("/home".into())]);
    let bytes = b.m.see(SPARE, len as usize);
    let (mut names, mut rest) = (Vec::new(), &bytes[..]);
    while !rest.is_empty() {
        let (one, more) = rest.split_at(rest[16] as usize);
        names.push((one[18], String::from_utf8(one[19..].split(|b| *b == 0).next().unwrap().into()).unwrap()));
        rest = more;
    }
    assert_eq!(names, [(4, ".".into()), (4, "..".into()), (4, "bin".into()), (8, "a long name.txt".into())]);
    assert_eq!(b.ask(61, &[n, SPARE, 4096]), 0);
    let at = b.put(SPARE, b"../games\0");
    assert_eq!((b.with(49, &[at], [Reply::Entry(folder("games"))]).0, b.ask(17, &[SPARE, 100]), b.m.see(SPARE, 7)), (0, 7, b"/games\0".to_vec()));
    b.m.now += 2_500_000;
    b.ask(113, &[0, SPARE]);
    assert_eq!(b.m.see(SPARE, 16), [1_800_000_002u64.to_le_bytes(), 500_000_000u64.to_le_bytes()].concat());
    b.ask(113, &[1, SPARE]);
    assert_eq!(b.m.see(SPARE, 8), 7u64.to_le_bytes());
}

#[test]
fn nonsense_does_no_harm() {
    let mut random = 3u64;
    let mut next = move || {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random
    };
    for round in 0..300 {
        let mut b = Bench::person([round % 2 == 0; 3]);
        b.put(SPARE, b"/a/b\0\x01\0\0");
        for _ in 0..200 {
            let mut word = || match next() % 7 {
                0 => next() % 8,
                1 => next(),
                2 => SPARE + next() % 64,
                3 => HERE,
                4 => u64::MAX - next() % 5000,
                5 => BASE as u64 + next() % (PLACES * UNIT) as u64 / 0x10000 * 0x10000,
                _ => 1 << (next() % 64),
            };
            let words = [word(), word(), word(), word(), word(), word()];
            let n = next() % 300;
            let mut state = b.begin(n, &words);
            let mut turns = 0;
            while state == Next::Stop {
                if b.p.end().is_some() || turns > 30 {
                    break;
                }
                turns += 1;
                while b.p.news().is_some() {}
                if b.p.want().is_some() {
                    b.p.reply(match next() % 8 {
                        0 => Reply::Done,
                        1 => Reply::No(next() as i32),
                        2 => file(next() >> (next() % 64)),
                        3 => Reply::Entry(Entry { name: "x".into(), kind: Kind::Folder, size: 0, time: 0 }),
                        4 => Reply::Entries(vec![]),
                        5 => Reply::Bytes(vec![0; next() as usize % 70_000]),
                        6 => Reply::Input { data: b"some\n".into(), end: false },
                        _ => Reply::Input { data: vec![], end: next() % 2 == 0 },
                    });
                }
                state = b.p.resume(&mut b.m);
            }
            if b.p.end().is_some() {
                break;
            }
        }
    }
}

#[test]
fn it_calls_others() {
    let mut b = Bench::new();
    for wrong in ["/dev/tcp/host", "/dev/tcp/host/", "/dev/tcp/host/0", "/dev/tcp/host/65536", "/dev/tcp//80", "/dev/tls/host/80/x"] {
        assert_eq!(b.open(wrong, 2, []), -errno::NOENT as i64, "{wrong}");
    }
    assert_eq!(b.open("/dev/tls/example.org/443", 2, [no(errno::CONNREFUSED)]), -errno::CONNREFUSED as i64);
    let n = b.open("/dev/tcp/example.org/80", 2, [Reply::Line(7)]) as u64;
    let hears = |us| Want::Input { us, keys: false, lines: vec![7] };
    let came = |data: &[u8], end| Reply::Came { line: 7, data: data.into(), end };
    b.put(SPARE, b"hello");
    assert_eq!(b.with(64, &[n, SPARE, 5], [Reply::Done]), (5, vec![Want::Send { line: 7, data: b"hello".into() }]));
    assert_eq!(b.with(64, &[n, SPARE, 5], [no(errno::PIPE)]).0, -errno::PIPE as i64);
    assert_eq!(b.with(63, &[n, SPARE, 3], [came(b"abcde", false)]), (3, vec![hears(None)]));
    assert_eq!((b.m.see(SPARE, 3), b.ask(63, &[n, SPARE, 3])), (b"abc".to_vec(), 2));
    // It doesn't want to wait.
    assert_eq!(b.ask(25, &[n, 4, 0x802]), 0);
    assert_eq!(b.with(63, &[n, SPARE, 3], [Reply::Input { data: vec![], end: false }]), (-errno::AGAIN as i64, vec![hears(Some(0))]));
    // `poll` for the keys and for it: only one has something.
    let polls = |b: &mut Bench| b.put(SPARE + 200, &[&[0, 0, 0, 0, 1, 0, 0, 0], &(n as u32).to_le_bytes()[..], &[1, 0, 0, 0]].concat());
    polls(&mut b);
    let poll = [SPARE + 200, 2, 0, 0];
    assert_eq!(b.with(73, &poll, [came(b"x", false)]), (1, vec![Want::Input { us: None, keys: true, lines: vec![7] }]));
    assert_eq!((b.m.see(SPARE + 206, 1), b.m.see(SPARE + 214, 1)), (vec![0], vec![1]));
    // It has it still, and doesn't ask for that again.
    polls(&mut b);
    assert_eq!(b.ask(73, &poll), 1);
    // The same with `select`.
    b.put(SPARE + 300, &(1u64 | 1 << n).to_le_bytes());
    assert_eq!((b.ask(72, &[n + 1, SPARE + 300, 0, 0, 0, 0]), b.m.see(SPARE + 300, 1)), (1, vec![1 << n]));
    assert_eq!((b.ask(63, &[n, SPARE, 3]), b.with(63, &[n, SPARE, 3], [came(b"", true)]).0, b.ask(63, &[n, SPARE, 3])), (1, 0, 0));
    // Two numbers for it: only with the second one it hangs up.
    let m = b.ask(23, &[n]) as u64;
    assert_eq!((b.ask(57, &[n]), b.with(57, &[m], [Reply::Done]), b.ask(57, &[m])), (0, (0, vec![Want::HangUp(7)]), -errno::BADF as i64));
}

/// The call for Flyback's own programs: words there, an answer back, in a second step if there was no room for it.
#[test]
fn what_beams_own_say() {
    let mut b = Bench::new();
    let (said, room) = (b.put(SPARE, b"hello"), SPARE + 0x1000);
    b.put(room, b"........");
    let answer = |text: &[u8]| [Reply::Flyback(text.into())];
    assert_eq!(b.with(FLYBACK, &[said, 5, room, 8], answer(b"yes")), (3, vec![Want::Flyback(b"hello".into())]));
    assert_eq!(b.m.see(room, 5), b"yes..");
    assert_eq!(b.with(FLYBACK, &[said, 5, room, 2], answer(b"longer")).0, 6);
    assert_eq!(b.m.see(room, 5), b"yes..");
    assert_eq!((b.ask(FLYBACK, &[0, 0, room, 8]), b.m.see(room, 7)), (6, b"longer.".into()));
    // Once.
    assert_eq!(b.ask(FLYBACK, &[0, 0, room, 8]), 0);
    assert_eq!(b.with(FLYBACK, &[said, 5, room, 8], [Reply::No(errno::NOSYS)]).0, -(errno::NOSYS as i64));
    for (at, len, no) in [(said, MOST_FLYBACK as u64 + 1, errno::NOMEM), (said, u64::MAX, errno::NOMEM), (0, 5, errno::FAULT)] {
        assert_eq!(b.ask(FLYBACK, &[at, len, room, 8]), -(no as i64), "{at:#x} {len}");
    }
    assert_eq!(b.with(FLYBACK, &[said, 5, 16, 8], answer(b"yes")).0, -(errno::FAULT as i64));
}
