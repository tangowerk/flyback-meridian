//! The shell and the menus are two ways to the same things: whatever one of them can do the other can, too, but for what is in the lists here with its
//! reason. Something new that only one of them has makes these tests fail.
mod common;

use common::{Desk, Fake};
use flyback_home::{Disks, Ink, Part, Sheet, Wish, bar::Kind};
use std::collections::{BTreeMap, BTreeSet};

/// Where the menus have what a command does.
#[derive(Debug, PartialEq)]
enum At {
    /// One can go there and do it.
    Page(Sheet),
    /// A line of a menu types it.
    Line,
    /// A line of a menu does the same without typing it.
    Entry(&'static str),
    /// Only with something that has the focus, or with a file of one's own.
    Thing,
    /// For whoever types.
    Typed(&'static str),
}

const TEXT: At = At::Typed("works on text or files");
const SCRIPT: At = At::Typed("for scripts and lines");
const FILES: At = At::Typed("names files, and names want a keyboard");
const AWAY: At = At::Typed("wants an address");
const TELLS: At = At::Typed("only tells something, for who wants to know more");

fn at(command: &str) -> At {
    use At::*;
    match command {
        "about" | "help" | "ls" | "cd" | "dial" | "get" | "gopher" | "news" | "receive" | "go" | "mc" | "ask" | "part" => Line,
        "columns" => Line,
        "stop" => Page(Sheet::Open),
        "kill" | "open" | "ps" => Page(Sheet::Open),
        "freeze" => Entry("To the shell"),
        "overlay" => Entry("Overlay"),
        "fast" => Entry("Fast forward"),
        "rewind" => Entry("Back 10 seconds"),
        "port" => Entry("Joystick in port 2"),
        "run" => Page(Sheet::Games),
        "save" => Page(Sheet::SaveState),
        "load" => Page(Sheet::LoadState),
        "reset" => Page(Sheet::Reset),
        "disk" => Page(Sheet::Disks),
        "option" => Page(Sheet::Options),
        "button" => Page(Sheet::Buttons),
        "output" | "cpu" => Page(Sheet::System),
        "eject" | "sync" | "format" | "home" | "bootdisk" | "usb" => Page(Sheet::Usb),
        "mount" | "umount" | "ssh" | "ip" => Page(Sheet::Network),
        "allow" => Page(Sheet::Passes),
        "bluetooth" => Page(Sheet::Bluetooth),
        "wifi" => Page(Sheet::Network),
        "pads" => Page(Sheet::Pads),
        "mode" => Page(Sheet::Mode),
        "geometry" => Page(Sheet::Position),
        "shape" => Page(Sheet::Shape),
        "set" => Page(Sheet::Sound),
        "zone" | "grow" => Page(Sheet::System),
        "top" | "uptime" | "uname" | "ver" => Page(Sheet::Details),
        "reboot" => Page(Sheet::Restart),
        "poweroff" => Page(Sheet::PowerOff),
        "menu" => Typed("opens the pages by name"),
        "clear" => Entry("Clear screen"),
        "clip" => Entry("Paste"),
        "edit" | "rm" | "less" => Thing,
        "cat" | "cp" | "mv" | "mkdir" | "rmdir" | "touch" | "mkdisk" | "hdimage" | "unzip" | "zip" | "gzip" | "gunzip" | "zcat" | "tar" | "cpio" | "find" | "vi" | "pwd" => FILES,
        "du" | "df" | "tree" | "stat" | "file" | "free" | "hostname" | "cal" | "date" | "history" | "man" | "which" | "type" => TELLS,
        "intro" => Typed("a toy"),
        "floppy" => Typed("its drives are at a device that few have, and their disks are easily lost: whoever types a name has thought of it"),
        "screen" | "press" => Typed("what Stan sees and presses, for somebody who has asked him"),
        "saver" => Page(Sheet::Saver),
        "sound" => Typed("plays each of them by its name; the page plays one when it is set"),
        "key" | "scp" | "telnet" | "ping" | "traceroute" | "nslookup" | "dig" | "curl" | "wget" | "nc" | "weather" | "radio" | "ftp" | "tftp" | "finger" | "whois" | "art" => AWAY,
        "irc" => Typed("one talks there, and talking wants a keyboard"),
        "gemini" => Typed("Gopher goes there, too: it is on its first page"),
        "echo" | "grep" | "sed" | "awk" | "head" | "tail" | "from" | "sort" | "uniq" | "cut" | "paste" | "fold" | "tr" | "tac" | "rev" | "nl" | "wc" | "tee" | "comm" | "cmp" | "diff" | "hex" | "xxd" | "od" | "strings"
        | "md5sum" | "sha256sum" | "base64" | "join" | "split" | "patch" | "ed" | "cksum" | "sum" | "uuencode" | "uudecode" | "dd" | "iconv" | "expand" | "unexpand" | "ts" => TEXT,
        "printf" | "seq" | "expr" | "basename" | "dirname" | "test" | "read" | "sleep" | "watch" | "bc" | "yes" | "time" | "xargs" | "sh" | "." | "command" | "alias" | "unalias" | "export" | "readonly" | "local" | "declare"
        | "let" | "env" | "printenv" | "hash" | "unset" | "shift" | "getopts" | "eval" | "exec" | "trap" | "return" | "exit" | "break" | "continue" | "true" | "false" | "mktemp" | "realpath" | "readlink" | "source" | "pathchk" | "getconf" => SCRIPT,
        other => panic!("{other} is new: where do the menus have what it does? If only whoever types needs it, say so here"),
    }
}

/// The command for what a page is for.
fn of_page(sheet: Sheet) -> &'static str {
    match sheet {
        Sheet::Games | Sheet::Files(_) => "run",
        Sheet::Open => "open",
        Sheet::Network => "ssh",
        Sheet::Passes => "allow",
        Sheet::Stan => "ask",
        Sheet::Mode => "mode",
        // With a picture that one looks at while the arrows move it: a line can only open them.
        Sheet::Position => "geometry",
        Sheet::Shape => "shape",
        Sheet::Images | Sheet::Lag | Sheet::Letters => "menu",
        Sheet::Effects | Sheet::Sound | Sheet::Terminal => "set",
        Sheet::Saver => "saver",
        Sheet::Usb => "eject",
        Sheet::Bluetooth => "bluetooth",
        Sheet::Pads => "pads",
        Sheet::System => "zone",
        Sheet::Details => "uname",
        Sheet::Restart => "reboot",
        Sheet::PowerOff => "poweroff",
        Sheet::SaveState => "save",
        Sheet::LoadState => "load",
        Sheet::Disks => "disk",
        Sheet::Options => "option",
        Sheet::Buttons => "button",
        Sheet::Reset => "reset",
    }
}

fn of_wish(wish: &Wish) -> &'static str {
    match wish {
        Wish::Show(sheet) | Wish::Page(sheet) => of_page(*sheet),
        Wish::SwapPorts => "port",
        Wish::GoOn => "go",
        Wish::ToShell => "freeze",
        // Of the mouse and the arrows, and not of a line: nobody types with the picture half down.
        Wish::Pull => "menu",
        // Escape does it.
        Wish::Away => "press",
        Wish::Overlay => "overlay",
        Wish::Hurry => "fast",
        Wish::Rewind => "rewind",
        Wish::End => "stop",
        // A click on the sign before the song; its value in the folder of the player does the same.
        Wish::Pause => "echo",
        Wish::Start(_) => "run",
        Wish::Try(_) => "mode",
        Wish::Place => "geometry",
        Wish::Output(_) => "output",
        Wish::Clock(_) => "cpu",
        Wish::Previous => "reboot",
    }
}

