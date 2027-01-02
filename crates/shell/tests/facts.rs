//! Stan looks before he acts, and before he says no: with the real manual, and with a model that guesses until it has read the sentence that matters.
#![allow(dead_code)]
mod common;
#[path = "common/classics.rs"]
mod classics;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, run, until};
use common::{ALL_OF_IT, Desk, whole};
use flyback_home::Kind;
use flyback_shell::Key;

fn start(columns: usize) -> (Servers, Desk) {
    ALL_OF_IT.store(true, std::sync::atomic::Ordering::Relaxed);
    let (servers, mut d) = (Servers::of("fake_model.py"), classics::desk(columns));
    let address = format!("http://192.168.7.9:{}/v1", servers.port("model"));
    d.world.door.stan = flyback_home::Stan { address, model: "old-set-7b".into(), known: d.world.door.stan.known, ..Default::default() };
    (servers, d)
}

struct Case {
    asked: &'static str,
    /// What he looks up by himself, if anything.
    first: &'static str,
    /// Without having read this he says the other.
    read: &'static str,
    blind: &'static str,
    right: &'static str,
}

/// All that anybody has seen of it.
fn asks(d: &mut Desk, c: &Case) -> String {
    let quoted = |t: &str| format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"));
    let json = format!("{{\"first\":{},\"read\":{},\"blind\":{},\"right\":{}}}", quoted(c.first), quoted(c.read), quoted(c.blind), quoted(c.right));
    let hex: String = json.bytes().map(|b| format!("{b:02x}")).collect();
    d.shell.press_key(Key::Ctrl('u'), false, true, false);
    d.shell.text("ask new\n");
    until(d, "new", |d| !d.shell.is_busy());
    d.shell.text("clear\n");
    until(d, "clear", |d| !d.shell.is_busy());
    d.shell.text(&format!("ask {} CASE:{hex}\n", c.asked));
    // Whatever asks something is answered by nobody here: what it asks about is what counts.
    until(d, c.asked, |d| !d.shell.is_busy() || d.shell.question().is_some());
    d.settle();
    let all = whole(d.shell.transcript(), 200) + &d.shell.transcript().typing;
    if d.shell.question().is_some() {
        d.shell.press_key(Key::Escape, false, false, false);
        until(d, c.asked, |d| !d.shell.is_busy());
    }
    all
}

const fn case(asked: &'static str, first: &'static str, read: &'static str, blind: &'static str, right: &'static str) -> Case {
    Case { asked, first, read, blind, right }
}

const NO: &str = "Das geht hier nicht.";

