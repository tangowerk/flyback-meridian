//! `cpio` in the shell, and against the programs of this computer where there are some.
mod common;

use common::{Desk, Fake};
use luneo_beam_home::Kind;
use luneo_beam_zip::cpio::{Cpio, Format};
use std::{fs, io::Write, path::{Path, PathBuf}, process::{Command, Stdio}};

/// A folder with a bit of everything.
fn desk() -> Desk {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("mkdir -p /tmp w; cd w; mkdir one one/two empty; echo hello > one/a.txt; echo 12345 > one/two/b; touch one/nothing; seq 20000 > large");
    d
}

fn bytes(d: &Desk, path: &str) -> Vec<u8> {
    d.world.nodes.get(path).unwrap_or_else(|| panic!("no {path}")).data.clone()
}

const NAMES: &str = ".\nempty\nlarge\none\none/a.txt\none/nothing\none/two\none/two/b";

fn is_same(d: &mut Desk, folder: &str) {
    assert_eq!(d.run(&format!("cd /home/w; find . | sort > /tmp/x; cd {folder}; find . | sort | diff - /tmp/x; for f in large one/a.txt one/nothing one/two/b; do cmp $f /home/w/$f; done; cd /home/w")), "", "{folder}");
}

#[test]
fn there_and_back() {
    let mut d = desk();
    for (n, how) in ["", "-H odc", "-c", "--quiet --format=newc"].iter().enumerate() {
        let listed: String = d.run(&format!("find . | sort | cpio -o {how} > ../x; cpio -t < ../x")).split_inclusive('\n').map(|l| l.replace("/\n", "\n")).collect();
        assert_eq!(listed, NAMES, "{how}");
        assert_eq!(d.run(&format!("mkdir ../n{n}; cpio -idF ../x -D ../n{n}")), "4 files, 106k", "{how}");
        is_same(&mut d, &format!("/home/n{n}"));
    }
    // Into a file by its name, and packed.
    assert_eq!(d.run("find one | sort | cpio -o -F ../y.cpio"), "y.cpio, 3 files, 1.0k");
    assert_eq!(d.run("gzip -c ../y.cpio | cpio -idv -D ../g; mkdir ../g; gzip -c ../y.cpio | cpio -idv -D ../g"), "cpio: ~/g: not found\none/a.txt\none/nothing\none/two/b");
    assert_eq!(d.run("cat ../g/one/a.txt"), "hello");
}

#[test]
fn from_folder_to_folder() {
    let mut d = desk();
    assert_eq!(d.run("find . | cpio -pd /tmp/there/x"), "4 files, 106k");
    is_same(&mut d, "/tmp/there/x");
    assert_eq!(d.run("find one -print0 | cpio -0pdv /tmp/z | sort"), "one/a.txt\none/nothing\none/two/b");
    assert_eq!(d.run("echo one/a.txt | cpio -p /tmp/no; echo $?"), "cpio: /tmp/no: not found. -d makes it\n1");
    assert_eq!(d.run("mkdir /tmp/no; echo one/a.txt | cpio -p /tmp/no; echo $?"), "cpio: one/a.txt: its folder isn't there: left out. -d makes it\n0 files, 0\n1");
    // Not into itself without end.
    assert_eq!(d.run("mkdir in; echo x > in/x; find in | cpio -pd in"), "cpio: in/x: is in the folder where all goes: left out\n0 files, 0");
}

#[test]
fn what_is_there_already() {
    let mut d = desk();
    d.run("find one | cpio -o > ../x; echo mine > one/a.txt");
    assert_eq!(d.run("echo one/a.txt | cpio -o | wc -c; cpio -i one/a.txt < ../x; echo $?; cat one/a.txt"), "512\none/a.txt: the one that is there is as new, or newer: it stays. -u replaces it\n0 files, 0\n0\nmine");
    assert_eq!(d.run("cpio -iu a.txt nowhere < ../x; echo $?; cat one/a.txt"), "cpio: nowhere isn't in it. -t lists what is\n1 file, 6\n1\nhello");
    assert_eq!(d.run("cpio -t '*b' < ../x; cpio -t nowhere < ../x"), "one/two/b\ncpio: nowhere isn't in it. -t lists what is");
}

