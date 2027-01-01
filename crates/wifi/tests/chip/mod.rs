//! A made-up chip, as far as this crate looks at one: the commands of the bus, its memory, and a firmware that answers. It can be asked to be a bad one.

use flyback_wifi::{Answer, Fault, Order, Slot};
use std::{cell::RefCell, collections::{HashMap, VecDeque}, rc::Rc, task::Poll};

pub const NAME: &str = "Lighthouse";
pub const PASSWORD: &str = "a made-up one";
const MEMORY: u32 = 0x19_8000;
const MEMORY_SIZE: usize = 0xC_8000;
const CORE: u32 = 0x1800_4000;
const PROCESSOR: u32 = 0x1810_2000;

pub type Spoiler = Box<dyn FnMut(&mut Vec<u8>)>;

pub struct Chip {
    pub now: u64,
    pub revision: u32,
    /// Its firmware keeps quiet from now on, or says that it has stopped.
    pub is_deaf: bool,
    /// The bus works, but nothing comes any more.
    pub is_mute: bool,
    /// Its radio is off.
    pub is_down: bool,
    /// What it was told of saving power.
    pub saves: Option<u8>,
    /// The open network lets everybody in.
    pub has_open: bool,
    pub has_halted: bool,
    /// It can't do the handshake.
    pub lacks_keys: bool,
    /// Turns something that goes to the host into something else.
    pub spoils: Option<Spoiler>,
    /// The next so many commands fail like this.
    pub fails: VecDeque<Option<Fault>>,
    pub power: Vec<bool>,
    pub memory: Vec<u8>,
    registers: HashMap<u32, u32>,
    bytes: HashMap<(u8, u32), u8>,
    pub frames: VecDeque<Vec<u8>>,
    /// Each of them comes after an answer: its kind, and what is in it.
    pub more: Vec<Vec<u8>>,
    /// The rest of the one that is being read.
    rest: Vec<u8>,
    number: u8,
    /// Names of variables and numbers of commands, in the order in which they came.
    pub asked: Vec<String>,
    pub sent: Vec<Vec<u8>>,
    password: Vec<u8>,
    closed: bool,
    pub countries: Vec<u8>,
    runs: bool,
    order: Option<Order>,
}