/// All that `help` names.
fn commands() -> BTreeSet<String> {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("help");
    let parts = &d.shell.transcript().blocks.last().unwrap().parts;
    let mut all = BTreeSet::new();
    for line in parts.iter().filter_map(|p| if let Part::Text(lines) = p { Some(lines) } else { None }).flatten().take_while(|l| l.first().is_some_and(|s| !s.text.starts_with("more"))) {
        all.extend(line.iter().filter(|s| s.ink == Ink::Bright).map(|s| s.text.trim().to_string()));
    }
    assert!(all.len() > 100);
    all
}

fn desk(over: bool) -> Desk {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    d.run("run krakout");
    d.world.freeze();
    d.settle();
    d.run("echo text | clip");
    d.run("run galaga");
    d.world.disks = Some(Disks { count: 3, drives: vec![Some(0)] });
    if !over {
        d.world.freeze();
    }
    d.settle();
    d.world.shows_pc = true;
    d.shell.set_over(over);
    d.shell.set_pull(true);
    d
}

/// Every entry of every menu, chosen: what it is called, and the command that does it.
fn entries() -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    for over in [false, true] {
        for menu in 0..6 {
            for i in 0.. {
                let mut d = desk(over);
                d.shell.menu_key(true);
                d.settle();
                d.shell.bar_move(Some(flyback_home::BarSpot::Title(menu)));
                d.settle();
                let entries = &d.shell.transcript().bar.open.as_ref().unwrap().entries;
                let Some(entry) = entries.get(i) else { break };
                if entry.kind != Kind::Choice {
                    continue;
                }
                let name = entry.name.clone();
                let before = d.shell.transcript().blocks.len();
                d.world.wishes.clear();
                let spot = Some(flyback_home::BarSpot::Entry(i));
                d.shell.bar_down(spot);
                d.shell.bar_up(spot);
                d.settle();
                let typed = d.shell.transcript().blocks.get(before).and_then(|b| b.typed.clone());
                let command = match (d.world.wishes.iter().find(|w| !matches!(w, Wish::ToShell) || name == "To the shell"), typed) {
                    (Some(wish), _) => of_wish(wish).to_string(),
                    (None, Some(line)) => line.split(' ').next().unwrap().to_string(),
                    // Keys of the line, which has them itself.
                    (None, None) => match &*name {
                        "Clear screen" => "clear".into(),
                        "Copy" | "Paste" => "clip".into(),
                        "Clear line" | "Go on" => continue,
                        _ => panic!("what does {name} do?"),
                    },
                };
                all.insert(name, command);
            }
        }
    }
    all
}

