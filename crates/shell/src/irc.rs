//! `irc`: one server, its channels and the people there, on the whole screen. The line stays while a game is in front.

use crate::{
    board::{BLUE, BRIGHT, Board, CYAN, DIM, GREEN, GROUND, Hand, NORMAL, PINK, Row, SHADE, Typed, View, WHITE, YELLOW, is_escape},
    cable::Cable,
    commands::none,
    links::{self, MOST_LINKS},
    net::SECOND,
    notes::{self, Settings},
    parse::Word,
    streams::Input,
    table::{Flags, how_to},
    text,
    work::{Ctx, Res, idle},
};
use alloc::{collections::{BTreeMap, VecDeque}, format, string::{String, ToString}, vec, vec::Vec};
use luneo_beam_classic::{irc::{Incoming, Message, PORT, SECURE, command, ctcp, folded, is_channel, is_nick, is_target, names, pieces, plain, same, spans}, text::clean};
use luneo_beam_home::places;
use luneo_beam_tty::Key;

const SETTINGS: &str = places::IRC;
const NEW: &str = "# For irc. server: name [port] [tls]; nick: who you are there; join: channels to go to at once\n";
const PORTS: (u16, u16) = (PORT, SECURE);
/// Lines of a window, windows, people of a channel and lines typed before that are kept.
const MOST_LINES: usize = 500;
const MOST_WINDOWS: usize = 30;
const MOST_PEOPLE: usize = 3000;
const MOST_BEFORE: usize = 50;
/// In a channel with more people nobody wants to read who comes and goes.
const CROWD: usize = 40;
/// So often the server is asked whether it is still there: nobody may have a word to say for hours.
const ASK_US: u64 = 40 * SECOND;
/// Messages that one turn takes: the rest has time until the next.
const AT_ONCE: usize = 8;
const HELP: &[&str] = &[
    "/join channel, /part [channel]", "/msg nick words: only for this one", "/me does something", "/nick name", "/topic [words], /names", "/close this window, Ctrl+N the next", "/open: a link that somebody has written, Ctrl+O", "/quit [words]",
];

/// Whatever ends the command: the next one sleeps again behind a game.
struct Awake(Ctx);

impl Drop for Awake {
    fn drop(&mut self) {
        self.0.port.borrow_mut().awake = false;
    }
}

type Spans = Vec<(u8, String)>;

#[derive(Default)]
struct Window {
    /// A channel, somebody's nick, or nothing: what the server says.
    name: String,
    topic: String,
    lines: VecDeque<Spans>,
    view: View,
    /// By the one way to write them that counts.
    people: BTreeMap<String, String>,
    /// The names of who is there come in several lines: the first of them begins anew.
    names_end: bool,
    news: bool,
    called: bool,
    is_in: bool,
}

/// Broken between words, and what goes on is a little further in.
fn rows(line: &Spans, width: usize) -> Vec<Row> {
    let letters: Vec<(u8, char)> = line.iter().flat_map(|(ink, text)| text.chars().map(|c| (*ink, c))).collect();
    let (mut all, mut from, mut front) = (Vec::new(), 0, 0);
    loop {
        let room = width.saturating_sub(front).max(1);
        let rest = &letters[from..];
        let end = if rest.len() <= room {
            rest.len()
        } else {
            rest[..=room].iter().rposition(|l| l.1 == ' ').filter(|e| *e > room / 3).unwrap_or(room)
        };
        let mut spans: Spans = vec![(NORMAL, " ".repeat(front))];
        for (ink, c) in &rest[..end] {
            match spans.last_mut().filter(|s| s.0 == *ink) {
                Some(last) => last.1.push(*c),
                None => spans.push((*ink, (*c).into())),
            }
        }
        all.push(Row { spans, pick: None });
        from += end + usize::from(rest.get(end).is_some_and(|l| l.1 == ' '));
        front = 2;
        if from >= letters.len() {
            return all;
        }
    }
}

