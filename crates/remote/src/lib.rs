//! SSH for the one shell: a terminal shows its transcript and gives it keys, and a single line gets its words back as text. Who may
//! come in is decided at the device (`Door`). Nothing here waits, and nothing knows of sockets: whoever has them is a `Wire`.
//!
//! By hand on a PC: `cargo run -p flyback-remote --example serve`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
extern crate alloc;

mod ask;
mod caller;
#[cfg(test)]
#[path = "../../shell/tests/common/mod.rs"]
mod common;
mod control;
mod files;
#[doc(hidden)]
pub mod keys;
mod line;
mod queue;
mod pictures;
#[doc(hidden)]
pub mod shares;
mod store;
mod terminal;
mod view;

use alloc::{format, string::{String, ToString}, vec::Vec};
use line::{Line, Wants};
use flyback_home::{Door, Known, World};
use flyback_record::{Answer, Ask};
use flyback_shell::{Key, Shell};
use store::Store;
use terminal::{Came, Decoder};
use queue::Queue;
use view::View;

pub use caller::{Caller, State};
pub use control::{Control, Inside, Stage};
pub use flyback_control::{Hands, Scene, Step};
pub use keys::print;

/// The usual one for SSH.
pub const PORT: u16 = 22;
/// Connections at once: a terminal, a command beside it, and one more that comes instead.
pub const LINES: usize = 4;
/// So long to come in.
const LATE_US: u64 = 30_000_000;
/// A PC that says nothing any more doesn't hold up a restart.
const GOODBYE_US: u64 = 150_000;
/// Least time between two pictures of the transcript.
const PICTURE_US: u64 = 25_000;
/// So long the first one waits for the answers of the terminal. Later ones count, too, but by then it is there without them.
const WAITS_US: u64 = 300_000;
const ANSWERS_US: u64 = 3_000_000;
/// So long the shell may wait for somebody's answer before a line that has to wait for that, too, is sent back.
const ASKED_US: u64 = 1_000_000;

/// A connection of the network, as it is right now.
pub trait Wire {
    /// Somebody is connected, or was and there is still something to read.
    fn is_open(&self) -> bool;
    /// Who, for people.
    fn from(&self) -> String;
    /// Waits for the next one, or doesn't.
    fn listen(&mut self, on: bool);
    /// Gives what came; `take` tells how much of it is used up.
    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize);
    /// How much of it went.
    fn send(&mut self, bytes: &[u8]) -> usize;
    /// No more will come.
    fn has_ended(&self) -> bool;
    fn close(&mut self);
}

/// The one terminal in which the shell is.
struct Terminal {
    line: usize,
    decoder: Decoder,
    view: View,
    /// Version of the transcript and size of what is shown, and when that was.
    shown: Option<(u32, (usize, usize))>,
    at: u64,
    /// When it was asked what it can do, or would have been.
    asked: Option<u64>,
}

#[derive(Default)]
pub struct Remote {
    store: Store,
    lines: [Option<Line>; LINES],
    /// Those who still have to say something, and then go.
    leaving: [bool; LINES],
    /// Since when the device is about to go off.
    goodbye: Option<u64>,
    terminal: Option<Terminal>,
    /// The connection whose line the shell runs.
    command: Option<usize>,
    /// Since when the shell waits for an answer that only a person can give.
    asked: Option<u64>,
    /// The connection that waits for a person's yes.
    asking: Option<usize>,
    files: Queue,
    /// The connection that has screen and keys: one at a time.
    control: Option<(usize, Control)>,
    inside: Inside,
    /// Closed from here, and the network isn't done with it.
    closed: [bool; LINES],
    /// Somebody did something since the last `take_used`.
    used: bool,
    /// Somebody looked at the screen since the last `take_looked`.
    looked: bool,
    pub log: Vec<String>,
}

impl Remote {
    /// The secret half of the key this device shows others.
    pub fn login(&self) -> Option<[u8; 32]> {
        self.store.login
    }

    /// Letters in a line and lines of the terminal, if there is one.
    pub fn size(&self) -> Option<(usize, usize)> {
        let t = self.terminal.as_ref()?;
        self.lines[t.line].as_ref().map(|l| l.size)
    }