#[test]
fn whatever_the_menus_do_has_a_command() {
    let commands = commands();
    let entries = entries();
    for (name, command) in &entries {
        assert!(commands.contains(command), "{name}: {command}");
    }
    for (sheet, word, title, _) in Sheet::ALL {
        assert!(commands.contains(of_page(sheet)), "{word}");
        // The same words on both sides.
        assert!(entries.contains_key(&format!("{title}...")) || matches!(sheet, Sheet::Options | Sheet::Buttons | Sheet::Effects), "{title}: {:?}", entries.keys());
    }
}

#[test]
fn whatever_a_command_does_is_in_the_menus() {
    let entries = entries();
    for command in commands() {
        match at(&command) {
            At::Line => assert!(entries.values().any(|c| *c == command), "{command}"),
            At::Entry(name) => assert!(entries.contains_key(name), "{command}: {name}"),
            // What the pages do: the tests of crates/menu press their rows and read the lines.
            At::Page(sheet) => assert!(Sheet::ALL.iter().any(|s| s.0 == sheet), "{command}"),
            At::Thing | At::Typed(_) => (),
        }
    }
}

#[test]
fn pages_by_name() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    let all = d.run("menu");
    for (sheet, word, title, _) in Sheet::ALL {
        assert!(all.lines().any(|l| l.starts_with(word) && l.ends_with(title)), "{all}");
        assert_eq!(Sheet::of_word(word), Some(sheet));
    }
    assert_eq!((d.run("menu sound").as_str(), d.world.wishes.as_slice()), ("", &[Wish::Page(Sheet::Sound)][..]));
    assert_eq!(d.run("menu save"), "menu: nothing is running");
    assert_eq!(d.run("menu nonsense"), "menu: there is no page nonsense. menu shows them all");
    d.world.is_crt = true;
    assert!(d.run("menu effects").contains("only for a display over HDMI"));
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    assert_eq!((d.run("menu LOAD").as_str(), d.world.wishes.last()), ("", Some(&Wish::Page(Sheet::LoadState))));
    assert_eq!(d.run("menu disks"), "menu: what is running has no page disks");
}

#[test]
fn modes_by_name() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("mode"), "288p50        50.08 Hz  now\n576i50        50.00 Hz");
    assert_eq!(d.run("mode 288P50"), "288p50 is on already");
    assert_eq!(d.run("mode 1080p"), "mode: there is no 1080p here. mode shows them all");
    assert!(d.world.wishes.is_empty());
    assert!(d.run("mode 576i50").contains("on trial"));
    assert_eq!(d.world.wishes, [Wish::Try("576i50")]);
}

#[test]
fn place_and_size_by_name() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("geometry"), "288p50\nx           0\ny           0\nwidth       +0.0%\nheight      +0.0%");
    // A place is there at once, a size asks on the screen.
    assert_eq!((d.run("geometry x 2 Y -1").as_str(), d.run("geometry y").as_str()), ("", "-1"));
    assert_eq!(d.run("geometry width -1.2%"), "width -1.2%, height +0.0% is on trial: the screen asks whether it stays");
    assert_eq!(d.run("geometry"), "288p50\nx           +2\ny           -1\nwidth       -1.2%\nheight      +0.0%");
    assert_eq!(d.run("geometry width -1.2"), "");
    assert_eq!((d.run("echo $(geometry width)").as_str(), d.run("geometry 576I50 height").as_str()), ("-1.2", "+0.0"));
    // What the hardware makes of it: the made-up one has even tenths.
    assert_eq!(d.run("geometry width -1.3"), "width -1.2%, height +0.0% is as near as it gets, and on already");
    // Another mode.
    assert_eq!((d.run("geometry 576i50 x -3").as_str(), d.run("geometry 576i50 x").as_str(), d.run("geometry x").as_str()), ("", "-3", "+2"));
    assert_eq!(d.run("geometry x 50"), "geometry: x goes no further than +40");
    for (line, why) in [
        ("geometry 1080p", "geometry: 1080p is no mode here, and none of x y width height. mode shows the modes"), ("geometry x 2 left 3", "geometry: left: there are x y width height"),
        ("geometry x 2 y", "geometry: y what?"), ("geometry x 1.5", "geometry: x 1.5: takes a number like 4"), ("geometry width 1.25", "geometry: width 1.25: takes a number like -1.2"),
        ("geometry x 9999999", "geometry: x 9999999: takes a number like 4"), ("geometry width -", "geometry: width -: takes a number like -1.2"),
    ] {
        assert_eq!(d.run(line), why);
    }
    // Of a PC's picture.
    assert_eq!((d.run("shape left 8 bow -3").as_str(), d.run("shape").as_str()), ("", "288p50\nleft        8\nright       0\ntop         0\nbottom      0\npincushion  0\ntrapezoid   0\nslant       0\nbow         -3"));
    assert_eq!(d.run("shape 576i50 left 1"), "shape: 576i50 has none, its pixels stay as they are");
    // Over a game nobody could answer: whoever is elsewhere hears why.
    d.run("run /games/c64/galaga");
    d.shell.set_apart(true);
    assert!(d.run("geometry height 1").contains("has the screen"));
    assert_eq!((d.run("geometry x 3").as_str(), d.run("geometry x").as_str()), ("", "+3"));
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.geometry.clear();
    assert_eq!(d.run("geometry"), "geometry: it is only for a CRT, and this picture goes over HDMI");
}