impl Window {
    fn add(&mut self, line: Spans, width: usize) {
        let at_end = self.view.is_at_end();
        self.view.rows.extend(rows(&line, width));
        self.lines.push_back(line);
        if self.lines.len() > MOST_LINES {
            self.lines.drain(..MOST_LINES / 5);
            self.fit(width);
        }
        if at_end {
            self.view.end();
        }
    }

    fn fit(&mut self, width: usize) {
        self.view.rows = self.lines.iter().flat_map(|l| rows(l, width)).collect();
    }

    fn enter(&mut self, nick: &str) {
        if self.people.len() < MOST_PEOPLE && is_target(nick) {
            self.people.insert(folded(nick), nick.into());
        }
    }

    /// Whether this one was there.
    fn leave(&mut self, nick: &str) -> bool {
        self.people.remove(&folded(nick)).is_some()
    }
}

/// Always the same one for a nick.
fn ink_of(nick: &str) -> u8 {
    let sum = nick.bytes().fold(0u32, |n, b| n.wrapping_mul(31).wrapping_add(b.to_ascii_lowercase().into()));
    [CYAN, GREEN, YELLOW, BLUE, PINK][sum as usize % 5]
}

/// The colours of a text, in ours. On a dark ground black would be none.
fn painted(words: &str, usual: u8) -> Spans {
    const INKS: [u8; 16] = [WHITE, DIM, BLUE, GREEN, PINK, PINK, PINK, NORMAL, YELLOW, GREEN, CYAN, CYAN, BLUE, PINK, DIM, BRIGHT];
    let ink = |s: &luneo_beam_classic::irc::Span| s.color.map_or(if s.bold { BRIGHT } else { usual }, |c| INKS[usize::from(c) % 16]);
    spans(words).into_iter().map(|s| (ink(&s), s.text)).collect()
}

struct App {
    ctx: Ctx,
    board: Board,
    set: Settings,
    nick: String,
    cable: Option<Cable>,
    from: Incoming,
    /// The server has said hello.
    known: bool,
    /// Channels to go to as soon as it has.
    wanted: Vec<String>,
    windows: Vec<Window>,
    at: usize,
    line: Typed,
    before: VecDeque<String>,
    /// Which one of them is shown, from the end.
    back: usize,
    /// Columns of the names on the screen.
    tabs: Vec<(usize, usize, usize)>,
    asked: u64,
    changed: bool,
    over: bool,
}

impl App {
    fn time(&self, now: (u64, luneo_beam_home::Zone)) -> String {
        text::clock(now.1.local(now.0))
    }

    /// The window of this name; one is made if there is room, else it is what the server says.
    fn window(&mut self, name: &str) -> usize {
        let name = clean(name);
        if let Some(at) = self.windows.iter().position(|w| same(&w.name, &name)) {
            return at;
        }
        if self.windows.len() >= MOST_WINDOWS || !is_target(&name) {
            return 0;
        }
        self.windows.push(Window { name, ..Window::default() });
        self.windows.len() - 1
    }

    async fn put(&mut self, at: usize, line: Spans) {
        let now = self.ctx.now(|w| (w.now(), w.zone())).await;
        let mut all = vec![(DIM, format!("{} ", self.time(now)))];
        all.extend(line);
        let width = self.board.columns;
        if let Some(window) = self.windows.get_mut(at) {
            window.add(all, width);
            window.news |= at != self.at;
        }
        self.changed = true;
    }

    /// Something that nobody said.
    async fn tell(&mut self, at: usize, words: &str) {
        self.put(at, vec![(DIM, "- ".into()), (NORMAL, clean(words.strip_prefix("- ").unwrap_or(words)))]).await;
    }

