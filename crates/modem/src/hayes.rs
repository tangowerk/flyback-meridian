//! The modem itself: commands, registers, result codes, and the way of the bytes.

use alloc::{collections::VecDeque, format, string::{String, ToString}, vec::Vec};

use crate::{Course, Heard, Met, Standard, keep::{Keep, Keeper}};

/// What the modem wants from whoever has the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// To be called: what stood behind `ATD`, in small letters. Answered by [`Modem::connected`].
    Dial(String),
    /// The connection, or the call that isn't one yet, is to be ended.
    Hangup,
    /// For the other side.
    Data(Vec<u8>),
}

/// Why there is no connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    NoCarrier,
    Busy,
    NoAnswer,
    /// There is no such name or number.
    Wrong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    /// It takes commands, also with a carrier.
    Command,
    Dialing,
    Online,
}

/// What it tells on its other wires; `false` is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub carrier: bool,
    pub ready: bool,
    /// It takes more bytes.
    pub clear: bool,
}

/// What its speaker plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sounding {
    /// `None`: of data, with this speed.
    course: Option<Course>,
    speed: u32,
    /// Not while it dials.
    is_shy: bool,
    /// Microseconds, in the time of the course.
    pub now: u64,
    /// Up to 1.
    pub loud: f32,
}

impl Sounding {
    /// `None`: nothing at this time.
    pub fn at(&self, now: u64) -> Option<Heard> {
        let Some(course) = &self.course else { return Some(Course::data(self.speed)) };
        let heard = course.at(now);
        let is_on = course.ends_at().is_none_or(|end| now < end) && !(self.is_shy && matches!(heard.near, crate::Signal::Two(..) | crate::Signal::Pulses(_)));
        is_on.then_some(heard)
    }
}

const REGISTERS: usize = 40;
/// Letters in a command; what is longer is none.
const LONGEST: usize = 250;
/// Bytes that the computer has sent faster than the line takes them, and when it is told to wait.
const FULL: usize = 4096;
const WAIT: usize = 1024;
/// Bytes that have come for a computer that doesn't take them, and those that wait before these.
const TAKEN: usize = 256;
const ROOM: usize = 16 << 10;
/// Of the line, by register 37, as chips of Rockwell have it.
const BY_REGISTER: [u32; 20] = [0, 300, 300, 300, 1200, 1200, 2400, 4800, 7200, 9600, 12_000, 14_400, 16_800, 19_200, 21_600, 24_000, 26_400, 28_800, 31_200, 33_600];

/// What `ATZ` and `AT&F` bring back.
#[derive(Clone)]
struct Settings {
    echo: bool,
    verbose: bool,
    quiet: bool,
    /// `X`: what is told of a call.
    more: u8,
    /// `M` and `L`: when the speaker is on, and how loud.
    speaker: u8,
    loud: u8,
    /// `&C`, `&S`: 0, and the line is always on.
    carrier: u8,
    ready: u8,
    /// `&D`: what it does when the computer isn't ready any more.
    gone: u8,
    /// It dials with pulses.
    pulse: bool,
    registers: [u8; REGISTERS],
}

impl Default for Settings {
    fn default() -> Self {
        let mut registers = [0; REGISTERS];
        // Escape letter, CR, LF, backspace, seconds for a dial tone, for a carrier and for a comma, tenths until a lost carrier counts, milliseconds of a touch
        // tone, 1/50 s around +++, 1/100 s without DTR.
        for (n, v) in [(2, b'+'), (3, 13), (4, 10), (5, 8), (6, 2), (7, 50), (8, 2), (9, 6), (10, 14), (11, 95), (12, 50), (25, 5)] {
            registers[n] = v;
        }
        Self { echo: true, verbose: true, quiet: false, more: 4, speaker: 1, loud: 2, carrier: 1, ready: 0, gone: 2, pulse: false, registers }
    }
}

