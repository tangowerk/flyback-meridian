//! One way to type for all commands and settings (docs/shell.md, "One way to type"), a line for whatever the menu does, and `set -p`.
mod common;

use common::{Desk, Fake};
use flyback_games::{Library, buttons::Bind};
use flyback_home::{Board, Choice, Disks, Event, Pad, Passes, SHAPE, Sheet, TONES};
use flyback_menu::{part, Action, Around, Button, Facts, Folder, KNOBS, Menu, Running, Settings, States, Tone};
use flyback_proto::{Mode, SceneNames};
use flyback_saver::Saver;
use flyback_systems::{System, buttons::Layout};
use std::{collections::BTreeMap, sync::LazyLock};

/// They only say, compare or calculate something, or do nothing at all: an option they don't know is a word like any other.
const WORDS: [&str; 10] = ["echo", "printf", "expr", "test", "let", "eval", "true", "false", "find", "set"];

/// With the settings of a device whose picture has this mode.
fn real(settings: Settings, mode: &str) -> Desk {
    let mut w = Fake::new();
    w.is_crt = Mode::from_name(mode).unwrap().is_scart();
    w.real = Some((Menu::new(settings), Mode::from_name(mode).unwrap()));
    Desk::new(w, "/home", 80)
}

fn settings(d: &mut Desk) -> &mut Settings {
    &mut d.world.real.as_mut().unwrap().0.settings
}

fn code(d: &mut Desk) -> String {
    d.run("echo $?")
}

/// What stands in a file then: on the screen some are sliders.
fn text(d: &mut Desk, line: &str) -> String {
    d.run(&format!("{line} > /home/said; cat /home/said"))
}

/// A game with everything that can be changed in one.
fn with_a_game() -> Desk {
    let mut w = Fake::new();
    w.board = Board { output: Some("auto"), clock: Some("1500") };
    w.disks = Some(Disks { count: 3, drives: vec![Some(0), None] });
    let choice = |name, values, means| Choice { name, values, now: 0, at_once: false, means };
    w.options = vec![choice("floppy", &["normal", "fast"], None), choice("run-ahead", &["as set", "off", "1", "2"], Some("off"))];
    w.for_all = vec![choice("run-ahead", &["off", "1", "2"], None)];
    w.machines = (vec!["A500 1 MB, as usual", "A500 512 KB, early games"], Some(0));
    w.pad = Some(Pad { lines: BUTTONS.map(|b| format!("button-{b} {}\n", if b == "a" { "fire auto-3" } else { "nothing" })).concat(), does: vec!["up", "fire"] });
    let mut d = Desk::new(w, "/games/c64", 80);
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    d
}
const BUTTONS: [&str; 16] = ["up", "down", "left", "right", "a", "b", "x", "y", "lb", "rb", "lt", "rt", "select", "start", "l3", "r3"];

#[test]
fn every_command_is_asked_and_misused_in_the_same_way() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    let all = d.run("help all");
    let names: Vec<String> = all.lines().filter(|l| !l.starts_with(' ')).filter_map(|l| l.split(' ').next()).map(String::from).collect();
    assert!(names.len() > 190, "{}", names.len());
    for name in &names {
        let help = d.run(&format!("help {name}"));
        assert!(help.starts_with(name.as_str()), "{name}: {help}");
        if !WORDS[..4].contains(&name.as_str()) {
            assert_eq!(d.run(&format!("{name} --help")), help);
            assert_eq!(code(&mut d), "0", "{name} --help");
        }
        if WORDS.contains(&name.as_str()) {
            continue;
        }
        // Also behind other options, but not where a word may be meant for somebody else.
        assert_eq!(d.run(&format!("{name} --help a b")), help, "{name} --help a b");
        // -h alone, unless it is an option of its own: these are the ones that others have, too.
        if ["ls", "df", "du", "free", "sort", "poweroff", "whois", "grep"].contains(&name.as_str()) {
            assert!(d.run(&format!("{name} -h")) != help || name == "grep", "{name} has no -h of its own any more");
        } else {
            assert_eq!(d.run(&format!("{name} -h")), help, "{name} -h");
        }
        for wrong in ["-Q", "--nosuch"] {
            let said = d.run(&format!("{name} {wrong}"));
            assert!(said.starts_with(&format!("{name}: there is no {wrong}")) && said.contains(&format!("Use: {name}")), "{said}");
            assert_eq!(d.run(&format!("{name} {wrong} 2>/dev/null; echo $?")), "2", "{name} {wrong}");
        }
    }
    // Text isn't asked.
    assert_eq!(d.run("echo --help; echo -h; echo a | grep -e --help; echo $?; echo a | grep -- --help; echo $?"), "--help\n-h\n1\n1");
    d.run("echo 'echo $1' > say.sh");
    assert_eq!((d.run("say --help"), d.run("say -h"), d.run("env sh say.sh --help")), ("--help".into(), "-h".into(), "--help".into()));
}

