//! What the AI can do with the device, in its words.

use flyback_shell::hands::{Board, How, Script, button};
use flyback_shell::png::{base64, png, scale};
use crate::link::Flyback;
use flyback_control::{Answer, Ask, MOST_MS, Scene, State, Step, unpack};
use flyback_shell::Layout;
use flyback_usb::Buttons;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// Fields of the picture that don't count when it blinks there.
const SPARE: u8 = 4;
/// Milliseconds a key is held, and until the next one: some pictures of a machine, so that its system sees it.
const TAP: (u64, u64) = (80, 60);
const TYPED: u64 = 40;
/// The shell hears every key, however short.
const TYPED_IN_SHELL: u64 = 12;
/// Further than any screen is wide: there the pointer is in its corner.
const CORNER: i32 = 1200;
const QUICK: u32 = 60;

type Result<T> = std::result::Result<T, String>;

pub const INSTRUCTIONS: &str = "Controls flyback, a Raspberry Pi 4 with its own system, Flyback, on a TV set: a shell, files on its card, and emulators (C64, Amiga 500, NES). \
You work on the one screen that people in the room see, too, and they see that you do. Begin with `status` and `screenshot`. For files, settings and starting games use `run` (the shell; `help all` lists its commands): \
it is quicker and surer than keys. Use `press`, `type`, `mouse` and `pad` for what runs on the screen, and look again after each step (`look: true` does both). \
If somebody at the TV set presses a key, everything you hold is let go and you have to wait for some seconds: that isn't an error to work around. Look at the screen before you go on.";

fn tool(name: &str, about: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": about, "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false } })
}