#[derive(Clone)]
pub struct Modem {
    /// Ticks of the caller's clock in a second. Not kept.
    hz: u32,
    /// Speed of the serial port.
    port: u32,
    /// The line isn't quicker than that; 0: as the port. Not kept.
    most: u32,
    /// A call can be heard and takes as long as that sounds. Not kept.
    sounds: bool,
    /// The other side is asked in telnet. Kept over `ATZ`.
    telnet: bool,
    set: Settings,
    line: Line,
    /// Both modems are through.
    carrier: bool,
    /// The network has the other side, whatever the modem has said of it.
    linked: bool,
    /// The other side is gone; what has come from it is still told first.
    lost: bool,
    /// Bits per second of the line.
    speed: u32,
    dtr: bool,
    /// When it was taken away.
    dtr_at: Option<u64>,
    command: Vec<u8>,
    too_long: bool,
    last: Vec<u8>,
    number: Vec<u8>,
    plus: u8,
    plus_at: u64,
    last_at: u64,
    /// The call, and when it began.
    course: Option<Course>,
    began: u64,
    result: Option<u8>,
    dial: Option<Vec<u8>>,
    hangup: bool,
    /// From the computer: before the line and behind it.
    out: VecDeque<u8>,
    out_at: u64,
    sent: Vec<u8>,
    /// From the other side, before the line, and all that is for the computer.
    coming: VecDeque<u8>,
    coming_at: u64,
    told: VecDeque<u8>,
}

fn upper(b: u8) -> u8 {
    match b {
        // Letters of a C64 with shift.
        0xC1..=0xDA => b - 0x80,
        _ => (b & 0x7F).to_ascii_uppercase(),
    }
}

impl Modem {
    pub fn new(hz: u32, port: u32) -> Self {
        Self {
            hz: hz.max(1),
            port,
            most: 0,
            sounds: false,
            telnet: true,
            set: Settings::default(),
            line: Line::Command,
            carrier: false,
            linked: false,
            lost: false,
            speed: 0,
            dtr: true,
            dtr_at: None,
            command: Vec::new(),
            too_long: false,
            last: Vec::new(),
            number: Vec::new(),
            plus: 0,
            plus_at: 0,
            last_at: 0,
            course: None,
            began: 0,
            result: None,
            dial: None,
            hangup: false,
            out: VecDeque::new(),
            out_at: 0,
            sent: Vec::new(),
            coming: VecDeque::new(),
            coming_at: 0,
            told: VecDeque::new(),
        }
    }

    pub fn set_clock(&mut self, hz: u32) {
        self.hz = hz.max(1);
    }

    /// `most`: bits per second of the line, 0: as many as the port has. `sounds`: a call is heard, and takes its time.
    pub fn set_line(&mut self, most: u32, sounds: bool) {
        (self.most, self.sounds) = (most, sounds);
    }

    /// The computer has set its port to this speed, or as near to one of the usual ones as its clock comes.
    pub fn set_port(&mut self, speed: u32) {
        const USUAL: [u32; 11] = [300, 1200, 2400, 4800, 9600, 14_400, 19_200, 31_250, 38_400, 57_600, 115_200];
        let is_near = |usual: &u32| usual.abs_diff(speed) <= usual / 40;
        self.port = USUAL.into_iter().find(is_near).unwrap_or(speed.max(1));
    }

    pub fn port(&self) -> u32 {
        self.port
    }

    fn micros(&self, ticks: u64) -> u64 {
        ticks / self.hz as u64 * 1_000_000 + ticks % self.hz as u64 * 1_000_000 / self.hz as u64
    }

    fn ticks(&self, micros: u64) -> u64 {
        micros / 1_000_000 * self.hz as u64 + (micros % 1_000_000 * self.hz as u64).div_ceil(1_000_000)
    }

    // ---- The side of the network.

    /// Everything since the last call.
    pub fn events(&mut self) -> Vec<Event> {
        let mut all = Vec::new();
        if !self.sent.is_empty() {
            all.push(Event::Data(core::mem::take(&mut self.sent)));
        }
        if core::mem::take(&mut self.hangup) {
            all.push(Event::Hangup);
        }
        // `ATHDT...`: the old call ends first. One that was given up before anybody knew of it isn't here.
        if let Some(number) = self.dial.take() {
            all.push(Event::Dial(number.iter().map(|b| *b as char).collect()));
        }
        all
    }