    async fn said(&mut self, at: usize, nick: &str, words: &str, does: bool) {
        let own = same(nick, &self.nick);
        let called = !own && names(&plain(words), &self.nick);
        let mut line = if does { vec![(DIM, "* ".into()), (ink_of(nick), format!("{nick} "))] } else { vec![(if own { WHITE } else { ink_of(nick) }, nick.into()), (DIM, ": ".into())] };
        line.extend(painted(words, if called { YELLOW } else if own { BRIGHT } else { NORMAL }));
        self.put(at, line).await;
        if at != self.at && let Some(w) = self.windows.get_mut(at) {
            w.called |= called || !is_channel(&w.name);
        }
    }

    fn send(&mut self, words: &str) -> Res<()> {
        let line = command(words).ok_or("that is too long")?;
        let cable = self.cable.as_mut().ok_or("nobody is there. Enter calls again")?;
        cable.send(&line);
        self.asked = self.ctx.port.borrow().now;
        Ok(())
    }

    async fn call(&mut self) {
        self.known = false;
        self.from = Incoming::default();
        let words = format!("calling {}   Esc stops", self.set.host);
        self.tell(0, &format!("calling {}", self.set.line())).await;
        self.draw();
        self.board.note(&words);
        self.board.show();
        let (ctx, set) = (self.ctx.clone(), self.set.clone());
        match self.board.until(Cable::open(&ctx, &set.host, set.port(PORTS), set.secure)).await {
            Some(Ok(cable)) => {
                self.cable = Some(cable);
                let nick = self.nick.clone();
                // Only the nick: nothing else is anybody's business.
                let done = self.send(&format!("NICK {nick}")).and_then(|()| self.send(&format!("USER {nick} 0 * :{nick}")));
                if let Err(why) = done {
                    self.tell(0, &why).await;
                }
            }
            Some(Err(why)) => self.lost(&why).await,
            None => self.lost("stopped").await,
        }
    }

    async fn lost(&mut self, why: &str) {
        self.cable = None;
        self.known = false;
        self.wanted = self.windows.iter().filter(|w| w.is_in).map(|w| w.name.clone()).chain(core::mem::take(&mut self.wanted)).collect();
        for w in &mut self.windows {
            w.is_in = false;
            w.people.clear();
        }
        self.tell(0, why).await;
        self.tell(0, "The line is gone. Enter calls again, /quit leaves.").await;
        if self.at != 0 {
            self.tell(self.at, &format!("{why}. Enter calls again.")).await;
        }
    }