/// What can't be meant is 2, and what didn't work is 1.
#[test]
fn the_code_says_whose_fault_it_is() {
    let mut d = real(Settings::default(), "288p50");
    for line in [
        "volume loud", "volume 101", "volume 1 2", "tick loud", "tick beep loud", "tick beep volume", "tick beep volume 101", "keyboard Finnish", "set nothing", "set volume x", "set -p x", "mode nothing", "mode -s nothing", "geometry nothing", "geometry x", "geometry x 2 y",
        "shape left x", "menu nothing", "sound nothing", "saver nothing", "overlay x", "columns 50", "zone x", "zone cet uk", "pwd x", "clear x", "rmdir", "pathchk", "realpath", "readlink", "type", "which", "unalias", "time", "seq x", "history x", "dd x", "cal x", "break x",
        "cat", "cp a", "sleep", "sleep x", "hostname a b", "reboot x", "ssh pair x y",
    ] {
        let said = d.run(line);
        let two = if line == "geometry x" { "0" } else { "2" };
        assert_eq!(code(&mut d), two, "{line}: {said}");
        assert_eq!(d.run(&format!("{line} 2>/dev/null")).is_empty(), two == "2", "{line}");
    }
    for line in ["cat none", "cd none", "effect tube", "port", "disk", "option", "button", "eject x", "stop x"] {
        let said = d.run(line);
        assert_eq!((code(&mut d).as_str(), said.is_empty()), ("1", false), "{line}: {said}");
    }
    let mut d = with_a_game();
    for line in ["port 3", "fast x", "rewind x", "disk 9", "disk -d 9 1", "disk 9 1", "option nothing", "option floppy x", "option -a floppy fast", "option machine 9", "button nothing", "button a nonsense", "button a up b", "button -r x a up", "button -r 3 a", "output x", "cpu 3000", "reset x"] {
        let said = d.run(line);
        assert_eq!(code(&mut d), "2", "{line}: {said}");
    }
}

