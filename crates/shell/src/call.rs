//! `telnet` and `ssh` to other computers: a terminal that has the screen and the keys, and files that come and go over it.

use crate::{
    parse::Word,
    phone::{self, Sound},
    table::{self, how_to},
    keys,
    net::{self, PIECE, SECOND, Told, Wire},
    path,
    safe::Writer,
    streams::Input,
    text,
    work::{Ctx, Out, Res, pause},
};
use alloc::{collections::VecDeque, format, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use flyback_home::{Ask, Cell, Cells, Ink, Letters, NO_ANSWER, News, REFUSED, Reply, SocketAddrV4, Stage, Way};
use flyback_modem::Met;
use flyback_tty::{
    Held, Key, Kind, Mouse, MouseAct, Terminal,
    telnet::Telnet,
    transfer::{self, Call as Zmodem, Ear, PROGRAM, Protocol, SEQUENTIAL, Transfer, Why},
};

/// Pictures of the screen, at most so often.
const FRAME: u64 = SECOND / 60;
const MOST_KEYS: usize = 1000;
/// So much waits at a slow line before the other side has to.
const MOST_LATE: usize = 2 << 10;
/// A file is written in such pieces.
const BLOCK: usize = 32 << 10;
/// Bytes that wait for the other side. Whoever asks and never listens gets no more answers.
const MOST_OUT: usize = 64 << 10;
/// How long somebody may take to pick up.
const RING: u64 = 30 * SECOND;
/// Between two calls of somebody who is busy.
const BETWEEN: u64 = 10 * SECOND;
const AGAIN: &[&str] = &["Call again", "Not now"];
const MENU: &[&str] = &["Hang up", "Files", "Go on"];
const FILES: &[&str] = &["Receive", "Send", "Go on"];
const YES: &[&str] = &["Yes", "No"];
const HOWS: [(&str, Protocol); 4] = [("ZMODEM", Protocol::Zmodem), ("YMODEM", Protocol::Ymodem), ("XMODEM", Protocol::Xmodem1k), ("Punter", Protocol::Punter)];

pub enum Did {
    Key(Key, Held),
    Mouse(Mouse),
}

/// The keys and the mouse of a terminal that is open.
#[derive(Default)]
pub struct Call {
    did: VecDeque<Did>,
    /// The program there wants to know what the mouse does.
    pub wants_mouse: bool,
    /// The cell where the mouse was last.
    at: (usize, usize),
    menu: bool,
    hangs_up: bool,
    /// Something was typed since the last Enter.
    within: bool,
    /// `~` at the beginning of a line: it depends on the next key.
    tilde: bool,
    /// A program of this device has it: `~` is a letter like others.
    pub is_plain: bool,
    /// No other computer but a command here has the screen: all keys are for it, none has a meaning of its own.
    pub own: bool,
    /// And that is a text adventure.
    pub is_story: bool,
    /// The same, but the commander.
    pub is_files: bool,
    /// It comes in as slowly as somebody wanted it for this call.
    pub is_paced: bool,
}

impl Call {
    pub fn plain() -> Self {
        Self { is_plain: true, ..Self::default() }
    }

    pub fn own() -> Self {
        Self { own: true, wants_mouse: true, ..Self::default() }
    }

    pub fn of_story() -> Self {
        Self { own: true, is_story: true, ..Self::default() }
    }

    pub fn of_files() -> Self {
        Self { own: true, is_files: true, wants_mouse: true, ..Self::default() }
    }

    /// From the bar at the top.
    pub fn leave(&mut self) {
        if self.is_files { self.push(Key::F(10), Held::default()) } else { self.menu() }
    }

    /// Whether somebody wants to go back, whatever was pressed before that.
    pub fn wants_out(&mut self) -> bool {
        let out = self.takes_menu() || self.did.iter().any(|d| matches!(d, Did::Key(Key::Escape | Key::F(10), _)));
        if out {
            self.did.clear();
        }
        out
    }

    pub fn menu(&mut self) {
        self.menu = true;
    }

    /// What was done first; `None` within: a remote's button for going back.
    pub fn take(&mut self) -> Option<Option<Did>> {
        self.did.pop_front().map(Some).or_else(|| self.takes_menu().then_some(None))
    }

    pub fn has_some(&self) -> bool {
        self.menu || !self.did.is_empty()
    }

    /// From the shell, for a command in a program of its own.
    pub fn did(&mut self, did: Did) {
        self.did.push_back(did);
    }

    /// Whether that was asked for since the last time.
    pub fn takes_menu(&mut self) -> bool {
        core::mem::take(&mut self.menu)
    }

    pub fn next(&mut self) -> Option<Did> {
        self.did.pop_front()
    }

    pub fn key(&mut self, key: keys::Key, held: Held) {
        let (key, held) = match key {
            keys::Key::F(9) if !self.own => return self.menu(),
            keys::Key::Char(c) => (Key::Char(c), Held { shift: false, ctrl: false, alt: false, ..held }),
            keys::Key::Ctrl(c) => (Key::Char(c), Held { ctrl: true, ..held }),
            keys::Key::Alt(c) => (Key::Char(c), Held { shift: false, ctrl: false, alt: true, ..held }),
            keys::Key::Tab { back } => (Key::Tab, Held { shift: back, ..held }),
            keys::Key::Enter => (Key::Enter, held),
            keys::Key::Escape => (Key::Escape, held),
            keys::Key::Backspace { .. } => (Key::Backspace, held),
            keys::Key::Delete { .. } => (Key::Delete, held),
            keys::Key::Insert => (Key::Insert, held),
            keys::Key::Left { .. } => (Key::Left, held),
            keys::Key::Right { .. } => (Key::Right, held),
            keys::Key::Up { .. } => (Key::Up, held),
            keys::Key::Down { .. } => (Key::Down, held),
            keys::Key::Home => (Key::Home, held),
            keys::Key::End => (Key::End, held),
            keys::Key::PageUp => (Key::PageUp, held),
            keys::Key::PageDown => (Key::PageDown, held),
            keys::Key::F(n) => (Key::F(n), held),
        };
        const TILDE: Key = Key::Char('~');
        if self.own {
            return self.push(key, held);
        }
        if core::mem::take(&mut self.tilde) {
            if key == Key::Char('.') {
                self.hangs_up = true;
                return;
            }
            self.push(TILDE, Held::default());
            if key == TILDE {
                return;
            }
        } else if key == TILDE && !self.within && !self.is_plain {
            self.tilde = true;
            return;
        }
        self.push(key, held);
    }

    fn push(&mut self, key: Key, held: Held) {
        self.within = key != Key::Enter;
        if self.did.len() < MOST_KEYS {
            self.did.push_back(Did::Key(key, held));
        }
    }

    /// `at`: the row and column; `None`: where it was.
    pub fn mouse(&mut self, at: Option<(usize, usize)>, act: MouseAct, held: Held) {
        let moved = at.is_some_and(|at| at != self.at);
        self.at = at.unwrap_or(self.at);
        // Without anybody who wants to know there is only the wheel.
        let counts = match act {
            MouseAct::Wheel { .. } => true,
            MouseAct::Move(_) => self.wants_mouse && moved,
            _ => self.wants_mouse,
        };
        if !counts {
            return;
        }
        // Of a way only its end counts.
        if let (MouseAct::Move(_), Some(Did::Mouse(Mouse { act: MouseAct::Move(_), .. }))) = (act, self.did.back()) {
            self.did.pop_back();
        }
        if self.did.len() < MOST_KEYS {
            self.did.push_back(Did::Mouse(Mouse { row: self.at.0, column: self.at.1, act, held }));
        }
    }
}

/// Where a call goes, and as which computer.
struct Target {
    name: String,
    port: u16,
    kind: Kind,
    size: (u16, u16),
    /// Somebody wants exactly so many columns.
    exact: bool,
    /// What is typed is shown here, not by the other side.
    echo: bool,
    /// Bits a second, if somebody wants it as slow as it was.
    speed: Option<u32>,
}

impl Target {
    /// What its modem sounds like: like those that called such computers.
    fn sounds(&self) -> u32 {
        self.speed.unwrap_or(match self.kind {
            Kind::Petscii => 2400,
            Kind::Amiga => 14_400,
            Kind::Ansi | Kind::Xterm => phone::SPEED,
        })
    }

    /// The size of the screen. A program of a Unix fits itself into any: then all of it is seen in a PC's terminal, too, with the line
    /// that has the keys below it. What others send is made for 25 lines.
    fn fitting(&self, ctx: &Ctx) -> (u16, u16) {
        let Some((columns, rows)) = ctx.port.borrow().terminal.filter(|_| self.kind == Kind::Xterm) else { return self.size };
        let least = |n: usize, most: u16, least: u16| most.min(u16::try_from(n).unwrap_or(most).max(least));
        (if self.exact { self.size.0 } else { least(columns, self.size.0, 20) }, least(rows.saturating_sub(1), self.size.1, 5))
    }
}

/// Takes the options that both have out of the words, up to the name.
struct Words {
    command: &'static str,
    words: VecDeque<String>,
    port: Option<u16>,
    kind: Option<Kind>,
    columns: Option<u16>,
    echo: bool,
    user: Option<String>,
    speed: Option<u32>,
}

impl Words {
    fn of(command: &'static str, flags: table::Flags, words: Vec<Word>) -> Res<Self> {
        let words = words.into_iter().map(|w| w.text).collect();
        let mut all = Self { command, words, port: None, kind: None, columns: None, echo: false, user: None, speed: None };
        for (option, value) in flags {
            match option {
                'e' => all.echo = true,
                'p' => all.port = Some(net::port(&value)?),
                'b' => all.speed = Some(phone::speed(command, &value)?),
                'l' => all.user = Some(value),
                't' => {
                    all.kind = Some(match value.as_str() {
                        "ansi" | "pc" => Kind::Ansi,
                        "petscii" | "c64" => Kind::Petscii,
                        "amiga" => Kind::Amiga,
                        "xterm" | "utf8" => Kind::Xterm,
                        _ => return Err(format!("{command}: {value}: ansi, petscii, amiga or xterm")),
                    });
                }
                _ => all.columns = Some(value.parse().ok().filter(|n| (20..=132).contains(n)).ok_or_else(|| format!("{command}: -c takes 20 to 132 columns"))?),
            }
        }
        Ok(all)
    }

    fn target(&mut self, port: u16, kind: Kind) -> Res<Target> {
        let mut name = self.words.pop_front().ok_or_else(|| format!("{}: which computer? {}", self.command, how_to(self.command)))?;
        if let Some((n, p)) = name.rsplit_once(':') {
            self.port = Some(net::port(p)?);
            name = n.into();
        }
        let kind = self.kind.unwrap_or(kind);
        let columns = self.columns.unwrap_or(if kind == Kind::Petscii { 40 } else { 80 });
        Ok(Target { name, port: self.port.unwrap_or(port), kind, size: (columns, 25), exact: self.columns.is_some(), echo: self.echo, speed: self.speed })
    }
}

/// The options of a line of the list of `dial`, and the rest of it.
pub fn taken(command: &str, words: Vec<String>) -> Res<(table::Flags, Vec<Word>)> {
    let words = words.into_iter().map(|text| Word { text, quoted: false }).collect();
    table::find(command).ok_or_else(|| format!("{command}: telnet or ssh"))?.take(words)
}

/// Whether a line of the list of `dial` can be run.
pub fn check(command: &str, words: Vec<String>) -> Res<()> {
    let (command, port, kind) = match command {
        "telnet" => ("telnet", 23, Kind::Ansi),
        "ssh" => ("ssh", 22, Kind::Xterm),
        _ => return Err(format!("{command}: telnet or ssh")),
    };
    let (flags, words) = taken(command, words)?;
    let mut words = Words::of(command, flags, words)?;
    words.target(port, kind)?;
    match words.words.pop_front() {
        Some(typed) if command == "telnet" => net::port(&typed).map(|_| ()),
        _ => Ok(()),
    }
}

/// Only somebody at the screen can use a terminal.
pub fn needs_person(ctx: &Ctx, command: &str) -> Res<()> {
    if !ctx.screen || ctx.port.borrow().call.is_some() { Err(format!("{command}: a terminal needs the screen and somebody in front of it")) } else { Ok(()) }
}

fn say(ctx: &Ctx, words: impl Into<String>) {
    ctx.out(Out::Lines(vec![text::line(Ink::Normal, words)]));
}

async fn ring(ctx: &Ctx, to: SocketAddrV4) -> Res<Wire> {
    let wire = Wire::open(ctx, Way::Tcp(to)).await?;
    let until = ctx.port.borrow().now + RING;
    if wire.is_open(until).await? { Ok(wire) } else { Err(NO_ANSWER.into()) }
}

fn rings(ctx: &Ctx, to: SocketAddrV4, calls: usize) {
    ctx.status(if calls == 1 { format!("Calling {to}. Ctrl+C ends it.") } else { format!("Calling {to}, {calls} times now. Ctrl+C ends it.") });
}

/// After a call that nobody took: asks once whether to go on until somebody does, and waits for the next one.
async fn again(ctx: &Ctx, calls: usize, why: String) -> Res<()> {
    if ctx.sure || calls == 1 && ctx.ask(format!("{why}. Call again until somebody picks up?"), AGAIN).await != 0 {
        return Err(why);
    }
    let next = ctx.port.borrow().now + BETWEEN;
    while ctx.port.borrow().now < next {
        pause().await;
    }
    Ok(())
}

/// `dialled`: the name in the list. Whoever is busy then may be called again until somebody picks up.
pub async fn telnet(ctx: &Ctx, flags: table::Flags, words: Vec<Word>, dialled: Option<&str>) -> Res<()> {
    let mut words = Words::of("telnet", flags, words)?;
    let mut target = words.target(23, Kind::Ansi)?;
    if let Some(port) = words.words.pop_front() {
        target.port = net::port(&port)?;
    }
    if !words.words.is_empty() {
        return Err(format!("telnet: too many words. {}", how_to("telnet")));
    }
    needs_person(ctx, "telnet")?;
    let fault = |why: String| if why.starts_with(&target.name) { format!("telnet: {why}") } else { format!("telnet: {}: {why}", target.name) };
    let number = dialled.unwrap_or(&target.name);
    let mut sound = Sound::dial(ctx, number, target.sounds(), true).await;
    let to = match net::find(ctx, &target.name).await {
        Ok(address) => SocketAddrV4::new(address, target.port),
        Err(why) => {
            sound.failed(&why).await;
            return Err(fault(why));
        }
    };
    let mut calls = 0;
    let wire = loop {
        calls += 1;
        rings(ctx, to, calls);
        let why = match ring(ctx, to).await {
            Ok(wire) => break wire,
            Err(why) => why,
        };
        sound.failed(&why).await;
        if dialled.is_none() {
            return Err(fault(why));
        }
        again(ctx, calls, fault(why)).await?;
        sound = Sound::dial(ctx, number, target.sounds(), true).await;
    };
    sound.tell(Met::Up);
    let telnet = Telnet::new(Terminal::new(target.kind, 1, 1).name(), target.fitting(ctx));
    Line::new(ctx, wire, target, Some(telnet), sound).run().await
}

/// `None`: the words are those of the old command, for whoever comes in. `dialled` as with `telnet`.
pub async fn ssh(ctx: &Ctx, flags: table::Flags, words: Vec<Word>, input: Option<Input>, last: bool, dialled: Option<&str>) -> Res<Option<Input>> {
    let mut words = Words::of("ssh", flags, words)?;
    if matches!(words.words.front().map(String::as_str), None | Some("list" | "pair" | "on" | "off" | "remove" | "forget" | "hosts" | "key")) && words.words.len() < 4 {
        return Ok(None);
    }
    let mut target = words.target(22, Kind::Xterm)?;
    if let Some((user, host)) = target.name.rsplit_once('@') {
        (words.user, target.name) = (Some(user.into()), host.into());
    }
    let command = (!words.words.is_empty()).then(|| Vec::from(words.words).join(" "));
    if command.is_none() {
        if input.is_some() {
            return Err("ssh: what comes through a pipe needs a command there: ssh user@name command".into());
        }
        needs_person(ctx, "ssh")?;
    }
    let user = match words.user.filter(|u| !u.is_empty()) {
        Some(user) => user,
        None if ctx.sure => return Err("ssh: as who? user@name".into()),
        None => {
            say(ctx, format!("Which user at {}?", target.name));
            ctx.ask_line().await
        }
    };
    let fault = |why: String| if why.starts_with(&target.name) { format!("ssh: {why}") } else { format!("ssh: {}: {why}", target.name) };
    let (number, is_heard) = (dialled.unwrap_or(&target.name), command.is_none());
    let mut sound = if is_heard { Sound::dial(ctx, number, target.sounds(), false).await } else { Sound::none(ctx) };
    let to = match net::find(ctx, &target.name).await {
        Ok(address) => SocketAddrV4::new(address, target.port),
        Err(why) => {
            sound.failed(&why).await;
            return Err(fault(why));
        }
    };
    let term = Terminal::new(target.kind, 1, 1).name().into();
    let way = Way::Ssh { to, host: target.name.clone(), user: user.clone(), command: command.clone(), term, size: target.fitting(ctx) };
    let who = format!("{user}@{}", target.name);
    let mut calls = 0;
    let (wire, early) = loop {
        calls += 1;
        rings(ctx, to, calls);
        let wire = Wire::open(ctx, way.clone()).await.map_err(fault)?;
        match meet(ctx, &wire, &who, &mut sound).await {
            Ok(early) => break (wire, early),
            // Whoever was there and didn't let us in won't do it the next time.
            Err(why) if dialled.is_some() && [NO_ANSWER, REFUSED].contains(&&*why) => {
                drop(wire);
                sound.failed(&why).await;
                again(ctx, calls, fault(why)).await?;
                sound = Sound::dial(ctx, number, target.sounds(), false).await;
            }
            Err(why) => {
                sound.failed(&why).await;
                return Err(fault(why));
            }
        }
    };
    if command.is_none() {
        let mut line = Line::new(ctx, wire, target, None, sound);
        line.came(&early).await?;
        line.run().await?;
        return Ok(Some(crate::streams::Fixed::of([])));
    }
    let (ctx, told) = (ctx.clone(), Told::default());
    let to = told.clone();
    Ok(Some(told.tale(async move {
        if !early.is_empty() {
            to.bytes(early);
        }
        let code = net::talk(&ctx, &to, wire, input, None, false, None).await.map_err(|why| format!("ssh: {why}"))?;
        if last && code != 0 {
            ctx.code(code as i32);
        }
        Ok(())
    })))
}

/// The files of another computer. `port`: if it isn't the usual one.
pub async fn files(ctx: &Ctx, host: &str, port: Option<u16>, user: Option<String>) -> Res<(Wire, Vec<u8>)> {
    let user = match user {
        Some(user) => user,
        None if ctx.sure => return Err(format!("scp: as who? user@{host}:...")),
        None => {
            say(ctx, format!("Which user at {host}?"));
            ctx.ask_line().await
        }
    };
    let fault = |why: String| if why.starts_with(host) { format!("scp: {why}") } else { format!("scp: {host}: {why}") };
    let to = SocketAddrV4::new(net::find(ctx, host).await.map_err(fault)?, port.unwrap_or(22));
    rings(ctx, to, 1);
    let wire = Wire::open(ctx, Way::Files { to, host: host.into(), user: user.clone() }).await.map_err(fault)?;
    let early = meet(ctx, &wire, &format!("{user}@{host}"), &mut Sound::none(ctx)).await.map_err(fault)?;
    Ok((wire, early))
}

/// Until the other side has let us in: whether it is the right one, and passwords. What it said already.
async fn meet(ctx: &Ctx, wire: &Wire, who: &str, sound: &mut Sound) -> Res<Vec<u8>> {
    let mut early = Vec::new();
    let mut tried = false;
    loop {
        let (_, news, stage) = wire.turn(Vec::new()).await;
        for news in news {
            if let News::Bytes(bytes, is_error) = news {
                if is_error {
                    let words = text::decode(&bytes);
                    ctx.out(Out::Lines(words.lines().map(|l| text::clean(text::line(Ink::Normal, l))).collect()));
                } else {
                    early.extend(bytes);
                }
            }
        }
        let ask = match stage {
            Stage::Open(_) | Stage::Ended(_) => {
                sound.tell(Met::Up);
                return Ok(early);
            }
            Stage::Failed(why) => return Err(why.to_string()),
            Stage::Opening => continue,
            Stage::Asks(ask) => ask,
        };
        // Its first question comes when the modems are through.
        sound.connected().await;
        let reply = match ask {
            Ask::Host { fingerprint, changed } if ctx.sure => {
                let why = if changed { "has another key than before" } else { "isn't known yet" };
                wire.answer(Reply::No).await;
                return Err(format!("this computer {why}: {fingerprint}. Go there from the screen first"));
            }
            Ask::Host { fingerprint, changed } => {
                let host = who.rsplit('@').next().unwrap_or_default();
                let words = if changed {
                    format!("CAREFUL: {host} has another key than before. Somebody may pretend to be it. The new one is {fingerprint}. Is that right?")
                } else {
                    format!("{host} isn't known yet. Its key is {fingerprint}. Is that right?")
                };
                // Who only presses Enter doesn't go to a wrong one.
                let choices = if changed { &["No", "Yes"] } else { YES };
                if choices[ctx.ask(words, choices).await] == "Yes" {
                    Reply::Yes
                } else {
                    wire.answer(Reply::No).await;
                    return Err("not gone there".into());
                }
            }
            Ask::Password if ctx.sure => {
                wire.answer(Reply::No).await;
                return Err("it wants a password. ssh key shows a key for it".into());
            }
            Ask::Password => {
                say(ctx, format!("{}Password for {who}:", if core::mem::replace(&mut tried, true) { "That wasn't right. " } else { "" }));
                Reply::Word(ctx.ask_secret().await)
            }
        };
        wire.answer(reply).await;
        pause().await;
    }
}

/// The screen of a terminal for ours, with this line below it, if there is one. `open`: it has the keys.
pub fn cells(terminal: &Terminal, words: String, open: bool) -> Cells {
    let s = terminal.screen();
    Cells {
        columns: s.columns(),
        rows: s.rows(),
        cells: s.cells().iter().map(|c| Cell { letter: c.letter, ink: c.ink, paper: c.paper, underline: c.underline, blink: c.blink }).collect(),
        colours: terminal.colours(),
        border: 0,
        letters: match terminal.kind() {
            Kind::Petscii => Letters::Petscii,
            Kind::Amiga => Letters::Topaz,
            Kind::Ansi | Kind::Xterm => Letters::Ansi,
        },
        cursor: s.cursor(),
        status: if words.is_empty() { Vec::new() } else { vec![text::line(Ink::Dim, words)] },
        open,
        framed: false,
        photo: None,
    }
}

struct Line {
    ctx: Ctx,
    wire: Wire,
    target: Target,
    terminal: Terminal,
    telnet: Option<Telnet>,
    ear: Ear,
    out: VecDeque<u8>,
    changed: bool,
    drawn: u64,
    /// Instead of the name and the keys.
    note: String,
    /// Until it is over nothing is shown: the two modems still talk. But the other side already gets its answers, for whoever asks what kind of
    /// terminal this is doesn't wait for long.
    sound: Option<Sound>,
    /// What has come and isn't through the slow line yet, and until when all before it was.
    late: VecDeque<u8>,
    paced: u64,
}

impl Line {
    fn new(ctx: &Ctx, wire: Wire, target: Target, telnet: Option<Telnet>, sound: Sound) -> Self {
        let size = target.fitting(ctx);
        let terminal = Terminal::new(target.kind, size.0.into(), size.1.into());
        Self { ctx: ctx.clone(), wire, target, terminal, telnet, ear: Ear::default(), out: VecDeque::new(), changed: true, drawn: 0, note: String::new(), sound: Some(sound), late: VecDeque::new(), paced: 0 }
    }

    fn now(&self) -> u64 {
        self.ctx.port.borrow().now
    }

    /// `None`: nobody has the terminal any more.
    fn call<T>(&self, f: impl FnOnce(&mut Call) -> T) -> Option<T> {
        self.ctx.port.borrow_mut().call.as_mut().map(f)
    }

    /// Whether the call is made, also for the ears.
    fn is_through(&mut self) -> bool {
        let Some(sound) = &mut self.sound else { return true };
        let was_heard = sound.is_heard();
        if !sound.is_over() {
            return false;
        }
        if was_heard {
            say(&self.ctx, format!("CONNECT {}", self.target.sounds()));
        }
        (self.sound, self.changed) = (None, true);
        true
    }

    fn draw(&mut self, open: bool) {
        if self.sound.is_some() {
            return;
        }
        (self.changed, self.drawn) = (false, self.now());
        let words = if self.note.is_empty() { format!("{}  F9: files, hang up", self.target.name) } else { self.note.clone() };
        self.ctx.out(Out::Cells(Arc::new(cells(&self.terminal, words, open))));
    }

    fn draw_now_and_then(&mut self) {
        if self.changed && self.now() >= self.drawn + FRAME {
            self.draw(true);
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        match &self.telnet {
            Some(t) => self.out.extend(t.send(bytes)),
            None => self.out.extend(bytes),
        }
    }

    /// Sends what is to be sent; what has come, without what belongs to telnet, and whether it is over.
    async fn turn(&mut self) -> Res<(Vec<u8>, bool)> {
        if let Some(t) = &mut self.telnet {
            let answers = t.answers();
            if self.out.len() < MOST_OUT {
                self.out.extend(answers);
            }
        }
        let some = self.out.iter().take(PIECE).copied().collect();
        let is_full = self.late.len() > MOST_LATE;
        let (sent, news, stage) = self.wire.turn_with(some, if is_full { 0 } else { net::SOME }).await;
        self.out.drain(..sent);
        let nothing = news.is_empty() && !is_full;
        let mut came = Vec::new();
        for news in news {
            if let News::Bytes(bytes, _) = news {
                came.extend(match &mut self.telnet {
                    Some(t) => t.feed(&bytes),
                    None => bytes,
                });
            }
        }
        match stage {
            Stage::Failed(why) if nothing => Err(format!("{}: {why}", self.target.name)),
            stage => Ok((came, nothing && matches!(stage, Stage::Ended(_)))),
        }
    }

    /// What of it has come through a line that is as slow as somebody wants it.
    fn slowly(&mut self, came: Vec<u8>) -> Vec<u8> {
        let Some(speed) = self.target.speed else { return came };
        let now = self.now();
        if self.late.is_empty() {
            self.paced = self.paced.max(now);
        }
        self.late.extend(came);
        let byte = 10 * SECOND / u64::from(speed);
        let through = (now.saturating_sub(self.paced) / byte).min(self.late.len() as u64);
        self.paced += through * byte;
        self.late.drain(..through as usize).collect()
    }

    /// Onto the screen; the other side may also begin to send a file in there.
    async fn came(&mut self, bytes: &[u8]) -> Res<()> {
        let mut rest = bytes;
        while !rest.is_empty() {
            // A few letters can move the whole screen: much of that at once would keep everybody else waiting.
            let some = &rest[..rest.len().min(PIECE)];
            let heard = self.ear.hear(some);
            let (mine, more) = rest.split_at(heard.map_or(some.len(), |h| h.0));
            self.terminal.feed(mine);
            self.changed = true;
            let answers = self.terminal.answers();
            if self.out.len() < MOST_OUT {
                self.send(&answers);
            }
            rest = more;
            if let Some((_, zmodem)) = heard {
                // A file comes as fast as it can.
                let rest = &[rest, &Vec::from(core::mem::take(&mut self.late))].concat()[..];
                let left = match zmodem {
                    Zmodem::Sends => self.receive(Protocol::Zmodem, None, rest).await?,
                    // Its first words are of no use: it says them again.
                    Zmodem::Waits => {
                        self.offer(Protocol::Zmodem).await?;
                        Vec::new()
                    }
                };
                self.terminal.feed(&left);
                break;
            }
            if !rest.is_empty() {
                pause().await;
            }
        }
        Ok(())
    }

    async fn run(mut self) -> Res<()> {
        self.ctx.port.borrow_mut().call = Some(Call { is_paced: self.target.speed.is_some(), ..Call::default() });
        if self.is_through() {
            self.draw(true);
        } else {
            self.ctx.status("Somebody is there. Any key ends the sounds of the modems.".into());
        }
        let done = self.talk().await;
        self.draw(false);
        self.ctx.port.borrow_mut().call = None;
        done.map(|words| say(&self.ctx, words))
    }

    /// Somebody may have come in with a smaller terminal, or made theirs larger.
    async fn fit(&mut self) {
        let size = self.target.fitting(&self.ctx);
        let s = self.terminal.screen();
        if (s.columns(), s.rows()) == (size.0.into(), size.1.into()) {
            return;
        }
        self.terminal.resize(size.0.into(), size.1.into());
        self.changed = true;
        match &mut self.telnet {
            Some(t) => t.resize(size),
            None => self.wire.resize(size).await,
        }
    }

    async fn talk(&mut self) -> Res<&'static str> {
        loop {
            self.fit().await;
            while let Some(did) = self.call(|c| c.did.pop_front()).flatten() {
                let (key, held) = match did {
                    Did::Key(key, held) => (key, held),
                    Did::Mouse(mouse) => {
                        let bytes = self.terminal.mouse(mouse);
                        self.send(&bytes);
                        continue;
                    }
                };
                if !self.note.is_empty() {
                    (self.note, self.changed) = (String::new(), true);
                }
                let bytes = self.terminal.key(key, held);
                if self.target.echo || self.telnet.as_ref().is_some_and(|t| t.speaks() && !t.echoes()) {
                    self.terminal.feed(if bytes == b"\r" { b"\r\n" } else { &bytes });
                    self.changed = true;
                }
                self.send(&bytes);
            }
            if self.call(|c| c.hangs_up) != Some(false) {
                // What was typed before it still goes.
                self.turn().await?;
                return Ok("hung up");
            }
            if self.call(|c| core::mem::take(&mut c.menu)) == Some(true) {
                self.draw(false);
                match self.ctx.ask(format!("{}:", self.target.name), MENU).await {
                    0 => return Ok("hung up"),
                    1 => self.files().await?,
                    _ => (),
                }
                self.changed = true;
            }
            let (came, over) = self.turn().await?;
            let came = self.slowly(came);
            self.came(&came).await?;
            if self.is_through() && over && self.late.is_empty() {
                return Ok("The other side has hung up.");
            }
            let wants = self.terminal.wants_mouse();
            self.call(|c| c.wants_mouse = wants);
            self.draw_now_and_then();
        }
    }

    async fn files(&mut self) -> Res<()> {
        let sends = match self.ctx.ask("Files:".into(), FILES).await {
            0 => false,
            1 => true,
            _ => return Ok(()),
        };
        let mut hows = HOWS;
        if self.target.kind == Kind::Petscii {
            hows.rotate_right(1);
        }
        let names: Vec<&str> = hows.iter().map(|h| h.0).chain(["Go on"]).collect();
        let Some((_, how)) = hows.get(self.ctx.ask("How? The other side has to use the same.".into(), &names).await).copied() else { return Ok(()) };
        if sends {
            return self.offer(how).await;
        }
        let name = match how {
            Protocol::Zmodem | Protocol::Ymodem => None,
            // These don't tell it.
            _ => match self.typed("Under which name?").await {
                Some(name) => Some(name),
                None => return Ok(()),
            },
        };
        let left = self.receive(how, name, &[]).await?;
        self.terminal.feed(&left);
        Ok(())
    }

    async fn typed(&self, question: &str) -> Option<String> {
        say(&self.ctx, format!("{question} (An empty line: none.)"));
        Some(self.ctx.ask_line().await.trim().into()).filter(|n: &String| !n.is_empty())
    }

    /// Asks for a file and sends it.
    async fn offer(&mut self, how: Protocol) -> Res<()> {
        self.draw(false);
        let mut found = None;
        while found.is_none() {
            let Some(typed) = self.typed("Which file is to be sent?").await else { break };
            match self.ctx.find(&self.ctx.whole(&typed)).await {
                Ok(f) if f.is_folder() => say(&self.ctx, format!("{typed} is a folder")),
                Ok(f) => found = Some(f),
                Err(why) => say(&self.ctx, why),
            }
        }
        let Some(file) = found else {
            if how == Protocol::Zmodem {
                // It may be waiting already.
                self.out.extend([0x18; 8]);
            }
            return Ok(());
        };
        let kind = if path::fits("*.seq", &file.entry.name) { SEQUENTIAL } else { PROGRAM };
        let told = transfer::File { name: file.entry.name.clone().into_bytes(), size: Some(file.entry.size), kind: Some(kind) };
        let transfer = Transfer::send(how, vec![told], self.now() / 1000);
        let left = self.carry(transfer, Some(&file.path), Some(file.entry.name.clone()), &[]).await?;
        self.terminal.feed(&left);
        Ok(())
    }

    async fn receive(&mut self, how: Protocol, name: Option<String>, begun: &[u8]) -> Res<Vec<u8>> {
        let transfer = Transfer::receive(how, self.now() / 1000);
        self.carry(transfer, None, name, begun).await
    }

    /// Until all files are there. What came after them, for the terminal. Only if the line breaks the call fails with it.
    async fn carry(&mut self, mut transfer: Transfer, from: Option<&str>, name: Option<String>, begun: &[u8]) -> Res<Vec<u8>> {
        if let Some(t) = &mut self.telnet {
            t.binary();
        }
        self.call(|c| c.did.clear());
        let mut files = Files { ctx: self.ctx.clone(), name, writer: None, waiting: Vec::new(), shown: String::new(), size: None, at: 0, done: Vec::new() };
        let mut left = transfer.feed(begun, self.now() / 1000);
        let mut rest = begun[left..].to_vec();
        let result = loop {
            match self.step(&mut transfer, &mut files, from).await {
                Ok(None) => (),
                Ok(Some(words)) => {
                    self.out_of(&mut transfer);
                    break Ok(words);
                }
                Err(why) => {
                    transfer.cancel();
                    self.out_of(&mut transfer);
                    break Err(why);
                }
            }
            self.out_of(&mut transfer);
            let gives_up = |c: &mut Call| {
                let stop = |did: &Did| matches!(did, Did::Key(Key::Escape, _) | Did::Key(Key::Char('c'), Held { ctrl: true, .. }));
                core::mem::take(&mut c.menu) || c.hangs_up || c.did.drain(..).any(|k| stop(&k))
            };
            if self.call(gives_up) != Some(false) {
                transfer.cancel();
                self.out_of(&mut transfer);
                break Err("stopped".into());
            }
            let (came, over) = match self.turn().await {
                Ok(done) => done,
                Err(why) => {
                    files.give_up().await;
                    return Err(why);
                }
            };
            if over {
                files.give_up().await;
                break Err("the other side has hung up".into());
            }
            if came.is_empty() {
                transfer.turn(self.now() / 1000);
            } else {
                left = transfer.feed(&came, self.now() / 1000);
                rest.extend(&came[left..]);
            }
            let note = files.words(from.is_some());
            if note != self.note {
                (self.note, self.changed) = (note, true);
            }
            self.draw_now_and_then();
        };
        files.give_up().await;
        if let Some(t) = &mut self.telnet {
            t.text();
        }
        self.note = match result {
            Ok(words) => words,
            Err(why) => format!("Not done: {why}. F9: files, hang up"),
        };
        self.changed = true;
        Ok(rest)
    }

    fn out_of(&mut self, transfer: &mut Transfer) {
        // Not more than fits: it is asked again when all of it is out.
        if self.out.is_empty() || transfer.is_over() {
            let bytes = transfer.out();
            self.send(&bytes);
        }
    }

    /// What the transfer wants done. At its end the words for it.
    async fn step(&self, transfer: &mut Transfer, files: &mut Files, from: Option<&str>) -> Res<Option<String>> {
        while let Some(news) = transfer.news() {
            match news {
                transfer::News::File(file) => {
                    files.begin(file).await?;
                    transfer.take(0, self.now() / 1000);
                }
                transfer::News::Data(data) => files.data(data).await?,
                transfer::News::End => files.end().await?,
                transfer::News::Want { at, size, .. } => {
                    let bytes = self.ctx.read(from.unwrap_or_default(), at, size).await?;
                    files.at = at + bytes.len() as u64;
                    transfer.give(at, &bytes, self.now() / 1000);
                }
                transfer::News::Sent(_) => files.done.push(files.name.clone().unwrap_or_default()),
                transfer::News::Skipped(_) => return Err("the other side doesn't want it".into()),
                transfer::News::Done => {
                    let what = match &files.done[..] {
                        [] => "Nothing came".into(),
                        [one] => format!("{one} is {}", if from.is_some() { "there" } else { "here" }),
                        all => format!("{} files are here", all.len()),
                    };
                    return Ok(Some(format!("{what}. F9: files, hang up")));
                }
                transfer::News::Failed(why) => {
                    return Err(match why {
                        Why::Cancelled => "the other side gave up",
                        Why::Silent => "the other side says nothing",
                        Why::Broken => "too many errors",
                        Why::Short => "the file has changed",
                    }
                    .into());
                }
            }
        }
        Ok(None)
    }
}

/// Those of one transfer.
struct Files {
    ctx: Ctx,
    /// If the protocol tells none.
    name: Option<String>,
    writer: Option<Writer>,
    waiting: Vec<u8>,
    shown: String,
    size: Option<u64>,
    at: u64,
    done: Vec<String>,
}

impl Files {
    async fn begin(&mut self, file: transfer::File) -> Res<()> {
        let name = self.name.clone().unwrap_or_else(|| harmless(&file.name));
        let wanted = self.ctx.whole(&name);
        let mut path = wanted.clone();
        // Nothing that is there is ever replaced.
        let mut n = 1;
        while self.ctx.look(&path).await?.is_some() {
            n += 1;
            let name = path::name(&wanted);
            let (stem, end) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
            path = path::join(path::parent(&wanted), &format!("{stem} {n}{end}"));
        }
        (self.shown, self.size, self.at) = (path::name(&path).into(), file.size, 0);
        self.writer = Some(Writer::on(&self.ctx, &path, false).await);
        Ok(())
    }

    async fn write(&mut self) -> Res<()> {
        let data = core::mem::take(&mut self.waiting);
        match &mut self.writer {
            Some(w) if !data.is_empty() => w.write(data).await.map_err(|f| format!("{}: {f}", self.shown)),
            _ => Ok(()),
        }
    }

    async fn data(&mut self, data: Vec<u8>) -> Res<()> {
        self.at += data.len() as u64;
        self.waiting.extend(data);
        if self.waiting.len() >= BLOCK { self.write().await } else { Ok(()) }
    }

    async fn end(&mut self) -> Res<()> {
        self.write().await?;
        if let Some(mut w) = self.writer.take() {
            w.finish().await.map_err(|f| format!("{}: {f}", self.shown))?;
            self.done.push(self.shown.clone());
        }
        Ok(())
    }

    async fn give_up(&mut self) {
        if let Some(mut w) = self.writer.take() {
            w.give_up().await;
        }
    }

    fn words(&self, sends: bool) -> String {
        let name = if sends { self.name.as_deref().unwrap_or_default() } else { &self.shown };
        let kb = self.at >> 10;
        let far = match self.size.filter(|s| *s > 0) {
            Some(size) => format!("{} %", (self.at.min(size) * 100) / size),
            None => format!("{kb} KB"),
        };
        match (name, sends) {
            ("", _) => "Waiting for a file. Esc stops it".into(),
            (name, true) => format!("Sending {name}, {kb} KB. Esc stops it"),
            (name, false) => format!("Receiving {name}, {far}. Esc stops it"),
        }
    }
}

/// Only the last part of a name from the other side, without what the card can't have.
fn harmless(name: &[u8]) -> String {
    let all = text::decode(name);
    let last = all.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c)).take(100).collect();
    // A name of dots is a folder, one that begins with some is hidden.
    let clean = clean.trim().trim_start_matches('.').trim_end_matches(['.', ' ']);
    if clean.is_empty() { "file".into() } else { clean.into() }
}

#[test]
fn harmless_names() {
    let all = ["a.d64", "../../autorun", "C:\\GAMES\\X.PRG", "..", "", "a?b*.txt\r", ".profile", "  x. "].map(|n| harmless(n.as_bytes()));
    assert_eq!(all, ["a.d64", "autorun", "X.PRG", "file", "file", "ab.txt", "profile", "x"]);
}