    /// What became of the call.
    pub fn connected(&mut self, result: Result<(), Fail>, now: u64) {
        if self.line != Line::Dialing || self.result.is_some() {
            // Nobody waits for it any more.
            self.hangup |= result.is_ok();
            return;
        }
        let (code, met) = match result {
            Ok(()) => (1, Met::Up),
            Err(Fail::Busy) => (7, Met::Busy),
            Err(Fail::NoAnswer) => (8, Met::Nobody),
            Err(Fail::Wrong) => (3, Met::Wrong),
            Err(Fail::NoCarrier) => (3, Met::Not),
        };
        self.linked = result.is_ok();
        self.result = Some(code);
        let at = self.micros(now.saturating_sub(self.began));
        if let Some(course) = &mut self.course {
            course.tell(met, at);
        }
        self.poll(now);
    }

    /// What has come from the other side; it waits here until the line has brought it.
    pub fn receive(&mut self, data: &[u8], now: u64) {
        if self.linked && !self.lost {
            if self.coming.is_empty() {
                self.coming_at = self.coming_at.max(now);
            }
            self.coming.extend(data);
            self.poll(now);
        }
    }

    /// Bytes that may still come: no more is to be fetched.
    pub fn room(&self) -> usize {
        ROOM.saturating_sub(self.coming.len())
    }

    /// The other side has hung up.
    pub fn carrier_lost(&mut self, now: u64) {
        self.lost |= self.linked;
        self.poll(now);
    }

    /// The machine goes on from a state: whoever was on the line then isn't any more.
    pub fn forget_call(&mut self, now: u64) {
        let was = self.carrier || self.line == Line::Dialing;
        self.hang_up();
        self.told.clear();
        self.hangup = false;
        if was {
            self.say(3, "NO CARRIER");
        }
        self.poll(now);
    }

    /// Whether the other side is to be asked in telnet, and bytes of it are doubled (`ATNET0`: they are not).
    pub fn has_telnet(&self) -> bool {
        self.telnet
    }

    /// `None`: nothing is heard now.
    pub fn sounding(&self, now: u64) -> Option<Sounding> {
        if self.set.speaker == 0 || !self.sounds {
            return None;
        }
        let loud = [0.35, 0.35, 0.6, 1.0][(self.set.loud & 3) as usize];
        let now = self.micros(now.saturating_sub(self.began));
        let course = self.course.filter(|c| c.ends_at().is_none_or(|end| now < end));
        let is_on = course.is_some() || self.set.speaker == 2 && self.carrier;
        is_on.then_some(Sounding { course, speed: self.speed, is_shy: self.set.speaker == 3, now, loud })
    }

    // ---- The side of the computer.

    pub fn lines(&self) -> Lines {
        Lines { carrier: self.carrier || self.set.carrier == 0, ready: true, clear: self.out.len() < WAIT }
    }

    pub fn is_dialing(&self) -> bool {
        self.line == Line::Dialing
    }

    pub fn carrier(&self) -> bool {
        self.carrier
    }

    /// It takes commands, and none was begun.
    pub fn is_fresh(&self) -> bool {
        self.line == Line::Command && self.command.is_empty()
    }

    /// Bytes that wait for the computer.
    pub fn waiting(&self) -> usize {
        self.told.len()
    }

    pub fn take(&mut self, now: u64) -> Option<u8> {
        let b = self.told.pop_front();
        self.poll(now);
        b
    }

    /// Whether the computer is ready.
    pub fn set_dtr(&mut self, on: bool, now: u64) {
        if on != self.dtr {
            self.dtr = on;
            self.dtr_at = (!on).then_some(now);
        }
        self.poll(now);
    }