    /// Whether somebody works here right now.
    pub fn is_here(&self) -> bool {
        self.control.is_some() || self.is_apart()
    }

    /// Whether somebody works here who doesn't need the screen.
    pub fn is_apart(&self) -> bool {
        self.terminal.is_some() || self.command.is_some() || self.lines.iter().flatten().any(|l| l.who().is_some() && !matches!(l.wants, Wants::Nothing | Wants::Control | Wants::Record))
    }

    /// Who sees the screen and has the keys from elsewhere.
    pub fn controls(&self) -> Option<&str> {
        if self.inside.steers() {
            return Some("Stan");
        }
        let (i, _) = self.control.as_ref()?;
        self.lines[*i].as_ref()?.who().map(|w| &w.name[..])
    }

    /// Whether somebody looks at the screen from elsewhere.
    pub fn take_looked(&mut self) -> bool {
        core::mem::take(&mut self.looked)
    }

    /// Whether somebody did something since the last time.
    pub fn take_used(&mut self) -> bool {
        core::mem::take(&mut self.used)
    }

    /// Between a connection and the network, once in every turn of the main loop.
    pub fn wire(&mut self, i: usize, wire: &mut dyn Wire, door: &Door, clock: &dyn Fn() -> u64) {
        let Some(host) = self.store.host.as_ref() else { return wire.listen(false) };
        if !wire.is_open() {
            if self.lines[i].is_some() {
                self.gone(i, "hung up");
            }
            self.closed[i] = false;
            return wire.listen(door.is_open());
        }
        if self.closed[i] {
            return;
        }
        let now = clock();
        let line = self.lines[i].get_or_insert_with(|| Line::new(wire.from(), now));
        let mut fault = None;
        wire.receive(&mut |bytes| match line.feed(bytes) {
            Ok(n) => n,
            Err(e) => {
                fault = Some(e);
                0
            }
        });
        let result = match fault {
            Some(e) => Err(e),
            None => line.turn(host, door, clock),
        };
        while !line.output().is_empty() {
            match wire.send(line.output()) {
                0 => break,
                n => line.sent(n),
            }
        }
        let late = line.who().is_none() && now > line.began + LATE_US;
        let over = matches!(result, Ok(false)) && wire.has_ended();
        let why = match result {
            Err(e) => Some(format!("{e:?}")),
            _ if late => Some("too late".to_string()),
            _ if over => Some("hung up".to_string()),
            _ => None,
        };
        if let Some(why) = why {
            self.gone(i, &why);
            wire.close();
            self.closed[i] = true;
        }
    }

    fn gone(&mut self, i: usize, why: &str) {
        if let Some(line) = self.lines[i].take() {
            // Single commands come and go: only what went wrong is worth a word.
            if !line.is_ending() {
                let name = line.who().map_or("somebody unknown", |w| &w.name);
                self.log.push(format!("ssh: {name} is gone: {why}"));
            }
        }
        self.leaving[i] = false;
        self.files.close(i);
    }

    /// Only what is on the card, in place of `poll` as long as nobody can come: the radio's devices are known without a network, too.
    pub fn keep(&mut self, world: &mut dyn World, now: u64) {
        self.store.poll(world, now);
        self.log.append(&mut self.store.log);
    }

    /// With the shell and the world, once in every turn. `world` is one of its own: what it is asked must not get in the way of what the
    /// shell asks. `columns`: of the screen here.
    pub fn poll(&mut self, shell: &mut Shell, world: &mut dyn World, columns: usize, now: u64) {
        self.store.poll(world, now);
        self.log.append(&mut self.store.log);
        self.ask(world.door());
        self.newcomers(world.door());
        self.command(shell, world.door(), now);
        self.terminal(shell, columns, self.asking.is_some(), now);
        let here = self.terminal.as_ref().and_then(|t| self.lines[t.line].as_ref()).and_then(|l| l.who()).map(|w| w.name.clone());
        let door = world.door();
        if door.here != here {
            self.log.push(match &here {
                Some(name) => format!("ssh: {name} is in the shell"),
                None => "ssh: nobody is in the shell".to_string(),
            });
            door.here = here;
        }
        shell.set_apart(self.is_apart());
        shell.set_terminal(self.size());
        let size = self.size();
        shell.set_dressed(self.terminal.as_ref().zip(size).is_some_and(|(t, size)| t.view.is_dressed(size)));
    }