/// He gets the right place of the manual by himself, whether he has thought of looking or not.
#[test]
fn requests() {
    let (_servers, mut d) = start(80);
    for folder in ["/home/setup", "/games/amiga", "/games/pc", "/games/mac", "/roms/pc", "/net"] {
        d.world.put(folder, Kind::Folder, b"");
    }
    d.world.put("/home/autoexec.sh", Kind::File, b"echo hi\n");
    for file in ["/home/setup/a.adf", "/home/setup/b.adf"] {
        d.world.put(file, Kind::File, &[1; 901_120]);
    }
    let cases = [
        // Installing a system.
        case("installiere bitte das workbench 1.3 aus /home/setup auf eine festplatte", "NONE", "copy df0: dh0: all", NO, "$ mkdir /games/amiga/os"),
        case("bitte install workbench 1.3 from the disks in /home/setup", "LOOK man -k workbench", "copy df0: dh0: all", NO, "$ mkdir /games/amiga/wb"),
        // The wrong tool, until he has read what it is for.
        case("bitte pack die zwei disketten auf ein festplattenimage", "NONE", "a hard disk for the PC, from the folder of a DOS game", "$ hdimage -r a.adf /home/setup /home/wb.img", "$ ls /home/setup"),
        case("bitte entpack die adf in /home/setup", "NONE", "take files out of a .zip", "$ unzip /home/setup/a.adf -d /home/out", "$ ls /home/setup"),
        // A hard disk for DOS, and one for the Macintosh.
        case("bitte leg eine festplatte für dos an", "NONE", "mkdisk -s 200M -n GAMES", NO, "$ mkdir /games/pc/new"),
        case("bitte leg eine leere festplatte für den macintosh an", "LOOK man macintosh", "mkdisk -s 500M /games/mac/os/disk.img", NO, "$ mkdir /games/mac/os"),
        case("how do I bring DOS to the PC", "NONE", "scp dos.img ADDRESS:/roms/pc/", "There is no way.", "Like this.\n$ ls /roms/pc"),
        // Disks of a game.
        case("wie wechsel ich im spiel die diskette?", "NONE", "disk 2              # the second one", NO, "So.\n$ disk 2"),
        case("how do I get a second drive in an amiga game", "LOOK man disks second drive", "option drives 2", "That's impossible.", "So.\n$ option drives 2"),
        // Sound and picture.
        case("warum höre ich keinen ton?", "LOOK man troubleshooting", "always comes out of the jack", "Keine Ahnung, geht nicht.", "Der Ton kommt aus der Buchse."),
        case("bitte mach die schwarzen ränder weg", "NONE", "geometry", NO, "$ geometry width 2"),
        case("why does the workbench text flicker", "NONE", "option interlace off", "I can't know that.", "Two fields.\n$ option interlace off"),
        // The network.
        case("verbinde mich bitte mit meinem nas", "NONE", "mount -u kim //nas/music", NO, "$ ls /net"),
        case("wie komme ich ins wlan?", "NONE", "wifi join", NO, "So.\n$ wifi join"),
        case("how can I pair my controller", "NONE", "bluetooth", "You cannot.", "So.\n$ bluetooth"),
        case("how do I copy files from my pc", "LOOK man -k scp", "ssh pair", "There's no way.", "So.\n$ ssh pair"),
        // All the rest.
        case("wie ziehe ich mit allem auf die usb platte um?", "LOOK man usb-disks home", "home set /usb/", NO, "So.\n$ home"),
        case("how do I read my old floppy disks with a greaseweazle", "NONE", "Greaseweazle", "Not possible.", "So.\n$ floppy"),
        case("wie spule ich im spiel zurück, rewind?", "NONE", "ewind", NO, "Halt Super und Bild auf."),
        case("bitte stell beim start immer die uhr ein, autoexec", "NONE", "autoexec.sh", NO, "$ cat /home/autoexec.sh"),
        case("a game stays black on the amiga, why", "NONE", "1.5 MB", "I can't say.", "Another Amiga.\n$ option"),
    ];
    let mut wrong = Vec::new();
    for c in &cases {
        let said = asks(&mut d, c);
        if std::env::var_os("SHOW").is_some() {
            println!("{said}\n");
        }
        let right = c.right.lines().last().unwrap().trim_start_matches("$ ");
        let blind = c.blind.lines().any(|b| said.contains(b.trim_start_matches("$ ")));
        if !said.contains(right) || blind || said.contains("Kein Befehl") || said.contains("NONE") {
            wrong.push(said);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// What he wants to read is for him: it doesn't run, and who watches sees that he reads.
#[test]
fn he_reads_instead_of_showing() {
    let (_servers, mut d) = start(80);
    let said = asks(&mut d, &case("bitte richte mir das workbench ein", "NONE", "SUBSTANCE", "$ man amiga-500\n$ man -k workbench", "It is known."));
    assert!(said.contains("Stan reads: man amiga-500, man -k workbench") && !said.contains("KICKSTART"), "{said}");
    // Who wants to see it does.
    let said = asks(&mut d, &case("bitte zeig mir die hilfe zu disks", "NONE", "SUBSTANCE", "$ help ls", ""));
    assert!(said.contains("ls ["), "{said}");
}

/// A person who waits never hears that there is no command.
#[test]
fn no_command_needed() {
    let (_servers, mut d) = start(80);
    for idle in ["Kein Befehl nötig.", "(Kein Befehl nötig.)", "NONE", "", "No command needed."] {
        for asked in ["bist du noch da?", "na dann danke dir", "how are you"] {
            let said = asks(&mut d, &case(asked, "NONE", "sees nothing of that", idle, "Ich bin da."));
            assert!(said.contains("Ich bin da.") && !said.contains("Befehl") && !said.contains("command needed") && !said.contains("NONE"), "{idle:?}: {said}");
            // Nor if he has nothing at all.
            let said = asks(&mut d, &case(asked, "NONE", "NEVER THERE", idle, ""));
            assert!(said.contains("it had nothing to say") && !said.contains("Befehl") && !said.contains("NONE"), "{idle:?}: {said}");
        }
    }
}

/// All of its room went into thoughts, or half of a line is missing.
#[test]
fn no_room_left() {
    let (_servers, mut d) = start(80);
    let said = run(&mut d, "ask how is your musing");
    assert!(said.starts_with("We had") && !said.contains("nothing to say"), "{said}");
    d.shell.press_key(Key::Escape, false, false, false);
    assert_eq!(run(&mut d, "ask how is it cutshort"), "Here.");
    assert_eq!(d.shell.transcript().typing, "");
}

/// As `cp` has it: what he is at, and for how long. It goes when he speaks, and no talk remembers it.
#[test]
fn he_thinks() {
    let (_servers, mut d) = start(40);
    d.shell.text("ask how silent are you\n");
    until(&mut d, "the first", |d| d.last().ends_with("Stan thinks"));
    until(&mut d, "seconds", |d| d.last().ends_with("Stan thinks  3 s"));
    until(&mut d, "more", |d| d.last().ends_with("Stan thinks  4 s"));
    assert_eq!(whole(d.shell.transcript(), 40).matches("Stan thinks").count(), 1);
    classics::picture(&d, "stan-thinks");
    d.shell.press_key(Key::Escape, false, false, false);
    until(&mut d, "the end", |d| !d.shell.is_busy());
    assert!(!d.last().contains("Stan thinks"), "{}", d.last());
    assert!(!run(&mut d, "ask how full is my card?").contains("Stan thinks"));
    assert!(!d.world.data("/home/.stan").contains("thinks"));
}

/// The real pages in the small and in the usual letters.
#[test]
fn what_the_manual_looks_like() {
    for columns in [40, 80] {
        for (line, name) in [("man", "man"), ("man amiga-500", "man-page"), ("man -k hard disk | cat", "man-k"), ("man installing-workbench copy", "man-part")] {
            let (_servers, mut d) = start(columns);
            d.shell.text(&format!("{line}\n"));
            (0..2000).for_each(|_| d.turn());
            classics::picture(&d, name);
        }
    }
}