    /// A byte of the computer.
    pub fn put(&mut self, b: u8, now: u64) {
        // What is due before it comes first.
        self.poll(now);
        match self.line {
            Line::Online => {
                let escape = self.set.registers[2];
                let guard = self.guard();
                let quiet = now.saturating_sub(self.last_at) >= guard;
                let follows = self.plus > 0 && self.plus < 3 && now.saturating_sub(self.plus_at) < guard;
                (self.plus, self.plus_at) = if b == escape && escape < 128 && (self.plus == 0 && quiet || follows) { (self.plus + 1, now) } else { (0, self.plus_at) };
                self.last_at = now;
                if self.out.len() < FULL {
                    if self.out.is_empty() {
                        self.out_at = self.out_at.max(now);
                    }
                    self.out.push_back(b);
                }
            }
            // The LF of a CR LF is no reason to give up.
            Line::Dialing if b & 0x7F == self.set.registers[4] => (),
            Line::Dialing => {
                self.hang_up();
                self.say(3, "NO CARRIER");
            }
            Line::Command => self.letter(b, now),
        }
        self.poll(now);
    }

    fn guard(&self) -> u64 {
        self.hz as u64 * self.set.registers[12].max(1) as u64 / 50
    }

    /// One byte on the line: a start, eight bits, a stop.
    fn byte(&self) -> u64 {
        (self.hz as u64 * 10 / self.speed.max(1) as u64).max(1)
    }

    /// Does what is due. Call it at [`Modem::next`] at the latest.
    pub fn poll(&mut self, now: u64) {
        if let Some(at) = self.dtr_at
            && now >= at + self.ticks(self.set.registers[25] as u64 * 10_000)
        {
            self.dtr_at = None;
            self.is_alone();
        }
        if self.plus == 3 && now >= self.plus_at + self.guard() {
            self.plus = 0;
            if self.line == Line::Online {
                self.line = Line::Command;
                self.say(0, "OK");
            }
        }
        if let Some(code) = self.result
            && now >= self.known_at()
        {
            self.result = None;
            self.is_through(code, now);
        }
        if self.course.as_ref().is_some_and(|c| c.ends_at().is_some_and(|end| now >= self.began + self.ticks(end))) && self.result.is_none() {
            self.course = None;
        }
        if self.carrier {
            let byte = self.byte();
            while now >= self.out_at && let Some(b) = self.out.pop_front() {
                self.sent.push(b);
                self.out_at += byte;
            }
            while self.line == Line::Online && self.told.len() < TAKEN && now >= self.coming_at && let Some(b) = self.coming.pop_front() {
                self.told.push_back(b);
                self.coming_at += byte;
            }
            if self.lost && (self.coming.is_empty() || self.line != Line::Online) {
                self.hang_up();
                self.hangup = false;
                self.say(3, "NO CARRIER");
            }
        }
    }

    /// When the result of a call is told.
    fn known_at(&self) -> u64 {
        self.course.as_ref().map_or(0, |c| c.is_known_at().map_or(u64::MAX, |at| self.began + self.ticks(at)))
    }

    /// When something is due, in the caller's ticks; `u64::MAX`: nothing.
    pub fn next(&self) -> u64 {
        let due = |is: bool, at: u64| if is { at } else { u64::MAX };
        [
            self.dtr_at.map_or(u64::MAX, |at| at + self.ticks(self.set.registers[25] as u64 * 10_000)),
            due(self.plus == 3, self.plus_at + self.guard()),
            due(self.result.is_some(), self.known_at()),
            due(self.carrier && !self.out.is_empty(), self.out_at),
            due(self.carrier && self.line == Line::Online && !self.coming.is_empty() && self.told.len() < TAKEN, self.coming_at),
        ].into_iter().min().unwrap_or(u64::MAX)
    }

    fn is_through(&mut self, code: u8, now: u64) {
        if code != 1 {
            self.line = Line::Command;
            // Only those who listen for them know these tones.
            match code {
                7 if self.set.more > 2 => self.say(7, "BUSY"),
                8 if self.set.more > 2 => self.say(8, "NO ANSWER"),
                _ => self.say(3, "NO CARRIER"),
            }
            return;
        }
        (self.carrier, self.line, self.last_at, self.plus) = (true, Line::Online, now, 0);
        (self.out_at, self.coming_at) = (now, now);
        self.say_connected();
    }

    /// The computer isn't ready any more.
    fn is_alone(&mut self) {
        let was = self.carrier || self.line == Line::Dialing;
        match self.set.gone {
            0 => (),
            1 if self.line == Line::Online => {
                self.line = Line::Command;
                self.say(0, "OK");
            }
            1 => (),
            gone => {
                if was {
                    self.hang_up();
                }
                if gone == 3 {
                    self.set = Settings::default();
                }
            }
        }
    }

