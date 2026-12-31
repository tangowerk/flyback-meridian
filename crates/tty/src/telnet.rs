//! The telnet protocol: what isn't text in its bytes. It starts nothing by itself, for many systems at a telnet port don't speak it.

use alloc::{string::String, vec::Vec};

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

const BINARY: u8 = 0;
const ECHO: u8 = 1;
const NO_GO_AHEAD: u8 = 3;
const KIND: u8 = 24;
const SIZE: u8 = 31;
const LONGEST: usize = 512;

#[derive(Clone, Default)]
enum At {
    #[default]
    Text,
    Command,
    Option(u8),
    /// What belongs to an option; true: the byte before was IAC.
    More(Vec<u8>, bool),
}

#[derive(Clone)]
pub struct Telnet {
    at: At,
    name: String,
    size: (u16, u16),
    /// The other side speaks it.
    speaks: bool,
    /// A file comes from somebody who doesn't: nothing in it is telnet.
    plain: bool,
    /// Options that are on, there and here.
    theirs: Vec<u8>,
    ours: Vec<u8>,
    /// The byte before was CR.
    after_return: bool,
    back: Vec<u8>,
}

impl Telnet {
    /// `name`: what kind of terminal it is; empty: nobody knows, nor its size.
    pub fn new(name: &str, size: (u16, u16)) -> Self {
        Self { at: At::Text, name: name.into(), size, speaks: false, plain: false, theirs: Vec::new(), ours: Vec::new(), after_return: false, back: Vec::new() }
    }

    /// The text in what came.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        if self.plain {
            return bytes.into();
        }
        let mut text = Vec::with_capacity(bytes.len());
        for b in bytes.iter().copied() {
            match core::mem::take(&mut self.at) {
                At::Text if b == IAC => self.at = At::Command,
                At::Text => self.letter(b, &mut text),
                At::Command => match b {
                    IAC => self.letter(IAC, &mut text),
                    SB => self.at = At::More(Vec::new(), false),
                    WILL..=DONT => self.at = At::Option(b),
                    SE.. => (),
                    // It was only a letter, like the C64's pi.
                    _ => {
                        self.letter(IAC, &mut text);
                        self.letter(b, &mut text);
                    }
                },
                At::Option(verb) => self.option(verb, b),
                At::More(more, true) if b == SE => self.told(&more),
                At::More(mut more, was) => {
                    let escape = b == IAC && !was;
                    if !escape && more.len() < LONGEST {
                        more.push(b);
                    }
                    self.at = At::More(more, escape);
                }
            }
        }
        text
    }

    /// CR NUL is only a CR.
    fn letter(&mut self, b: u8, text: &mut Vec<u8>) {
        let after = core::mem::replace(&mut self.after_return, b == b'\r');
        if !(after && b == 0 && self.speaks && !self.theirs.contains(&BINARY)) {
            text.push(b);
        }
    }

    fn say(&mut self, verb: u8, option: u8) {
        self.back.extend([IAC, verb, option]);
    }

    fn option(&mut self, verb: u8, option: u8) {
        self.speaks = true;
        // Nobody knows what is behind a modem.
        let is_known = !self.name.is_empty();
        let (list, may, yes, no) = match verb {
            WILL | WONT => (&mut self.theirs, [BINARY, ECHO, NO_GO_AHEAD].contains(&option), DO, DONT),
            _ => (&mut self.ours, [BINARY, NO_GO_AHEAD].contains(&option) || is_known && [KIND, SIZE].contains(&option), WILL, WONT),
        };
        let was = list.contains(&option);
        // Only what changes is answered, or the two would never end.
        match verb {
            WILL | DO if was => (),
            WILL | DO if may => {
                list.push(option);
                self.say(yes, option);
                if verb == DO && option == SIZE {
                    self.tell_size();
                }
            }
            WILL | DO => self.say(no, option),
            _ if was => {
                list.retain(|o| *o != option);
                self.say(no, option);
            }
            _ => (),
        }
    }

    fn told(&mut self, more: &[u8]) {
        if let [KIND, 1, ..] = more {
            self.back.extend([IAC, SB, KIND, 0]);
            self.back.extend(self.name.bytes());
            self.back.extend([IAC, SE]);
        }
    }

    fn tell_size(&mut self) {
        let (columns, rows) = self.size;
        self.back.extend([IAC, SB, SIZE]);
        for b in columns.to_be_bytes().into_iter().chain(rows.to_be_bytes()) {
            self.back.push(b);
            if b == IAC {
                self.back.push(b);
            }
        }
        self.back.extend([IAC, SE]);
    }

    pub fn resize(&mut self, size: (u16, u16)) {
        self.size = size;
        if self.ours.contains(&SIZE) {
            self.tell_size();
        }
    }

    /// Before a file: every byte is only itself from now on. Who doesn't speak telnet isn't asked.
    pub fn binary(&mut self) {
        self.plain = !self.speaks;
        if self.speaks && !self.ours.contains(&BINARY) {
            self.ours.push(BINARY);
            self.say(WILL, BINARY);
        }
        if self.speaks && !self.theirs.contains(&BINARY) {
            self.theirs.push(BINARY);
            self.say(DO, BINARY);
        }
    }

    /// After the files.
    pub fn text(&mut self) {
        self.plain = false;
    }

    /// What has to be sent to the other side, before anything else.
    pub fn answers(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.back)
    }

    /// Somebody there knows the protocol.
    pub fn speaks(&self) -> bool {
        self.speaks
    }

    /// The other side shows itself what is typed.
    pub fn echoes(&self) -> bool {
        self.theirs.contains(&ECHO)
    }

    /// As it goes over the line.
    pub fn send(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        for (i, b) in bytes.iter().copied().enumerate() {
            out.push(b);
            if !self.speaks {
                continue;
            }
            if b == IAC {
                out.push(b);
            } else if b == b'\r' && !self.ours.contains(&BINARY) && bytes.get(i + 1) != Some(&b'\n') {
                out.push(0);
            }
        }
        out
    }
}