    /// What the server says. Every name and text in it is from strangers.
    async fn hear(&mut self, m: Message) -> Res<()> {
        let own = same(&m.from, &self.nick);
        match m.command.as_str() {
            "PING" => self.send(&format!("PONG :{}", clean(m.text())))?,
            "PONG" | "CAP" | "AUTHENTICATE" => (),
            "001" => {
                // It may have made it shorter.
                if is_nick(m.word(0)) {
                    self.nick = m.word(0).into();
                }
                self.known = true;
                self.tell(0, m.text()).await;
                for name in core::mem::take(&mut self.wanted) {
                    self.send(&format!("JOIN {name}"))?;
                }
            }
            "433" | "436" if !self.known => {
                let next = format!("{}_", self.nick);
                self.tell(0, &format!("{} is somebody else there: {next}", self.nick)).await;
                if next.len() > 20 {
                    return Err("every nick is somebody else's".into());
                }
                self.nick = next;
                self.send(&format!("NICK {}", self.nick))?;
            }
            "JOIN" if own => {
                let at = self.window(m.word(0));
                if let Some(w) = self.windows.get_mut(at).filter(|_| at > 0) {
                    (w.is_in, w.names_end) = (true, true);
                    self.at = at;
                }
                self.changed = true;
            }
            "JOIN" | "PART" => {
                let at = self.window_of(m.word(0));
                let Some(w) = self.windows.get_mut(at).filter(|_| at > 0) else { return Ok(()) };
                let comes = m.command == "JOIN";
                if comes { w.enter(&m.from) } else { _ = w.leave(&m.from) }
                if own {
                    w.is_in = false;
                    w.people.clear();
                }
                if own || w.people.len() <= CROWD {
                    self.tell(at, &format!("{} {}", m.from, if comes { "comes in" } else { "leaves" })).await;
                }
            }
            "QUIT" => {
                for at in 1..self.windows.len() {
                    let few = self.windows[at].people.len() <= CROWD;
                    if self.windows[at].leave(&m.from) && few {
                        self.tell(at, &format!("{} is gone: {}", m.from, plain(m.text()))).await;
                    }
                }
            }
            "KICK" => {
                let (at, who) = (self.window_of(m.word(0)), clean(m.word(1)));
                if let Some(w) = self.windows.get_mut(at).filter(|_| at > 0) {
                    w.leave(&who);
                    w.is_in &= !same(&who, &self.nick);
                    self.tell(at, &format!("{} has thrown {who} out: {}", m.from, plain(m.text()))).await;
                }
            }
            "NICK" => {
                let new = clean(m.word(0));
                if own && is_target(&new) {
                    self.nick.clone_from(&new);
                    self.tell(self.at, &format!("you are {new} now")).await;
                }
                for at in 1..self.windows.len() {
                    if self.windows[at].leave(&m.from) {
                        self.windows[at].enter(&new);
                        if !own && self.windows[at].people.len() <= CROWD {
                            self.tell(at, &format!("{} is {new} now", m.from)).await;
                        }
                    }
                }
            }
            "TOPIC" | "332" => {
                let at = self.window_of(m.word(usize::from(m.command == "332")));
                if let Some(w) = self.windows.get_mut(at).filter(|_| at > 0) {
                    w.topic = plain(m.text());
                    let topic = format!("topic: {}", w.topic);
                    self.tell(at, &topic).await;
                }
            }
            "353" => {
                let at = self.window_of(m.word(2));
                if let Some(w) = self.windows.get_mut(at).filter(|_| at > 0) {
                    if core::mem::take(&mut w.names_end) {
                        w.people.clear();
                    }
                    m.text().split(' ').for_each(|n| w.enter(&clean(n.trim_start_matches(['@', '+', '%', '&', '~']))));
                }
            }
            "366" => {
                let at = self.window_of(m.word(1));
                if let Some(w) = self.windows.get_mut(at).filter(|_| at > 0) {
                    w.names_end = true;
                    let words = format!("{} here", w.people.len());
                    self.tell(at, &words).await;
                }
            }
            "PRIVMSG" | "NOTICE" => self.message(&m).await,
            "INVITE" => self.tell(self.at, &format!("{} asks you to come to {}", m.from, clean(m.text()))).await,
            "ERROR" => self.tell(0, m.text()).await,
            // Who may do what there.
            "MODE" => (),
            number if number.starts_with(|c: char| c.is_ascii_digit()) => {
                let words = plain(&m.words.get(1..).unwrap_or_default().join(" "));
                let is_no = number.starts_with(['4', '5']);
                self.tell(if is_no { self.at } else { 0 }, &words).await;
            }
            _ => (),
        }
        Ok(())
    }

    /// The window of a name that is there; else 0.
    fn window_of(&self, name: &str) -> usize {
        self.windows.iter().position(|w| !w.name.is_empty() && same(&w.name, name)).unwrap_or(0)
    }

    async fn message(&mut self, m: &Message) {
        let to = m.word(0);
        let from = if m.from.is_empty() { "server" } else { &m.from }.to_string();
        let quiet = m.command == "NOTICE";
        let at = match () {
            _ if is_channel(to) => self.window_of(to),
            // The server itself, and those who only note something.
            _ if quiet || from.contains('.') => match self.window_of(&from) {
                0 if from.contains('.') => 0,
                0 => self.at,
                at => at,
            },
            _ => self.window(&from),
        };
        match ctcp(m.text()) {
            Some((name, words)) if name == "ACTION" => self.said(at, &from, words, true).await,
            // Others want to know which program this is, or how late it is here. That stays here.
            Some(_) => (),
            None if quiet => {
                let mut line = vec![(DIM, format!("-{from}- "))];
                line.extend(painted(m.text(), NORMAL));
                self.put(at, line).await;
            }
            None => self.said(at, &from, m.text(), false).await,
        }
    }

