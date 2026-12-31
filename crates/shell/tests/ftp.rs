//! `ftp`, and `curl` with such addresses, against a made-up server.
#![allow(dead_code)]
mod common;
#[path = "common/classics.rs"]
mod classics;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, desk, run, until};
use common::Desk;
use luneo_beam_home::Kind;

fn big() -> Vec<u8> {
    (0..1_000_003u64).map(|i| ((i * i) >> 9) as u8).collect()
}

/// A line at the prompt, until the next prompt; what was said.
fn say(d: &mut Desk, line: &str) -> String {
    let before = d.last().len();
    d.shell.text(line);
    d.shell.text("\n");
    d.turn();
    until(d, line, |d| d.shell.is_reading() || !d.shell.is_busy());
    d.settle();
    d.last()[before..].trim_end().trim_end_matches("ftp>").trim_end().into()
}

#[test]
fn in_one_line() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let at = format!("ftp://192.168.7.9:{}", servers.port("ftp"));
    let said = run(&mut d, &format!("ftp {at}/pub/big.bin"));
    assert!(said.starts_with("big.bin, 0.9M, ") && said.ends_with("/s"), "{said}");
    assert!(d.world.nodes["/home/big.bin"].data == big());
    assert_eq!(run(&mut d, &format!("ftp -qo - {at}/readme.txt | tr '\\r' x | head 1")), "hellox");
    assert_eq!(run(&mut d, &format!("curl -s {at}/pub/one.txt {at}/pub/two.txt | tr -d '\\r'")), "1\n2");
    assert_eq!(run(&mut d, &format!("curl -s {at}/pub/ | grep one")), "one.txt");
    assert_eq!(run(&mut d, &format!("wget -q '{at}/pub/a%20b.txt'; cat 'a b.txt'")), "spaces");
    assert_eq!(run(&mut d, &format!("wget -q ftp://kim:secret@192.168.7.9:{}/readme.txt -O r; wc -c < r", servers.port("ftp"))), "19");
    assert!(run(&mut d, &format!("curl ftp://kim:wrong@192.168.7.9:{}/readme.txt", servers.port("ftp"))).contains("Wrong password"));
    assert!(run(&mut d, &format!("curl {at}/none")).contains("No such file"));
    assert!(run(&mut d, &format!("curl -d x {at}/none")).contains("-d is for web servers"));
    // Up, and what is there isn't replaced by a script.
    d.world.put("/home/up.txt", Kind::File, b"one\ntwo\n");
    assert!(run(&mut d, &format!("ftp -u {at}/in/ up.txt")).starts_with("in/up.txt, 8, "));
    assert_eq!(run(&mut d, &format!("curl -s {at}/in/up.txt")), "one\ntwo");
    assert!(run(&mut d, &format!("ftp -u {at}/in/full up.txt")).contains("disk is full"));
}

#[test]
fn line_that_breaks() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let at = format!("ftp://192.168.7.9:{}", servers.port("ftp"));
    let said = run(&mut d, &format!("ftp {at}/pub/cut.bin"));
    assert!(said.contains("The line broke") && said.contains("are here as cut.bin.part"), "{said}");
    assert!(!d.world.has("/home/cut.bin") && d.world.nodes["/home/cut.bin.part"].data == big()[..500_001]);
    // Half of the rest, as each caller hears it break once.
    run(&mut d, &format!("ftp -C {at}/pub/cut.bin"));
    assert!(d.world.nodes["/home/cut.bin.part"].data == big()[..750_002]);
    d.shell.text(&format!("ftp 192.168.7.9 {}\n", servers.port("ftp")));
    until(&mut d, "name", |d| d.shell.is_reading());
    say(&mut d, "");
    say(&mut d, "cd pub");
    assert!(say(&mut d, "reget cut.bin").contains("The line broke"));
    let said = say(&mut d, "reget cut.bin");
    assert!(said.contains("cut.bin, 0.9M, "), "{said}");
    assert!(d.world.nodes["/home/cut.bin"].data == big() && !d.world.has("/home/cut.bin.part"));
    assert!(say(&mut d, "reget cut.bin").contains("is whole already"));
    say(&mut d, "bye");
    assert!(!d.shell.is_busy());
}

