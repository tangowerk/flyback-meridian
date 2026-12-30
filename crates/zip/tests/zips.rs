//! Files made here, as others write them and as nobody should: what was packed comes out, or it is said what is wrong. Never a panic, never more memory
//! than was allowed.

use luneo_beam_zip::{Entries, Entry, Fault, LIST, MOST, Stream, TAIL, Unpack, find};
use miniz_oxide::deflate::compress_to_vec;

const LARGE: usize = 4 << 20;

fn sum(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ *b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()))
}

/// What is written of a file, all of which can be wrong.
#[derive(Clone)]
struct File {
    name: Vec<u8>,
    data: Vec<u8>,
    flags: u16,
    method: u16,
    sum: u32,
    size: u32,
    packed: u32,
    /// Instead of where it is.
    at: Option<u32>,
    /// Its sizes are behind it, as programs do that write without going back.
    late: bool,
}

impl File {
    fn new(name: &str, data: &[u8], level: u8) -> Self {
        let packed = if level == 0 { data.to_vec() } else { compress_to_vec(data, level) };
        Self {
            name: name.into(), flags: 0, method: if level == 0 { 0 } else { 8 }, sum: sum(data), size: data.len() as u32, packed: packed.len() as u32, data: packed, at: None, late: false,
        }
    }

    fn head(&self, place: Option<u32>) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        out.extend(if place.is_some() { &b"PK\x01\x02\x14\0\x14\0"[..] } else { b"PK\x03\x04\x14\0" });
        let flags = self.flags | if self.late { 8 } else { 0 };
        [flags, self.method, 0, 0].iter().for_each(|n| out.extend(n.to_le_bytes()));
        let sizes = if self.late && place.is_none() { [0; 3] } else { [self.sum, self.packed, self.size] };
        sizes.iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.extend((self.name.len() as u16).to_le_bytes());
        match place {
            // Something of its own beside the name, of another length than in the list.
            None => out.extend(5u16.to_le_bytes()),
            Some(at) => {
                out.extend([9, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                out.extend(self.at.unwrap_or(at).to_le_bytes());
            }
        }
        out.extend(&self.name);
        out.extend(if place.is_some() { &b"\x01\0\x05\0moreabc"[..] } else { b"\x01\0\x01\0m" });
        if place.is_some() {
            out.push(b'!');
        }
        out
    }
}

fn zip(files: &[File]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for f in files {
        list.extend(f.head(Some(out.len() as u32)));
        out.extend(f.head(None));
        out.extend(&f.data);
        if f.late {
            out.extend(b"PK\x07\x08");
            [f.sum, f.packed, f.size].iter().for_each(|n| out.extend(n.to_le_bytes()));
        }
    }
    let at = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    (0..2).for_each(|_| out.extend((files.len() as u16).to_le_bytes()));
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

/// As one does it who reads only the end of the file first.
fn list(zip: &[u8]) -> Result<Vec<Entry>, Fault> {
    let list = find(&zip[zip.len().saturating_sub(TAIL)..], zip.len() as u64)?;
    let at = usize::try_from(list.at).unwrap();
    assert!(list.len <= LIST && at + list.len <= zip.len());
    let mut entries = Entries::new(&list);
    loop {
        if let Some(all) = entries.step(&zip[at..])? {
            return Ok(all);
        }
    }
}

fn unpack(zip: &[u8], entry: &Entry) -> Result<Vec<u8>, Fault> {
    let mut u = Unpack::new(entry, LARGE)?;
    let whole = loop {
        match u.step(zip) {
            Ok(true) => break Ok(u.finish()),
            Ok(false) => {}
            Err(why) => break Err(why),
        }
    };
    // With no more of it than is asked for the same comes out.
    let (mut s, mut out) = (Stream::new(entry)?, Vec::new());
    let pieces = loop {
        let wants = s.wants();
        let (from, to) = (wants.start.min(zip.len() as u64), wants.end.min(zip.len() as u64));
        assert!(to - from <= 17_000);
        match s.step(&zip[from as usize..to as usize], from) {
            Ok(Some(more)) => out.extend_from_slice(more),
            Ok(None) => break Ok(out),
            Err(why) => break Err(why),
        }
    };
    assert_eq!(whole, pieces);
    whole
}

/// The first file, or the first thing that is wrong.
fn first(zip: &[u8]) -> Result<Vec<u8>, Fault> {
    unpack(zip, &list(zip)?[0])
}

fn random(seed: &mut u32) -> u32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *seed >> 8
}

/// Something between a game and a text: runs, repetitions and noise.
fn game(len: usize, mut seed: u32) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    while out.len() < len {
        let (kind, n) = (random(&mut seed) % 4, 1 + random(&mut seed) as usize % 700);
        match kind {
            0 => out.extend(vec![random(&mut seed) as u8; n]),
            1 => (0..n).for_each(|_| out.push(random(&mut seed) as u8)),
            2 => (0..n).for_each(|_| out.push(b"etaoin shrdlu"[random(&mut seed) as usize % 13])),
            _ => {
                let back = 1 + random(&mut seed) as usize % out.len().clamp(1, 32768);
                (0..n).for_each(|_| out.push(out.len().checked_sub(back).map_or(0, |i| out[i])));
            }
        }
    }
    out.truncate(len);
    out
}

