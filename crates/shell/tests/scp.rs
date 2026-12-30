//! `scp` with OpenSSH's own `sftp-server` at the other end.
mod common;
#[path = "common/sockets.rs"]
#[allow(dead_code)]
mod sockets;

use common::{Desk, Fake};
use luneo_beam_home::{Ask, Kind};
use sockets::{Sockets, sftp_server};
use std::{
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt, fs::{PermissionsExt, symlink}},
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// A folder of the other computer, for one test.
struct Far(PathBuf);

impl Drop for Far {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn data() -> Vec<u8> {
    (0..700_001u32).map(|i| (i.wrapping_mul(i) >> 7) as u8).collect()
}

fn desk(name: &str, change: impl FnOnce(&mut Sockets)) -> (Desk, Far, Arc<Mutex<Vec<String>>>) {
    let far = std::env::temp_dir().join(format!("scp-{name}-{}", std::process::id()));
    fs::create_dir_all(far.join("sub/deep")).unwrap();
    fs::write(far.join("large"), data()).unwrap();
    fs::write(far.join("sub/a.txt"), "a").unwrap();
    fs::write(far.join("sub/b.txt"), "bb").unwrap();
    fs::write(far.join("sub/deep/empty"), "").unwrap();
    let mut sockets = Sockets::default();
    sockets.home = far.to_str().unwrap().into();
    change(&mut sockets);
    let calls = sockets.calls.clone();
    let mut world = Fake::new();
    world.net = Box::new(sockets);
    (Desk::new(world, "/home", 80), Far(far), calls)
}

fn run(d: &mut Desk, line: &str) -> String {
    d.shell.text(line);
    d.shell.text("\n");
    for _ in 0..400_000 {
        d.turn();
        if !d.shell.is_busy() {
            d.settle();
            return d.last();
        }
    }
    panic!("{line}: never ends: {}", d.last());
}

/// As in a script: nobody is asked.
fn script(d: &mut Desk, line: &str) -> String {
    d.world.put("/home/t.sh", Kind::File, format!("{line}\necho $?\n").as_bytes());
    run(d, "/home/t.sh")
}

#[test]
fn there_and_back() {
    if sftp_server().is_none() {
        return;
    }
    let (mut d, far, calls) = desk("both", |_| ());
    assert_eq!(run(&mut d, "scp kim@192.168.7.9:large ."), "1 file");
    assert!(d.world.nodes["/home/large"].data == data());
    assert_eq!(calls.lock().unwrap()[..], ["kim@192.168.7.9 192.168.7.9:22"]);
    assert_eq!(run(&mut d, "scp -P 2222 large kim@192.168.7.9:sub/new"), "1 file");
    assert!(fs::read(far.0.join("sub/new")).unwrap() == data() && calls.lock().unwrap()[1].ends_with(":2222"));
    // Into a folder, and with a name of its own.
    assert_eq!(run(&mut d, "mkdir in; scp kim@192.168.7.9:sub/a.txt in; scp kim@192.168.7.9:sub/b.txt in/c; cat in/a.txt in/c"), "1 file\n1 file\nabb");
    // Whole folders, both ways; the home of the other side has a name, too.
    assert_eq!(run(&mut d, "scp -r kim@192.168.7.9:sub kim@192.168.7.9:sub/deep in"), "5 files");
    assert_eq!((d.world.data("/home/in/sub/b.txt"), d.world.data("/home/in/sub/deep/empty"), d.world.has("/home/in/deep/empty")), ("bb".into(), String::new(), true));
    assert_eq!(run(&mut d, "scp -rq in kim@192.168.7.9:"), "");
    assert_eq!((fs::read(far.0.join("in/sub/a.txt")).unwrap(), fs::read(far.0.join("in/deep/empty")).unwrap().len()), (b"a".to_vec(), 0));
    // In quotes, too: they keep the shell here from it, as elsewhere.
    for line in ["mkdir q; scp 'kim@192.168.7.9:sub/?.txt' q", "mkdir r; scp kim@192.168.7.9:sub/*.txt r"] {
        assert_eq!(run(&mut d, line), "2 files");
    }
    assert_eq!(run(&mut d, "cat q/a.txt q/b.txt r/a.txt r/b.txt"), "abbabb");
    let home = far.0.file_name().unwrap().to_str().unwrap().to_lowercase();
    run(&mut d, "mkdir all; scp -r kim@192.168.7.9: all");
    assert!(d.world.nodes.keys().any(|k| k.to_lowercase() == format!("/home/all/{home}/sub/a.txt")), "{:?}", d.world.nodes.keys());
}

#[test]
fn what_is_there_stays() {
    if sftp_server().is_none() {
        return;
    }
    let (mut d, _far, _) = desk("stays", |s| s.most = Some(300_000));
    d.world.put("/home/large", Kind::File, b"old");
    // It breaks off in the middle.
    assert_eq!(script(&mut d, "scp kim@192.168.7.9:large ."), "scp: 192.168.7.9: the other side has hung up\n1");
    assert_eq!(d.world.data("/home/large"), "old");
    assert!(!d.world.nodes.keys().any(|k| k.ends_with('~')));
    d.shell.text("scp kim@192.168.7.9:sub/a.txt large\n");
    for _ in 0..40_000 {
        d.turn();
    }
    assert!(d.last().contains("is there already. Replace it?"), "{}", d.last());
    d.press(0x29);
    d.settle();
    assert_eq!(d.world.data("/home/large"), "old");
    let (mut d, _far, _) = desk("full", |_| ());
    d.world.room = 100_000;
    assert_eq!(script(&mut d, "scp kim@192.168.7.9:large ."), "scp: ~/large: the card is full\n1");
    assert!(!d.world.has("/home/large"));
}

/// Names that lead elsewhere can't come from a real one: crates/shell/src/scp.rs lets none with a / in. But all others can.
#[test]
fn names_and_kinds_of_others() {
    if sftp_server().is_none() {
        return;
    }
    let (mut d, far, _) = desk("names", |_| ());
    let at = far.0.join("odd");
    fs::create_dir(&at).unwrap();
    for name in [&b"good"[..], b"a:b", b"new\nline", b"\xFF\xFE", b"dot."] {
        fs::write(at.join(OsStr::from_bytes(name)), "x").unwrap();
    }
    symlink(".", at.join("circle")).unwrap();
    symlink("good", at.join("link")).unwrap();
    symlink("nowhere", at.join("dead")).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(at.join("pipe")).status().unwrap().success());
    fs::write(at.join("shut"), "x").unwrap();
    fs::set_permissions(at.join("shut"), fs::Permissions::from_mode(0o000)).unwrap();
    // Root may read this one all the same, and CI is root.
    let root = fs::read(at.join("shut")).is_ok();
    if root {
        fs::remove_file(at.join("shut")).unwrap();
    }
    let said = script(&mut d, "scp -r kim@192.168.7.9:odd .");
    let mut there: Vec<_> = d.world.nodes.keys().filter_map(|k| k.strip_prefix("/home/odd/")).collect();
    there.sort_unstable();
    assert_eq!(there, ["good", "link"], "{said}");
    for part in ["odd/a:b: no file here can have this name", "odd/dead: is a link or no file", "odd/circle: is a link", "odd/pipe: is a link or no file", "is no name"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert!(root || said.contains("odd/shut: it isn't allowed"), "{said}");
    assert!(said.ends_with("\n1"), "{said}");
}

#[test]
fn what_goes_wrong() {
    if sftp_server().is_none() {
        return;
    }
    let (mut d, _far, calls) = desk("wrong", |_| ());
    d.world.put("/home/x", Kind::File, b"x");
    let pc = "kim@192.168.7.9";
    for (line, said) in [
        ("scp PC:none .", "scp: 192.168.7.9:none: not found\n1"),
        ("scp PC:none PC:sub/a.txt .", "scp: 192.168.7.9:none: not found\n1"),
        ("scp PC:sub .", "scp: 192.168.7.9:sub: is a folder, -r copies it\n1"),
        ("scp PC:sub/a.txt PC:sub/b.txt nowhere", "scp: ~/nowhere: not found\n1"),
        ("scp x PC:none/x", "scp: 192.168.7.9:none/x: not found\n1"),
        ("scp x none PC:", "scp: ~/none: not found\n1"),
        ("scp 'PC:*.zip' .", "scp: 192.168.7.9:*.zip: nothing fits\n1"),
        ("scp PC:x PC:y", "scp: from one computer to another: only by way of this one\n1"),
        ("scp x y", "scp: which other computer? name:path, or cp for files here\n1"),
        ("scp x PC:x .", "scp: from there or from here, not both\n1"),
        ("scp 192.168.7.9:x .", "scp: as who? user@192.168.7.9:...\n1"),
        ("scp", "scp: what and where to? Use: scp [-r] [-P port] [-q] from ... to\n2"),
    ] {
        assert_eq!(script(&mut d, &line.replace("PC", pc)), said, "{line}");
    }
    assert_eq!(d.world.data("/home/a.txt"), "a");
    // In a script nobody can say whether a computer is the right one.
    let (mut d, _far, asked) = desk("trust", |s| s.asks = vec![Ask::Host { fingerprint: "SHA256:abc".into(), changed: true }]);
    assert_eq!(script(&mut d, &format!("scp {pc}:large .")), "scp: 192.168.7.9: this computer has another key than before: SHA256:abc. Go there from the screen first\n1");
    assert!(asked.lock().unwrap().contains(&"No".into()) && !d.world.has("/home/large"));
    assert!(calls.lock().unwrap().len() > 5);
}