    async fn say(&mut self, to: String, words: &str, does: bool) -> Res<()> {
        let at = if is_channel(&to) { self.window_of(&to) } else { self.window(&to) };
        for piece in pieces(&to, words) {
            let what = if does { format!("\x01ACTION {piece}\x01") } else { piece.clone() };
            self.send_said(&to, &what)?;
            // Whoever proves there who they are doesn't want the word on a TV set.
            let hides = to.to_ascii_lowercase().ends_with("serv");
            let nick = self.nick.clone();
            self.said(at, &nick, if hides { "****" } else { &piece }, does).await;
        }
        Ok(())
    }

    fn send_said(&mut self, to: &str, what: &str) -> Res<()> {
        if !self.known {
            return Err("the server hasn't said hello yet".into());
        }
        self.send(&format!("PRIVMSG {to} :{what}"))
    }

    fn go(&mut self, at: usize) {
        self.at = at.min(self.windows.len() - 1);
        self.changed = true;
    }

    /// A line that somebody typed.
    async fn typed(&mut self, line: &str) -> Res<()> {
        let here = self.windows[self.at].name.clone();
        let Some(rest) = line.strip_prefix('/').filter(|r| !r.starts_with('/')) else {
            // //x is said as /x
            let words = line.strip_prefix('/').unwrap_or(line);
            if here.is_empty() {
                return Err("nobody hears you here: /join a channel first".into());
            }
            return self.say(here, words, false).await;
        };
        let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let rest = rest.trim();
        let channel = |typed: &str| {
            let name = if is_channel(typed) { typed.to_string() } else { format!("#{typed}") };
            if is_channel(&name) { Ok(name) } else { Err(format!("{typed}: no channel is called like this")) }
        };
        match name.to_ascii_lowercase().as_str() {
            "join" | "j" => {
                for name in rest.split([' ', ',']).filter(|n| !n.is_empty()) {
                    let name = channel(name)?;
                    if self.known { self.send(&format!("JOIN {name}"))? } else { self.wanted.push(name) }
                }
            }
            "part" | "close" => {
                let name = if rest.is_empty() { here } else { channel(rest)? };
                let at = self.window_of(&name);
                if at == 0 {
                    return Err("this window stays: /quit leaves".into());
                }
                if self.windows[at].is_in {
                    self.send(&format!("PART {name}"))?;
                }
                self.windows.remove(at);
                self.go(at - 1);
            }
            "msg" | "query" => {
                let (to, words) = rest.split_once(' ').unwrap_or((rest, ""));
                if !is_target(to) {
                    return Err("/msg nick words".into());
                }
                if !words.is_empty() {
                    self.say(to.into(), words, false).await?;
                }
                let at = self.window(to);
                self.go(at);
            }
            "me" if !here.is_empty() && !rest.is_empty() => self.say(here, rest, true).await?,
            "nick" => {
                if !is_nick(rest) {
                    return Err(format!("{rest}: a nick has letters, digits and _ - only"));
                }
                if self.known { self.send(&format!("NICK {rest}"))? } else { self.nick = rest.into() }
            }
            "topic" if is_channel(&here) => self.send(&if rest.is_empty() { format!("TOPIC {here}") } else { format!("TOPIC {here} :{rest}") })?,
            "names" | "who" => {
                let people = &self.windows[self.at].people;
                let more = people.len().saturating_sub(200);
                let people: Vec<&str> = people.values().take(200).map(String::as_str).collect();
                let words = format!("{}{}", people.join(" "), if more > 0 { format!(" and {more} more") } else { String::new() });
                self.tell(self.at, if words.is_empty() { "nobody" } else { &words }).await;
            }
            "open" => self.links().await?,
            "quit" | "exit" | "bye" => {
                // It may be gone already.
                let _ = self.send(&if rest.is_empty() { "QUIT".into() } else { format!("QUIT :{rest}") });
                self.over = true;
            }
            "help" => {
                for row in HELP {
                    self.tell(self.at, row).await;
                }
            }
            other => return Err(format!("/{other}: /help shows what there is")),
        }
        Ok(())
    }

