//! cpio archives of other programs, where there are some, and ours read by them; cut off, damaged and made to do harm.

use luneo_beam_zip::{cpio::{Cpio, Fault, Format, Next, Uncpio, plain}, tar::{Kind, Member}};
use std::{fs, io::Write, path::PathBuf, process::{Command, Stdio}};

type One = (Member, Option<(u64, u64)>, Vec<u8>);

fn read(data: &[u8], piece: usize) -> Result<Vec<One>, Fault> {
    let (mut from, mut all, mut pieces) = (Uncpio::new(), Vec::<One>::new(), data.chunks(piece));
    loop {
        match from.step()? {
            Next::More => match pieces.next() {
                Some(more) => from.add(more),
                None => from.end(),
            },
            Next::Member { member, twin } => all.push((member, twin, Vec::new())),
            Next::Data(more) => all.last_mut().unwrap().2.extend(more),
            Next::End => assert!(all.last().is_some_and(|(m, _, data)| m.size == data.len() as u64)),
            Next::Over => return Ok(all),
        }
    }
}

const FILES: [(&str, bool, &[u8]); 5] = [("folder", true, b""), ("folder/a.txt", false, b"hello\n"), ("folder/empty", false, b""), ("folder/five", false, b"12345"), ("b", false, &[7; 3000])];

fn write(format: Format) -> Vec<u8> {
    let (mut cpio, mut out) = (Cpio::new(format), Vec::new());
    for (name, is_folder, data) in FILES {
        out.extend(cpio.begin(name, is_folder, data.len() as u64, 1_798_000_000).unwrap());
        out.extend(data);
        out.extend(cpio.end(data.len() as u64));
    }
    out.extend(cpio.finish());
    out
}

fn has(program: &str) -> bool {
    Command::new(program).arg("--version").output().is_ok()
}

fn run(at: &PathBuf, program: &str, args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new(program).args(args).current_dir(at).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (mut to, input) = (child.stdin.take().unwrap(), input.to_vec());
    let writer = std::thread::spawn(move || { let _ = to.write_all(&input); });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

#[test]
fn there_and_back() {
    for format in [Format::Newc, Format::Odc] {
        let data = write(format);
        assert_eq!(data.len() % 512, 0);
        for piece in [1, 7, 110, 512, 1 << 20] {
            let all = read(&data, piece).unwrap();
            assert_eq!(all.len(), FILES.len());
            for ((m, twin, bytes), (name, is_folder, data)) in all.iter().zip(FILES) {
                assert_eq!((&m.name[..], m.kind == Kind::Folder, m.time, *twin, &bytes[..]), (name, is_folder, 1_798_000_000, None, data));
            }
        }
    }
}

/// Both ways, with whatever cpio this computer has.
#[test]
fn as_others_have_it() {
    let room = std::env::temp_dir().join(format!("beam-cpios-{}", std::process::id()));
    for program in ["cpio", "bsdcpio"].into_iter().filter(|p| has(p)) {
        for (format, name) in [(Format::Newc, "newc"), (Format::Odc, "odc")] {
            let _ = fs::remove_dir_all(&room);
            fs::create_dir_all(&room).unwrap();
            run(&room, program, &["-i", "-d"], &write(format));
            for (name, is_folder, data) in FILES {
                assert!(if is_folder { room.join(name).is_dir() } else { fs::read(room.join(name)).unwrap() == data }, "{program} {name}");
            }
            // The other name of a file, and a link.
            fs::hard_link(room.join("b"), room.join("c")).unwrap();
            std::os::unix::fs::symlink("b", room.join("d")).unwrap();
            let all = read(&run(&room, program, &["-o", "-H", name], b"folder\nfolder/a.txt\nfolder/five\nb\nc\nd\n"), 1000).unwrap();
            let names: Vec<_> = all.iter().map(|a| (&a.0.name[..], a.0.kind)).collect();
            assert_eq!(names, [("folder", Kind::Folder), ("folder/a.txt", Kind::File), ("folder/five", Kind::File), ("b", Kind::File), ("c", Kind::File), ("d", Kind::Link)], "{program}");
            assert_eq!((&all[1].2[..], &all[2].2[..], &all[4].2[..], &all[5].2[..]), (&b"hello\n"[..], &b"12345"[..], &[7; 3000][..], &b"b"[..]));
            assert!(all[3].1.is_some() && all[3].1 == all[4].1 && all[1].1.is_none());
        }
    }
    if has("cpio") {
        // With sums.
        let mut data = run(&room, "cpio", &["-o", "-H", "crc"], b"b\nfolder/a.txt\n");
        assert_eq!(read(&data, 100).unwrap().len(), 2);
        let at = data.windows(6).position(|w| w == b"hello\n").unwrap();
        data[at] ^= 1;
        assert_eq!(read(&data, 100), Err(Fault::Sum));
        assert_eq!(read(&run(&room, "cpio", &["-o", "-H", "bin"], b"b\n"), 100), Err(Fault::Binary));
    }
    let _ = fs::remove_dir_all(&room);
}

#[test]
fn cut_off_and_damaged() {
    for format in [Format::Newc, Format::Odc] {
        let data = write(format);
        let end = data.windows(10).position(|w| w == b"TRAILER!!!").unwrap() + 11;
        for n in 0..end {
            let why = read(&data[..n], 300).unwrap_err();
            assert_eq!(why, if n < 6 { Fault::NotACpio } else { Fault::Short }, "{n}");
        }
        assert!(read(&data[..end + 3], 300).is_ok());
        // Whatever byte is another one: it ends, and nothing is larger than it was.
        for at in 0..400 {
            for new in [0, b'0', b'7', b'f', 0xFF] {
                let mut bad = data.clone();
                bad[at] = new;
                if let Ok(all) = read(&bad, 300) {
                    assert!(all.iter().map(|a| a.2.len()).sum::<usize>() <= data.len());
                }
            }
        }
        let mut large = data.clone();
        let (from, len) = if format == Format::Newc { (94, 8) } else { (59, 6) };
        large[from..from + len].fill(b'7');
        assert_eq!(read(&large, 300), Err(Fault::NotACpio));
    }
    for other in [&b""[..], b"070", b"some text that is long enough", b"0707010000"] {
        assert!(matches!(read(other, 9), Err(Fault::NotACpio | Fault::Short)));
    }
}

#[test]
fn names_that_lead_out() {
    let of = |name: &str| read(&[Cpio::new(Format::Newc).begin(name, false, 0, 0).unwrap(), Cpio::new(Format::Newc).finish()].concat(), 99).unwrap()[0].0.path();
    assert_eq!((of("../x"), of("a/../../x"), of("a\nb")), (None, None, None));
    assert_eq!((of("/etc/x").as_deref(), of("./a//b").as_deref(), of(".").as_deref()), (Some("etc/x"), Some("a/b"), Some("")));
    assert_eq!((plain("./a/b"), plain(".//a"), plain("."), plain("./"), plain("../a"), plain(".a")), ("a/b".into(), "a".into(), ".".into(), ".".into(), "../a".into(), ".a".into()));
}

#[test]
fn what_has_no_room() {
    let (mut new, mut old) = (Cpio::new(Format::Newc), Cpio::new(Format::Odc));
    assert!(new.begin("a", false, 1 << 32, 0).is_none() && old.begin("a", false, 1 << 32, 0).is_some() && old.begin("a", false, 1 << 33, 0).is_none());
    assert!(new.begin(&"a".repeat(5000), false, 0, 0).is_none() && new.begin("a", false, 0, u64::MAX).is_some());
}