    /// The files of those who want them, once in every turn. `world` is one of its own again, and guards what nobody may change.
    pub fn files(&mut self, world: &mut dyn World) {
        for i in 0..LINES {
            if self.lines[i].as_ref().is_some_and(|l| l.wants == Wants::Files && !l.is_ending() && !self.leaving[i]) {
                self.files.open(i);
            } else {
                self.files.close(i);
            }
        }
        self.files.turn(&mut self.lines, world);
    }

    /// Screen and keys for a program on a PC, once in every turn. `world` is one of its own again.
    pub fn control(&mut self, world: &mut dyn World, stage: &mut dyn Stage, clock: &dyn Fn() -> u64) {
        let may = |line: &Line, leaving: bool, door: &Door| line.wants == Wants::Control && !line.is_ending() && !leaving && line.who().is_some_and(|w| door.finds(&w.key).is_some());
        let door = world.door();
        if self.control.as_ref().is_some_and(|(i, _)| !self.lines[*i].as_ref().is_some_and(|l| may(l, self.leaving[*i], door))) {
            stage.release();
            if let Some((_, control)) = self.control.take() {
                let c = control.cost;
                self.log.push(format!("control: over, {} pictures of {} us and at most {} KB, longest turn {} us", c.pictures, c.took / c.pictures.max(1) as u64, c.bytes >> 10, c.longest));
            }
        }
        for (i, line) in self.lines.iter_mut().enumerate() {
            let Some(line) = line.as_mut().filter(|l| may(l, self.leaving[i], door)) else { continue };
            if self.inside.steers() {
                line.complain(b"Stan controls this device just now.\n");
                line.end(1);
                continue;
            }
            let (has, _) = self.control.get_or_insert_with(|| {
                self.log.push(format!("control: {} is here", line.who().map_or("", |w| &w.name)));
                (i, Control::default())
            });
            if *has != i {
                line.complain(b"Another program controls this device.\n");
                line.end(1);
            }
        }
        self.inside.turn(self.control.is_some(), world, stage, clock);
        let Some((i, control)) = &mut self.control else { return };
        let Some(line) = &mut self.lines[*i] else { return };
        if control.wants_more() {
            control.feed(&core::mem::take(&mut line.input));
        }
        if control.turn(world, stage, clock).is_err() {
            line.complain(b"That makes no sense here: is the program on the PC as old as this device?\n");
            line.end(1);
            return;
        }
        self.used |= core::mem::take(&mut control.used);
        self.looked |= core::mem::take(&mut control.looked);
        if line.is_quiet() {
            line.say(&control.say());
        }
        if line.heard_all && line.is_quiet() && control.is_idle() {
            line.end(0);
        }
    }

    /// Those who want to record, once in every turn. `answer`: `None` if it has to be asked again.
    pub fn record(&mut self, door: &Door, answer: &mut dyn FnMut(Ask, &Known) -> Option<Answer>) {
        for (line, leaving) in self.lines.iter_mut().zip(self.leaving) {
            let Some(line) = line.as_mut().filter(|l| l.wants == Wants::Record && !l.is_ending() && !leaving) else { continue };
            let Some(who) = line.who().filter(|w| door.finds(&w.key).is_some()).cloned() else { continue };
            let said = match line.input.first_chunk() {
                Some(ask) => Ask::read(*ask).map_or_else(|why| Some(Answer::No(why.to_string())), |ask| answer(ask, &who)),
                None if line.heard_all => return line.end(1),
                None => None,
            };
            if let Some(said) = said {
                line.say(&said.write());
                line.end(0);
            }
        }
    }

