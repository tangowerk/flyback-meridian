//! `ftp`, and `curl` with such addresses, against a made-up server.
#![allow(dead_code)]
mod common;
#[path = "common/classics.rs"]
mod classics;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, desk, run, until};
use common::Desk;
use flyback_home::Kind;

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
    assert_eq!(run(&mut d, &format!("ftp -qo - {at}/readme.txt | tr '\\r' x | head -n 1")), "hellox");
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
fn onto_a_share() {
    let (servers, mut d) = (Servers::start(), desk(80));
    d.world.put("/net", Kind::Folder, b"");
    d.world.put("/net/pub", Kind::Folder, b"");
    let at = format!("ftp://192.168.7.9:{}", servers.port("ftp"));
    let said = run(&mut d, &format!("cd /net/pub; ftp {at}/pub/big.bin"));
    assert!(said.starts_with("big.bin, 0.9M, ") && d.world.nodes["/net/pub/big.bin"].data == big(), "{said}");
    assert!(!d.world.has("/net/pub/big.bin.part"));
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

/// With files that Flyback starts, or a game keeps. The server has old ones of the same names.
fn kept(servers: &Servers) -> (Desk, String) {
    let mut d = desk(80);
    for folder in ["/saves", "/saves/C64", "/home/bin", "/tmp"] {
        d.world.put(folder, Kind::Folder, b"");
    }
    for (path, text) in [("/home/a.txt", "apple\n"), ("/home/autoexec.sh", "echo 1\n"), ("/home/bin/tool.sh", "echo 2\n"), ("/saves/C64/1.sav", "state\n"), ("/tmp/old", "old\n")] {
        d.world.put(path, Kind::File, text.as_bytes());
    }
    let at = format!("ftp://192.168.7.9:{}", servers.port("ftp"));
    for name in ["a.txt", "autoexec.sh", "tool.sh", "1.sav"] {
        assert!(run(&mut d, &format!("ftp -u {at}/in/{name} /tmp/old")).starts_with("in/"));
    }
    (d, at)
}

const OLD: [&str; 4] = ["old"; 4];

/// `a.txt`, `autoexec.sh`, `tool.sh` and `1.sav` as the server has them.
fn there(d: &mut Desk, at: &str) -> [String; 4] {
    ["a.txt", "autoexec.sh", "tool.sh", "1.sav"].map(|name| run(d, &format!("curl -s {at}/in/{name}")))
}

/// A line at the prompt; whatever is asked gets the first answer.
fn say_yes(d: &mut Desk, line: &str) -> String {
    let before = d.last().len();
    d.shell.text(line);
    d.shell.text("\n");
    d.turn();
    for _ in 0..50 {
        let asks = |d: &Desk| d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).any(|p| matches!(p, flyback_home::Part::Buttons(_)));
        until(d, line, |d| d.shell.is_reading() || !d.shell.is_busy() || asks(d));
        if !asks(d) {
            d.settle();
            return d.last()[before..].into();
        }
        d.press(0x28);
    }
    panic!("{line}: asks for ever");
}

fn call(d: &mut Desk, servers: &Servers) {
    d.shell.text(&format!("ftp 192.168.7.9 {}\n", servers.port("ftp")));
    until(d, "name", |d| d.shell.is_reading());
    for line in ["", "cd in", "prompt"] {
        say(d, line);
    }
}

/// Whatever a person names goes there whole, also with a pattern, and in the folder where `lcd` has led.
#[test]
fn what_is_named_goes() {
    for (lines, new) in [
        (&["mput *"][..], ["apple", "echo 1", "old", "old"]), (&["mput *.sh"], ["old", "echo 1", "old", "old"]), (&["mput bin/*"], ["old", "old", "echo 2", "old"]), (&["put autoexec.sh"], ["old", "echo 1", "old", "old"]),
        (&["lcd /saves/C64", "mput *"], ["old", "old", "old", "state"]), (&["lcd /saves/C64", "put 1.sav"], ["old", "old", "old", "state"]), (&["put /saves/C64/1.sav"], ["old", "old", "old", "state"]),
        (&["lcd bin", "mput t*"], ["old", "old", "echo 2", "old"]), (&["lcd /saves", "lcd /none", "lcd ../home", "put autoexec.sh"], ["old", "echo 1", "old", "old"]), (&["lcd /", "lcd home/bin", "put tool.sh"], ["old", "old", "echo 2", "old"]),
    ] {
        let servers = Servers::start();
        let (mut d, at) = kept(&servers);
        call(&mut d, &servers);
        for line in lines {
            say_yes(&mut d, line);
        }
        assert!(say(&mut d, "pwd").contains("/in"), "{lines:?}: {}", d.last());
        say(&mut d, "bye");
        assert_eq!(there(&mut d, &at), new, "{lines:?}");
    }
}