    fn hang_up(&mut self) {
        self.hangup |= self.dial.take().is_none() && (self.linked && !self.lost || self.line == Line::Dialing);
        (self.carrier, self.linked, self.lost, self.line, self.plus) = (false, false, false, Line::Command, 0);
        (self.course, self.result) = (None, None);
        self.out.clear();
        self.coming.clear();
    }

    // ---- What it says.

    fn write(&mut self, text: &str) {
        self.told.extend(text.bytes());
    }

    /// Between two ends of a line.
    fn row(&mut self, text: &str) {
        let [cr, lf] = [self.set.registers[3], self.set.registers[4]];
        self.told.extend([cr, lf]);
        self.write(text);
        self.told.extend([cr, lf]);
    }

    fn say(&mut self, code: u8, text: &str) {
        if self.set.quiet {
        } else if self.set.verbose {
            self.row(text);
        } else {
            self.write(&code.to_string());
            self.told.push_back(self.set.registers[3]);
        }
    }

    fn say_connected(&mut self) {
        let code = match self.speed {
            _ if self.set.more == 0 => 1,
            1200 => 5,
            2400 => 10,
            4800 => 11,
            9600 => 12,
            14_400 => 13,
            19_200 => 14,
            7200 => 15,
            12_000 => 16,
            57_600 => 18,
            115_200 => 19,
            28_800 => 24,
            33_600 => 27,
            38_400 => 28,
            _ => 1,
        };
        if self.set.more == 0 || self.speed <= 300 { self.say(1, "CONNECT") } else { self.say(code, &format!("CONNECT {}", self.speed)) }
    }

    // ---- What it is told.

    fn letter(&mut self, b: u8, now: u64) {
        if self.set.echo {
            self.told.push_back(b);
        }
        let c = b & 0x7F;
        // A/ does the last one again, without waiting for the end of a line.
        let again = c == b'/' && self.command.len() == 1 && upper(self.command[0]) == b'A';
        if again || c == self.set.registers[3] {
            let line = if again { self.last.clone() } else { core::mem::take(&mut self.command) };
            self.command.clear();
            if core::mem::take(&mut self.too_long) {
                return self.say(4, "ERROR");
            }
            self.run(line, now);
        } else if c == self.set.registers[5] || matches!(c, 0x14 | 0x7F) {
            self.command.pop();
        } else if c >= b' ' {
            if self.command.len() < LONGEST {
                self.command.push(b);
            } else {
                self.too_long = true;
            }
        }
    }

    fn run(&mut self, line: Vec<u8>, now: u64) {
        let all: Vec<u8> = line.iter().map(|b| upper(*b)).collect();
        // Before it there may be anything; without it nobody meant the modem.
        let Some(at) = all.windows(2).position(|w| w == b"AT") else { return };
        let mut words = Words(&all[at + 2..]);
        while let Some(c) = words.letter() {
            let done = match c {
                b' ' => true,
                b'D' => {
                    let from = line.len() - words.0.len();
                    self.last.clone_from(&line);
                    return self.dial(&line[from..], now);
                }
                b'A' => {
                    // Nobody calls here.
                    return self.say(3, "NO CARRIER");
                }
                b'O' => {
                    words.number();
                    if !self.carrier {
                        false
                    } else {
                        (self.line, self.last_at, self.plus, self.coming_at) = (Line::Online, now, 0, self.coming_at.max(now));
                        return self.say_connected();
                    }
                }
                _ => self.command(c, &mut words),
            };
            if !done {
                self.last = line;
                return self.say(4, "ERROR");
            }
        }
        self.last = line;
        self.say(0, "OK");
    }