#[test]
fn what_it_refuses() {
    let mut d = desk();
    let usage = "Use: cpio -o|-i|-t|-p [-d] [-u] [-v] [-H newc|odc] [-F file] [-D folder] [folder|name ...]";
    for (line, said) in [
        ("cpio < large", format!("cpio: one of -o, -i, -t and -p. {usage}")),
        ("cpio -io < large", format!("cpio: one of -o, -i, -t and -p. {usage}")),
        ("cpio -o", format!("cpio: the names of the files come through the pipe: find . | cpio -o. {usage}")),
        ("cpio -i", format!("cpio: which archive? {usage}")),
        ("ls | cpio -p", format!("cpio: into which folder? {usage}")),
        ("ls | cpio -o -H tar", "cpio: there is no form tar here, only newc and odc".into()),
        ("ls | cpio -o -H crc", "cpio: crc is only read here. -H newc writes the same without sums".into()),
        ("cpio -i < large", "cpio: it isn't a cpio archive".into()),
        ("cpio -i -D large < large", "cpio: ~/w/large: not a folder".into()),
        ("cat /dev/zero | head -c 9999 | cpio -o", "cpio: these are no names of files, each on a line of its own".into()),
    ] {
        let heard = d.run(line);
        assert_eq!(heard, said, "{line}");
    }
    assert_eq!(d.run("printf '../w/large\\nnowhere\\none/a.txt\\n' | cpio -o > ../x; echo $?; cpio -t < ../x"), "cpio: ../w/large: leads out of its folder: left out. -D names another one\ncpio: ~/w/nowhere: not found\n1\none/a.txt");
}

fn one(out: &mut Vec<u8>, cpio: &mut Cpio, name: &str, data: &[u8]) {
    out.extend(cpio.begin(name, false, data.len() as u64, 4_000_000_000).unwrap());
    out.extend(data);
    out.extend(cpio.end(data.len() as u64));
}

/// Nothing gets out of the folder, nor to what Beam starts or keeps for itself.
#[test]
fn an_archive_that_wants_harm() {
    let mut d = desk();
    let (mut cpio, mut all) = (Cpio::new(Format::Newc), Vec::new());
    for name in ["../out", "a/../../out", "/home/abs", "one", "one/a.txt/x", "con?", "good"] {
        one(&mut all, &mut cpio, name, b"evil");
    }
    all.extend(cpio.finish());
    d.world.put("/home/x", Kind::File, &all);
    let said = d.run("cpio -idu < ../x; echo $?");
    assert!(said.ends_with("2 files, 8\n1") && said.matches("leads out of its folder").count() == 2, "{said}");
    assert!(!d.world.has("/home/out") && !d.world.has("/home/abs") && !d.world.has("/out"));
    assert_eq!((d.world.data("/home/w/home/abs"), d.world.data("/home/w/good"), d.world.data("/home/w/one/a.txt")), ("evil".into(), "evil".into(), "hello\n".into()));
    // Where Beam's own files are.
    d.world.put("/home/autoexec.sh", Kind::File, b"good");
    let (mut cpio, mut all) = (Cpio::new(Format::Odc), Vec::new());
    for name in ["system/ssh/authorized_keys", "home/autoexec.sh", "kernel8.img", "home/fine"] {
        one(&mut all, &mut cpio, name, b"evil");
    }
    all.extend(cpio.finish());
    d.world.put("/home/x", Kind::File, &all);
    for name in ["system/ssh/authorized_keys", "home/autoexec.sh", "kernel8.img", "home/fine"] {
        d.run(&format!("cpio -idu -D / {name} < /home/x"));
    }
    assert_eq!(d.world.data("/home/autoexec.sh"), "good");
    assert!(!d.world.has("/system/ssh/authorized_keys") && d.world.nodes.get("/kernel8.img").is_none_or(|n| n.data != b"evil"));
    assert_eq!(d.world.data("/home/fine"), "evil");
}