/// The same through the pipe, where names that are there already end it: these are new ones.
#[test]
fn what_a_script_names_goes() {
    let servers = Servers::start();
    let (mut d, at) = kept(&servers);
    for (n, (lines, whole)) in [
        ("put autoexec.sh NEW", "echo 1"), ("put /saves/C64/1.sav NEW\\n", "state"), ("lcd /saves/C64\\nput 1.sav NEW", "state"), ("lcd /saves\\nlcd C64\\nput 1.sav NEW\\nbye\\n", "state"), ("lcd bin\\nput tool.sh NEW\\n", "echo 2"),
    ].into_iter().enumerate() {
        let name = format!("new{n}");
        let said = run(&mut d, &format!("printf 'cd in\\n{}' | ftp {at}/", lines.replace("NEW", &name)));
        assert_eq!(run(&mut d, &format!("curl -s {at}/in/{name}")), whole, "{lines}: {said}");
    }
    run(&mut d, &format!("printf 'mkdir some\\ncd some\\nprompt\\nmput *.sh' | ftp {at}/"));
    assert_eq!(run(&mut d, &format!("curl -s {at}/some/autoexec.sh")), "echo 1");
    // In one line, too.
    for (line, name, whole) in [("ftp -u AT/one/ bin/*.sh", "tool.sh", "echo 2"), ("cd /; ftp -u AT/one/ home/*.sh; cd", "autoexec.sh", "echo 1"), ("cd /saves; ftp -u AT/one/ C64/*.sav; cd", "1.sav", "state")] {
        run(&mut d, &line.replace("AT", &at));
        assert_eq!(run(&mut d, &format!("curl -s {at}/one/{name}")), whole, "{line}");
    }
    assert_eq!(there(&mut d, &at), OLD);
}

/// What can't be read here leaves the server's file as it was, and what breaks off in the middle says so. The line stays.
#[test]
fn what_cant_be_read_stays_there() {
    let servers = Servers::start();
    let (mut d, at) = kept(&servers);
    call(&mut d, &servers);
    d.world.broken = Some("/home/a.txt".into());
    for line in ["put a.txt", "mput a*", "put /system/none a.txt", "put bin a.txt"] {
        let said = say_yes(&mut d, line);
        assert!(!said.contains("cut off") && !said.contains("/s\n"), "{line}: {said}");
        assert!(say(&mut d, "pwd").contains("/in"), "{line}");
    }
    say(&mut d, "bye");
    assert_eq!(there(&mut d, &at), OLD);
    // It begins well.
    d.world.put("/home/big.bin", Kind::File, &big());
    (d.world.broken, d.world.broken_at) = (Some("/home/big.bin".into()), 300_000);
    call(&mut d, &servers);
    let said = say_yes(&mut d, "put big.bin");
    assert!(said.contains("the card can't be read") && said.contains("big.bin there may be cut off now"), "{said}");
    assert!(say_yes(&mut d, "put a.txt").contains("a.txt, 6, "), "{}", d.last());
    say(&mut d, "bye");
    // Nothing at all is a file as well.
    d.world.put("/home/empty", Kind::File, b"");
    run(&mut d, &format!("ftp -u {at}/in/empty empty"));
    assert_eq!(run(&mut d, &format!("curl -s {at}/in/ | grep empty; curl -s {at}/in/a.txt")), "empty\napple");
}

/// `*` of what a server has isn't a word for what Flyback starts here.
#[test]
fn what_a_server_has_starts_nothing() {
    let servers = Servers::start();
    let (mut d, at) = kept(&servers);
    d.world.nodes.remove("/home/autoexec.sh");
    let said = run(&mut d, &format!("printf 'cd in\\nprompt\\nmget *.sh' | ftp {at}/"));
    assert!(said.contains("ftp may not write there, as Flyback starts what is there"), "{said}");
    assert!(!d.world.has("/home/autoexec.sh"));
}

/// If the server has nothing to send, all is here as it was.
#[test]
fn nothing_here_goes_before_it_comes() {
    let servers = Servers::start();
    let (mut d, _) = kept(&servers);
    for (name, text) in [("cut.bin", "mine"), ("none.bin.part", "half"), ("none.bin", "whole")] {
        d.world.put(&format!("/home/{name}"), Kind::File, text.as_bytes());
    }
    call(&mut d, &servers);
    for line in ["get none.bin", "reget none.bin", "get none.bin a.txt", "reget none.bin a.txt", "mget none*"] {
        say_yes(&mut d, line);
        assert_eq!(["cut.bin", "none.bin.part", "none.bin", "a.txt"].map(|n| d.world.data(&format!("/home/{n}"))), ["mine", "half", "whole", "apple\n"], "{line}");
        assert!(!d.world.has("/home/a.txt.part") && say(&mut d, "pwd").contains("/in"), "{line}");
    }
    // The size is known, but then it is gone.
    say(&mut d, "cd ../pub");
    let said = say_yes(&mut d, "reget lost.bin cut.bin");
    assert!(said.contains("No such file") && d.world.data("/home/cut.bin") == "mine" && !d.world.has("/home/cut.bin.part"), "{said}");
    // One that another program has left goes on.
    d.world.put("/home/two.txt", Kind::File, b"2");
    say(&mut d, "reget two.txt");
    assert_eq!(d.world.data("/home/two.txt"), "2\r\n");
    say(&mut d, "bye");
}
