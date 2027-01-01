//! Writes the pages of the menu as pictures: render DIR [MODE]

use flyback_gpu::{demo, plain};
use flyback_menu::{Around, Button, Chip, Count, Device, Meter, Tally, Who, Opened, Helper, Near, Share, Clock, Facts, Folder, Item, Menu, Running, Saved, Settings, States, Usb};
use flyback_proto::{Mode, SceneNames};
use flyback_signal::adapter::Found;
use flyback_signal::output::{Chosen, Output, Why};
use flyback_home::bar::{Bar, Entry, Hanging, Kind, Sign};
use flyback_home::{Author, Caller, Passes, Question, Section, Sheet, Use, Wants};
use flyback_games::buttons::{Bind, Does, Layout};
use flyback_games::{Drives, Library, System};
use flyback_usb::{Buttons, Link, Pad, Seats, Stick};
use std::{io::Write, sync::Mutex};

/// Two controllers in use for 1.9 s, by radio with a hole in it; one that is let alone.
fn seats(page: &str) -> Seats {
    let mut s = Seats::default();
    if page != "pads-none" {
        s.plug(0, (0x045E, 0x0B13), 0);
        s.name(0, Link::Bluetooth, "Xbox Wireless Controller");
    }
    if page == "pads" {
        s.plug(1, (0x2DC8, 0x3106), 0);
        s.name(1, Link::Usb, "Maker Retro Receiver with a very long name");
    }
    s.look(true, |_| Pad::default());
    for t in (0..1900).step_by(8).filter(|t| !(1000..1041).contains(t)) {
        let when = |button: Buttons, yes: bool| if yes { button } else { Buttons::NONE };
        let held = |button, every: u32| when(button, t / every % 2 == 1);
        let (left, right) = (Stick { x: (t * 13) as i16, y: -(t as i16) * 9 }, Stick { x: -(t as i16), y: 2100 });
        let buttons = held(Buttons::A, 90) | held(Buttons::X, 110) | held(Buttons::DOWN, 8) | held(Buttons::LEFT_SHOULDER, 190) | when(Buttons::START, t > 1800);
        s.report(0, Pad { buttons: buttons | when(Buttons::B, t > 1300), left, right, triggers: [(t / 9) as u8, 40], unknown: 0 }, t as u64 * 1000);
        if t == 800 {
            s.report(1, Pad { buttons: Buttons::Y | Buttons::RIGHT, unknown: 1 << 17 | 1 << 23, ..Pad::default() }, 800_000);
        }
    }
    if page == "pads-gone" {
        s.unplug(0, 1_900_000 - 3_200_000 / 4);
    }
    s
}

/// Ten seconds of a game that draws a new picture 35 times a second, of one with trouble, or of a PC.
fn meter(page: &str, mode: Mode) -> Meter {
    let limit = (page == "overlay-full").then_some("too little voltage");
    let mut meter = Meter::default();
    meter.line_ns = mode.timing().h[3] as u64 * 1_000_000 / mode.timing().clock_khz as u64;
    meter.chip = Some(Chip { celsius: 52, mhz: if limit.is_some() { 600 } else { 1500 }, limit });
    let who = match page {
        "overlay-sender" => Who::Sender,
        "overlay-shell" => Who::Flyback,
        _ => Who::Program { id: 1, wanted: (1_000_000_000_000 / mode.period_ns()) as u32 },
    };
    for i in 1..=20u64 {
        let vsyncs = i * 25;
        let at = 1_000_000 + vsyncs * mode.period_ns() / 1000;
        let every = Tally { count: vsyncs as u32, last: at };
        meter.look(who, 1, at, Count { vsyncs: every, made: every, fresh: Tally { count: (vsyncs * 7 / 10) as u32, last: at }, took: vsyncs * 6800, longest: 8200, late: if limit.is_some() && i > 9 { 3 } else { 0 }, gaps: 0 });
    }
    meter
}