#[test]
fn by_hand() {
    let (servers, mut d) = (Servers::start(), desk(80));
    d.shell.text(&format!("ftp 192.168.7.9 {}\n", servers.port("ftp")));
    until(&mut d, "name", |d| d.shell.is_reading());
    assert!(d.last().contains("Welcome to nowhere\n  220 is what this line isn't\nReady\nName (only Enter: anonymous):"), "{}", d.last());
    assert!(say(&mut d, "kim").contains("Password of kim"));
    assert!(say(&mut d, "wrong").contains("Wrong password"));
    say(&mut d, "user kim");
    assert!(say(&mut d, "secret").contains("Hello kim") && !d.last().contains("secret"));
    let all = say(&mut d, "ls");
    assert!(all.contains("     -  in/\n     -  pub/\n    19  readme.txt"), "{all}");
    assert!(say(&mut d, "cd pub").contains("/pub"));
    let all = say(&mut d, "ls");
    assert!(all.contains("red") && !all.contains('\x1b') && all.contains("grün.txt"), "{all}");
    assert!(say(&mut d, "cd nowhere").contains("No such folder"));
    // Texts with the ends of lines of this side.
    say(&mut d, "ascii");
    say(&mut d, "get ../readme.txt r.txt");
    assert_eq!(d.world.data("/home/r.txt"), "hello\nfrom there\n");
    say(&mut d, "binary");
    // One after the other, and only those that are wanted.
    d.shell.text("mget *.txt\n");
    until(&mut d, "question", |d| d.last().contains("get a b.txt?"));
    d.press(0x28);
    until(&mut d, "question", |d| d.last().contains("get grün.txt?"));
    d.press(0x4F);
    d.press(0x28);
    until(&mut d, "question", |d| d.last().contains("get one.txt?"));
    d.press(0x4F);
    d.press(0x4F);
    d.press(0x28);
    until(&mut d, "all", |d| d.shell.is_reading());
    assert!(d.world.has("/home/a b.txt") && !d.world.has("/home/grün.txt") && d.world.has("/home/one.txt") && d.world.has("/home/two.txt"));
    // What is here is only replaced after a question, and what is there, too.
    d.world.put("/home/one.txt", Kind::File, b"mine");
    d.shell.text("get one.txt\n");
    until(&mut d, "question", |d| d.last().contains("Replace it?"));
    d.press(0x4F);
    d.press(0x28);
    until(&mut d, "kept", |d| d.shell.is_reading());
    assert_eq!(d.world.data("/home/one.txt"), "mine");
    d.shell.text("put one.txt\n");
    until(&mut d, "question", |d| d.last().contains("\none.txt is there already"));
    d.press(0x28);
    until(&mut d, "put", |d| d.shell.is_reading());
    say(&mut d, "get one.txt again.txt");
    assert_eq!(d.world.data("/home/again.txt"), "mine");
    say(&mut d, "mkdir new");
    say(&mut d, "rename one.txt new/1");
    assert!(say(&mut d, "size new/1").contains('4') && say(&mut d, "delete new/1").contains("gone"));
    assert!(say(&mut d, "x").contains("help shows") && say(&mut d, "help").contains("reget"));
    say(&mut d, "close");
    assert!(say(&mut d, "ls").contains("nobody is there"));
    say(&mut d, "bye");
    assert!(!d.shell.is_busy());
}

/// One that knows nothing new, and names another computer for its files: nobody goes there. And one of Windows.
#[test]
fn old_servers() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let port = servers.port("ftp");
    assert_eq!(run(&mut d, &format!("ftp ftp://old@192.168.7.9:{port}/readme.txt; wc -c < readme.txt")).lines().last(), Some("19"));
    assert_eq!(run(&mut d, &format!("printf 'cd pub\\nls\\nget grün.txt\\nbye\\n' | ftp -q ftp://old@192.168.7.9:{port}/ | grep gr; cat grün.txt")), "     5  grün.txt\ngreen");
    assert!(run(&mut d, &format!("curl -s ftp://dos@192.168.7.9:{port}/pub/")).contains("a b.txt\n"));
    // In a script the first that fails ends it.
    assert!(run(&mut d, &format!("printf 'cd none\\ndelete readme.txt\\n' | ftp ftp://192.168.7.9:{port}/")).contains("No such folder"));
    assert_eq!(run(&mut d, &format!("curl -s ftp://192.168.7.9:{port}/ | grep read")), "readme.txt");
}