pub fn list() -> Value {
    let look = json!({ "type": "boolean", "description": "Afterwards wait until the picture stands still (2 seconds at most) and return a screenshot." });
    let board = json!({ "type": "string", "enum": ["de", "us", "gb", "fr", "it", "es", "c64"], "description": "What is on the keys. Left out: that of the shell's setting, c64 for a C64, us for other machines. An Amiga with a German keymap needs de." });
    json!([
        tool("status", "What is on the screen, which games and machines are open, which disk is in the drive, and whether a person has the keys right now.", json!({}), &[]),
        tool("screenshot", "The picture on the TV set as a PNG: the pixels of the machine or the shell, small ones enlarged by whole numbers (the text says how).", json!({}), &[]),
        tool("run", "Runs a line in Flyback's shell and returns what it says and its exit status. It is a POSIX-like language with commands such as ls, cat, cp, mv, rm, mkdir, run NAME (starts a game or disk), open, go, freeze, stop, disk, volume; `help all` lists all of them. Works beside a game that runs.",
            json!({ "command": { "type": "string" }, "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "description": "60 if left out. After that the command is ended." } }), &["command"]),
        tool("press", "Presses keys of the keyboard one after the other, each alone or with others: \"Return\", \"ctrl+c\", \"F1\", \"up\", \"amiga+m\". Names: letters and signs, enter, escape, backspace, tab, space, delete, insert, home, end, pageup, pagedown, up, down, left, right, F1 to F12, kp0 to kp9, kpenter, shift, ctrl, alt, altgr, super, amiga, rightamiga, or a USB usage like 0x64. On a C64: runstop, restore, commodore. Flyback's own hotkeys all have super, every other key is for what is in front: super+escape goes from a game to the shell and back, super+space opens Flyback's menu bar over it (arrows, enter, escape, first letters; F2 in the shell), super+tab goes to the next open game, super+F1 shows a box with the mode, speed, fps and load of a game until it is pressed again (it is in screenshots, too). In a game super+pageup held goes back in time, super+pagedown held goes faster than time, super+end keeps it fast until it is pressed again. ctrl+amiga+rightamiga restarts an Amiga; ctrl+alt+delete resets the emulated machine in front, a PC by its own BIOS; in the shell, with an app in front, or after super+space over a game it restarts the whole device.",
            json!({
                "keys": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                "hold_ms": { "type": "integer", "minimum": 1, "maximum": 20000, "description": "How long each is held; 80 if left out." },
                "action": { "type": "string", "enum": ["press", "down", "up"], "description": "down keeps them held after this call, until up. A minute without any call lets go of everything." },
                "layout": board, "look": look,
            }), &["keys"]),
        tool("type", "Types a text, a line break is Return. On a C64 as it is switched on, letters are written without shift whatever their case.",
            json!({ "text": { "type": "string" }, "layout": board, "key_ms": { "type": "integer", "minimum": 5, "maximum": 1000, "description": "How long each key is held, and the time to the next one. Longer if a slow machine loses letters. 40 if left out." }, "look": look }), &["text"]),
        tool("mouse", "Moves the mouse, then does something with a button. These machines only know how far a mouse went, not where the pointer is: dx and dy are steps of the mouse, and the system there decides how many pixels each of them is (it may be 1, 2 or 1/2, and it may speed up). So move, look where the pointer is, and correct before you click. `from_corner` first pushes the pointer into the upper left corner, so that dx and dy count from there. To drag: down, move, up.",
            json!({
                "dx": { "type": "integer", "minimum": -4000, "maximum": 4000, "description": "To the right." },
                "dy": { "type": "integer", "minimum": -4000, "maximum": 4000, "description": "Down." },
                "from_corner": { "type": "boolean" },
                "speed": { "type": "integer", "minimum": 1, "maximum": 100, "description": "Steps every 20 ms; 6 if left out. Slower is more exact where the system speeds up." },
                "action": { "type": "string", "enum": ["move", "click", "double_click", "down", "up"], "description": "move if left out." },
                "button": { "type": "string", "enum": ["left", "right", "middle"], "description": "left if left out. On an Amiga the right one held shows the menus." },
                "wheel": { "type": "integer", "minimum": -100, "maximum": 100, "description": "Steps up. Only the shell knows a wheel." },
                "look": look,
            }), &[]),
        tool("pad", "Joystick or game controller for the game in front. Not for the shell or the menu: use press there.",
            json!({
                "buttons": { "type": "array", "items": { "type": "string", "enum": ["up", "down", "left", "right", "fire", "b", "x", "y", "l", "r", "start", "select"] }, "description": "Held together. fire is the only button of a C64's joystick, on a NES fire is B and b is A. Empty: let go." },
                "player": { "type": "integer", "minimum": 1, "maximum": 2, "description": "1 if left out." },
                "ms": { "type": "integer", "minimum": 20, "maximum": 20000, "description": "How long; 200 if left out." },
                "hold": { "type": "boolean", "description": "Keep them held after this call, until the next one for this player." },
                "look": look,
            }), &["buttons"]),
        tool("wait", "Waits until the picture stands still (something has loaded or is finished) or until it changes. Says whether that happened.",
            json!({
                "for": { "type": "string", "enum": ["still", "change"] },
                "still_ms": { "type": "integer", "minimum": 40, "maximum": 30000, "description": "Still means: nothing changed for so long. 1000 if left out; a machine that loads from a disk may stand still for some seconds." },
                "timeout_ms": { "type": "integer", "minimum": 0, "maximum": MOST_MS, "description": "15000 if left out." },
                "ignore_small": { "type": "boolean", "description": "Changes as small as a cursor that blinks don't count. True if left out." },
                "look": look,
            }), &["for"]),
        tool("open", "Brings a game or machine that is open to the front, where it goes on, or the shell (the game stands still meanwhile). To start another one: run with `run NAME`.",
            json!({ "name": { "type": "string", "description": "As in status, or its beginning; \"shell\" for the shell." }, "look": look }), &["name"]),
        tool("insert_disk", "Puts another disk of the game in front into a drive, as a person would do it.", json!({ "disk": { "type": "integer", "minimum": 0, "maximum": 254, "description": "From 1, see status; 0: none, only where there are several drives." }, "drive": { "type": "integer", "minimum": 1, "maximum": 4, "description": "1 if left out." }, "look": look }), &["disk"]),
        tool("put_file", "Copies a file from this PC to the card. A file that is there already is replaced. Games belong into /games/c64, /games/amiga and /games/nes, ROMs into /roms/c64 and /roms/amiga. What the device starts from can't be changed.",
            json!({ "from": { "type": "string", "description": "Whole path on this PC." }, "to": { "type": "string", "description": "Whole path of the new file on the card, its name included." } }), &["from", "to"]),
        tool("get_file", "Copies a file from the card to this PC.",
            json!({ "from": { "type": "string", "description": "Whole path on the card." }, "to": { "type": "string", "description": "Whole path of the new file on this PC, its name included." }, "overwrite": { "type": "boolean", "description": "Replace a file of this PC." } }), &["from", "to"]),
    ])
}

/// The arguments of a call. What has the wrong type is an error, not left out.
struct Args<'a>(&'a Value);

impl Args<'_> {
    fn get<T>(&self, name: &str, kind: &str, read: impl Fn(&Value) -> Option<T>) -> Result<Option<T>> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => read(v).map(Some).ok_or(format!("{name} has to be {kind}")),
        }
    }

    fn text(&self, name: &str) -> Result<Option<String>> {
        self.get(name, "a text", |v| v.as_str().map(String::from))
    }

    fn need(&self, name: &str) -> Result<String> {
        self.text(name)?.ok_or(format!("{name} is missing"))
    }

    fn yes(&self, name: &str) -> Result<Option<bool>> {
        self.get(name, "true or false", Value::as_bool)
    }

    fn number(&self, name: &str, from: i64, to: i64) -> Result<Option<i64>> {
        self.get(name, &format!("a whole number from {from} to {to}"), |v| v.as_i64().filter(|n| (from..=to).contains(n)))
    }

    fn list(&self, name: &str) -> Result<Vec<String>> {
        let list = self.get(name, "a list of texts", |v| v.as_array()?.iter().map(|v| v.as_str().map(String::from)).collect())?;
        list.ok_or(format!("{name} is missing"))
    }
}