    fn complete(&mut self) {
        let text = self.line.text();
        let word = text.rsplit(' ').next().unwrap_or_default();
        let Some(w) = self.windows.get(self.at).filter(|_| !word.is_empty()) else { return };
        let front = folded(word);
        let found = w.people.range(front.clone()..).take_while(|p| p.0.starts_with(&front)).map(|p| p.1).find(|p| !same(p, &self.nick));
        if let Some(nick) = found {
            let front = &text[..text.len() - word.len()];
            self.line = Typed::new(&format!("{front}{nick}{}", if front.is_empty() { ": " } else { " " }));
        }
    }

    fn older(&mut self, by: isize) {
        self.back = self.back.saturating_add_signed(by).min(self.before.len());
        self.line = Typed::new(self.back.checked_sub(1).and_then(|b| self.before.iter().rev().nth(b)).map_or("", |l| l));
    }

    async fn enter(&mut self) -> Res<()> {
        let line = core::mem::take(&mut self.line).text();
        self.back = 0;
        if line.trim().is_empty() {
            if self.cable.is_none() {
                self.call().await;
            }
            return Ok(());
        }
        // A password for one of the services isn't shown again.
        if !line.to_ascii_lowercase().contains("serv ") {
            self.before.push_back(line.clone());
            if self.before.len() > MOST_BEFORE {
                self.before.pop_front();
            }
        }
        self.windows[self.at].view.end();
        self.typed(&line).await
    }

    /// Those that people have written in this window.
    async fn links(&mut self) -> Res<()> {
        let lines: Vec<String> = self.windows[self.at].lines.iter().map(|l| l.iter().map(|s| s.1.as_str()).collect()).collect();
        links::pick(&self.ctx, &mut self.board, links::all_in(lines.iter().map(String::as_str), MOST_LINKS)).await
    }

    async fn more(&mut self) -> Res<()> {
        let in_channel = is_channel(&self.windows[self.at].name);
        let mut all = vec!["Go on", "Next window", "Join a channel...", "Open a link..."];
        if in_channel {
            all.extend(["Who is here", "Leave this channel"]);
        } else if self.at > 0 {
            all.push("Close this window");
        }
        if self.cable.is_none() {
            all.push("Call again");
        }
        all.push(if self.board.columns < 60 { "Small letters" } else { "Large letters" });
        all.push("Hang up");
        let Some(chosen) = self.board.choose("IRC", "", &all).await else { return Ok(()) };
        match all[chosen] {
            "Next window" => self.go((self.at + 1) % self.windows.len()),
            "Join a channel..." => {
                if let Some(name) = self.board.ask("Channel:", "", false).await {
                    return self.typed(&format!("/join {name}")).await;
                }
            }
            "Open a link..." => return self.links().await,
            "Who is here" => return self.typed("/names").await,
            "Leave this channel" | "Close this window" => return self.typed("/close").await,
            "Call again" => self.call().await,
            "Hang up" => return self.typed("/quit").await,
            "Go on" => (),
            _ => self.board.turn_letters(),
        }
        Ok(())
    }

