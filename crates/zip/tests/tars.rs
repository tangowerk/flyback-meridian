//! .tar of other programs, made here by them, and ours read by them; cut off, damaged and made to do harm.

use luneo_beam_zip::tar::{END, Fault, Kind, Member, Next, Untar, head, pad};
use std::{fs, path::PathBuf, process::Command};

type All = Vec<(Member, Vec<u8>)>;

fn read(data: &[u8], piece: usize) -> Result<All, Fault> {
    let (mut untar, mut all, mut pieces) = (Untar::new(), All::new(), data.chunks(piece));
    loop {
        match untar.step()? {
            Next::More => match pieces.next() {
                Some(more) => untar.add(more),
                None => untar.end(),
            },
            Next::Member(m) => all.push((m, Vec::new())),
            Next::Data(more) => all.last_mut().unwrap().1.extend(more),
            Next::End => assert!(all.last().is_some_and(|(m, data)| m.size == data.len() as u64)),
            Next::Over => return Ok(all),
        }
    }
}

fn write(all: &[(&str, bool, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, is_folder, data) in all {
        out.extend(head(name, *is_folder, data.len() as u64, 1_798_000_000));
        out.extend(*data);
        out.resize(out.len() + pad(data.len() as u64), 0);
    }
    out.extend(END);
    out
}

/// A folder of its own, gone afterwards.
struct Room(PathBuf);

impl Room {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("beam-tars-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn run(&self, program: &str, args: &[&str]) {
        let out = Command::new(program).args(args).current_dir(&self.0).output().expect(program);
        assert!(out.status.success() && out.stderr.is_empty(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn long() -> String {
    format!("deep/{}/{}.txt", "folder with a long name".repeat(6), "ä".repeat(90))
}

#[test]
fn others_wrote_it() {
    let room = Room::new("others");
    let data: Vec<u8> = (0..70_000u32).flat_map(|i| i.wrapping_mul(i).to_le_bytes()).collect();
    let files = [("a.txt".to_string(), b"hello".to_vec()), ("empty".into(), vec![]), ("block".into(), vec![7; 512]), ("sub/Größe.bin".into(), data), (long(), b"far".to_vec())];
    for (name, data) in &files {
        let path = room.0.join("in").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    std::os::unix::fs::symlink("a.txt", room.0.join("in/link")).unwrap();
    let python = "import sys,tarfile; t=tarfile.open('t.tar','w',format=getattr(tarfile,sys.argv[1])); t.add('in','.'); t.close()";
    let ways: [(&str, &[&str]); 7] = [
        ("tar", &["-cf", "t.tar", "--format=gnu", "-C", "in", "."]),
        ("tar", &["-cf", "t.tar", "--format=posix", "-C", "in", "."]),
        ("tar", &["-cf", "t.tar", "--format=ustar", "--exclude=deep", "-C", "in", "."]),
        ("tar", &["-cf", "t.tar", "--format=v7", "--exclude=deep", "-C", "in", "."]),
        ("python3", &["-Ic", python, "GNU_FORMAT"]),
        ("python3", &["-Ic", python, "PAX_FORMAT"]),
        ("tar", &["-cPf", "t.tar", "-C", "in", "./a.txt", "empty", "block", "sub", "deep", "link"]),
    ];
    for (program, args) in ways {
        room.run(program, args);
        let whole = fs::read(room.0.join("t.tar")).unwrap();
        for piece in [1 << 20, 4096, 100] {
            let all = read(&whole, piece).unwrap_or_else(|why| panic!("{args:?}, {piece}: {why}"));
            for (name, data) in files.iter().filter(|f| !(f.0.starts_with("deep") && args.contains(&"--exclude=deep"))) {
                let (m, there) = all.iter().find(|(m, _)| m.path().as_ref() == Some(name)).unwrap_or_else(|| panic!("{args:?}: {name}"));
                assert!(m.kind == Kind::File && there == data && m.time > 1_700_000_000, "{args:?}: {name}");
            }
            assert!(all.iter().any(|(m, _)| m.path().as_deref() == Some("link") && m.kind == Kind::Link));
            assert!(all.iter().any(|(m, _)| m.path().as_deref() == Some("sub") && m.kind == Kind::Folder));
        }
    }
}

#[test]
fn others_read_it() {
    let room = Room::new("ours");
    let data: Vec<u8> = (0..99_999u32).map(|i| (i.wrapping_mul(i) >> 7) as u8).collect();
    let (long, hundred) = (long(), "x".repeat(100));
    let folder = "y".repeat(100);
    let files = [("sub", true, &b""[..]), ("sub/Größe.bin", false, &data), ("empty", false, b""), (&long, false, b"far"), (&hundred, false, b"100"), (&folder, true, b"")];
    let whole = write(&files);
    assert!(read(&whole, 999).unwrap().iter().zip(&files).all(|((m, there), (name, _, data))| m.path().as_deref() == Some(name) && there == data));
    fs::write(room.0.join("t.tar"), &whole).unwrap();
    for (i, (program, args)) in [("tar", &["-xf", "../t.tar"][..]), ("bsdtar", &["-xf", "../t.tar"]), ("python3", &["-Ic", "import tarfile; tarfile.open('../t.tar').extractall('.')"])].into_iter().enumerate() {
        // Not on every computer.
        if program == "bsdtar" && Command::new(program).arg("--version").output().is_err() {
            continue;
        }
        let to = Room(room.0.join(format!("out{i}")));
        fs::create_dir(&to.0).unwrap();
        to.run(program, args);
        for (name, is_folder, data) in &files {
            let path = to.0.join(name);
            assert!(if *is_folder { path.is_dir() } else { fs::read(&path).unwrap() == *data }, "{program}: {name}");
        }
        assert_eq!(fs::metadata(to.0.join("empty")).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), 1_798_000_000);
    }
}

#[test]
fn large_sizes() {
    for size in [0, 1, 511, 512, (1 << 33) - 1, 1 << 33, 1 << 40] {
        let mut untar = Untar::new();
        untar.add(&head("a", false, size, 5));
        assert_eq!(untar.step(), Ok(Next::Member(Member { name: "a".into(), kind: Kind::File, size, time: 5 })));
    }
}

#[test]
fn names_that_lead_out() {
    let path = |name: &str| Member { name: name.into(), kind: Kind::File, size: 0, time: 0 }.path();
    for (name, is) in [("/etc/a", Some("etc/a")), ("./a//b/", Some("a/b")), (".", Some("")), ("../a", None), ("a/../../b", None), ("a/..", None), ("a\nb", None), ("..a/b..", Some("..a/b.."))] {
        assert_eq!(path(name).as_deref(), is, "{name}");
    }
}

#[test]
fn nothing_is_believed() {
    let whole = write(&[("sub", true, b""), (&long(), false, &[3; 3000]), ("b", false, b"bbb")]);
    assert_eq!(read(b"", 9), Err(Fault::NotATar));
    assert_eq!(read(&[b'x'; 2000], 9), Err(Fault::NotATar));
    let end = whole.len() - END.len();
    for cut in 1..end {
        match read(&whole[..cut], 4096) {
            Ok(all) => assert!(all.iter().all(|(m, data)| m.size == data.len() as u64), "{cut}"),
            Err(why) => assert_eq!(why, if cut < 512 { Fault::NotATar } else { Fault::Short }, "{cut}"),
        }
    }
    // A name of a gigabyte, remarks without end, a size that can't be.
    let made = |kind: u8, size: &[u8]| {
        let mut b = head("a", false, 0, 0);
        b[156] = kind;
        b[124..124 + size.len()].copy_from_slice(size);
        b[148..156].copy_from_slice(b"        ");
        let sum: u32 = b.iter().map(|b| *b as u32).sum();
        b[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        b
    };
    assert_eq!(read(&made(b'L', b"10000000000"), 512), Err(Fault::Damaged));
    assert_eq!(read(&made(b'x', b"00000000000").repeat(1000), 512), Err(Fault::Damaged));
    assert_eq!(read(&made(b'0', &[0xFF; 12]), 512), Err(Fault::NotATar));
    assert_eq!(read(&made(b'S', b"00000000000"), 512), Err(Fault::Sparse));
    for bad in [&b"99999999999999999999999 path=x\n"[..], b"0 path=x\n", b"3 =\n", b"9 size=-1\n", b"xx", b"4 a\n", b"9 path=x"] {
        let mut data = made(b'x', format!("{:011o}", bad.len()).as_bytes());
        data.extend(bad);
        data.resize(1024, 0);
        data.extend(write(&[("b", false, b"bbb")]));
        let _ = read(&data, 4096);
    }
    let mut seed = 5u32;
    for _ in 0..20_000 {
        let mut bad = whole.clone();
        for _ in 0..3 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            bad[seed as usize % whole.len()] = (seed >> 24) as u8;
        }
        let _ = read(&bad, 4096);
    }
}
