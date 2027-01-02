//! What is packed here comes out of others' programs as it was, and what they pack comes out here; damaged or cut off it is said, never a panic.

use flyback_zip::{
    deflate::Deflate,
    gzip::{Fault, Gunzip, Gzip, Next},
    Look, Stream, write::Zip,
};
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec};
use std::{
    io::Write,
    process::{Command, Stdio},
};

struct Dice(u32);

impl Dice {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// All kinds of data: none, noise, text, long runs, short cycles, and one after the other.
fn kinds() -> Vec<(&'static str, Vec<u8>)> {
    let mut dice = Dice(7);
    let noise: Vec<u8> = (0..300_000).map(|_| dice.next() as u8).collect();
    let words: Vec<String> = (0..2000).map(|_| (0..2 + dice.next() % 8).map(|_| (b'a' + (dice.next() % 26) as u8) as char).collect()).collect();
    let text: Vec<u8> = (0..150_000).flat_map(|_| [words[(dice.next() % 2000 * (dice.next() % 100) / 100) as usize].as_bytes(), b" "].concat()).collect();
    // Letters that come 1, 2, 4, 8 ... times: codes of any length.
    let steep: Vec<u8> = (0..20u32).flat_map(|i| vec![i as u8 * 3; 1 << i.min(17)]).collect();
    let mut mixed = steep.clone();
    (0..mixed.len()).rev().for_each(|i| mixed.swap(i, dice.next() as usize % (i + 1)));
    let few = |n: usize, m: u32, dice: &mut Dice| (0..n).map(|_| (dice.next() % m) as u8).collect::<Vec<u8>>();
    vec![
        ("nothing", vec![]),
        ("one", b"a".to_vec()),
        ("three", b"aaa".to_vec()),
        ("zeros", vec![0; 1_000_000]),
        ("cycle", b"abcab".repeat(40_000)),
        ("two", few(100_000, 2, &mut dice)),
        ("four", few(100_000, 4, &mut dice)),
        ("far", [&noise[..32_768], &noise[..32_768], b"x", &noise[..32_768]].concat()),
        ("all", [&noise[..], &text[..200_000], &vec![9; 70_000], &noise[..100_000], &steep].concat()),
        ("noise", noise),
        ("text", text),
        ("steep", steep),
        ("mixed", mixed),
    ]
}

fn pack(data: &[u8], piece: usize) -> Vec<u8> {
    let mut deflate = Deflate::new();
    let mut out: Vec<u8> = data.chunks(piece).flat_map(|d| deflate.add(d)).collect();
    out.extend(deflate.finish());
    out
}

fn gzip(data: &[u8], piece: usize) -> Vec<u8> {
    let mut gzip = Gzip::new("Größe ☺.txt", 1_798_000_000);
    let mut out: Vec<u8> = data.chunks(piece).flat_map(|d| gzip.add(d)).collect();
    out.extend(gzip.finish());
    out
}

fn gunzip(data: &[u8], piece: usize) -> Result<Vec<u8>, Fault> {
    let (mut gunzip, mut out, mut pieces) = (Gunzip::new(), Vec::new(), data.chunks(piece));
    loop {
        match gunzip.step()? {
            Next::Over => return Ok(out),
            Next::Some(more) => out.extend_from_slice(more),
            Next::More => match pieces.next() {
                Some(more) => gunzip.add(more),
                None => gunzip.end(),
            },
        }
    }
}

/// Through a program of this computer.
fn through(program: &[&str], data: &[u8]) -> Vec<u8> {
    let mut child = Command::new(program[0]).args(&program[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect(program[0]);
    let (mut to, data) = (child.stdin.take().unwrap(), data.to_vec());
    let writer = std::thread::spawn(move || to.write_all(&data));
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{program:?}");
    writer.join().unwrap().unwrap();
    out.stdout
}

#[test]
fn comes_out_as_it_was() {
    for (name, data) in kinds() {
        for piece in [1 << 20, 4096, 777] {
            let packed = pack(&data, piece);
            assert!(decompress_to_vec(&packed).unwrap() == data, "{name} in pieces of {piece}");
        }
        let (own, other) = (pack(&data, 4096).len(), compress_to_vec(&data, 6).len());
        println!("{name}: {} -> {own}, others {other}", data.len());
        assert!(own <= other + other / 10 + 1200, "{name}: {own} instead of {other}");
    }
}

#[test]
fn others_understand_it_and_it_understands_others() {
    for (name, data) in kinds() {
        assert!(through(&["gzip", "-dc"], &gzip(&data, 5000)) == data, "{name}");
        assert!(through(&["python3", "-Ic", "import gzip,sys; sys.stdout.buffer.write(gzip.decompress(sys.stdin.buffer.read()))"], &gzip(&data, 5000)) == data, "{name}");
        for level in ["-1", "-6", "-9"] {
            let packed = through(&["gzip", level, "-c"], &data);
            for piece in [1 << 20, 4096, 13] {
                assert!(gunzip(&packed, piece).unwrap() == data, "{name} {level}");
            }
        }
        // Two are one, and zeros behind them don't matter.
        let two = [gzip(&data, 999), gzip(b"more", 9), vec![0; 700]].concat();
        assert!(gunzip(&two, 4096).unwrap() == [&data[..], b"more"].concat(), "{name}");
    }
}

#[test]
fn heads_with_everything() {
    let body = &gzip(b"hello", 9)[10 + 12..];
    let head = [&[0x1F, 0x8B, 8, 0x1F, 1, 2, 3, 4, 0, 3, 3, 0][..], b"abc", b"name\0", b"remark\0", &[7, 7]].concat();
    assert_eq!(gunzip(&[&head, body].concat(), 1), Ok(b"hello".to_vec()));
    assert_eq!(gunzip(&[&head[..4], &vec![b'x'; 200_000]].concat(), 999), Err(Fault::Damaged));
}

/// For a copy of a disk nothing is looked away from.
#[test]
fn strict() {
    let unpack = |data: &[u8], mut gunzip: Gunzip| {
        let (mut out, mut pieces) = (Vec::new(), data.chunks(1000));
        loop {
            match gunzip.step()? {
                Next::Over => return Ok((out, String::from_utf8(gunzip.remark().to_vec()).unwrap())),
                Next::Some(more) => out.extend_from_slice(more),
                Next::More => match pieces.next() {
                    Some(more) => gunzip.add(more),
                    None => gunzip.end(),
                },
            }
        }
    };
    let head = Gzip::with_remark("bytes: 9").finish();
    let (one, two) = (gzip(b"hello", 9), gzip(b"more", 9));
    let whole = [&head[..], &one, &two].concat();
    assert_eq!(unpack(&whole, Gunzip::strict()), Ok((b"hellomore".to_vec(), "bytes: 9".into())));
    assert!(through(&["gzip", "-dc"], &whole) == b"hellomore");
    for at in [head.len(), head.len() + one.len()] {
        let mut damaged = whole.clone();
        damaged[at] ^= 1;
        assert!(unpack(&damaged, Gunzip::new()).is_ok() && unpack(&damaged, Gunzip::strict()) == Err(Fault::Damaged));
    }
    assert_eq!(unpack(&[&whole[..], &[0x1F]].concat(), Gunzip::strict()), Err(Fault::Short));
    assert_eq!(unpack(&one, Gunzip::strict()).unwrap().1, "");
}

#[test]
fn nothing_is_believed() {
    let good = gzip(&kinds()[8].1, 4096);
    assert_eq!(gunzip(b"", 9), Err(Fault::NotAGzip));
    assert_eq!(gunzip(b"hello", 1), Err(Fault::NotAGzip));
    for cut in (1..good.len()).step_by(good.len() / 300).chain(good.len() - 9..good.len()) {
        let why = gunzip(&good[..cut], 4096).unwrap_err();
        assert!(why == Fault::Short || cut < 2, "{cut}: {why}");
    }
    let mut dice = Dice(99);
    for _ in 0..500 {
        let mut bad = good.clone();
        let at = 23 + dice.next() as usize % (bad.len() - 23);
        bad[at] ^= 1 << (dice.next() % 8);
        assert!(gunzip(&bad, 4096).is_err(), "{at}");
        let noise: Vec<u8> = (0..500).map(|_| dice.next() as u8).collect();
        let _ = gunzip(&[&good[..22], &noise].concat(), 100);
    }
}

fn zip(files: &[(String, bool, Vec<u8>)]) -> Vec<u8> {
    let (mut zip, mut out) = (Zip::new(), Vec::new());
    for (name, is_folder, data) in files {
        // 2026-12-30 17:45:58
        out.extend(zip.begin(name, *is_folder, [46 << 9 | 12 << 5 | 30, 17 << 11 | 45 << 5 | 29]).unwrap());
        data.chunks(4096).for_each(|d| out.extend(zip.add(d)));
        out.extend(zip.end().unwrap());
    }
    out.extend(zip.finish().unwrap());
    out
}

#[test]
fn a_zip_for_others() {
    let mut files: Vec<_> = kinds().into_iter().map(|(name, data)| (format!("sub/Größe {name}"), false, data)).collect();
    files.push(("sub/empty folder".into(), true, vec![]));
    let whole = zip(&files);
    // Our own.
    let mut look = Look::new(whole.len() as u64);
    let list = loop {
        let (at, rest) = look.rest();
        let n = rest.len();
        if n > 0 {
            look.rest().1.copy_from_slice(&whole[at as usize..at as usize + n]);
            look.add(n);
        } else if let Some(all) = look.poll().unwrap() {
            break all;
        }
    };
    assert_eq!(list.len(), files.len() - 1);
    for (e, (name, _, data)) in list.iter().zip(&files) {
        let (mut stream, mut out) = (Stream::new(e).unwrap(), Vec::new());
        while let Some(more) = stream.step(&whole, 0).unwrap() {
            out.extend_from_slice(more);
        }
        assert!(e.name == *name && out == *data, "{name}");
    }
    let path = std::env::temp_dir().join(format!("beam-pack-{}.zip", std::process::id()));
    std::fs::write(&path, &whole).unwrap();
    let path = path.to_str().unwrap();
    let said = through(&["python3", "-Ic", "import sys,zipfile,zlib; z=zipfile.ZipFile(sys.argv[1]); assert z.testzip() is None\nfor i in z.infolist(): print(i.filename, i.is_dir(), i.file_size, zlib.crc32(z.read(i)), i.date_time, sep='|')", path], b"");
    let sum = |data: &[u8]| !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| c >> 1 ^ 0xEDB8_8320 & (c & 1).wrapping_neg()));
    let want: Vec<String> = files.iter().map(|(name, dir, data)| format!("{name}{}|{}|{}|{}|(2026, 12, 30, 17, 45, 58)", if *dir { "/" } else { "" }, if *dir { "True" } else { "False" }, data.len(), sum(data))).collect();
    assert_eq!(String::from_utf8(said).unwrap().lines().collect::<Vec<_>>(), want);
    // It reads the list as well as each file alone, as from a pipe.
    if Command::new("bsdtar").arg("--version").output().is_ok() {
        let all: Vec<u8> = files.iter().flat_map(|f| f.2.clone()).collect();
        assert!(through(&["bsdtar", "-xOf", path], b"") == all && through(&["bsdtar", "-xOf", "-"], &whole) == all);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_zip_has_its_limits() {
    let mut zip = Zip::new();
    assert_eq!(zip.begin(&"x".repeat(300), false, [0; 2]), Err(flyback_zip::Fault::Name));
    for i in 0..flyback_zip::MOST {
        zip.begin(&format!("{i}"), true, [0; 2]).unwrap();
    }
    assert_eq!(zip.begin("a", true, [0; 2]), Err(flyback_zip::Fault::TooMany));
    assert_eq!(Zip::new().finish().unwrap().len(), 22);
}