fn text(words: impl Into<String>) -> Value {
    json!({ "type": "text", "text": words.into() })
}

/// The contents of the answer.
pub fn call(flyback: &mut Flyback, name: &str, args: &Value) -> Result<Vec<Value>> {
    let a = Args(args);
    let done = match name {
        "status" => return Ok(vec![text(tell(&state(flyback)?))]),
        "screenshot" => return screenshot(flyback),
        "run" => return run(flyback, &a),
        "press" => press(flyback, &a)?,
        "type" => write(flyback, &a)?,
        "mouse" => mouse(flyback, &a)?,
        "pad" => pad(flyback, &a)?,
        "wait" => wait(flyback, &a)?,
        "open" => open(flyback, &a)?,
        "insert_disk" => {
            let disk = a.number("disk", 0, 254)?.ok_or("disk is missing")?;
            let drive = a.number("drive", 1, 4)?.unwrap_or(1);
            simple(flyback, &Ask::Insert { drive: drive as u8 - 1, disk: (disk as u8).checked_sub(1) })?;
            if disk == 0 { format!("Drive {drive} is empty.") } else { format!("Disk {disk} is in drive {drive}.") }
        }
        "put_file" => {
            let (from, to) = (a.need("from")?, a.need("to")?);
            whole(&from)?;
            whole(&to)?;
            if !Path::new(&from).is_file() {
                return Err(format!("{from}: there is no such file on this PC"));
            }
            flyback.copy("put", &from, &to, COPY)?;
            format!("{to} is on the card.")
        }
        "get_file" => {
            let (from, to) = (a.need("from")?, a.need("to")?);
            whole(&from)?;
            whole(&to)?;
            if Path::new(&to).exists() && !a.yes("overwrite")?.unwrap_or(false) {
                return Err(format!("{to} is there already"));
            }
            flyback.copy("get", &from, &to, COPY)?;
            format!("{to} is on this PC.")
        }
        _ => return Err(format!("there is no tool {name:?}")),
    };
    let mut all = vec![text(done)];
    if a.yes("look")?.unwrap_or(false) {
        ask(flyback, &Ask::Wait { still: Some(300), most: 2000, spare: SPARE })?;
        all.extend(screenshot(flyback)?);
    }
    Ok(all)
}

const COPY: Duration = Duration::from_secs(600);

fn whole(path: &str) -> Result<()> {
    if path.starts_with('/') { Ok(()) } else { Err(format!("{path:?} isn't a whole path: it has to begin with /")) }
}

