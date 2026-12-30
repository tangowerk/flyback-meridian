//! `gzip`, `tar` and `zip` against the programs of this computer, in a world that answers late.
mod common;
#[path = "common/pack.rs"]
mod pack;

use common::{Desk, Fake};
use luneo_beam_home::Kind;
use luneo_beam_zip::tar;
use pack::zip;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn desk() -> Desk {
    Desk::new(Fake::new(), "/home", 80)
}

fn bytes(d: &Desk, path: &str) -> Vec<u8> {
    d.world.nodes.get(path).unwrap_or_else(|| panic!("no {path}")).data.clone()
}

/// Some of it gets smaller, some doesn't, and it is more than is read or written at once.
fn mixed(n: usize) -> Vec<u8> {
    let mut seed = 1u32;
    (0..n).map(|i| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); if i % 200_000 < 60_000 { (seed >> 24) as u8 } else { b'a' + (i / 1000 % 26) as u8 } }).collect()
}

fn through(folder: &Path, program: &[&str], data: &[u8]) -> Vec<u8> {
    let mut child = Command::new(program[0]).args(&program[1..]).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect(program[0]);
    let (mut to, data) = (child.stdin.take().unwrap(), data.to_vec());
    let writer = std::thread::spawn(move || { let _ = to.write_all(&data); });
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{program:?}: {}", String::from_utf8_lossy(&out.stderr));
    writer.join().unwrap();
    out.stdout
}

struct Room(PathBuf);