#[test]
fn what_was_packed_comes_out() {
    for (i, len) in [0, 1, 100, 4096, 40976, 174_848, 901_120, 3_000_000].into_iter().enumerate() {
        let data = game(len, i as u32);
        let files: Vec<_> = [0, 1, 6, 9].map(|level| File::new(&format!("dir/level {level}"), &data, level)).into();
        let mut late = files.clone();
        late.iter_mut().for_each(|f| f.late = true);
        for zip in [zip(&files), zip(&late)] {
            let all = list(&zip).unwrap();
            assert_eq!(all.iter().map(|e| (e.name.as_str(), e.size as usize)).collect::<Vec<_>>(), [0, 1, 6, 9].map(|n| (["dir/level 0", "dir/level 1", "", "", "", "", "dir/level 6", "", "", "dir/level 9"][n], len)));
            assert!(all.iter().all(|e| unpack(&zip, e).unwrap() == data), "{len}");
        }
    }
}

#[test]
fn others_write_it_in_other_ways() {
    let data = game(5000, 1);
    let one = zip(&[File::new("a.nes", &data, 6)]);
    // With something said at its end, that looks like an end itself, and with a program in front of it.
    let mut said = one.clone();
    let n = said.len();
    said[n - 2..].copy_from_slice(&30u16.to_le_bytes());
    said.extend(b"PK\x05\x06 is how it ends, they say.");
    said.extend(b"..");
    assert_eq!(first(&said).unwrap(), data);
    let mut program = game(70_000, 2);
    program.extend(&one);
    assert_eq!(first(&program).unwrap(), data);
    // Folders have places of their own, and nothing else.
    let folder = File::new("My Games/", b"", 0);
    let all = zip(&[folder.clone(), File::new("My Games/a.nes", &data, 6), folder]);
    assert_eq!(list(&all).unwrap().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["My Games/a.nes"]);
    // Names from a PC of the time, from one of today, and with the wrong stroke.
    let mut old = File::new("", &data, 6);
    old.name = b"Fu\xE1ball \x81ber\\a.nes".into();
    let mut new = File::new("Fußball/b.nes", &data, 6);
    new.flags = 1 << 11;
    assert_eq!(list(&zip(&[old, new])).unwrap().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Fußball über/a.nes", "Fußball/b.nes"]);
    assert_eq!(list(&zip(&[])).unwrap(), []);
}

#[test]
fn what_is_wrong_is_said() {
    let data = game(5000, 1);
    let good = File::new("a.nes", &data, 6);
    let one = |change: &dyn Fn(&mut File)| {
        let mut f = good.clone();
        change(&mut f);
        first(&zip(&[f, File::new("b.nes", &data, 6)]))
    };
    assert_eq!(one(&|_| ()), Ok(data.clone()));
    assert_eq!(one(&|f| f.flags = 1), Err(Fault::Encrypted));
    for method in [1, 6, 9, 12, 14, 93, 99] {
        assert_eq!(one(&|f| f.method = method), Err(Fault::Method(method)));
    }
    assert_eq!(one(&|f| f.sum ^= 1), Err(Fault::Sum));
    for size in [0, 1, 4999, 5001, 100_000] {
        assert_eq!(one(&|f| f.size = size), Err(Fault::Size), "{size}");
    }
    assert_eq!(one(&|f| (f.method, f.size) = (0, 5000)), Err(Fault::Size));
    assert_eq!(one(&|f| f.size = LARGE as u32 + 1), Err(Fault::TooLarge));
    assert!(one(&|f| f.packed -= 1).is_err() && one(&|f| f.packed = 2).is_err());
    assert_eq!(one(&|f| f.packed += 100), Err(Fault::Shared));
    assert_eq!(one(&|f| f.size = u32::MAX), Err(Fault::Zip64));
    // The same bytes twice, and a place behind all files.
    assert_eq!(first(&zip(&[good.clone(), File { at: Some(0), ..good.clone() }])), Err(Fault::Shared));
    assert_eq!(one(&|f| f.at = Some(100_000)), Err(Fault::Damaged));
    let long = "x".repeat(65535);
    for name in ["", "/a.nes", "../a.nes", "a/../../b.nes", "..\\a.nes", "a//b.nes", "a\nb.nes", "a\0.nes", ".", &"x".repeat(256), &long] {
        assert_eq!(one(&|f| f.name = name.into()), Err(Fault::Name), "{name:.20}");
    }
    assert_eq!(one(&|f| (f.name, f.flags) = (b"\xFF.nes".into(), 1 << 11)), Err(Fault::Name));
    assert!(one(&|f| f.name = "x".repeat(255).into()).is_ok());

    let whole = zip(std::slice::from_ref(&good));
    let end = whole.len() - 22;
    let with = |at: usize, bytes: &[u8]| {
        let mut zip = whole.clone();
        zip[end + at..][..bytes.len()].copy_from_slice(bytes);
        first(&zip)
    };
    assert_eq!((with(10, &[0xFF; 2]), with(16, &[0xFF; 4]), with(4, &[1]), with(8, &[2])), (Err(Fault::Zip64), Err(Fault::Zip64), Err(Fault::Parts), Err(Fault::Parts)));
    assert_eq!((with(12, &[0xFF, 0xFF, 0xFF, 0]), with(8, &[2, 0, 2, 0])), (Err(Fault::TooMany), Err(Fault::Damaged)));
    assert_eq!((first(b""), first(b"PK"), first(&data), first(&whole[..whole.len() - 1])), (Err(Fault::NotAZip), Err(Fault::NotAZip), Err(Fault::NotAZip), Err(Fault::NotAZip)));
    let many: Vec<_> = (0..=MOST).map(|i| File::new(&format!("{i}.nes"), b"", 0)).collect();
    assert_eq!((list(&zip(&many)).err(), list(&zip(&many[1..])).map(|l| l.len())), (Some(Fault::TooMany), Ok(MOST)));
}

#[test]
fn a_bomb_does_not_go_off() {
    // 100 MB of nothing in 100 KB, told as it is and as something small.
    let mut bomb = File::new("a.nes", &vec![0; 100_000_000], 9);
    assert!(bomb.packed < 200_000);
    assert_eq!(first(&zip(&[bomb.clone()])), Err(Fault::TooLarge));
    for size in [10, 40_000, LARGE as u32] {
        bomb.size = size;
        assert_eq!(first(&zip(&[bomb.clone()])), Err(Fault::Size));
    }
    // Millions of blocks with nothing in them: ten bits each, always the same.
    let mut empty = File::new("a.nes", &[0; 1000], 9);
    empty.data = [0b0000_0010, 0b0000_1000, 0b0010_0000, 0b1000_0000, 0].repeat(200_000);
    empty.packed = empty.data.len() as u32;
    assert_eq!(first(&zip(&[empty])), Err(Fault::Damaged));
}

#[test]
fn no_step_takes_long() {
    let data = game(1 << 20, 3);
    for level in [0, 1, 9] {
        let zip = zip(&[File::new("a", &data, level)]);
        let (mut u, mut steps, mut got) = (Unpack::new(&list(&zip).unwrap()[0], LARGE).unwrap(), 0, 0);
        while !u.step(&zip).unwrap() {
            steps += 1;
        }
        got += u.finish().len();
        assert!(got == data.len() && steps >= got / 8192 && steps < 2000, "{level}: {steps}");
    }
}

#[test]
fn any_damage_is_an_error_or_does_no_harm() {
    let data = game(3000, 5);
    let good = zip(&[File::new("a.nes", &data, 6), File::new("dir/b.nes", &data, 1), File::new("c.nes", &data, 0)]);
    let (mut seed, mut fine) = (1, 0);
    let mut open = |zip: &[u8]| {
        for e in list(zip).unwrap_or_default() {
            match unpack(zip, &e) {
                // The sum says so: only its name or something nobody reads was hit.
                Ok(out) => (fine += 1, assert!(out == data || out.is_empty() && e.size == 0)).1,
                Err(why) => assert!(!why.to_string().is_empty()),
            }
        }
    };
    for len in 0..good.len() {
        open(&good[..len]);
        open(&good[len..]);
    }
    for i in 0..60_000 {
        let mut zip = good.clone();
        // Most of them in what is said about the files, not in the files.
        let from = if i % 3 == 0 { 0 } else { zip.len() - 250 };
        for _ in 0..=random(&mut seed) % 4 {
            let at = from + random(&mut seed) as usize % (zip.len() - from);
            zip[at] = if random(&mut seed) & 1 == 0 { random(&mut seed) as u8 } else { zip[at] ^ 1 << (random(&mut seed) % 8) };
        }
        open(&zip);
    }
    assert!(fine > 10_000, "{fine}");
}