fn ask(flyback: &mut Flyback, ask: &Ask) -> Result<Answer> {
    let ms = match ask {
        Ask::Act(steps) => steps.iter().map(|s| if let Step::Rest(ms) = s { *ms as u64 } else { 0 }).sum(),
        Ask::Wait { most, .. } => *most as u64,
        Ask::Bring(_) => 30_000,
        _ => 0,
    };
    match flyback.ask(ask, Duration::from_millis(ms))? {
        Answer::No(why) => Err(why),
        answer => Ok(answer),
    }
}

fn paused(ms: u32) -> String {
    let when = if ms > 0 { format!("They have it to themselves for another {} seconds at least. Wait, then", ms.div_ceil(1000)) } else { "Now you may go on, but".to_string() };
    format!("Somebody at the TV set used the keys or the mouse. Everything you held was let go. {when} take a new screenshot first: the screen may be another one.")
}

fn simple(flyback: &mut Flyback, question: &Ask) -> Result<()> {
    match ask(flyback, question)? {
        Answer::Paused(ms, _) => Err(paused(ms)),
        _ => Ok(()),
    }
}

pub fn state(flyback: &mut Flyback) -> Result<State> {
    match ask(flyback, &Ask::State)? {
        Answer::State(state) => Ok(state),
        _ => Err("the device answers something else".to_string()),
    }
}

fn tell(s: &State) -> String {
    let mut lines = vec![format!("On the screen: {}{}", match s.scene {
        Scene::Start => "the start screen or the screen saver (any key ends it)",
        Scene::Shell => "the shell",
        Scene::Game => "a game or machine",
        Scene::Sender => "pictures from a PC",
    }, if s.menu { ", under Flyback's menu bar or a page of it" } else { "" })];
    if s.paused > 0 {
        lines.push(format!("A person at the TV set has the keys, for another {} seconds at least.", s.paused.div_ceil(1000)));
    }
    lines.push(format!("Keyboard of the shell: {}", Layout::of(s.keyboard).code()));
    for (i, inside) in s.drives.iter().enumerate() {
        lines.push(match inside {
            Some(disk) => format!("Drive {}: Disk {} of {}", i + 1, *disk as u32 + 1, s.disks),
            None => format!("Drive {}: empty", i + 1),
        });
    }
    lines.push(if s.games.is_empty() { "Nothing is open.".to_string() } else { "Open:".to_string() });
    for g in &s.games {
        let how = match (g.front, s.frozen, g.whole) {
            (true, false, _) => format!(", runs in front, also as {}", s.system),
            (true, true, _) => format!(", stands still, also as {}", s.system),
            (_, _, true) => ", stands still".to_string(),
            _ => ", on the card".to_string(),
        };
        lines.push(format!("- {} (folder {}{how})", g.title, g.folder));
    }
    lines.join("\n")
}

/// Width, height, and 0xRRGGBB.
pub fn pixels(flyback: &mut Flyback) -> Result<(usize, usize, Vec<u32>)> {
    let Answer::Picture(width, height, data) = ask(flyback, &Ask::Picture)? else { return Err("the device answers something else".to_string()) };
    let (width, height) = (width as usize, height as usize);
    let pixels = unpack(&data, width * height).filter(|p| !p.is_empty()).ok_or("the picture is damaged")?;
    Ok((width, height, pixels))
}

/// Ends the start screen without pressing anything in what comes behind it.
pub fn wake(flyback: &mut Flyback) -> Result<()> {
    simple(flyback, &Ask::Act(Vec::new()))
}

fn screenshot(flyback: &mut Flyback) -> Result<Vec<Value>> {
    let (width, height, pixels) = pixels(flyback)?;
    let (across, down) = scale(width, height);
    let how = if (across, down) == (1, 1) { String::new() } else { format!(", here every pixel {across} wide and {down} high") };
    Ok(vec![text(format!("{width}x{height} pixels{how}")), json!({ "type": "image", "data": base64(&png(&pixels, width, (across, down))), "mimeType": "image/png" })])
}