impl Room {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("beam-packing-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_file_with_gzip() {
    let (mut d, room, data) = (desk(), Room::new("gzip"), mixed(700_000));
    d.world.put("/home/a.bin", Kind::File, &data);
    let said = d.run("gzip a.bin");
    assert!(said.starts_with("a.bin.gz, ") && said.ends_with(" instead of 683k"), "{said}");
    assert!(!d.world.has("/home/a.bin"));
    assert!(through(&room.0, &["gzip", "-dc"], &bytes(&d, "/home/a.bin.gz")) == data);
    assert!(d.run("gunzip a.bin.gz").starts_with("a.bin, 683k instead of "));
    assert!(bytes(&d, "/home/a.bin") == data && !d.world.has("/home/a.bin.gz"));
    // What others packed, and the file stays.
    d.world.put("/home/b.gz", Kind::File, &through(&room.0, &["gzip", "-9c"], &data));
    d.run("gzip -dk b.gz");
    assert!(bytes(&d, "/home/b") == data && d.world.has("/home/b.gz"));
    assert_eq!(d.run("gzip -t b.gz; echo $?"), "0");
    d.world.put("/home/c.tgz", Kind::File, &through(&room.0, &["gzip", "-c"], b"tar"));
    d.run("gunzip c.tgz");
    assert_eq!(d.world.data("/home/c.tar"), "tar");
}

#[test]
fn gzip_in_a_pipe() {
    let (mut d, room) = (desk(), Room::new("pipe"));
    assert_eq!(d.run("gzip -c notes.txt | gunzip"), d.run("cat notes.txt"));
    assert!(d.world.has("/home/notes.txt"));
    d.run("cat notes.txt | gzip > n.gz");
    assert_eq!(through(&room.0, &["gzip", "-dc"], &bytes(&d, "/home/n.gz")), bytes(&d, "/home/notes.txt"));
    d.run("gzip -k notes.txt");
    assert_eq!(d.run("zcat n.gz notes.txt.gz | wc -l"), d.run("cat notes.txt notes.txt | wc -l"));
    assert_eq!(d.run("zcat n.gz | grep words"), "two words");
    assert_eq!(d.run("echo hello | gunzip; echo $?"), "gunzip: it isn't packed with gzip\n1");
    assert_eq!(d.run("gzip"), "gzip: which file? Use: gzip [-d] [-c] [-k] [-f] [-t] [file ...]");
    // For each line of a loop, not from its input.
    d.world.put("/home/list", Kind::File, b"x1\nx2\n");
    d.run("while read f; do echo $f > $f; gzip $f; done < list");
    assert!(d.world.has("/home/x1.gz") && d.world.has("/home/x2.gz"));
}

#[test]
fn what_gzip_refuses() {
    let mut d = desk();
    d.run("echo one > a; echo two > b; mkdir folder; gzip -k a");
    let good = bytes(&d, "/home/a.gz");
    for (line, said) in [
        ("gzip a.gz", "gzip: ~/a.gz: is packed already"),
        ("gunzip a", "gunzip: ~/a: its name doesn't end in .gz"),
        ("gzip folder", "gzip: ~/folder: is a folder"),
        ("gzip nothing", "gzip: ~/nothing: not found"),
    ] {
        assert_eq!(d.run(&format!("{line}; echo $?")), format!("{said}\n1"));
    }
    // The rest is done all the same.
    let said = d.run("gzip b nothing folder a.gz 2>/dev/null; echo $?");
    assert!(said.starts_with("b.gz, 26 instead of 4") && said.ends_with("\n1"), "{said}");
    // Nothing is replaced without a word.
    d.run("gzip a");
    assert!(d.shell.is_busy());
    d.shell.text("k");
    d.settle();
    assert!(d.world.has("/home/a") && bytes(&d, "/home/a.gz") == good);
    d.run("gzip -f a");
    assert!(!d.world.has("/home/a"));
    // Damaged: what was there stays, and so does the packed one.
    let mut bad = good.clone();
    let at = bad.len() - 6;
    bad[at] ^= 1;
    d.world.put("/home/a.gz", Kind::File, &bad);
    d.world.put("/home/a", Kind::File, b"old");
    assert_eq!(d.run("gunzip -f a.gz"), "gunzip: ~/a.gz: the packed file is damaged: its sum is wrong");
    assert_eq!((d.world.data("/home/a"), d.world.has("/home/a.gz"), d.world.has("/home/a.new~")), ("old".into(), true, false));
    d.world.put("/home/a.gz", Kind::File, &good[..good.len() - 1]);
    assert_eq!(d.run("gunzip -t a.gz; echo $?"), "gunzip: ~/a.gz: the end of the packed file is missing\n1");
}

/// More comes out than there is room for: it ends, and what there is of it goes away.
#[test]
fn bombs() {
    let (mut d, room) = (desk(), Room::new("bombs"));
    let zeros = through(&room.0, &["gzip", "-9c"], &vec![0; 30 << 20]);
    d.world.put("/home/bomb.gz", Kind::File, &zeros);
    fs::write(room.0.join("bomb"), vec![0; 30 << 20]).unwrap();
    d.world.put("/home/bomb.tgz", Kind::File, &through(&room.0, &["tar", "-czf", "-", "bomb"], b""));
    d.world.room = 5 << 20;
    assert_eq!(d.run("gunzip bomb.gz"), "gunzip: ~/bomb: the card is full");
    d.world.room = 5 << 20;
    assert_eq!(d.run("tar xf bomb.tgz"), "tar: ~/bomb: the card is full");
    assert!(!d.world.has("/home/bomb") && d.world.has("/home/bomb.gz"));
}

#[test]
fn a_tar_for_others() {
    let (mut d, room, data) = (desk(), Room::new("tar"), mixed(700_000));
    let deep = format!("/home/stuff/{}", "long name ".repeat(12).trim());
    d.world.put("/home/stuff", Kind::Folder, b"");
    d.world.put("/home/stuff/a.bin", Kind::File, &data);
    d.world.put("/home/stuff/Größe", Kind::File, b"");
    d.world.put(&deep, Kind::Folder, b"");
    d.world.put(&format!("{deep}/b"), Kind::File, b"far");
    let said = d.run("tar -czf stuff.tgz stuff notes.txt");
    assert!(said.starts_with("stuff.tgz, 4 files, "), "{said}");
    assert!(d.run("tar cf stuff.tar stuff notes.txt").starts_with("stuff.tar, 4 files, 69"));
    d.run("tar c stuff notes.txt | cat > pipe.tar");
    assert!(bytes(&d, "/home/pipe.tar") == bytes(&d, "/home/stuff.tar"));
    for name in ["stuff.tgz", "stuff.tar"] {
        let to = room.0.join(format!("{name}.out"));
        fs::create_dir(&to).unwrap();
        fs::write(to.join(name), bytes(&d, &format!("/home/{name}"))).unwrap();
        through(&to, &["tar", "-xf", name], b"");
        assert!(fs::read(to.join("stuff/a.bin")).unwrap() == data && fs::read(to.join("stuff/Größe")).unwrap().is_empty());
        assert_eq!(fs::read(to.join(&deep[6..]).join("b")).unwrap(), b"far");
        assert_eq!(fs::read(to.join("notes.txt")).unwrap(), bytes(&d, "/home/notes.txt"));
    }
    // And back again, elsewhere, with all names.
    assert_eq!(d.run("mkdir out; tar xf stuff.tgz -C out"), "4 files, 683k");
    assert!(bytes(&d, "/home/out/stuff/a.bin") == data && d.world.has("/home/out/stuff/größe"));
    let names = d.run("tar tf stuff.tar");
    assert_eq!(names.lines().filter(|l| ["stuff/", "stuff/a.bin", "stuff/Größe", "notes.txt"].contains(l)).count(), 4, "{names}");
    assert_eq!(d.run("tar tvf stuff.tar notes.txt"), format!("    {}  2026-12-27 22:00  notes.txt", bytes(&d, "/home/notes.txt").len()));
    assert_eq!(d.run("tar cvf x.tar -C out stuff/a.bin -v"), "stuff/a.bin");
    assert_eq!(d.run("tar xvf x.tar -C /games | wc -l"), "1");
    assert!(d.world.has("/games/stuff/a.bin"));
    assert_eq!(d.run("tar -xOf stuff.tgz b"), "far");
    // It isn't in itself, and folders above lead nowhere.
    d.run("cd out; tar cf all.tar . ; tar cUf all.tar .");
    assert!(!d.run("tar tf all.tar").contains("all.tar"));
    d.run("cd stuff; tar cf up.tar ../../notes.txt");
    assert_eq!(d.run("tar tf up.tar"), "home/notes.txt");
}

#[test]
fn a_tar_of_others() {
    let (mut d, room, data) = (desk(), Room::new("others"), mixed(300_000));
    fs::create_dir_all(room.0.join("in/sub/empty")).unwrap();
    fs::write(room.0.join("in/sub/a.bin"), &data).unwrap();
    fs::write(room.0.join("in/b.txt"), b"b").unwrap();
    fs::write(room.0.join("in/what?.txt"), b"q").unwrap();
    std::os::unix::fs::symlink("b.txt", room.0.join("in/link")).unwrap();
    for (i, how) in ["-cf", "-czf"].into_iter().enumerate() {
        d.world.put("/home/o.tar", Kind::File, &through(&room.0, &["tar", how, "-", "--sort=name", "-C", "in", "."], b""));
        let said = d.run(&format!("mkdir o{i}; tar xf o.tar -C o{i}; echo $?"));
        assert!(said.contains("tar: link: is a link, which there isn't here: left out") && said.contains("tar: what?.txt: no file here can have this name: left out") && said.contains("2 files, 292k") && said.ends_with("\n1"), "{said}");
        assert!(bytes(&d, &format!("/home/o{i}/sub/a.bin")) == data && d.world.has(&format!("/home/o{i}/sub/empty")));
    }
    // What is there already: a question, or -k and -U.
    d.world.put("/home/o0/b.txt", Kind::File, b"mine");
    d.run("tar xf o.tar -C o0 b.txt");
    assert!(d.shell.is_busy());
    d.shell.text("k");
    d.settle();
    d.run("tar xkf o.tar -C o0 b.txt");
    assert_eq!(d.world.data("/home/o0/b.txt"), "mine");
    d.run("tar xUf o.tar -C o0 b.txt");
    assert_eq!(d.world.data("/home/o0/b.txt"), "b");
    assert_eq!(d.run("cat o.tar | tar t sub"), "sub/\nsub/a.bin\nsub/empty/");
    d.world.put("/home/z.tar", Kind::File, b"BZh91AY&SY");
    d.world.put("/home/empty.tar", Kind::File, b"");
    for (line, said) in [
        ("tar tf o.tar nothing", "tar: nothing isn't in it. -t lists what is\n1"),
        ("tar tf z.tar", "tar: ~/z.tar: it is packed with bzip2, and only gzip is known here\n1"),
        ("tar tf notes.txt", "tar: ~/notes.txt: it isn't a .tar\n1"),
        ("tar tf empty.tar", "tar: ~/empty.tar: it isn't a .tar\n1"),
        ("tar xf o.tar -C nowhere", "tar: ~/nowhere: not found\n1"),
        ("tar cf new.tar nothing", "tar: ~/nothing: not found\n1"),
        ("tar -tf", "tar: -f what? Use: tar -c|-x|-t [-z] [-v] [-k] [-f file.tar] [-C folder] [name ...]\n2"),
        ("tar -f o.tar", "tar: one of -c, -x and -t. Use: tar -c|-x|-t [-z] [-v] [-k] [-f file.tar] [-C folder] [name ...]\n2"),
    ] {
        assert_eq!(d.run(&format!("{line}; echo $?")), said);
    }
    assert!(!d.world.has("/home/new.tar"));
}

fn made(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in files {
        out.extend(tar::head(name, false, data.len() as u64, 0));
        out.extend(*data);
        out.resize(out.len() + tar::pad(data.len() as u64), 0);
    }
    out.extend(tar::END);
    out
}

#[test]
fn a_tar_that_wants_harm() {
    let mut d = desk();
    let before: Vec<String> = d.world.nodes.keys().cloned().collect();
    d.world.put("/home/in", Kind::Folder, b"");
    d.world.put("/home/in/bad.tar", Kind::File, &made(&[("../up", b"x"), ("a/../../up", b"x"), ("/etc/root", b"in here"), ("bad.tar", b"x"), ("c:evil", b"x"), ("con\u{7}", b"x"), ("good", b"y")]));
    let said = d.run("cd in; tar xUf bad.tar; echo $?");
    assert_eq!(said.matches("left out").count(), 5, "{said}");
    assert!(said.ends_with("\n1") && said.contains("tar: ../up: leads out of its folder: left out") && said.contains("bad.tar: is the .tar itself"), "{said}");
    let new: Vec<&String> = d.world.nodes.keys().filter(|k| !before.contains(k) && !k.contains(".history")).collect();
    assert_eq!(new, ["/home/in", "/home/in/bad.tar", "/home/in/etc", "/home/in/etc/root", "/home/in/good"]);
    // Cut off in the middle of a file: the old one stays.
    let cut = made(&[("first", b"1"), ("good", &[7; 5000])]);
    d.world.put("/home/in/cut.tar", Kind::File, &cut[..3000]);
    assert_eq!(d.run("tar xUf cut.tar; echo $?"), "1 file done, then:\ntar: ~/in/cut.tar: the end of the .tar is missing\n1");
    assert_eq!((d.world.data("/home/in/good"), d.world.data("/home/in/first"), d.world.has("/home/in/good.new~")), ("y".into(), "1".into(), false));
    // A file where a folder should be, and the other way round.
    d.world.put("/home/in/odd.tar", Kind::File, &made(&[("etc", b"x"), ("last", b"z")]));
    assert_eq!(d.run("tar xUf odd.tar"), "tar: ~/in/etc: exists already\n1 file, 1");
    d.world.put("/home/in/odd.tar", Kind::File, &made(&[("good/x", b"x")]));
    assert_eq!(d.run("tar xUf odd.tar"), "tar: ~/in/good: not a folder");
}

#[test]
fn a_zip_for_others() {
    let (mut d, room, data) = (desk(), Room::new("zip"), mixed(700_000));
    d.world.put("/home/stuff", Kind::Folder, b"");
    d.world.put("/home/stuff/Größe.bin", Kind::File, &data);
    d.world.put("/home/stuff/none", Kind::Folder, b"");
    let said = d.run("zip -r all stuff notes.txt");
    assert!(said.starts_with("all.zip, 2 files, "), "{said}");
    fs::write(room.0.join("all.zip"), bytes(&d, "/home/all.zip")).unwrap();
    through(&room.0, &["python3", "-Ic", "import zipfile; z=zipfile.ZipFile('all.zip'); assert z.testzip() is None; z.extractall('.')"], b"");
    assert!(fs::read(room.0.join("stuff/Größe.bin")).unwrap() == data && room.0.join("stuff/none").is_dir());
    assert_eq!(d.run("mkdir out; unzip all.zip -d out | sed 's/.*, //'"), "683k");
    assert!(bytes(&d, "/home/out/stuff/größe.bin") == data);
    // What was there isn't replaced without a word.
    d.run("zip all.zip notes.txt");
    assert!(d.shell.is_busy());
    d.shell.text("k");
    d.settle();
    assert_eq!(d.run("unzip -l all.zip | tail 1"), "  683k  2 files");
    assert_eq!(d.run("zip -vf all.zip notes.txt"), "notes.txt");
    assert_eq!(d.run("unzip -l all.zip | tail 1 | cut -c 9-"), "1 file");
    d.run("zip - notes.txt | cat > b.zip");
    assert!(bytes(&d, "/home/b.zip") == bytes(&d, "/home/all.zip"));
    assert_eq!(d.run("zip all.zip; echo $?"), "zip: which .zip, and what into it? Use: zip [-v] [-f] file.zip file|folder ...\n2");
    assert_eq!(d.run("zip new.zip nothing; echo $?"), "zip: ~/nothing: not found\n1");
    assert!(!d.world.has("/home/new.zip") && zip(&[]).len() == 22);
}

/// Stopped at any time: the file that was there is whole, or the new one is, and nothing is left beside it.
#[test]
fn stopped_at_any_time() {
    let data = mixed(100_000);
    let packed = |line: &str, d: &mut Desk| {
        d.world.put("/home/a", Kind::File, &data);
        d.world.put("/home/a.gz", Kind::File, b"old");
        d.world.put("/home/a.tar", Kind::File, b"old");
        d.shell.text(line);
        d.shell.text("\n");
    };
    for (line, target) in [("gzip -f a", "/home/a.gz"), ("tar cUf a.tar a", "/home/a.tar")] {
        let mut ended = false;
        for turns in 0.. {
            let mut d = desk();
            packed(line, &mut d);
            for _ in 0..turns * 3 {
                d.turn();
            }
            let busy = d.shell.is_busy();
            // Ctrl+C
            d.shell.key(0xE0, true);
            d.shell.key(6, true);
            d.shell.key(6, false);
            d.shell.key(0xE0, false);
            d.settle();
            assert!(!d.shell.is_busy());
            let new = bytes(&d, target);
            assert!(new == b"old" || new.len() > 30_000, "{line} {turns}: {}", new.len());
            assert!(d.world.has("/home/a") || new != b"old");
            assert!(!d.world.nodes.keys().any(|k| k.ends_with('~')), "{line} {turns}");
            if !busy && turns > 5 {
                ended = true;
                break;
            }
        }
        assert!(ended);
    }
}