    /// Somebody that nobody knows waits for a yes.
    fn ask(&mut self, door: &mut Door) {
        let stranger = |l: &Line, door: &Door| l.who().filter(|w| door.finds(&w.key).is_none()).cloned();
        if let Some(i) = self.asking {
            let who = self.lines[i].as_ref().and_then(|l| stranger(l, door));
            match (who, door.answer.take()) {
                (Some(who), Some(true)) if door.pairing => {
                    self.log.push(format!("ssh: {} may come in", who.name));
                    door.known.push(who);
                    (door.changed, door.off, door.asks) = (true, false, None);
                    self.asking = None;
                }
                (Some(_), None) if door.pairing => (),
                (who, _) => {
                    // Said no, or nobody is there any more on one of both sides.
                    if who.is_some() {
                        self.dismiss(i, "Nobody at the device let this PC in.");
                    }
                    (door.asks, self.asking) = (None, None);
                }
            }
            return;
        }
        door.answer = None;
        if let Some((i, who)) = self.lines.iter().enumerate().filter(|(i, _)| !self.leaving[*i]).find_map(|(i, l)| Some((i, stranger(l.as_ref()?, door)?))) {
            if door.pairing {
                self.log.push(format!("ssh: {} asks to be let in", who.name));
                (door.asks, self.asking) = (Some(who), Some(i));
                if let Some(line) = &mut self.lines[i] {
                    line.complain(b"Somebody has to let this PC in, at the device.\r\n");
                }
            } else {
                // Also those who were in and are forgotten now.
                self.dismiss(i, "This PC isn't let in any more.");
            }
        }
    }

    /// The device goes off: whoever has the shell gets their terminal back as it was. True once the connections may be closed.
    pub fn say_goodbye(&mut self, now: u64) -> bool {
        if let Some(i) = self.terminal.as_ref().map(|t| t.line) {
            self.dismiss(i, "Flyback goes off, or starts anew.");
        }
        let since = *self.goodbye.get_or_insert(now);
        now > since + GOODBYE_US || self.lines.iter().zip(self.leaving).all(|(l, leaving)| l.is_none() || !leaving)
    }

    fn dismiss(&mut self, i: usize, why: &str) {
        let shown = self.terminal.take_if(|t| t.line == i);
        if let Some(line) = &mut self.lines[i] {
            if let Some(mut t) = shown {
                line.say(t.view.leave().as_bytes());
            }
            line.say(why.as_bytes());
            line.say(b"\r\n");
            line.end(1);
        }
        self.leaving[i] = true;
    }

    /// Takes the shell away from whoever has it.
    fn newcomers(&mut self, door: &Door) {
        for i in 0..LINES {
            let Some(line) = &self.lines[i] else { continue };
            let is_new = line.wants == Wants::Terminal && !line.is_ending() && self.terminal.as_ref().is_none_or(|t| t.line != i);
            if self.leaving[i] || !is_new || line.who().is_none_or(|w| door.finds(&w.key).is_none()) {
                continue;
            }
            if let Some(old) = self.terminal.take() {
                let name = line.who().map_or(String::new(), |w| w.name.clone());
                self.terminal = Some(old);
                if let Some(old) = self.terminal.as_ref().map(|t| t.line) {
                    self.dismiss(old, &format!("{name} works here now."));
                }
            }
            self.used = true;
            self.terminal = Some(Terminal { line: i, decoder: Decoder::default(), view: View::default(), shown: None, at: 0, asked: None });
        }
    }