fn run(flyback: &mut Flyback, a: &Args) -> Result<Vec<Value>> {
    let seconds = a.number("timeout_seconds", 1, 600)?.unwrap_or(60);
    let output = flyback.run(&a.need("command")?, Duration::from_secs(seconds as u64))?;
    let mut all = vec![String::from_utf8_lossy(&output.out).into_owned()];
    if !output.errors.trim().is_empty() {
        all.push(format!("[errors]\n{}", output.errors));
    }
    match output.code {
        None => all.push(format!("[ended after {seconds} seconds]")),
        Some(0) => {}
        Some(code) => all.push(format!("[exit status {code}]")),
    }
    all.retain(|t| !t.is_empty());
    Ok(vec![text(if all.is_empty() { "[it said nothing, exit status 0]".to_string() } else { all.join("\n") })])
}

/// `things`: what the script consists of, for people.
fn act(flyback: &mut Flyback, script: &Script, things: &str) -> Result<()> {
    let mut before = 0;
    for part in script.parts() {
        if let Answer::Paused(ms, done) = ask(flyback, &Ask::Act(part.to_vec()))? {
            let done = script.ends.iter().filter(|e| **e <= before + done as usize).count();
            let how = if things.is_empty() { String::new() } else { format!(" {done} of {} {things} were done.", script.ends.len()) };
            return Err(paused(ms) + &how);
        }
        before += part.len();
    }
    Ok(())
}

fn board(flyback: &mut Flyback, a: &Args) -> Result<(Board, bool)> {
    let state = state(flyback)?;
    let game = state.scene == Scene::Game && !state.menu;
    let board = match a.text("layout")? {
        Some(name) => Board::from_name(&name).ok_or("layout has to be de, us, gb, fr, it, es or c64")?,
        None if game && state.system == "/c64" => Board::C64,
        None if game => Board::Of(Layout::Us),
        None => Board::Of(Layout::of(state.keyboard)),
    };
    Ok((board, state.scene == Scene::Shell))
}

fn press(flyback: &mut Flyback, a: &Args) -> Result<String> {
    let keys = a.list("keys")?;
    let held = a.number("hold_ms", 1, 20_000)?.unwrap_or(TAP.0 as i64) as u16;
    let how = match a.text("action")?.as_deref() {
        None | Some("press") => How::Tap(held, TAP.1 as u16),
        Some("down") => How::Down,
        Some("up") => How::Up,
        _ => return Err("action has to be press, down or up".to_string()),
    };
    let script = Script::press(&keys, board(flyback, a)?.0, how)?;
    act(flyback, &script, "keys")?;
    Ok(format!("{}: {}", match how {
        How::Tap(..) => "Pressed",
        How::Down => "Held",
        How::Up => "Let go",
    }, keys.join(", ")))
}

fn write(flyback: &mut Flyback, a: &Args) -> Result<String> {
    let words = a.need("text")?;
    let (board, shell) = board(flyback, a)?;
    let ms = a.number("key_ms", 5, 1000)?.unwrap_or(if shell { TYPED_IN_SHELL } else { TYPED } as i64) as u16;
    let script = Script::text(&words, board, (ms, ms))?;
    act(flyback, &script, "letters")?;
    Ok(format!("Typed {} letters on a keyboard \"{}\".", script.ends.len(), board.name()))
}

/// Types a text on the keyboard that is right there. `rest`: milliseconds after each letter.
pub fn type_at(flyback: &mut Flyback, words: &str, rest: &mut dyn FnMut(char) -> u16) -> Result<()> {
    let (board, _) = board(flyback, &Args(&Value::Null))?;
    let mut script = Script::text(words, board, (TYPED as u16, TYPED as u16))?;
    for (c, end) in words.chars().zip(&script.ends) {
        script.steps[end - 1] = Step::Rest(rest(c));
    }
    act(flyback, &script, "letters")
}