/// How something is stands there as one would type it, and typing it changes nothing.
#[test]
fn what_it_says_can_be_typed() {
    for mode in ["288p50", "720p50"] {
        let mut d = real(Settings::default(), mode);
        settings(&mut d).effect = flyback_gpu::Effect::Tube;
        let all = d.run("set");
        // Sliders on the screen, and for everybody else the same line.
        assert_eq!(all.lines().next(), Some("volume 0--100--100"));
        let all = text(&mut d, "set");
        assert!(all.contains("\nkeyboard German  # or US, British, French, Italian or Spanish\n") && all.contains("\ntick tick volume 20 pitch 1200  # or off, beep or click\n") && all.contains("\nset saver intro after 10  # or off,"), "{all}");
        assert_eq!(all.contains("\neffect tube curvature 50 lines 80 glow 50 mask 40 sharpness 40 light 50  # or off, "), mode == "720p50", "{all}");
        assert!(!all.contains("tick-") && !all.contains("saver-"), "{all}");
        for line in all.lines().chain(["zone", "zone +5:30", "zone"]) {
            let said = d.run(line);
            assert!(line.starts_with("zone") || said.is_empty(), "{line}: {said}");
            assert_eq!(code(&mut d), "0", "{line}");
        }
        assert_eq!(text(&mut d, "set"), all);
        let zone = text(&mut d, "zone");
        assert!(zone.starts_with("zone +5:30  # "), "{zone}");
        assert_eq!(d.run(&zone), zone);
    }
    let mut d = with_a_game();
    for (command, first) in [("port", "port 2  # "), ("disk", "disk -d 1 1  # of 3, in drive 1\ndisk -d 2 -e  # "), ("option", "option floppy normal  # or fast\noption run-ahead as set  # or off, 1, 2; that is off now\noption machine 1  # A500 1 MB, as usual, now\n"), ("option -a", "option -a run-ahead off  # or 1, 2"), ("button", "button up nothing\n"), ("output", "output auto  # or crt, hdmi"), ("cpu", "cpu 1500  # or 1800; in MHz")] {
        let said = d.run(command);
        assert!(said.starts_with(first), "{command}: {said}");
        // The other machine is what one could choose.
        for line in said.lines().filter(|l| !l.starts_with("option machine 2")) {
            d.run(line);
            assert_eq!(code(&mut d), "0", "{line}");
        }
        assert_eq!(d.run(command), said);
    }
    // The values of a mode stand in a table, and that is typed as it is, too.
    for command in ["geometry", "shape"] {
        let said = d.run(command);
        assert_eq!((d.run(&format!("{command} $({command})")).as_str(), code(&mut d).as_str()), ("", "0"));
        assert_eq!(d.run(command), said);
    }
}

#[test]
fn a_setting_has_parts() {
    let mut d = real(Settings::default(), "720p50");
    let tick = |d: &mut Desk| d.run("tick").split_once("  #").unwrap().0.to_string();
    for (line, is) in [
        ("tick beep volume 40 pitch 800", "tick beep volume 40 pitch 800"), ("tick pitch 900 volume 30", "tick beep volume 30 pitch 900"), ("tick click", "tick click volume 30 pitch 900"), ("set tick BEEP Volume 5", "tick beep volume 5 pitch 900"), ("tick = off", "tick off volume 5 pitch 900"),
        // As it was typed before.
        ("tick-volume 60", "tick off volume 60 pitch 900"), ("set tick-pitch 2000", "tick off volume 60 pitch 2000"), ("tick-volume = 61", "tick off volume 61 pitch 2000"),
        // All or nothing.
        ("tick beep volume 10 pitch 9", "tick off volume 61 pitch 2000"), ("tick beep volume 10 loud 9", "tick off volume 61 pitch 2000"),
    ] {
        d.run(line);
        assert_eq!(tick(&mut d), is, "{line}");
    }
    assert_eq!((d.run("tick volume").as_str(), d.run("tick pitch").as_str(), d.run("echo $(tick volume)").as_str()), ("61", "2000", "61"));
    assert_eq!(d.run("tick beep pitch 9"), "tick pitch: goes from 200 to 6000");
    assert_eq!(d.run("tick loud 3"), "tick is off or tick or beep or click");
    assert_eq!(d.run("tick beep loud 3"), "tick: loud: there are volume pitch");
    assert_eq!(d.run("volume 3 4"), "volume: one value is enough");
    // What only another value makes possible.
    assert_eq!((d.run("effect"), d.run("effect scanlines lines 30")), ("effect off  # or tube, monitor, scanlines or soft".into(), String::new()));
    assert_eq!(d.run("effect"), "effect scanlines lines 30 sharpness 80 light 50  # or off, tube, monitor or soft");
    assert_eq!(d.run("effect glow 30"), "effect glow: can't be set now");
    assert_eq!((d.run("set saver clock after 5"), d.run("set saver after")), (String::new(), "5".into()));
    // How it is used, and what Tab knows.
    let help = d.run("tick --help");
    assert_eq!(help, "tick [off, tick, beep, click] [volume 0 to 100] [pitch 200 to 6000]\na setting. tick alone says what it is, tick volume only that. One value or several, in any order");
    assert_eq!((d.run("tick -h"), d.run("help tick"), d.run("set -h")), (help.clone(), help, d.run("help set")));
    for (line, whole) in [("tick be", "tick beep "), ("tick beep vo", "tick beep volume "), ("tick beep volume 4 pi", "tick beep volume 4 pitch "), ("tick volume 4 pi", "tick volume 4 pitch "), ("set tick cl", "set tick click "), ("tick-v", "tick-v"), ("effect mon", "effect monitor "), ("tick beep volume pi", "tick beep volume pi")] {
        d.shell.text(line);
        d.settle();
        d.press(0x2B);
        assert_eq!(d.shell.transcript().typing, whole);
        d.press(0x29);
        d.press(0x29);
    }
}

