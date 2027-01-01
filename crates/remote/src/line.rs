//! One connection: SSH itself, and what the PC wants of us. It knows neither sockets nor the shell.

use crate::keys;
use alloc::{format, string::{String, ToString}, vec::Vec};
use flyback_home::{Door, Known};
use sunset::{ChanData, ChanFail, ChanHandle, Error, Event, PubKey, Result, Runner, ServEvent, Server, SignKey};

/// Bytes that wait in here in each direction.
const MOST: usize = 32 << 10;
/// The same for files that come here.
const MOST_FILES: usize = 256 << 10;
/// What a PC may send before anybody has read it: keys and words for a program need no more.
const WINDOW: usize = 8 << 10;
/// The same for files. It is more than there is room for in here, on purpose: whoever reads them slowly leaves them in the network's buffer,
/// and TCP lets the PC wait. A smaller one would only cost speed.
const FILES_WINDOW: usize = 512 << 10;
/// The most in one packet, here and there: with AES, which this processor has no instructions for, one takes a millisecond.
const PACKET: usize = 16 << 10;
/// A key exchange takes a millisecond: nothing more in the same turn.
const TURN_US: u64 = 700;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wants {
    Nothing,
    /// The shell, in a terminal.
    Terminal,
    Command(String),
    /// `sftp`, also `scp`.
    Files,
    /// Screen and keys, for a program.
    Control,
    /// The key for a recording.
    Record,
}

pub struct Line {
    runner: Runner<'static, Server>,
    /// Where it comes from, for its name.
    from: String,
    /// The key that was let in last: the one that counts once `inside`.
    who: Option<Known>,
    inside: bool,
    opened: Option<ChanHandle>,
    chan: Option<ChanHandle>,
    pub wants: Wants,
    /// Columns and rows of the terminal.
    pub size: (usize, usize),
    /// What kind it is, `$TERM` there. Anything may stand in it.
    pub term: String,
    /// What came for whoever answers.
    pub input: Vec<u8>,
    /// No more will come.
    pub heard_all: bool,
    out: Vec<u8>,
    errors: Vec<u8>,
    /// How it went: ends the channel once everything is sent.
    done: Option<u32>,
    said: bool,
    /// The last event is done with. Before that nothing may be fed: sunset would throw away a packet that comes between them.
    settled: bool,
    pub began: u64,
}

impl Line {
    pub fn new(from: String, now: u64) -> Self {
        let mut runner = Runner::new_server_owned();
        runner.set_channel_limits(WINDOW, PACKET);
        Self {
            runner, from, who: None, inside: false, opened: None, chan: None, wants: Wants::Nothing, size: (80, 24), term: String::new(), input: Vec::new(), heard_all: false, out: Vec::new(), errors: Vec::new(), done: None,
            said: false, settled: true, began: now,
        }
    }

    /// For tests: somebody who came in.
    #[cfg(test)]
    pub fn of(who: Known) -> Self {
        Self { who: Some(who), inside: true, wants: Wants::Files, ..Self::new("a test".into(), 0) }
    }

