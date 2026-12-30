//! SSH the other way round: from here to another computer. Like `Line` it knows neither sockets nor the shell.
//!
//! sunset wants to know at once whether a host is trusted, and the password. A person takes longer. So the connection ends with the
//! question, and once there is an answer the same call is made again, with it.

use crate::keys;
use alloc::{collections::VecDeque, format, string::{String, ToString}, vec, vec::Vec};
use luneo_beam_home::{Ask, News};
use sunset::{ChanData, ChanHandle, CliEvent, CliSessionExit, Client, Error, Event, Pty, PubKey, Result, Runner, SignKey, WinChange, ed25519_dalek::SigningKey};

/// Bytes that wait in here in each direction.
const MOST: usize = 32 << 10;
/// What the other side may send before it is read, and the most in one packet.
const WINDOW: usize = 64 << 10;
const PACKET: usize = 16 << 10;
/// A key exchange takes a millisecond: nothing more in the same turn.
const TURN_US: u64 = 700;
/// So often a password may be wrong.
const TRIES: u32 = 3;
/// How a program ended that a signal has ended.
const KILLED: u32 = 255;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Needs a connection, a new one each time.
    Calls,
    Greets,
    Asks(Ask),
    Open,
    /// What came is still to be read.
    Ended(Option<u32>),
    Failed(String),
}

pub struct Caller {
    user: String,
    command: Option<String>,
    /// SFTP, instead of a command or a terminal.
    files: bool,
    term: String,
    size: (u16, u16),
    /// The key it must have. One that nobody knows is a question.
    trusted: Option<[u8; 32]>,
    /// The key it did have.
    pub met: Option<[u8; 32]>,
    /// The key of this device, for one try in each call.
    login: Option<[u8; 32]>,
    password: Option<String>,
    tries: u32,
    state: State,
    runner: Runner<'static, Client>,
    /// As in `Line`: before that nothing may be fed.
    settled: bool,
    chan: Option<ChanHandle>,
    code: Option<u32>,
    news: VecDeque<News>,
    unread: usize,
    out: Vec<u8>,
    finished: bool,
    resized: bool,
}

impl Caller {
    /// `size`: columns and rows.
    pub fn new(user: String, command: Option<String>, term: String, size: (u16, u16)) -> Self {
        Self {
            user, command, files: false, term, size, trusted: None, met: None, login: None, password: None, tries: 0, state: State::Calls, runner: Runner::new_client_owned(), settled: true, chan: None, code: None,
            news: VecDeque::new(), unread: 0, out: Vec::new(), finished: false, resized: false,
        }
    }