static LIBRARY: Library = Library::new();
static FOLDER: Folder = Folder::new();
static PASSES: Passes = Passes::new();
static AROUND: LazyLock<Around> = LazyLock::new(Around::default);
static NOBODY: [Option<flyback_usb::Seat>; flyback_usb::PLAYERS] = [const { None }; flyback_usb::PLAYERS];
static STATES: States = [const { None }; 9];

fn facts(mode: Mode) -> Facts<'static> {
    Facts { mode, output: None, sender: false, details: "", scenes: SceneNames::new([""; 9]), locked: false, passes: &PASSES, games: &LIBRARY, files: &FOLDER, usb: &[], pads: &NOBODY, clock: None, game: None, around: &AROUND, bar: None }
}

struct Dice(u32);

impl Dice {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as usize % n
    }
}

/// Whatever somebody does on any page: the lines of `set -p` make the same of another device. A setting that a page changes and `Settings::lines` doesn't
/// know makes this fail.
#[test]
fn whatever_the_menu_sets_comes_back_with_its_lines() {
    const KEYS: [Button; 9] = [Button::Up, Button::Down, Button::Down, Button::Left, Button::Right, Button::Right, Button::Ok, Button::Digit(3), Button::VolumeDown];
    const PAGES: [Sheet; 8] = [Sheet::Position, Sheet::Shape, Sheet::Effects, Sheet::Sound, Sheet::Terminal, Sheet::Saver, Sheet::System, Sheet::Mode];
    const S: u64 = 1_000_000;
    let mut dice = Dice(1);
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for round in 0..80 {
        // As it gets into autoexec.sh, page by page.
        let mut file: Option<Vec<u8>> = None;
        let mode = Mode::from_name(["288p50", "720p50", "576i50", "240p60"][round % 4]).unwrap();
        let (mut menu, facts, mut now) = (Menu::new(Settings::default()), Facts { sender: round % 3 == 0, ..facts(mode) }, S);
        for _ in 0..=dice.next(12) {
            menu.open_sheet(PAGES[dice.next(PAGES.len())], now, &facts);
            for _ in 0..dice.next(30) {
                now += S / 5;
                let key = KEYS[dice.next(KEYS.len())];
                menu.key(key, true, now, &facts);
                menu.key(key, false, now, &facts);
            }
            // What is on trial stays or goes, and the page is closed.
            for _ in 0..4 {
                menu.key(Button::Back, true, now, &facts);
                menu.key(Button::Back, false, now, &facts);
            }
            let keys = menu.take_changed();
            file = part::update(file.as_deref(), &menu.settings, &keys).unwrap().text.or(file);
        }
        // Those without a page, as lines set them.
        for (i, knob) in KNOBS.iter().enumerate().filter(|(_, k)| k.name != "effect") {
            if dice.next(4) == 0 && knob.is_there(&menu.settings) {
                (knob.set)(&mut menu.settings, knob.min + ((round * 7 + i) as i32 * 13) % (knob.max - knob.min + 1));
            }
        }
        let wanted = menu.settings;
        let keys = menu.take_changed();
        file = part::update(file.as_deref(), &wanted, &keys).unwrap().text.or(file);
        let in_it = file.as_deref().map_or(Vec::new(), |f| std::str::from_utf8(f).unwrap().lines().filter(|l| !l.starts_with('#')).map(String::from).collect());
        assert_eq!(in_it, wanted.lines(true).into_iter().filter(|l| !l.starts_with('#')).collect::<Vec<_>>());
        let name = mode.name().unwrap();
        let lines = text(&mut real(wanted, name), "set -p");
        let mut d = real(Settings::default(), name);
        for line in lines.lines() {
            *seen.entry(line.trim_start_matches("set ").split(' ').next().unwrap().into()).or_default() += 1;
            // What this file can't do is told there: somebody does it by hand.
            let by_hand = line.split_once(": ").filter(|_| line.starts_with('#')).map(|l| l.1);
            let far = line.contains("only over HDMI");
            if line.contains(" width ") || line.contains(" height ") {
                // Such a one is tried in its mode, and somebody says yes.
                let on = line.split(' ').nth(1).unwrap();
                let world = &mut d.world.real.as_mut().unwrap();
                world.1 = world.0.list_modes(true).into_iter().find(|m| m.0 == on).unwrap().1;
            }
            d.world.is_crt = mode.is_scart() && !far;
            let said = d.run(by_hand.unwrap_or(line));
            assert_eq!(code(&mut d), "0", "{line}: {said}");
            let (menu, on) = d.world.real.as_mut().unwrap();
            if menu.is_open() {
                menu.key(Button::Ok, true, S, &Facts { mode: *on, ..facts });
                assert!(!menu.is_open(), "{line}");
            }
        }
        let got = *settings(&mut d);
        assert_eq!(got.lines(true), wanted.lines(true), "{lines}");
        // And not only by what the lines know: all that is written on the card but for places, which may be said there although others have them, too.
        let kept = |s: &Settings| {
            let text = String::from_utf8_lossy(&s.write()).replace('\0', "\n");
            let is_own = |l: &&str| !["number", "sum", "shift", "shape", "keyboard new"].iter().any(|w| l.starts_with(w)) && *l != "baud 300" && !l.is_empty();
            text.lines().filter(is_own).map(String::from).collect::<Vec<_>>()
        };
        assert_eq!(kept(&got), kept(&wanted), "{lines}");
        for (name, mode) in real(wanted, name).world.real.unwrap().0.list_modes(true) {
            for pc in [false, true] {
                assert_eq!(got.geometry(mode, false, pc), wanted.geometry(mode, false, pc), "{name}: {lines}");
            }
        }
        // On the device itself they change nothing, and nobody is asked: autoexec.sh runs at each start.
        let mut d = real(wanted, name);
        d.run("set -p > again.sh");
        assert_eq!((d.run("sh again.sh").as_str(), d.world.real.as_ref().unwrap().0.is_open()), ("", false), "{lines}");
        assert_eq!(settings(&mut d).lines(true), wanted.lines(true));
        // And as it does run, whatever the display is.
        let Some(file) = file else { continue };
        assert!(part::is_alone(&file));
        for is_crt in [false, true] {
            let mut d = real(wanted, name);
            d.world.is_crt = is_crt;
            d.world.put("/home/autoexec.sh", flyback_home::Kind::File, &file);
            d.shell.startup("/home/autoexec.sh");
            while d.shell.is_in_startup() {
                d.world.real.as_mut().unwrap().0.by_file(true);
                d.turn();
                d.world.real.as_mut().unwrap().0.by_file(false);
            }
            d.settle();
            let menu = &mut d.world.real.as_mut().unwrap().0;
            assert_eq!((menu.is_open(), menu.take_changed(), menu.unsaved(u64::MAX)), (false, vec![], None), "{}", String::from_utf8_lossy(&file));
            assert_eq!(menu.settings, wanted);
            assert_eq!(d.last(), "");
        }
    }
    for name in ["volume", "tick", "saver", "zone", "mode", "geometry", "shape", "effect", "keyboard", "baud", "drive-sound", "bluetooth"] {
        assert!(seen.contains_key(name), "{name} never came: {seen:?}");
    }
}