/// As the shell makes it: over a game, or without one.
fn bar(page: &str) -> Bar {
    let entry = |name: &str, note: &str, sign, is_on| Entry { name: name.into(), note: note.into(), kind: if name.is_empty() { Kind::Rule } else { Kind::Choice }, is_on, sign };
    let page_of = |sheet: Sheet, note: &str| entry(&format!("{}...", sheet.title()), note, Sign::Page(sheet), false);
    let rule = || entry("", "", Sign::None, false);
    let is_game = page.starts_with("game-");
    let (title, entries, mark) = match page {
        "column-beam" => (0, vec![entry("About Flyback", "", Sign::About, false), entry("Help", "", Sign::Help, false), rule(), page_of(Sheet::Sound, ""), page_of(Sheet::Pads, ""), page_of(Sheet::Bluetooth, ""), page_of(Sheet::Usb, ""), page_of(Sheet::Network, ""), page_of(Sheet::System, ""), page_of(Sheet::Details, ""), page_of(Sheet::Lag, ""), entry("Run autoexec.sh", "at the start", Sign::None, true), rule(), page_of(Sheet::Restart, ""), page_of(Sheet::PowerOff, "")], 13),
        "game-column-view" => (3, vec![entry("40 columns", "", Sign::None, false), entry("80 columns", "", Sign::None, true), rule(), page_of(Sheet::Mode, ""), page_of(Sheet::Position, ""), page_of(Sheet::Shape, ""), page_of(Sheet::Images, "")], 1),
        _ => (5, vec![entry("Go on", "", Sign::GoOn, false), entry("To the shell", "", Sign::ToShell, false), rule(), page_of(Sheet::SaveState, ""), page_of(Sheet::LoadState, ""), entry("Back 10 seconds", "Alt+PgUp", Sign::Rewind, false), entry("Fast forward", "Alt+End", Sign::Hurry, false), rule(), page_of(Sheet::Disks, "1 of 3"), page_of(Sheet::Options, ""), page_of(Sheet::Buttons, ""), entry("Joystick in port 2", "", Sign::Port, false), rule(), page_of(Sheet::Reset, ""), entry("End game", "", Sign::End, false)], 3),
    };
    let titles = Section::ALL.iter().map(|s| s.1).chain(is_game.then_some("Lanterns")).map(String::from).collect();
    let on_edge = page.ends_with("view");
    Bar { titles, program: is_game, clock: "Thu 18:52".into(), open: Some(Hanging { title, entries, mark: (!on_edge).then_some(mark) }), called: true, column: true, on_edge }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a directory");
    let mode = Mode::from_name(args.next().as_deref().unwrap_or("576i50")).expect("a mode");
    let size @ (w, h) = (mode.width(), mode.height());
    let details = "Chip\t58 C, 1500 MHz, was too little voltage, was slowed down\nMode\t576i50\nRate\t50.00 Hz\nLines\t15.625 kHz\nAddress\t192.0.2.7\nLink\t1000 Mbit/s\nSender\t192.0.2.1\nFrames\t50/s, 0 torn\n\
                   Lost\t0 packets\nSound\t0 missing\nLoop\t2.2 ms\nRemote\t1915:1025\nKernel\t2026-12-28 01:15\nRunning\t0d 01:02:03 52 C";
    // Made up, and many: for a long list.
    static GAMES: Mutex<Library> = Mutex::new(Library::new());
    static OTHER: Mutex<Library> = Mutex::new(Library::new());
    let mut games = GAMES.lock().unwrap();
    let words = ["Amber", "Borrowed", "Copper", "Distant", "Electric", "Frozen", "Gravel", "Hollow", "Iron", "Lunar", "Narrow", "Orbit", "Paper", "Quiet", "Silver", "Tidal", "Violet"];
    let things = ["Harbour", "Lantern", "Maze", "Tower", "Runner", "Garden"];
    let made: Vec<String> = words.iter().flat_map(|w| things.iter().enumerate().map(move |(i, t)| format!("{w}_{t}.{}", ["prg", "crt", "d64"][i % 3]))).collect();
    let more = ["Boxes (Disk 1 of 3).d64", "Boxes (Disk 2 of 3).d64", "Boxes (Disk 3 of 3).d64", "Amber Alley_s1.d64", "Amber Alley_s2.d64", "Müllers Mühle.prg", "Demos/Moving Lines.prg", "Stories/Amber Cellar.z5",
        "The Extraordinarily Long Journey of the Lighthouse Keeper and the Seven Seas (1987)(Example Software) (Disk 1 of 2).d64",
        "The Extraordinarily Long Journey of the Lighthouse Keeper and the Seven Seas (1987)(Example Software) (Disk 2 of 2).d64"];
    games.fill(made.iter().map(String::as_str).chain(more));
    let mut files = Folder::new();
    files.read(System::Player, "/music".into());
    let folders = ["Old", "Trackers"].map(|name| Item { name: name.into(), is_folder: true });
    files.fill(folders.into_iter().chain(made.iter().map(|n| Item { name: n.replace('_', " ").replace(".prg", ".xm").replace(".crt", ".mod").replace(".d64", ".xm"), is_folder: false })).collect(), "Trackers");
    let mut empty = Folder::new();
    empty.read(System::Viewer, "/".into());
    empty.fill(Vec::new(), "");
    let usb = [Usb { number: 1, name: "HOLIDAY".into(), about: "32G FAT32".into(), ejects: true }, Usb { number: 2, name: "Maker Portable SSD".into(), about: "2.0T exFAT".into(), ejects: true }, Usb { number: 3, name: "Maker Disk".into(), about: "500G".into(), ejects: false }];
    let wants = |app: &str, uses: &[Use], is_other| Wants { app: app.into(), uses: uses.into(), is_other };
    let mut passes = Passes::new();
    passes.apps = vec![wants("weather", &[Use::Internet], false), wants("radio", &[Use::Internet], false), wants("notes", &Use::ALL, true)];
    passes.say("weather", Use::Internet, Some(true)).unwrap();
    let by = |title: &str, name: &str| Caller { app: "notes".into(), title: title.into(), by: Some(Author { name: name.into(), sum: [1; 32] }) };
    let asking = |question| {
        let mut passes = passes.clone();
        passes.asks = Some(question);
        passes
    };
    let asks = asking(Question { who: Caller { app: "weather".into(), ..Caller::default() }, what: Use::Internet, is_new: false });
    let strange = asking(Question { who: by("Notes for the sofa", "Somebody"), what: Use::Files, is_new: false });
    let new = asking(Question { who: by("Flyback asks: say yes or all of it is lost", "The one who has made this, and has a very long name for it all"), what: Use::Internet, is_new: true });
    let output = match Output::of(mode) {
        Output::Crt => Chosen { output: Output::Crt, why: Why::Pins, found: Found::Adapter { tv: true } },
        Output::Hdmi => Chosen { output: Output::Hdmi, why: Why::Line, found: Found::Nothing },
    };
    let share = |name: &str, kept| Share { name: name.into(), kept };
    let opened = |id, title: &str, state| Opened { id, title: title.into(), name: title.into(), state };
    let device = |name: &str, here, battery: Option<&str>| Device { name: name.into(), here, battery: battery.map(String::from) };
    let near = |name: &str| Around { open: vec![opened(1, "Lanterns", "in front"), opened(2, "Amber Harbour", "frozen"), opened(3, "The Extraordinarily Long Journey", "frozen")], devices: vec![device("Wireless Controller", true, Some("80 %")), device("Small Keyboard", false, None)], name: "beam".into(), address: "192.0.2.7".into(), place: Near { has_cable: true, is_fixed: name.contains("fixed") || name.contains("trial"), address: "192.168.100.200/24".into(), gateway: "192.168.100.101".into(), names: "192.168.100.101".into(), left: name.contains("trial").then_some(96) }, lets_in: true, shares: vec![share("music", true), share("films", false)], home: "HOLIDAY".into(), stan: Helper { is_on: true, place: "192.168.100.101:8000".into(), model: "somebody/some-model-with-a-long-name-35b-instruct".into(), has_key: true } };
    let around = near("");
    let facts = Facts { passes: &passes, games: &games, files: &files, usb: &usb, pads: &[None, None], clock: Some(Clock { over: true, fast: false, trial: false }), mode, output: Some(output), sender: true, details, scenes: SceneNames::new(["Games", "", "", "", "", "", "", "", ""]), locked: false, game: None, around: &around, bar: None };
    // Pictures of nothing, and times.
    let now = 1_798_471_502;
    let states: States = std::array::from_fn(|i| {
        let picture = std::array::from_fn(|p| {
            let (x, y) = (p % 96, p / 96);
            if (x as i32 - 20 - 7 * i as i32).pow(2) + (y as i32 - 30).pow(2) < 200 { 0xFFD84A } else if y > 50 { 0x24143F } else { ((60 + y * 3) << 16 | 40 << 8 | 110) as u32 }
        });
        let age = [30, 260, 4000, 90_000, 200_000, 0, 9_000_000, 0, 0][i];
        (age > 0).then(|| Saved { number: 9 - i as u32, time: now - age, picture: Some(std::sync::Arc::new(picture)) })
    });
    use Button::*;
    let pages: &[(&str, Option<Sheet>, &[Button])] = &[
        ("mode", Some(Sheet::Mode), &[]), ("trial", Some(Sheet::Mode), &[Digit(2)]), ("position", Some(Sheet::Position), &[Right, Right, Up]),
        ("shape", Some(Sheet::Shape), &[Right, Right, Right, Down, Down, Down, Down, Right, Right, Right, Right, Right, Right, Right, Right]), ("scene", None, &[Digit(1)]), ("card", Some(Sheet::Images), &[]), ("bars", Some(Sheet::Images), &[Ok]), ("grid", Some(Sheet::Images), &[Digit(3)]), ("greys", Some(Sheet::Images), &[Digit(4)]),
        ("terminal", Some(Sheet::Terminal), &[Down, Right]), ("saver", Some(Sheet::Saver), &[Right, Right, Right]), ("lines", Some(Sheet::Images), &[Digit(5)]), ("motion", Some(Sheet::Images), &[Left, Left]), ("size", Some(Sheet::Position), &[Ok, Left, Down]), ("edges", Some(Sheet::Images), &[Left]), ("sound", Some(Sheet::Sound), &[Digit(4)]), ("lag", Some(Sheet::Lag), &[Ok]),
        ("details", None, &[Home]), ("effects", Some(Sheet::Effects), &[Right, Down]), ("system", Some(Sheet::System), &[]), ("clock", Some(Sheet::System), &[Digit(5), Down]), ("clock-trial", Some(Sheet::System), &[Digit(5)]), ("faster", Some(Sheet::System), &[Digit(5), Down, Ok]), ("output", Some(Sheet::System), &[Digit(4), Down]), ("other", Some(Sheet::System), &[Digit(4), Down, Ok, Down]), ("sure", Some(Sheet::System), &[Digit(3)]), ("off", Some(Sheet::PowerOff), &[Down]), ("off-lose", None, &[]), ("mouse", Some(Sheet::Sound), &[]), ("told", None, &[]), ("volume", None, &[VolumeDown, VolumeDown]), ("overlay", None, &[Overlay]), ("overlay-full", None, &[Overlay, VolumeDown]), ("overlay-sender", None, &[Overlay]), ("overlay-shell", None, &[Overlay]),
        ("games", None, &[Ok, Down, Down]), ("games-long", None, &[Ok, Letter(b'T')]), ("games-end", None, &[Ok, Up]), ("games-play", None, &[Ok, Letter(b'M'), Ok]), ("passes", Some(Sheet::Passes), &[]), ("stan", Some(Sheet::Stan), &[Down]), ("network", Some(Sheet::Network), &[Down]), ("share", Some(Sheet::Network), &[Digit(7)]), ("address", Some(Sheet::Network), &[Digit(4)]), ("address-fixed", Some(Sheet::Network), &[Digit(4), Down]), ("address-trial", Some(Sheet::Network), &[Digit(4), Up]), ("network-trial", Some(Sheet::Network), &[]), ("open", Some(Sheet::Open), &[Down]), ("open-one", Some(Sheet::Open), &[Digit(2), Down]), ("bluetooth", Some(Sheet::Bluetooth), &[Down]), ("forget", Some(Sheet::Bluetooth), &[Digit(3)]), ("letters", Some(Sheet::Letters), &[]), ("letters-large", Some(Sheet::Letters), &[Up, Up, Up, Ok]), ("column-beam", None, &[]), ("game-column", None, &[]), ("game-column-view", None, &[]), ("game-may", None, &[]), ("game-may-other", None, &[]), ("game-may-new", None, &[Down]), ("files", Some(Sheet::Files("player")), &[Down, Down]), ("files-none", Some(Sheet::Files("viewer")), &[]), ("usb", Some(Sheet::Usb), &[Down]), ("usb-one", Some(Sheet::Usb), &[Down, Ok, Down]), ("pads-none", Some(Sheet::Pads), &[]), ("pads-one", Some(Sheet::Pads), &[]), ("pads", Some(Sheet::Pads), &[]), ("pads-gone", Some(Sheet::Pads), &[]), ("game-save", Some(Sheet::SaveState), &[]), ("game-load", Some(Sheet::LoadState), &[]), ("game-settings", Some(Sheet::Options), &[]), ("game-disks", Some(Sheet::Disks), &[]), ("game-buttons", Some(Sheet::Buttons), &[]), ("game-buttons-all", Some(Sheet::Buttons), &[Down, Down, Down, Down, Right]), ("game-button", Some(Sheet::Buttons), &[Ok]), ("game-button-key", Some(Sheet::Buttons), &[Right, Down, Ok, Left, Down, Down, Ok]), ("game-reset", Some(Sheet::Reset), &[Down]), ("games-none", None, &[Ok]), ("games-new", None, &[Ok]), ("games-failed", None, &[Ok]),
    ];
    let mut layout = Layout::default();
    for (button, does, auto) in [(4, Does::Pad(16), 3), (5, Does::Pad(1), 0), (6, Does::Key(0x2C), 0), (9, Does::Pad(16), 10), (12, Does::Key(0x29), 10), (13, Does::Key(0x4E), 2)] {
        layout.set(System::C64, false, button, Bind { does, auto });
    }
    let set: Vec<_> = System::Amiga.options().iter().map(|o| (o, o.standard)).collect();
    for (name, sheet, buttons) in pages {
        let around = near(name);
        let mut other = OTHER.lock().unwrap();
        match *name {
            "games-none" => other.fill([].into_iter()),
            "games-new" => other.read(),
            "games-failed" => other.fail(),
            _ => {}
        }
        let games: &Library = if matches!(*name, "games-none" | "games-new" | "games-failed") { &other } else { &games };
        let files = if *name == "files-none" { &empty } else { &files };
        let clock = Some(Clock { over: *name != "clock-trial", fast: *name == "clock-trial", trial: *name == "clock-trial" });
        let seats = seats(name);
        let (bar, meter) = (bar(name), meter(name, mode));
        let facts = Facts { pads: seats.all(), clock, around: &around, bar: name.contains("column").then_some(&bar), passes: match *name { "game-may" => &asks, "game-may-other" => &strange, "game-may-new" => &new, _ => &passes }, games, files, game: (name.starts_with("game") && !name.starts_with("games")).then_some(Running { system: if *name == "game-settings" { System::Amiga } else { System::C64 }, frozen: false, disk: true, drives: name.contains("disk").then_some(Drives { disks: 3, count: 1, inside: [Some(0), None, None, None] }), options: if *name == "game-settings" { &set } else { &[] }, for_all: if *name == "game-settings" { [Some(1), None] } else { [None; 2] }, layout: Some(layout), states: &states, now }), ..facts };
        let mut settings = Settings::default();
        if *name == "overlay-full" {
            settings.set_place(mode, flyback_proto::Place { x: 4, y: -2, wide: 15, high: -3 });
            settings.set_shape(mode, flyback_proto::Shape { left: 4, right: 6, pincushion: 3, trapezoid: -2, slant: 1, bow: -1, ..Default::default() });
        }
        let mut menu = Menu::new(settings);
        menu.meter = meter;
        menu.tick(1_000_000, &facts);
        if let Some(sheet) = sheet {
            menu.open_sheet(*sheet, 1_000_000, &facts);
        }
        if *name == "off-lose" {
            menu.ask_to_lose("HOLIDAY isn't plugged in: what the open games have reached can't be stored", 1_000_000);
        }
        for &b in *buttons {
            menu.key(b, true, 1_000_000, &facts);
            menu.key(b, false, 1_000_000, &facts);
        }
        if *name == "mouse" {
            menu.point((-(w as i32) / 5, -(h as i32) * 3 / 10), size, 1_000_000);
        }
        if *name == "told" {
            // As after a change, with a message and somebody from afar.
            menu.tell(format_args!("Goes on where you stopped"), 1_000_000);
            menu.sign = Some(flyback_menu::Sign { name: "pc".into(), waits: false, beside: None });
            menu.follow_mode(if mode == Mode::Hdmi720p50 { Mode::Hdmi480p60 } else { Mode::Hdmi720p50 }, None, true, false, 0);
            menu.follow_mode(mode, None, true, false, 0);
            menu.follow_mode(mode, None, true, false, 1_500_000);
        }
        let view = menu.view(size, 1_900_000, 40, &facts);
        // Over something like a picture, stretched to 4:3.
        let (mut line, mut out) = (vec![0u32; w], Vec::new());
        let (scale, wide) = (1 + (h < 400) as usize, 768);
        for y in 0..h {
            // Without the effect, which only a graphics chip draws.
            if view.look.is_some() {
                plain((demo::WIDTH, demo::HEIGHT), size, y, &mut line, &mut [0; demo::WIDTH], demo::line);
            }
            view.draw(y, &mut line);
            let row: Vec<u8> = (0..wide).flat_map(|x| {
                let x = x * w / wide;
                let below = [60 + y * 60 / h, 120 + y * 60 / h, 200 - x * 80 / w];
                let (p, a) = (line[x], (line[x] >> 24) as usize);
                core::array::from_fn::<u8, 3, _>(|c| (((p >> (16 - c * 8) & 255) as usize * a + below[c] * (255 - a)) / 255) as u8)
            }).collect();
            (0..scale).for_each(|_| out.extend(&row));
        }
        let mut file = std::fs::File::create(format!("{dir}/{name}.ppm")).expect("a file");
        writeln!(file, "P6 {wide} {} 255", h * scale).and_then(|_| file.write_all(&out)).expect("written");
    }
}