    pub fn files(user: String) -> Self {
        Self { files: true, ..Self::new(user, None, String::new(), (0, 0)) }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// There is a connection now. `trusted`: the key this host had before; `login`: the secret half of ours.
    pub fn begin(&mut self, trusted: Option<[u8; 32]>, login: Option<[u8; 32]>) {
        (self.trusted, self.login) = (trusted, login);
        (self.runner, self.settled) = (Runner::new_client_owned(), true);
        self.runner.set_channel_limits(WINDOW, PACKET);
        self.state = State::Greets;
    }

    fn is_talking(&self) -> bool {
        matches!(self.state, State::Greets | State::Open)
    }

    /// Bytes from the network; how many it took.
    pub fn feed(&mut self, bytes: &[u8]) -> usize {
        let mut used = 0;
        while self.is_talking() && self.settled && used < bytes.len() && self.runner.is_input_ready() {
            match self.runner.input(&bytes[used..]) {
                Ok(0) => break,
                Ok(n) => used += n,
                Err(e) => self.fail(&e),
            }
        }
        used
    }

    /// Bytes for the network; `sent` tells how many of them went.
    pub fn output(&mut self) -> &[u8] {
        self.runner.output_buf()
    }

    pub fn sent(&mut self, n: usize) {
        self.runner.consume_output(n);
    }

    /// The connection is gone, without a word.
    pub fn hung_up(&mut self, why: &str) {
        if self.is_talking() {
            self.state = match self.code {
                Some(code) => State::Ended(Some(code)),
                None => State::Failed(why.to_string()),
            };
        }
    }

    /// There was no connection at all.
    pub fn lost(&mut self, why: &str) {
        self.state = State::Failed(why.to_string());
    }

    pub fn send(&mut self, data: &[u8]) -> usize {
        if self.state != State::Open || self.finished {
            return 0;
        }
        let n = data.len().min(MOST.saturating_sub(self.out.len()));
        self.out.extend(&data[..n]);
        n
    }

    pub fn news(&mut self) -> Option<News> {
        let news = self.news.pop_front()?;
        if let News::Bytes(bytes, _) = &news {
            self.unread -= bytes.len();
        }
        Some(news)
    }

    pub fn finish(&mut self) {
        self.finished = true;
    }

    pub fn resize(&mut self, size: (u16, u16)) {
        self.resized |= self.size != size;
        self.size = size;
    }

    /// To a host that asked for trust.
    pub fn trust(&mut self, yes: bool) {
        if matches!(self.state, State::Asks(Ask::Host { .. })) {
            self.state = if yes { State::Calls } else { State::Failed("not trusted".to_string()) };
        }
    }

    /// `None`: nobody wants to say it.
    pub fn password(&mut self, word: Option<String>) {
        if self.state == State::Asks(Ask::Password) {
            self.state = if word.is_some() { State::Calls } else { State::Failed("no password".to_string()) };
            self.password = word;
        }
    }

    fn fail(&mut self, e: &Error) {
        let why = match e {
            Error::NoAuthMethods => "it lets nobody in without a key it knows".to_string(),
            Error::NotSSH => "that isn't SSH".to_string(),
            Error::AlgoNoMatch { algo } => format!("no {algo} that both know"),
            Error::SessionEOF | Error::ChannelEOF => "the other side hung up".to_string(),
            Error::BadSig | Error::BadDecrypt | Error::BadKex => "the connection is damaged".to_string(),
            e => format!("{e:?}"),
        };
        self.hung_up(&why);
    }

    /// Goes on for a short time.
    pub fn turn(&mut self, clock: &dyn Fn() -> u64) {
        let start = clock();
        while self.is_talking() && clock() - start < TURN_US {
            match self.step().and_then(|moved| Ok(moved | (self.is_talking() && self.words()?))) {
                Ok(true) => (),
                Ok(false) => break,
                Err(e) => self.fail(&e),
            }
        }
    }

    fn tell(&mut self, bytes: &[u8], errors: bool) {
        self.unread += bytes.len();
        match self.news.back_mut() {
            Some(News::Bytes(last, e)) if *e == errors => last.extend(bytes),
            _ => self.news.push_back(News::Bytes(bytes.into(), errors)),
        }
    }

    fn step(&mut self) -> Result<bool> {
        self.settled = false;
        let mut open = false;
        let (mut banner, mut goodbye) = (None, None);
        match self.runner.progress()? {
            Event::Cli(event) => match event {
                CliEvent::Hostkey(h) => {
                    let PubKey::Ed25519(k) = h.hostkey()? else { return Err(Error::AlgoNoMatch { algo: "kind of key" }) };
                    let key = k.key.0;
                    self.met = Some(key);
                    if self.trusted == Some(key) {
                        h.accept()?;
                    } else {
                        self.state = State::Asks(Ask::Host { fingerprint: keys::print(&key), changed: self.trusted.is_some() });
                    }
                }
                CliEvent::Username(u) => u.username(&self.user)?,
                CliEvent::Pubkey(p) => match self.login.take() {
                    Some(seed) => p.pubkey(SignKey::Ed25519(SigningKey::from_bytes(&seed)))?,
                    None => p.skip()?,
                },
                CliEvent::AgentSign(a) => a.skip()?,
                CliEvent::Password(p) => match self.password.take() {
                    Some(word) => {
                        self.tries += 1;
                        p.password(word)?;
                    }
                    None if self.tries >= TRIES => self.state = State::Failed("wrong password".to_string()),
                    None => self.state = State::Asks(Ask::Password),
                },
                CliEvent::Banner(b) => banner = b.banner().ok().map(ToString::to_string),
                CliEvent::Authenticated => open = true,
                CliEvent::SessionOpened(mut s) => {
                    match &self.command {
                        _ if self.files => s.subsystem("sftp")?,
                        Some(command) => s.exec(command)?,
                        None => {
                            let term = self.term.as_str().try_into().map_err(|_| Error::BadName)?;
                            s.pty(Pty { term, cols: self.size.0.into(), rows: self.size.1.into(), width: 0, height: 0, modes: Default::default() })?;
                            s.shell()?;
                        }
                    }
                    self.resized = false;
                    self.state = State::Open;
                }
                CliEvent::SessionExit(e) => self.code = Some(if let CliSessionExit::Status(n) = e { n } else { KILLED }),
                CliEvent::Disconnected(d) => goodbye = Some(d.desc().unwrap_or("").chars().filter(|c| !c.is_control()).take(100).collect::<String>()),
                CliEvent::Defunct => return Err(Error::SessionEOF),
                CliEvent::PollAgain => (),
            },
            Event::None => {
                self.settled = true;
                return Ok(false);
            }
            _ => (),
        }
        if let Some(words) = banner {
            self.tell(words.as_bytes(), true);
        }
        if let Some(why) = goodbye {
            self.hung_up(if why.is_empty() { "the other side hung up" } else { &why });
        }
        if open {
            self.chan = Some(self.runner.open_client_session()?);
        }
        Ok(true)
    }

    /// Between the channel and the shell.
    fn words(&mut self) -> Result<bool> {
        let Some(chan) = &self.chan else { return Ok(false) };
        if self.runner.is_channel_closed(chan) {
            if let Some(chan) = self.chan.take() {
                self.runner.channel_done(chan)?;
            }
            // One that never opened was refused.
            self.state = if self.state == State::Open { State::Ended(self.code) } else { State::Failed("it opens no session".to_string()) };
            return Ok(true);
        }
        if self.state != State::Open {
            return Ok(false);
        }
        let mut moved = false;
        if self.resized && self.command.is_none() && !self.files {
            let (cols, rows) = (self.size.0.into(), self.size.1.into());
            match self.runner.term_window_change(chan, &WinChange { cols, rows, width: 0, height: 0 }) {
                Err(Error::BusySend { .. }) => (),
                done => {
                    done?;
                    self.resized = false;
                }
            }
        }
        if !self.out.is_empty() {
            let n = match self.runner.write_channel(chan, ChanData::Normal, &self.out) {
                Ok(n) => n,
                // Nobody listens there any more: that isn't the end of what it says.
                Err(Error::ChannelEOF) => self.out.len(),
                Err(Error::BusySend { .. }) => 0,
                Err(e) => return Err(e),
            };
            self.out.drain(..n);
            moved |= n > 0;
        } else if self.finished && (self.command.is_some() || self.files) {
            // Again and again: only the first one counts.
            match self.runner.channel_send_eof(chan) {
                Err(Error::BusySend { .. }) => (),
                done => done?,
            }
        }
        if self.unread < MOST
            && let Some((_, kind, more)) = self.runner.read_channel_ready()
        {
            let mut data = vec![0; more];
            let errors = matches!(kind, ChanData::Stderr);
            let n = self.runner.read_channel(chan, kind, &mut data)?;
            self.tell(&data[..n], errors);
            moved |= n > 0;
        }
        Ok(moved)
    }
}