/// The line for what a page asks of the device. A new `Action` needs one here, or a reason why nobody types it.
fn line_for(action: &Action) -> Result<String, &'static str> {
    let line = |l: &str| Ok(l.into());
    match *action {
        Action::Try(_) => line("mode 576i50"),
        Action::Revert => Err("the mode before comes back by itself"),
        Action::Place => line("geometry x 2 y -1"),
        Action::Volume => line("volume 40"),
        Action::Sound(Some(tone)) => Ok(format!("sound {}", TONES.iter().find(|t| Tone::from_name(t) == Some(tone)).ok_or("the short one is of the menu itself")?)),
        Action::Sound(None) => Err("a tone that was typed ends by itself"),
        Action::Event(event) => Ok(format!("sound {}", event.name())),
        Action::Terminal => line("tick beep volume 40 pitch 800"),
        Action::Saver(saver) => Ok(format!("saver {}", saver.name())),
        Action::Restart => line("reboot"),
        Action::PowerOff { .. } => line("poweroff"),
        Action::PreviousKernel => line("reboot previous"),
        Action::Clock { fast } => line(if fast { "cpu 1800" } else { "cpu 1500" }),
        Action::Output(output) => Ok(format!("output {}", output.map_or("auto", |o| o.name()))),
        Action::Play(_) => line("run galaga"),
        Action::ReadGames | Action::ReadFolder => line("ls /games"),
        Action::Answer(_) => Err("a question on the screen is answered there; allow says it before"),
        Action::Pass { may, .. } => Ok(format!("allow ringlet {}", may.map_or("ask", |m| if m { "yes" } else { "no" }))),
        Action::Files(_) | Action::FolderUp => line("ls .."),
        Action::OpenItem(_) => line("run Galaga.d64"),
        Action::ResetGame { new_disk } => line(if new_disk { "reset -n" } else { "reset" }),
        Action::SaveState(n) => Ok(format!("save {n}")),
        Action::LoadState(0) => line("load before"),
        Action::LoadState(n) => Ok(format!("load {n}")),
        Action::Eject(_) => line("eject"),
        Action::Format { exfat, .. } => line(if exfat { "format STICK exfat" } else { "format STICK fat32" }),
        Action::InsertDisk { drive, disk } => Ok(format!("disk {} {}", disk.map_or("none".into(), |d| format!("{}", d + 1)), drive + 1)),
        Action::SetOption { .. } => line("option floppy fast"),
        Action::SetMachine(n) => Ok(format!("option machine {}", n + 1)),
        Action::SetForAll { .. } => line("option -a run-ahead 1"),
        Action::Bind { all, .. } => line(if all { "button -a -r 3 a fire" } else { "button a key-2c" }),
        Action::ResetButtons { all } => line(if all { "button -a reset" } else { "button reset" }),
        Action::Line(_) => Err("that is one"),
        Action::LetIn(on) => line(if on { "ssh on" } else { "ssh off" }),
        Action::Type(_) => Err("the keys on the screen are a keyboard themselves"),
    }
}