    async fn does(&mut self, hand: Hand) -> Res<()> {
        let n = self.windows.len();
        self.changed = true;
        match hand {
            Hand::Size => {
                let width = self.board.columns;
                for w in &mut self.windows {
                    w.fit(width);
                    w.view.end();
                }
            }
            Hand::Key(Key::Enter, _) => return self.enter().await,
            Hand::Key(Key::Tab, _) => self.complete(),
            Hand::Key(Key::Char('o'), held) if held.ctrl => return self.links().await,
            Hand::Key(Key::Char('n'), held) if held.ctrl => self.go((self.at + 1) % n),
            Hand::Key(Key::Char('p'), held) if held.ctrl => self.go((self.at + n - 1) % n),
            Hand::Key(Key::Right, _) if self.line.is_empty() => self.go((self.at + 1) % n),
            Hand::Key(Key::Left, _) if self.line.is_empty() => self.go((self.at + n - 1) % n),
            Hand::Key(key @ (Key::PageUp | Key::PageDown), _) => _ = self.windows[self.at].view.key(key),
            Hand::Key(Key::Up, _) => self.older(1),
            Hand::Key(Key::Down, _) => self.older(-1),
            Hand::Key(Key::F(1 | 9), _) => return self.more().await,
            hand if is_escape(hand) => return self.more().await,
            Hand::Key(key, held) => self.line.key(key, held),
            Hand::Wheel { up } => self.windows[self.at].view.wheel(up),
            Hand::At { row: 1, column, click: true } => {
                if let Some(tab) = self.tabs.iter().find(|t| (t.1..t.2).contains(&column)) {
                    self.go(tab.0);
                }
            }
            Hand::At { row, click: true, .. } if row == 0 || row == self.board.rows - 1 => return self.more().await,
            _ => (),
        }
        Ok(())
    }

    fn draw(&mut self) {
        self.changed = false;
        let board = &mut self.board;
        board.clear();
        let (rows, columns) = (board.rows, board.columns);
        // So that the window that is open is among those that fit.
        self.tabs.clear();
        let name = |w: &Window| if w.name.is_empty() { "server".into() } else { text::short(w.name.clone(), 14) };
        let widths: Vec<usize> = self.windows.iter().map(|w| name(w).chars().count() + 3).collect();
        let mut first = 0;
        while first < self.at && widths[first..=self.at].iter().sum::<usize>() > columns {
            first += 1;
        }
        let mut column = 0;
        for (i, w) in self.windows.iter().enumerate().skip(first) {
            if column + widths[i] > columns {
                break;
            }
            let (ink, paper) = match () {
                _ if i == self.at => (GROUND, NORMAL),
                _ if w.called => (YELLOW, SHADE),
                _ if w.news => (BRIGHT, SHADE),
                _ => (DIM, GROUND),
            };
            let mark = if w.called { '!' } else if w.news { '•' } else { ' ' };
            board.fill(1, column, column + widths[i], ' ', ink, paper);
            board.text(1, column, &format!("{mark}{}", name(w)), ink, paper);
            self.tabs.push((i, column, column + widths[i]));
            column += widths[i];
        }
        let w = &mut self.windows[self.at];
        (w.news, w.called) = (false, false);
        w.view.draw(board, 2, rows - 3);
        let title = match () {
            _ if w.name.is_empty() => format!("IRC  {}", self.set.host),
            _ if w.topic.is_empty() => w.name.clone(),
            _ => format!("{}  {}", w.name, w.topic),
        };
        let right = if self.cable.is_none() { "no line".into() } else if w.view.is_at_end() { if w.people.is_empty() { String::new() } else { w.people.len().to_string() } } else { w.view.part() };
        board.title(&clean(&title), &right);
        board.fill(rows - 1, 0, columns, ' ', NORMAL, SHADE);
        let at = board.short(rows - 1, 1, columns / 3, &self.nick, CYAN, SHADE) + 1;
        if self.line.is_empty() {
            board.short(rows - 1, at + 1, columns, "/join channel  /help  F1 more", DIM, SHADE);
        }
        self.line.draw(board, rows - 1, at, false);
        board.show();
    }