impl Chip {
    pub fn new() -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            now: 0, revision: 6, is_deaf: false, is_mute: false, is_down: true, saves: None, has_open: false, has_halted: false, lacks_keys: false, spoils: None, fails: VecDeque::new(), power: vec![], memory: vec![0xEE; MEMORY_SIZE], registers: HashMap::new(),
            bytes: HashMap::new(), frames: VecDeque::new(), more: vec![], rest: vec![], number: 0, asked: vec![], sent: vec![], password: vec![], closed: false, countries: vec![], runs: false, order: None,
        }))
    }

    fn frame(&mut self, channel: u8, body: &[u8]) {
        if self.is_mute {
            return;
        }
        let len = (12 + body.len()) as u16;
        let [a, b] = len.to_le_bytes();
        let mut frame = vec![a, b, !a, !b, self.number, channel, 0, 12, 0, self.number.wrapping_add(16), 0, 0];
        // The host's numbers go as fast as ours, near enough for the credit.
        self.number = self.number.wrapping_add(1);
        frame.extend_from_slice(body);
        self.frames.push_back(frame);
    }

    pub fn event(&mut self, kind: u32, status: u32, reason: u32, flags: u16, data: &[u8]) {
        let mut body = vec![0x20, 0, 0, 0];
        body.extend([0; 12]);
        body.extend([0x88, 0x6C, 0, 0, 0, 0, 0, 0, 0x10, 0x18, 0, 1]);
        body.extend(2u16.to_be_bytes());
        body.extend(flags.to_be_bytes());
        for word in [kind, status, reason, 0, data.len() as u32] {
            body.extend(word.to_be_bytes());
        }
        body.resize(body.len() + 6 + 16 + 2, 0);
        body.extend_from_slice(data);
        self.frame(1, &body);
    }

    pub fn network(&mut self, data: &[u8]) {
        self.frame(2, &[&[0x20, 0, 0, 0], data].concat());
    }

    /// One network, as a scan tells it.
    fn found(&mut self, name: &str, closed: bool, strength: i16) {
        let mut one = vec![0; 128];
        one[0..4].copy_from_slice(&109u32.to_le_bytes());
        one[16..18].copy_from_slice(&(if closed { 0x10u16 } else { 0 }).to_le_bytes());
        one[18] = name.len() as u8;
        one[19..19 + name.len()].copy_from_slice(name.as_bytes());
        one[72..74].copy_from_slice(&0x1006u16.to_le_bytes());
        one[78..80].copy_from_slice(&strength.to_le_bytes());
        one[116..118].copy_from_slice(&128u16.to_le_bytes());
        let lock: &[u8] = if closed { &[48, 20, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 2, 0, 0] } else { &[] };
        one[120..124].copy_from_slice(&(lock.len() as u32).to_le_bytes());
        one.extend_from_slice(lock);
        let len = one.len() as u32;
        one[4..8].copy_from_slice(&len.to_le_bytes());
        let all = [&(len + 12).to_le_bytes()[..], &[0; 6], &1u16.to_le_bytes(), &one].concat();
        self.event(69, 8, 0, 0, &all);
    }

    fn came(&mut self, frame: &[u8]) {
        let len = usize::from(u16::from_le_bytes([frame[0], frame[1]]));
        assert_eq!(u16::from_le_bytes([frame[2], frame[3]]), !(len as u16));
        let body = &frame[usize::from(frame[7])..len];
        if frame[5] == 2 {
            self.sent.push(body[4 + 4 * usize::from(body[3])..].to_vec());
            return;
        }
        if self.is_deaf {
            return;
        }
        let word = |at: usize| u32::from_le_bytes(body[at..at + 4].try_into().unwrap());
        let (command, flags, data) = (word(0), word(8), &body[16..]);
        let (name, value) = match command {
            262 | 263 => {
                let end = data.iter().position(|b| *b == 0).unwrap();
                (String::from_utf8(data[..end].to_vec()).unwrap(), &data[end + 1..])
            }
            _ => (command.to_string(), data),
        };
        let mut answer = vec![0; data.len()];
        let mut status = 0i32;
        let mut then: Vec<(u32, u32, u32)> = vec![];
        let mut scans = false;
        match &*name {
            "clmload" => self.countries.extend_from_slice(&value[12..]),
            "cur_etheraddr" => answer[..6].copy_from_slice(&[2, 0, 0, 0, 0, 7]),
            "ver" => answer[..9].copy_from_slice(b"wl0: 7\n\0\0"),
            "sup_wpa" if self.lacks_keys => status = -23,
            "2" => self.is_down = false,
            "3" => self.is_down = true,
            "escan" | "26" | "86" if self.is_down => status = -4,
            "86" => self.saves = Some(value[0]),
            "escan" => scans = true,
            "268" => self.password = value[4..4 + usize::from(value[0])].to_vec(),
            "134" => self.closed = value[0] != 0,
            "26" => match &value[4..4 + usize::from(value[0])] {
                b"Harbour" if self.has_open => then.push((0, 0, 0)),
                n if n != NAME.as_bytes() => then.push((0, 3, 0)),
                _ if !self.closed => then.push((0, 0, 0)),
                _ if self.password == PASSWORD.as_bytes() => then.extend([(46, 4, 0), (0, 0, 0), (46, 6, 0)]),
                _ => then.extend([(0, 0, 0), (46, 8, 15)]),
            },
            _ => {}
        }
        self.asked.push(name);
        let head: Vec<u8> = [command, answer.len() as u32, flags | u32::from(status != 0), status as u32].iter().flat_map(|w| w.to_le_bytes()).collect();
        self.frame(0, &[head, answer].concat());
        if let Some([kind, body @ ..]) = self.more.pop().as_deref() {
            self.frame(*kind, body);
        }
        then.iter().for_each(|(kind, status, reason)| self.event(*kind, *status, *reason, 0, &[]));
        if scans {
            self.found(NAME, true, -50);
            self.found("Harbour", false, -70);
            self.event(69, 0, 0, 0, &[]);
        }
    }

    fn get(&self, part: u8, at: u32) -> u8 {
        let was = self.bytes.get(&(part, at)).copied().unwrap_or(0);
        match (part, at) {
            (0, 3) => self.bytes.get(&(0, 2)).copied().unwrap_or(0) & if self.runs { 6 } else { 2 },
            (0, 0x13) => was | 1,
            // Its clock is there as soon as it is asked for.
            (1, 0x1000E) => was | if self.runs { 0xC0 } else { 0x40 },
            _ => was,
        }
    }

    fn inside(&self, at: u32) -> u32 {
        u32::from(self.get(1, 0x1000A)) << 8 | u32::from(self.get(1, 0x1000B)) << 16 | u32::from(self.get(1, 0x1000C)) << 24 | at & 0x7FFF
    }

    fn load(&mut self, at: u32) -> u32 {
        if let Some(bytes) = self.memory.get(at.wrapping_sub(MEMORY) as usize..).filter(|_| at >= MEMORY).and_then(|m| m.first_chunk()) {
            return u32::from_le_bytes(*bytes);
        }
        let was = self.registers.get(&at).copied().unwrap_or(0);
        match at {
            0x1800_0000 => 0x4345 | self.revision << 16,
            at if at == CORE + 0x20 => was | if self.has_halted { 0x80 } else { 0 } | if self.frames.is_empty() { 0 } else { 0x40 },
            at if at == CORE + 0x4C => if self.has_halted { 0x10 } else { 0 },
            _ => was,
        }
    }

    fn store(&mut self, at: u32, value: u32) {
        if let Some(bytes) = self.memory.get_mut(at.wrapping_sub(MEMORY) as usize..).filter(|_| at >= MEMORY).and_then(|m| m.first_chunk_mut()) {
            *bytes = value.to_le_bytes();
            return;
        }
        if at == CORE + 0x20 {
            return;
        }
        self.registers.insert(at, value);
        // It runs once its processor isn't halted any more, and has its first word.
        if at == PROCESSOR + 0x408 && value == 1 && self.registers.contains_key(&0) && !self.runs {
            self.runs = true;
            // It says first how much may be sent.
            self.frame(1, &[]);
        }
    }

    fn done(&mut self, order: Order, data: &mut [u8]) -> Result<u32, Fault> {
        if let Some(Some(fault)) = self.fails.pop_front() {
            return Err(fault);
        }
        let a = order.argument;
        let (writes, part, at) = (a >> 31 != 0, (a >> 28 & 7) as u8, a >> 9 & 0x1FFFF);
        match order.index {
            5 => return Ok(0xA0FF_FF00),
            3 => return Ok(0x0001_0000),
            52 if writes => drop(self.bytes.insert((part, at), a as u8)),
            52 => return Ok(0x1000 | u32::from(self.get(part, at))),
            53 => {
                assert_eq!(data.len(), order.data.map(|d| usize::from(d.size) * usize::from(d.count)).unwrap());
                match (part, writes) {
                    (1, _) => {
                        for (i, word) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            let at = self.inside(at) + 4 * i as u32;
                            if writes { self.store(at, u32::from_le_bytes(*word)) } else { *word = self.load(at).to_le_bytes() }
                        }
                    }
                    (_, true) => self.came(data),
                    (_, false) => {
                        if self.rest.is_empty() {
                            self.rest = self.frames.pop_front().unwrap_or_default();
                            self.rest.resize(self.rest.len().next_multiple_of(64).max(64), 0);
                            if let Some(spoils) = &mut self.spoils {
                                spoils(&mut self.rest);
                            }
                        }
                        let len = self.rest.len().min(data.len());
                        data[..len].copy_from_slice(&self.rest[..len]);
                        // What isn't fetched with the next one is gone: a real one throws it away when it is told so.
                        self.rest.drain(..len);
                    }
                }
            }
            _ => {}
        }
        if part == 0 && at == 6 {
            self.rest.clear();
        }
        Ok(0x1000)
    }

}

pub struct Line(pub Rc<RefCell<Chip>>);

impl Slot for Line {
    fn now(&self) -> u64 {
        self.0.borrow().now
    }

    fn power(&mut self, on: bool) {
        self.0.borrow_mut().power.push(on);
    }

    fn speed(&mut self, hz: u32, _: bool) {
        assert!(hz <= 50_000_000);
    }

    fn begin(&mut self, order: &Order) {
        assert!(order.index == 53 || order.data.is_none());
        assert!(order.index != 0 || order.answer == Answer::None);
        self.0.borrow_mut().order = Some(*order);
    }

    fn step(&mut self, data: &mut [u8]) -> Poll<Result<u32, Fault>> {
        let mut chip = self.0.borrow_mut();
        chip.now += 5;
        let order = chip.order.take().unwrap();
        Poll::Ready(chip.done(order, data))
    }

    fn calls(&self) -> bool {
        !self.0.borrow().frames.is_empty()
    }

    fn has_time(&self) -> bool {
        true
    }
}