/// Whatever comes out of a page when somebody presses keys there, and some that need more than keys: each has a line, and that is taken.
#[test]
fn whatever_the_menu_does_can_be_typed() {
    let mut all: Vec<Action> = vec![
        Action::Place, Action::Sound(Some(Tone::Sweep)), Action::Event(Event::Done), Action::Saver(Saver::Stars), Action::PreviousKernel, Action::Clock { fast: true }, Action::Output(flyback_signal::output::Output::from_name("hdmi")), Action::Pass { row: 0, may: None }, Action::SaveState(3), Action::LoadState(0), Action::LoadState(3),
        Action::Eject(1), Action::Format { number: 1, exfat: true }, Action::InsertDisk { drive: 1, disk: None }, Action::InsertDisk { drive: 0, disk: Some(1) }, Action::SetOption { option: 0, value: 1 }, Action::SetMachine(1), Action::SetForAll { which: 0, value: 1 }, Action::Bind { all: true, button: 4, bind: Bind::default() },
        Action::Bind { all: false, button: 4, bind: Bind::default() }, Action::ResetButtons { all: true }, Action::ResetButtons { all: false }, Action::LetIn(false),
    ];
    let mut dice = Dice(7);
    let (mode, mut menu) = (Mode::from_name("576i50").unwrap(), Menu::new(Settings::default()));
    let keys = [Button::Up, Button::Down, Button::Left, Button::Right, Button::Ok, Button::Ok, Button::Digit(1), Button::Digit(4), Button::VolumeUp];
    for i in 0..20_000u64 {
        let system = [System::C64, System::Amiga, System::Ringlet][i as usize / 500 % 3];
        let options: Vec<_> = system.options().iter().map(|c| (c, 0)).collect();
        let game = Running { system, frozen: false, disk: true, drives: None, options: &options, for_all: [Some(0); 2], layout: Some(Layout::default()), states: &STATES, now: 0 };
        let facts = Facts { game: (i / 1500 % 2 == 0).then_some(game), ..facts(mode) };
        if i % 25 == 0 {
            menu.open_sheet(Sheet::ALL[dice.next(Sheet::ALL.len())].0, i * 100_000, &facts);
        }
        let key = keys[dice.next(keys.len())];
        all.extend(menu.key(key, true, i * 100_000, &facts));
        menu.key(key, false, i * 100_000, &facts);
    }
    let kinds = |all: &[Action]| all.iter().map(|a| format!("{a:?}").split(['(', ' ']).next().unwrap().to_string()).collect::<std::collections::BTreeSet<_>>();
    assert!(kinds(&all).len() > 25, "{:?}", kinds(&all));
    let lines: std::collections::BTreeSet<String> = all.iter().filter_map(|a| line_for(a).ok()).collect();
    for line in &lines {
        let mut d = with_a_game();
        let said = d.run(line);
        assert!(!["Use: ", "no such setting", "there is no ", "there are ", " is one of", "comes from", "Error"].iter().any(|w| said.contains(w)) || line.starts_with("format") || line.starts_with("allow"), "{line}: {said}");
    }
    // What the shell itself can do about those that restart the device: it asks first.
    let mut d = with_a_game();
    assert!(d.run("output hdmi").contains("The device restarts"));
}