    fn command(&mut self, shell: &mut Shell, door: &Door, now: u64) {
        self.asked = shell.is_asking().then(|| self.asked.unwrap_or(now));
        let is_stuck = self.asked.is_some_and(|since| now >= since + ASKED_US);
        let refuse = |line: &mut Line| {
            line.complain(b"The shell waits for an answer to a question, somebody has to give it first.\n");
            line.end(1);
        };
        if let Some(i) = self.command {
            match self.lines[i].as_mut().filter(|l| matches!(l.wants, Wants::Command(_)) && !self.leaving[i]) {
                None => {
                    shell.hang_up();
                    self.command = None;
                }
                Some(line) => {
                    if line.input.contains(&3) {
                        // Ctrl+C in a terminal (`ssh -t`).
                        line.end(130);
                        shell.hang_up();
                        self.command = None;
                        return;
                    }
                    // Most commands don't want it: `ask setup key` does.
                    shell.exec_input(&line.input, line.heard_all);
                    line.input.clear();
                    if is_stuck && shell.is_exec_waiting() {
                        refuse(line);
                        shell.hang_up();
                        self.command = None;
                        return;
                    }
                    // It waits in the shell until the PC has taken what there is.
                    if line.room() == 0 {
                        return;
                    }
                    let heard = shell.hear();
                    line.say(&heard.out);
                    line.complain(&heard.errors);
                    if let Some(code) = heard.done {
                        line.end(code as u32 & 0xFF);
                        self.command = None;
                    }
                }
            }
            return;
        }
        for (i, line) in self.lines.iter_mut().enumerate() {
            let Some(line) = line.as_mut().filter(|l| l.who().is_some_and(|w| door.finds(&w.key).is_some()) && !l.is_ending() && !self.leaving[i]) else { continue };
            let Wants::Command(command) = &line.wants else { continue };
            if shell.exec(command) {
                (self.command, self.used) = (Some(i), true);
                return;
            }
            if shell.is_taken() {
                line.complain(b"Something is open in the shell and has to be closed first. ssh without a command shows it; F9 ends a program.\n");
                line.end(1);
            } else if is_stuck {
                refuse(line);
            }
        }
    }

    /// `asked`: a question at the device waits for an answer, and only a person there may give it.
    fn terminal(&mut self, shell: &mut Shell, columns: usize, asked: bool, now: u64) {
        let Some(t) = &mut self.terminal else { return };
        let Some(line) = self.lines[t.line].as_mut().filter(|l| l.wants == Wants::Terminal && !l.is_ending()) else {
            self.terminal = None;
            return;
        };
        let input = core::mem::take(&mut line.input);
        (t.decoder.raw, t.decoder.whole) = (shell.is_calling(), shell.takes_pasted());
        if t.asked.is_none() {
            t.asked = Some(now);
            if ask::may_be_asked(&line.term) {
                line.say(t.view.greet().as_bytes());
                t.decoder.asks = true;
            }
        }
        let mut all = t.decoder.feed(&input, now);
        all.extend(t.decoder.time(now));
        let mut leaves = false;
        self.used |= !all.is_empty();
        for came in all {
            let p = match came {
                Came::Press(p) => p,
                Came::Paste(text) => {
                    if !asked {
                        shell.paste_text(&text);
                    }
                    continue;
                }
            };
            if asked && p.key != Key::Ctrl('c') {
                continue;
            }
            let on_line = !shell.is_writing() && !shell.is_reading() && shell.transcript().focus.is_none();
            let typed = shell.transcript().typing.trim();
            match p.key {
                Key::Ctrl('d') if on_line && typed.is_empty() => leaves = true,
                Key::Enter if on_line && matches!(typed, "exit" | "logout") => {
                    shell.press_key(Key::End, false, false, false);
                    shell.press_key(Key::Ctrl('u'), false, true, false);
                    leaves = true;
                }
                _ => shell.press_key(p.key, p.shift, p.ctrl, p.alt),
            }
            if leaves {
                break;
            }
        }
        if leaves {
            line.say(t.view.leave().as_bytes());
            line.end(0);
            self.terminal = None;
            return;
        }
        if t.decoder.asks {
            let since = now.saturating_sub(t.asked.unwrap_or(now));
            if t.decoder.answers.last().is_some_and(|a| ask::is_last(a)) || since >= ANSWERS_US {
                if let Some(powers) = ask::read(&line.term, &t.decoder.stop_asking()) {
                    t.view.dress(powers);
                }
            } else if since < WAITS_US {
                return;
            }
        }
        let new = Some((shell.transcript().version, line.size));
        // One picture at a time is on its way.
        if !line.is_quiet() {
            return;
        }
        if (t.shown != new || t.view.is_stale(shell.transcript())) && (now >= t.at + PICTURE_US || t.view.is_unfinished()) {
            line.say(t.view.show(shell.transcript(), line.size, columns.min(line.size.0)).as_bytes());
            (t.shown, t.at) = (new, now);
        } else if let Some(more) = t.view.more() {
            line.say(more.as_bytes());
        }
    }
}