#[test]
fn shape_is_there_with_the_picture_of_a_pc() {
    for shows in [false, true] {
        let mut d = desk(false);
        d.world.shows_pc = shows;
        d.shell.menu_key(true);
        d.settle();
        d.shell.bar_move(Some(flyback_home::BarSpot::Title(3)));
        d.settle();
        let entries = &d.shell.transcript().bar.open.as_ref().unwrap().entries;
        assert_eq!((entries.iter().any(|e| e.name == "PC picture..."), entries.iter().any(|e| e.name == "Geometry...")), (shows, true));
    }
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("menu shape"), format!("menu: shape: {}", flyback_home::FOR_PC));
    d.world.shows_pc = true;
    assert_eq!((d.run("menu shape").as_str(), d.world.wishes.last()), ("", Some(&Wish::Page(Sheet::Shape))));
}

#[test]
fn the_overlay() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    for (line, is_on) in [("overlay off", false), ("overlay", true), ("overlay on", true), ("overlay", false), ("overlay on", true), ("overlay off", false)] {
        assert_eq!((d.run(line).as_str(), d.world.overlay), ("", is_on), "{line}");
    }
    assert_eq!(d.run("overlay loud"), "overlay: on or off. Use: overlay [on|off]");
    // The menu shows how it is, and over a game nothing but the box comes.
    let mut d = desk(true);
    for is_on in [false, true] {
        d.shell.menu_key(true);
        d.settle();
        d.shell.bar_move(Some(flyback_home::BarSpot::Title(3)));
        d.settle();
        let entries = &d.shell.transcript().bar.open.as_ref().unwrap().entries;
        let at = entries.iter().position(|e| e.name == "Overlay").unwrap();
        assert_eq!((entries[at].is_on, entries[at].note.as_str()), (is_on, "Super+F1"));
        d.world.wishes.clear();
        let spot = Some(flyback_home::BarSpot::Entry(at));
        d.shell.bar_down(spot);
        d.shell.bar_up(spot);
        d.settle();
        assert_eq!((d.world.wishes.as_slice(), d.world.overlay), (&[Wish::Overlay][..], !is_on));
    }
}

#[test]
fn what_is_in_front_by_name() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    for command in ["port", "fast", "rewind", "reset"] {
        assert_eq!(d.run(command), format!("{command}: nothing is running"));
    }
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    assert_eq!(d.run("port"), "port 2  # where the first joystick is");
    for (line, wish) in [("port 2", None), ("port 1", Some(Wish::SwapPorts)), ("fast off", None), ("fast on", Some(Wish::Hurry)), ("fast", Some(Wish::Hurry)), ("rewind", Some(Wish::Rewind))] {
        d.world.wishes.clear();
        assert_eq!((d.run(line).as_str(), d.world.wishes.first()), ("", wish.as_ref()), "{line}");
    }
    assert_eq!((d.run("port 3"), d.run("fast 2")), ("port: 1 or 2".into(), "fast: on or off. Use: fast [on|off]".into()));
    d.world.players = true;
    assert_eq!(d.run("port"), "port 1  # which player the first controller is");
    let before = d.world.resets;
    assert_eq!((d.run("reset").as_str(), d.world.resets), ("", before + 1));
    assert_eq!((d.run("reset -n").as_str(), d.world.resets), ("", before + 101));
    assert!(d.run("reset old").starts_with("reset: too many words") && d.run("reset new") == "reset: that is now reset -n");
}