/// The names of the pages' rows that are settings are typed as they stand in the list.
#[test]
fn every_setting_can_be_typed() {
    for knob in &KNOBS {
        let mut d = real(Settings::default(), "720p50");
        settings(&mut d).effect = flyback_gpu::Effect::Tube;
        let other = knob.words.last().map_or(format!("{}", knob.max), |w| (*w).into());
        let typed = match knob.whole() {
            Some((whole, part)) => format!("set {whole} {part} {other}"),
            None => format!("set {} {other}", knob.name),
        };
        for line in [typed, format!("set {} {other}", knob.name)] {
            assert_eq!((d.run(&line).as_str(), code(&mut d).as_str()), ("", "0"), "{line}");
        }
    }
    assert_eq!(SHAPE.len(), 8);
}

#[test]
fn what_restarts_the_device_asks() {
    for (line, yes) in [("output hdmi", "Restart"), ("cpu 1800", "Restart")] {
        let mut d = with_a_game();
        assert!(d.run(line).contains("The device restarts for it"), "{}", d.last());
        assert!(d.world.wishes.is_empty());
        d.shell.text(&yes[..1].to_lowercase());
        d.settle();
        assert_eq!(d.world.wishes.len(), 1, "{line}");
    }
    let mut d = with_a_game();
    assert_eq!((d.run("output auto").as_str(), d.run("cpu 1500").as_str()), ("", ""));
    d.run("echo 'cpu 1800' > a.sh");
    assert!(d.run("sh a.sh").contains("not in a script"));
    assert!(d.world.wishes.is_empty());
    d.run("reboot previous");
    assert_eq!((d.world.wishes.len(), d.world.restarts), (1, 0));
}
