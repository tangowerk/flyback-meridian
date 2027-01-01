//! Programs that people bring: their file, and what they ask Beam for. The kernel's part of the memory is made up here, and looks whether all is in order.

use super::{Input, KB, MB};
use crate::Target;
use luneo_beam_process::{BASE, Begin, Entry, Host, Kind, Next, PLACES, Process, Reply, Rights, Trap, UNIT, Want};
use std::collections::BTreeMap;

pub const ALL: &[Target] = &[
    Target { name: "program", seeds: files, run: program, longest: 4 * KB, memory: 16 * MB, cases: 2000 },
    Target { name: "calls", seeds: calls, run: call, longest: 4 * KB, memory: 48 * MB, cases: 2000 },
];

const UNITS: usize = 60;

#[derive(Default)]
struct Memory {
    units: BTreeMap<u16, Vec<u8>>,
    places: BTreeMap<usize, (u16, Rights)>,
    now: u64,
}

impl Host for Memory {
    fn take(&mut self) -> Option<u16> {
        let unit = (0..UNITS as u16).find(|u| !self.units.contains_key(u))?;
        self.units.insert(unit, vec![0; UNIT]);
        Some(unit)
    }

    fn give(&mut self, unit: u16) {
        assert!(self.places.values().all(|p| p.0 != unit), "given back, but still to be seen");
        assert!(self.units.remove(&unit).is_some(), "given back twice");
    }

    fn room(&self) -> usize {
        UNITS - self.units.len()
    }

    fn all(&self) -> usize {
        UNITS
    }

    fn bytes(&mut self, unit: u16) -> &mut [u8] {
        self.units.get_mut(&unit).expect("nobody's")
    }

    fn map(&mut self, place: usize, unit: u16, rights: Rights) -> bool {
        assert!(place < PLACES && self.units.contains_key(&unit));
        assert!(!(rights.write && rights.run), "to be written and run");
        assert!(self.places.iter().all(|(p, (u, _))| *p == place || *u != unit), "seen twice");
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
        8 * MB
    }
}

/// Code, and data with room behind it, or only code.
fn file(kind: u16, parts: u16) -> Vec<u8> {
    let mut f = b"\x7fELF\x02\x01\x01".to_vec();
    f.resize(16, 0);
    let base = if kind == 2 { BASE as u64 + 0x10000 } else { 0 };
    for (n, len) in [(kind as u64, 2), (183, 2), (1, 4), (base + 0x1000, 8), (64, 8), (0, 8), (0, 4), (64, 2), (56, 2), (parts as u64, 2), (0, 2), (0, 2), (0, 2)] {
        f.extend(&n.to_le_bytes()[..len]);
    }
    for (flags, from, at, len, all) in [(5u32, 0u64, 0u64, 0x1100u64, 0x1100u64), (6, 0x1100, 0x20000, 0x100, 0x50000)] {
        f.extend(1u32.to_le_bytes());
        f.extend(flags.to_le_bytes());
        for n in [from, base + at, base + at, len, all, 0x10000] {
            f.extend(n.to_le_bytes());
        }
    }
    f
}

fn files() -> Vec<Vec<u8>> {
    vec![file(3, 2), file(2, 2), file(3, 1), file(2, 1)]
}

fn begin(data: &[u8], m: &mut Memory, person: bool) -> Option<Process> {
    let mut data = data.to_vec();
    data.resize(0x1200, 0);
    let begin = Begin { words: vec!["tool".into(), "a".into()], values: vec!["HOME=/home".into()], folder: "/home".into(), person: [person; 3], size: (80, 25), now: 1_800_000_000, seed: [7; 32] };
    Process::start(m, &data, begin).ok()
}

fn program(data: &[u8]) {
    let mut m = Memory::default();
    if let Some(p) = begin(data, &mut m, false) {
        assert!(p.used() <= UNITS * UNIT);
    }
}

/// Those that there are, and one that there isn't.
const CALLS: [u8; 64] = [
    17, 23, 24, 25, 29, 34, 35, 36, 38, 46, 48, 49, 50, 52, 56, 57, 61, 62, 63, 64, 65, 66, 67, 68, 72, 73, 78, 79, 80, 82, 93, 94, 96, 98, 99, 101, 113, 114, 115, 122, 124, 129, 130, 131, 134, 135, 153, 160, 165, 169, 172, 174, 178, 198, 214, 215, 216,
    222, 226, 233, 71, 88, 43, 255,
];

/// Each call: its place in the table, then six words, each a byte that says which kind of number, and some more. Before it something for its memory.
fn calls() -> Vec<Vec<u8>> {
    let at = |n: u8| CALLS.iter().position(|c| *c == n).unwrap_or(0) as u8;
    let one = |n: u8, words: &[[u8; 2]]| {
        let mut all = vec![at(n)];
        (0..6).for_each(|i| all.extend(words.get(i).copied().unwrap_or([0, 0])));
        all
    };
    let put = |text: &[u8]| [&[0xF0, text.len() as u8][..], text].concat();
    let begin = |kind: u8| vec![kind];
    let (here, name, flags) = ([3, 0], [2, 0], |n| [6, n]);
    vec![
        [begin(0), put(b"a\0"), one(56, &[here, name, flags(6), [0, 0]]), one(64, &[[0, 3], [2, 0], [0, 200]]), one(62, &[[0, 3], [0, 0], [0, 0]]), one(63, &[[0, 3], [2, 1], [0, 100]]), one(57, &[[0, 3]])].concat(),
        [begin(1), put(b"/d\0"), one(56, &[here, name, flags(14), [0, 0]]), one(61, &[[0, 3], [2, 8], [6, 12]]), one(61, &[[0, 3], [2, 8], [6, 12]]), one(57, &[[0, 3]]), one(34, &[here, name]), one(35, &[here, name])].concat(),
        [begin(2), one(222, &[[0, 0], [6, 17], [0, 3], [0, 0x22], [4, 0], [0, 0]]), one(214, &[[0, 0]]), one(216, &[[5, 64], [6, 16], [6, 17], [0, 1]]), one(214, &[[5, 66]]), one(226, &[[5, 65], [6, 16], [0, 1]]), one(215, &[[5, 64], [6, 16]])].concat(),
        [begin(3), put(b"/dev/tcp/host/80\0"), one(56, &[here, name, [0, 2], [0, 0]]), one(64, &[[0, 3], [2, 0], [0, 5]]), one(63, &[[0, 3], [2, 0], [0, 9]]), one(73, &[[2, 0], [0, 2]]), one(72, &[[0, 5], [2, 8]]), one(29, &[[0, 0], [7, 1], [2, 0]])].concat(),
    ]
}