    /// False: there is no such command.
    fn command(&mut self, c: u8, words: &mut Words) -> bool {
        // Nothing behind a letter is 0.
        let switch = |words: &mut Words, to: &mut bool| {
            let n = words.number().unwrap_or(0);
            if n < 2 {
                *to = n == 1;
            }
            n < 2
        };
        let level = |words: &mut Words, to: &mut u8, most: u32| {
            let n = words.number().unwrap_or(0);
            if n <= most {
                *to = n as u8;
            }
            n <= most
        };
        match c {
            b'E' => switch(words, &mut self.set.echo),
            b'V' => switch(words, &mut self.set.verbose),
            b'Q' => switch(words, &mut self.set.quiet),
            b'X' => level(words, &mut self.set.more, 4),
            b'M' => level(words, &mut self.set.speaker, 3),
            b'L' => level(words, &mut self.set.loud, 3),
            b'T' => {
                self.set.pulse = false;
                true
            }
            b'P' => {
                self.set.pulse = true;
                true
            }
            b'Z' => {
                words.number();
                if self.carrier {
                    self.hang_up();
                }
                self.set = Settings::default();
                true
            }
            b'H' => {
                // H1 lifts the receiver, and nothing follows.
                if words.number().unwrap_or(0) == 0 && self.carrier {
                    self.hang_up();
                }
                true
            }
            b'I' => {
                let text = match words.number().unwrap_or(0) {
                    0 => "FLYBACK MODEM".into(),
                    3 => format!("{} BIT/S AT THE PORT, TELNET {}", self.port, if self.telnet { "ON" } else { "OFF" }),
                    _ => return true,
                };
                let [cr, lf] = [self.set.registers[3], self.set.registers[4]];
                self.told.extend([cr, lf]);
                self.write(&text);
                true
            }
            b'S' => self.register(words),
            b'N' if words.0.starts_with(b"ET") => {
                words.0 = &words.0[2..];
                switch(words, &mut self.telnet)
            }
            b'&' => {
                let Some(c) = words.letter() else { return false };
                match c {
                    b'C' => level(words, &mut self.set.carrier, 1),
                    b'D' => level(words, &mut self.set.gone, 3),
                    b'S' => level(words, &mut self.set.ready, 1),
                    b'F' => {
                        words.number();
                        self.set = Settings::default();
                        true
                    }
                    // As modems of U.S. Robotics have it.
                    b'N' => {
                        let n = words.number().unwrap_or(0) as usize;
                        const SPEEDS: [u8; 17] = [0, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19];
                        SPEEDS.get(n).inspect(|r| self.set.registers[37] = **r).is_some()
                    }
                    _ => {
                        words.number();
                        c.is_ascii_uppercase()
                    }
                }
            }
            // For other kinds of modems: there is nothing to be done here.
            b'\\' | b'%' => {
                let is_letter = words.letter().is_some_and(|c| c.is_ascii_uppercase());
                words.number();
                is_letter
            }
            b'B' | b'C' | b'F' | b'G' | b'J' | b'K' | b'N' | b'U' | b'W' | b'Y' => {
                words.number();
                true
            }
            _ => false,
        }
    }

    fn register(&mut self, words: &mut Words) -> bool {
        let n = words.number().unwrap_or(0) as usize;
        let Some(now) = self.set.registers.get(n).copied() else {
            // One that isn't here is taken, and says 0.
            return match words.0.first() {
                Some(b'=') => {
                    words.0 = &words.0[1..];
                    words.number();
                    n < 256
                }
                Some(b'?') => {
                    words.0 = &words.0[1..];
                    self.write("\r\n000");
                    n < 256
                }
                _ => n < 256,
            };
        };
        match words.0.first() {
            Some(b'=') => {
                words.0 = &words.0[1..];
                let v = words.number().unwrap_or(0);
                if v < 256 {
                    self.set.registers[n] = v as u8;
                }
                v < 256
            }
            Some(b'?') => {
                words.0 = &words.0[1..];
                let [cr, lf] = [self.set.registers[3], self.set.registers[4]];
                self.told.extend([cr, lf]);
                self.write(&format!("{now:03}"));
                true
            }
            _ => true,
        }
    }