fn mouse(flyback: &mut Flyback, a: &Args) -> Result<String> {
    let way = |name| Ok::<_, String>(a.number(name, -4000, 4000)?.unwrap_or(0) as i32);
    let (x, y) = (way("dx")?, way("dy")?);
    let speed = a.number("speed", 1, 100)?.unwrap_or(6) as u32;
    let button = match a.text("button")?.as_deref() {
        None | Some("left") => 0,
        Some("right") => 1,
        Some("middle") => 2,
        _ => return Err("button has to be left, right or middle".to_string()),
    };
    let mut script = Script::default();
    if a.yes("from_corner")?.unwrap_or(false) {
        script.way(-CORNER, -CORNER, QUICK);
        script.steps.push(Step::Rest(60));
    }
    script.way(x, y, speed);
    let wheel = a.number("wheel", -100, 100)?.unwrap_or(0) as i8;
    if wheel != 0 {
        script.steps.push(Step::Mouse(0, 0, wheel));
    }
    let (down, up) = ([Step::Button(button, true), Step::Rest(TAP.0 as u16)], [Step::Button(button, false), Step::Rest(TAP.1 as u16)]);
    let clicks = match a.text("action")?.as_deref() {
        None | Some("move") => 0,
        Some("click") => 1,
        Some("double_click") => 2,
        Some("down") => {
            script.steps.extend(down);
            0
        }
        Some("up") => {
            script.steps.extend(up);
            0
        }
        _ => return Err("action has to be move, click, double_click, down or up".to_string()),
    };
    (0..clicks).for_each(|_| script.steps.extend(down.into_iter().chain(up)));
    act(flyback, &script, "")?;
    Ok("Done.".to_string())
}

fn pad(flyback: &mut Flyback, a: &Args) -> Result<String> {
    let names = a.list("buttons")?;
    let mut held = Buttons::NONE;
    for name in &names {
        held |= button(name).ok_or(format!("a controller has no button {name:?}"))?;
    }
    let player = a.number("player", 1, 2)?.unwrap_or(1) as u8 - 1;
    let ms = a.number("ms", 20, 20_000)?.unwrap_or(200) as u16;
    let mut script = Script::default();
    script.steps.extend([Step::Pad(player, held.0), Step::Rest(ms)]);
    if !a.yes("hold")?.unwrap_or(false) {
        script.steps.extend([Step::Pad(player, 0), Step::Rest(TAP.1 as u16)]);
    }
    act(flyback, &script, "")?;
    Ok("Done.".to_string())
}

fn wait(flyback: &mut Flyback, a: &Args) -> Result<String> {
    let most = a.number("timeout_ms", 0, MOST_MS as i64)?.unwrap_or(15_000) as u32;
    let still = match &a.need("for")?[..] {
        "still" => Some(a.number("still_ms", 40, 30_000)?.unwrap_or(1000) as u32),
        "change" => None,
        _ => return Err("for has to be still or change".to_string()),
    };
    let spare = if a.yes("ignore_small")?.unwrap_or(true) { SPARE } else { 0 };
    let Answer::Waited(happened, ms) = ask(flyback, &Ask::Wait { still, most, spare })? else { return Err("the device answers something else".to_string()) };
    Ok(match (still, happened) {
        (Some(_), true) => format!("The picture stands still, after {ms} ms."),
        (Some(_), false) => format!("It still changes after {ms} ms."),
        (None, true) => format!("It changed after {ms} ms."),
        (None, false) => format!("Nothing changed in {ms} ms."),
    })
}

fn open(flyback: &mut Flyback, a: &Args) -> Result<String> {
    let name = a.need("name")?;
    if name.eq_ignore_ascii_case("shell") {
        match state(flyback)?.scene {
            Scene::Game => simple(flyback, &Ask::Bring(0))?,
            Scene::Shell => {}
            Scene::Start => return Err("the start screen or the screen saver is there: any key ends it".to_string()),
            Scene::Sender => return Err("pictures from a PC are there: super+f10 ends them".to_string()),
        }
        return Ok("The shell has the screen.".to_string());
    }
    let state = state(flyback)?;
    let low = name.to_lowercase();
    let is = |t: &str| t.to_lowercase() == low;
    let begins = state.games.iter().filter(|g| g.title.to_lowercase().starts_with(&low)).collect::<Vec<_>>();
    let same = state.games.iter().find(|g| is(&g.title) || is(g.folder.trim_start_matches("/open/")));
    let game = match (same, &begins[..]) {
        (Some(game), _) => game,
        (None, [game]) => *game,
        (None, []) => return Err(format!("nothing that is open is called {name:?}: `run` with \"run {name}\" starts a game")),
        (None, several) => return Err(format!("several begin like that: {}", several.iter().map(|g| &g.title[..]).collect::<Vec<_>>().join(", "))),
    };
    simple(flyback, &Ask::Bring(game.id))?;
    Ok(format!("{} is in front and goes on.", game.title))
}