fn word(input: &mut Input) -> u64 {
    let (kind, n) = (input.byte(), input.byte() as u64);
    match kind % 9 {
        0 => n,
        1 => u64::from(input.word()) << (n % 48),
        2 => SPARE + 8 * n,
        3 => -100i64 as u64 - n,
        4 => u64::MAX - n,
        5 => BASE as u64 + n * UNIT as u64,
        6 => 1 << (n % 64),
        7 => 0x5401 + n,
        _ => (BASE + PLACES * UNIT) as u64 - n * 0x101,
    }
}

/// The zeros behind its data.
const SPARE: u64 = (BASE + 64 * UNIT + 0x20400) as u64;

fn is_whole(path: &str) {
    assert!(path.starts_with('/') && (path == "/" || path[1..].split('/').all(|p| !matches!(p, "" | "." | ".."))) && !path.contains('\0'), "{path:?}");
}

fn look(want: &Want) {
    match want {
        Want::Look { path, .. } | Want::List(path) | Want::Read { path, .. } | Want::Save { path, .. } | Want::More { path, .. } | Want::MakeFolder(path) | Want::Remove { path, .. } => is_whole(path),
        Want::Rename { from, to } => [from, to].into_iter().for_each(|p| is_whole(p)),
        _ => (),
    }
}

fn answer(want: &Want, input: &mut Input) -> Reply {
    let (kind, n) = (input.byte(), input.byte());
    let entry = |kind| Entry { name: "x".into(), kind, size: 1 << (n % 34), time: 5 };
    match (kind % 8, want) {
        (0, _) => Reply::No(n as i32 - 10),
        (1, _) => Reply::Entry(entry(Kind::Folder)),
        (2, _) => Reply::Done,
        (_, Want::Look { .. }) => Reply::Entry(entry(Kind::File)),
        (_, Want::List(_)) => Reply::Entries((0..n).map(|_| entry(Kind::File)).collect()),
        (_, Want::Read { len, .. }) => Reply::Bytes(vec![n; if n % 4 == 0 { *len / 3 } else { *len }]),
        (_, Want::Input { lines, .. }) if n % 2 == 0 && !lines.is_empty() => Reply::Came { line: lines[0], data: vec![n; n.into()], end: n < 9 },
        (_, Want::Input { .. }) => Reply::Input { data: vec![n; n.into()], end: n < 9 },
        (_, Want::Call { .. }) => Reply::Line(n.into()),
        _ => Reply::Done,
    }
}

fn call(data: &[u8]) {
    let (mut input, mut m) = (Input(data), Memory::default());
    let kind = input.byte();
    let Some(mut p) = begin(&files()[kind as usize % 4], &mut m, kind & 8 != 0) else { panic!("it doesn't begin") };
    let mut kept = 0;
    while !input.is_empty() && p.end().is_none() {
        let n = input.byte();
        if n >= 0xF0 {
            let len = input.byte() as usize;
            for (i, b) in input.take(len).iter().enumerate() {
                let at = SPARE + i as u64;
                let place = (at as usize - BASE) / UNIT;
                if m.places.get(&place).is_none_or(|p| !p.1.write) && p.trap(&mut m, Trap::Memory { at, write: true, run: false }) != Next::Go {
                    return;
                }
                let unit = m.places[&place].0;
                m.bytes(unit)[(at as usize - BASE) % UNIT] = *b;
            }
            continue;
        }
        if n >= 0xE8 {
            let at = word(&mut input);
            _ = p.trap(&mut m, Trap::Memory { at, write: n & 1 != 0, run: n & 2 != 0 });
            continue;
        }
        let words = [(); 6].map(|()| word(&mut input));
        p.registers.x[..6].copy_from_slice(&words);
        p.registers.x[8] = CALLS[n as usize % CALLS.len()].into();
        m.now += 1000;
        let mut next = p.trap(&mut m, Trap::Call);
        for _ in 0..200 {
            if next == Next::Go || p.end().is_some() {
                break;
            }
            while p.news().is_some() {}
            if let Some(want) = p.want() {
                look(&want);
                if let Want::Save { data, .. } | Want::More { data, .. } = &want {
                    kept += data.len();
                }
                p.reply(answer(&want, &mut input));
            }
            if !p.is_ready() {
                break;
            }
            next = p.resume(&mut m);
        }
        if next != Next::Go {
            break;
        }
    }
    assert!(p.used() / UNIT == m.units.len(), "{} of {}, {kept}", p.used() / UNIT, m.units.len());
}