    #[cfg(test)]
    pub fn take_said(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.out)
    }

    /// Who it is, once the key was proved. It may be one that nobody knows.
    pub fn who(&self) -> Option<&Known> {
        self.who.as_ref().filter(|_| self.inside)
    }

    /// Bytes from the network; how many it took.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<usize> {
        let mut used = 0;
        while self.settled && used < bytes.len() && self.runner.is_input_ready() {
            match self.runner.input(&bytes[used..])? {
                0 => break,
                n => used += n,
            }
        }
        Ok(used)
    }

    /// Bytes for the network; `sent` tells how many of them went.
    pub fn output(&mut self) -> &[u8] {
        self.runner.output_buf()
    }

    pub fn sent(&mut self, n: usize) {
        self.runner.consume_output(n);
    }

    /// Room for words to the PC.
    pub fn room(&self) -> usize {
        MOST.saturating_sub(self.out.len().max(self.errors.len()))
    }

    /// Everything that was said is on its way.
    pub fn is_quiet(&self) -> bool {
        self.out.is_empty()
    }

    pub fn say(&mut self, bytes: &[u8]) {
        self.out.extend(bytes);
    }

    pub fn complain(&mut self, bytes: &[u8]) {
        self.errors.extend(bytes);
    }

    /// Nothing comes after this.
    pub fn end(&mut self, code: u32) {
        self.done.get_or_insert(code);
    }

    pub fn is_ending(&self) -> bool {
        self.done.is_some()
    }

    /// Goes on for a short time. An error is the end of the connection.
    pub fn turn(&mut self, host: &SignKey, door: &Door, clock: &dyn Fn() -> u64) -> Result<bool> {
        let start = clock();
        let mut any = false;
        while clock() - start < TURN_US {
            let moved = self.step(host, door)? | self.words()?;
            any |= moved;
            if !moved {
                break;
            }
        }
        Ok(any)
    }

    fn step(&mut self, host: &SignKey, door: &Door) -> Result<bool> {
        let mut wants = None;
        self.settled = false;
        match self.runner.progress()? {
            Event::Serv(event) => match event {
                ServEvent::Hostkeys(h) => h.hostkeys(&[host])?,
                ServEvent::FirstAuth(mut a) => {
                    a.set_auth_methods(false, true)?;
                    a.reject()?;
                }
                ServEvent::PasswordAuth(a) => a.reject()?,
                ServEvent::PubkeyAuth(a) => {
                    let key = if let PubKey::Ed25519(k) = a.pubkey()? { Some(k.key.0) } else { None };
                    let name = keys::name(&format!("{}@{}", a.username().unwrap_or("somebody"), self.from));
                    self.who = key.and_then(|key| match door.finds(&key) {
                        Some(known) => Some(known.clone()),
                        // While somebody at the device waits for it; the shell stays closed until they said yes.
                        None if door.pairing && door.asks.is_none() && door.known.iter().all(|k| k.key != key) => Some(Known { key, print: keys::print(&key), name }),
                        None => None,
                    });
                    if self.who.is_some() { a.allow()? } else { a.reject()? }
                }
                ServEvent::Authenticated => self.inside = true,
                ServEvent::OpenSession(o) => {
                    if self.opened.is_some() || self.chan.is_some() {
                        o.reject(ChanFail::SSH_OPEN_ADMINISTRATIVELY_PROHIBITED)?;
                    } else {
                        self.opened = Some(o.accept()?);
                    }
                }
                ServEvent::SessionPty(p) => {
                    let size = p.size()?;
                    self.size = sane(size.cols, size.rows);
                    self.term = p.term().unwrap_or("").chars().take(40).collect();
                    p.succeed()?;
                }
                ServEvent::SessionWinChange(w) => {
                    let size = w.size()?;
                    self.size = sane(size.cols, size.rows);
                }
                ServEvent::SessionShell(r) => {
                    if self.opened.is_some() {
                        r.succeed()?;
                        wants = Some(Wants::Terminal);
                    }
                }
                ServEvent::SessionExec(r) => {
                    let command = r.command()?.to_string();
                    if self.opened.is_some() {
                        r.succeed()?;
                        wants = Some(Wants::Command(command));
                    }
                }
                ServEvent::SessionSubsystem(r) => {
                    wants = match r.command()? {
                        "sftp" => Some(Wants::Files),
                        flyback_control::NAME => Some(Wants::Control),
                        flyback_record::NAME => Some(Wants::Record),
                        _ => None,
                    }.filter(|_| self.opened.is_some());
                    if wants.is_some() { r.succeed()? } else { r.fail()? }
                }
                ServEvent::SessionEnv(r) => r.fail()?,
                ServEvent::Disconnected(_) => (),
                ServEvent::Defunct => return Err(Error::SessionEOF),
                ServEvent::PollAgain => (),
            },
            Event::None => {
                self.settled = true;
                return Ok(false);
            }
            _ => (),
        }
        if let Some(wants) = wants {
            self.begin(wants)?;
        }
        Ok(true)
    }

    fn begin(&mut self, wants: Wants) -> Result<()> {
        (self.chan, self.wants) = (self.opened.take(), wants);
        (self.done, self.said) = (None, false);
        self.input.clear();
        self.heard_all = false;
        if let (Some(chan), Wants::Files) = (&self.chan, &self.wants) {
            self.runner.grow_channel_window(chan, FILES_WINDOW)?;
        }
        Ok(())
    }

    /// Between the channel and those who talk.
    fn words(&mut self) -> Result<bool> {
        let Some(chan) = &self.chan else { return Ok(false) };
        let mut moved = false;
        if self.runner.is_channel_closed(chan) {
            // Whoever answers sees that nobody listens.
            self.wants = Wants::Nothing;
            self.out.clear();
            self.errors.clear();
            self.input.clear();
            if let Some(chan) = self.chan.take() {
                self.runner.channel_done(chan)?;
            }
            return Ok(true);
        }
        if self.input.len() < if self.wants == Wants::Files { MOST_FILES } else { MOST }
            && let Some((_, _, more)) = self.runner.read_channel_ready()
        {
            // All of the packet, straight to where it is needed.
            let at = self.input.len();
            self.input.resize(at + more, 0);
            let n = self.runner.read_channel(chan, ChanData::Normal, &mut self.input[at..])?;
            self.input.truncate(at + n);
            moved |= n > 0;
        }
        for (what, bytes) in [(ChanData::Stderr, &mut self.errors), (ChanData::Normal, &mut self.out)] {
            if !bytes.is_empty() {
                let n = self.runner.write_channel(chan, what, &bytes[..bytes.len().min(PACKET)])?;
                bytes.drain(..n);
                moved |= n > 0;
            }
        }
        self.heard_all = self.input.is_empty() && self.runner.is_channel_eof(chan);
        if let Some(code) = self.done
            && self.out.is_empty()
            && self.errors.is_empty()
        {
            if !self.said {
                match self.runner.channel_exit_status(chan, code) {
                    Err(Error::BusySend { .. }) => return Ok(moved),
                    done => done?,
                }
                self.said = true;
            }
            match self.runner.close_channel(chan) {
                Err(Error::BusySend { .. }) => return Ok(moved),
                done => done?,
            }
        }
        Ok(moved)
    }
}

/// A PC may say anything, also nothing.
fn sane(columns: u32, rows: u32) -> (usize, usize) {
    let or = |n: u32, usual| if n == 0 { usual } else { n as usize };
    (or(columns, 80).clamp(20, 400), or(rows, 24).clamp(4, 200))
}