    /// `T` and `P` say how; `L` is the last number again.
    fn dial(&mut self, rest: &[u8], now: u64) {
        let mut number: Vec<u8> = rest.iter().map(|b| upper(*b).to_ascii_lowercase()).filter(|b| !matches!(b, b'"' | b';' | b'@' | b'!')).collect();
        match number.trim_ascii_start().first() {
            Some(c @ (b't' | b'p')) => {
                self.set.pulse = *c == b'p';
                number = number.trim_ascii_start()[1..].into();
            }
            Some(b'l') if number.trim_ascii().len() == 1 => number.clone_from(&self.number),
            _ => (),
        }
        let number = number.trim_ascii().to_vec();
        if number.is_empty() || self.carrier {
            return self.say(4, "ERROR");
        }
        let speed = [self.port, self.most, BY_REGISTER.get(self.set.registers[37] as usize).copied().unwrap_or(0)].into_iter().filter(|s| *s > 0).min().unwrap_or(300);
        (self.speed, self.line, self.began, self.result) = (speed, Line::Dialing, now, None);
        let text: String = number.iter().map(|b| *b as char).collect();
        // With its speaker off nobody would know what it waits for.
        self.course = (self.sounds && self.set.speaker > 0).then(|| Course::new(&text, self.set.pulse, speed));
        self.number.clone_from(&number);
        self.dial = Some(number);
    }

    // ---- States.

    /// All of it, for a state of the machine.
    pub fn save(&self) -> Vec<u8> {
        let mut k = Keeper::Out(Vec::new());
        self.clone().keep(&mut k);
        let Keeper::Out(out) = k else { return Vec::new() };
        out
    }

    /// Goes on from what [`Modem::save`] gave. False: it is damaged, and nothing has changed.
    pub fn load(&mut self, from: &[u8]) -> bool {
        let mut new = self.clone();
        let mut k = Keeper::In(from);
        new.keep(&mut k);
        let is_good = matches!(k, Keeper::In([]));
        if is_good {
            *self = new;
        }
        is_good
    }
}

/// How long a call to somebody who is there takes until both are through, in microseconds, without the number.
pub fn shaking_hands(speed: u32) -> u64 {
    Standard::of(speed).long()
}

struct Words<'a>(&'a [u8]);

impl Words<'_> {
    fn letter(&mut self) -> Option<u8> {
        let (c, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*c)
    }

    fn number(&mut self) -> Option<u32> {
        let n = self.0.iter().take_while(|b| b.is_ascii_digit()).count();
        let (digits, rest) = self.0.split_at(n);
        self.0 = rest;
        (n > 0).then(|| digits.iter().fold(0u32, |v, d| v.saturating_mul(10).saturating_add((d - b'0') as u32)))
    }
}

/// So much time no machine has seen: a state with more is damaged, and nothing overflows with less.
const FAR: u64 = 1 << 60;

impl Keep for Modem {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { hz: _, port, most: _, sounds: _, telnet, set, line, carrier, linked, lost, speed, dtr, dtr_at, command, too_long, last, number, plus, plus_at, last_at, course, began, result, dial, hangup, out, out_at, sent, coming, coming_at, told } = self;
        let Settings { echo, verbose, quiet, more, speaker, loud, carrier: shows, ready, gone, pulse, registers } = set;
        port.keep(k);
        for b in [telnet, echo, verbose, quiet, pulse, carrier, linked, lost, dtr, too_long, hangup] {
            b.keep(k);
        }
        for b in [more, speaker, loud, shows, ready, gone, plus] {
            b.keep(k);
            k.refuse_if(*b > 4);
        }
        registers.keep(k);
        const LINES: [Line; 3] = [Line::Command, Line::Dialing, Line::Online];
        let mut n = LINES.iter().position(|l| l == line).unwrap_or(0) as u8;
        n.keep(k);
        k.refuse_if(n > 2);
        *line = LINES[(n as usize).min(2)];
        speed.keep(k);
        dtr_at.keep(k);
        for list in [command, last, number, sent] {
            list.keep(k);
        }
        for at in [plus_at, last_at, began, out_at, coming_at] {
            at.keep(k);
            k.refuse_if(*at > FAR);
        }
        k.refuse_if(dtr_at.is_some_and(|at| at > FAR));
        course.keep(k);
        result.keep(k);
        dial.keep(k);
        for list in [out, coming, told] {
            list.keep(k);
        }
    }
}