    async fn run(&mut self) {
        self.call().await;
        while !self.over {
            if let Some(cable) = &mut self.cable {
                match cable.turn().await {
                    Ok(came) => self.from.feed(&came),
                    Err(why) => self.lost(&why).await,
                }
            } else {
                idle().await;
            }
            for _ in 0..AT_ONCE {
                let Some(m) = self.from.message() else { break };
                if let Err(why) = self.hear(m).await {
                    self.lost(&why).await;
                    break;
                }
            }
            if self.cable.as_ref().is_some_and(|c| c.over) {
                self.lost("the server has hung up").await;
            }
            let now = self.ctx.port.borrow().now;
            if self.cable.is_some() && now > self.asked + ASK_US {
                let _ = self.send("PING :beam");
            }
            // A few at once: whoever types is faster than the picture.
            for _ in 0..AT_ONCE {
                let Some(hand) = self.board.hand() else { break };
                if let Err(why) = self.does(hand).await {
                    self.tell(self.at, &why).await;
                }
            }
            if self.changed && self.board.is_due() && !self.ctx.port.borrow().asleep {
                self.draw();
            }
        }
        // So that the others read the last words: a line that is closed forgets what it hasn't sent. But not for long.
        let end = self.ctx.port.borrow().now + SECOND;
        let mut finished = false;
        while let Some(cable) = self.cable.as_mut().filter(|c| !c.over) {
            if self.ctx.port.borrow().now > end || cable.turn().await.is_err() {
                break;
            }
            if !finished && cable.waiting() == 0 {
                cable.finish().await;
                finished = true;
            }
        }
    }
}

pub async fn irc(ctx: &Ctx, flags: Flags, words: Vec<Word>) -> Res<Input> {
    let mut set = Settings::read(PORTS, notes::load(ctx, SETTINGS).await?.unwrap_or_default());
    let mut words = words.into_iter().map(|w| w.text);
    let mut nick = flags.iter().rfind(|f| f.0 == 'n').map_or_else(|| set.get("nick").to_string(), |f| f.1.clone());
    let mut wanted: Vec<String> = set.get("join").split([' ', ',']).filter(|c| is_channel(c)).map(String::from).collect();
    let typed = words.next();
    let mut board = Board::open(ctx, "irc")?;
    let mut keep = Vec::new();
    let done = async {
        match &typed {
            Some(server) => {
                set = set.place(server, PORTS)?;
                wanted = words.map(|w| if is_channel(&w) { w } else { format!("#{w}") }).collect();
                if let Some(bad) = wanted.iter().find(|w| !is_channel(w)) {
                    return Err(format!("{bad}: no channel is called like this. {}", how_to("irc")));
                }
            }
            None if set.host.is_empty() => {
                let Some(server) = board.ask("Server for IRC:", "", false).await else { return Ok(false) };
                set = set.place(&server, PORTS)?;
                if set.port.is_none() {
                    match board.choose("IRC", "With TLS nobody on the way reads along. Its cryptography was never audited.", &["With TLS", "Without"]).await {
                        Some(n) => set.secure = n == 0,
                        None => return Ok(false),
                    }
                }
                keep.push(("server", set.line()));
            }
            None => (),
        }
        set.secure |= flags.iter().any(|f| f.0 == 't');
        if nick.is_empty() {
            let Some(name) = board.ask("Your nick there:", "", false).await else { return Ok(false) };
            nick = name;
            keep.push(("nick", nick.clone()));
        }
        if !is_nick(&nick) {
            return Err(format!("{nick}: a nick has letters, digits and _ - only"));
        }
        for (name, value) in &keep {
            let text = set.with(NEW, name, value);
            set.text = text;
        }
        if !keep.is_empty() {
            notes::save(ctx, SETTINGS, set.text.clone()).await?;
        }
        Ok(true)
    }.await;
    if !matches!(done, Ok(true)) {
        board.leave();
        return done.map(|_| none());
    }
    ctx.port.borrow_mut().awake = true;
    let _awake = Awake(ctx.clone());
    let mut app = App {
        ctx: ctx.clone(), board, set, nick, cable: None, from: Incoming::default(), known: false, wanted, windows: vec![Window::default()], at: 0, line: Typed::default(), before: VecDeque::new(), back: 0, tabs: vec![], asked: 0, changed: true, over: false,
    };
    app.run().await;
    app.board.leave();
    Ok(none())
}