/// Whatever is cut off or another byte: no file is half there, and it says so.
#[test]
fn cut_off_and_damaged() {
    let mut d = desk();
    d.run("printf 'one/a.txt\\nlarge\\n' | cpio -o > ../x");
    let good = bytes(&d, "/home/x");
    for n in [3, 50, 111, 130, 5000, good.len() / 2] {
        d.world.put("/home/y", Kind::File, &good[..n]);
        let said = d.run("rm -rf ../t; mkdir ../t; cpio -idF ../y -D ../t; echo $?; ls ../t");
        assert!(said.contains("cpio: ~/y: ") && said.contains("\n1") && !said.contains("large") && !said.contains(".new"), "{n}: {said}");
    }
    for at in (0..250).step_by(3) {
        let mut bad = good.clone();
        bad[at] = b'9';
        d.world.put("/home/y", Kind::File, &bad);
        d.run("rm -rf ../t; mkdir ../t; cpio -idF ../y -D ../t; find ../t");
        assert!(!d.last().contains(".new"), "{at}: {}", d.last());
    }
}

fn has(program: &str) -> bool {
    Command::new(program).arg("--version").output().is_ok()
}

fn through(folder: &Path, program: &[&str], data: &[u8]) -> Vec<u8> {
    let mut child = Command::new(program[0]).args(&program[1..]).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect(program[0]);
    let (mut to, data) = (child.stdin.take().unwrap(), data.to_vec());
    let writer = std::thread::spawn(move || { let _ = to.write_all(&data); });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success(), "{program:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

struct Room(PathBuf);

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn as_others_have_it() {
    let room = Room(std::env::temp_dir().join(format!("beam-cpio-{}", std::process::id())));
    for program in ["cpio", "bsdcpio"].into_iter().filter(|p| has(p)) {
        for form in ["newc", "odc"] {
            let _ = fs::remove_dir_all(&room.0);
            fs::create_dir_all(&room.0).unwrap();
            let mut d = desk();
            d.run(&format!("find . | cpio -o -H {form} > ../x"));
            through(&room.0, &[program, "-id"], &bytes(&d, "/home/x"));
            for name in ["large", "one/a.txt", "one/two/b", "one/nothing"] {
                assert!(fs::read(room.0.join(name)).unwrap() == bytes(&d, &format!("/home/w/{name}")), "{program} {form} {name}");
            }
            // Back again, with two names for one file and a link.
            fs::hard_link(room.0.join("one/a.txt"), room.0.join("again")).unwrap();
            fs::hard_link(room.0.join("one/nothing"), room.0.join("nothing")).unwrap();
            std::os::unix::fs::symlink("/etc/passwd", room.0.join("link")).unwrap();
            let all = through(&room.0, &[program, "-o", "-H", form], b".\nlarge\none\none/two\none/a.txt\none/two/b\none/nothing\nagain\nnothing\nlink\n");
            d.world.put("/home/y", Kind::File, &all);
            assert_eq!(d.run("mkdir ../t; cpio -idF ../y -D ../t; echo $?"), "cpio: link: is a link, which there isn't here: left out\n6 files, 106k\n1", "{program} {form}");
            assert_eq!(d.run("cd ../t; cat again one/a.txt; cmp large ../w/large; wc -c < nothing; cd ../w"), "hello\nhello\n0", "{program} {form}");
            // Only the one whose bytes stand with the other.
            assert_eq!(d.run("mkdir ../u; cpio -idF ../y -D ../u one/a.txt; cat ../u/one/a.txt; ls ../u"), "1 file, 6\nhello\none", "{program} {form}");
        }
    }
}
