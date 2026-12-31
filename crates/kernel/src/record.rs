//! Pictures and sound on their way to a PC that records them (docs/record.md): the hardware's side of crates/record, all of it on core 0, in
//! small pieces, one in every turn of the main loop.
//!
//! What waits for the network lies in a large piece of RAM of its own, so that a recording can begin with the first picture, long before there
//! is a network: the kernel before leaves a note for that.

use crate::{audio::Audio, display::{self, Display, Pulled}, mmu, post, osd::Private, println, rng, time};
use alloc::{string::{String, ToString}, vec, vec::Vec};
use core::ops::Range;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use luneo_beam_home::Door;
use luneo_beam_proto::Mode;
use luneo_beam_record::{Answer, Ask, CHALLENGE, HELLO, MOST_PIXELS, Note, PIECE, PORT, Recorder, SECRET, Screen, Sealer, Shape, Vsync, is_hello};
use luneo_beam_remote::Remote;
use smoltcp::iface::{SocketHandle, SocketSet};
use smoltcp::socket::tcp::{Socket, SocketBuffer, State};
use smoltcp::time::Duration;

/// RAM that nothing else uses: behind the first GiB, and what a Pi with only that has left. post.rs tests what nobody has taken.
const LARGE: Range<usize> = 0x4000_0000..0x6000_0000;
const SMALL: Range<usize> = crate::heap::TOOLS;
/// Between the log and the parking loop. Outlives a restart, as the log does.
const NOTE: usize = 0x0F04_0000;

const SEND: usize = 256 << 10;
/// Whoever wanted a recording has to come for it.
const LATE_US: u64 = 120_000_000;
/// For the answer to our random bytes.
const HELLO_US: u64 = 3_000_000;
const GONE: Duration = Duration::from_secs(10);
const ALIVE: Duration = Duration::from_secs(2);
/// Longest time for sealing in one turn, and packets for the network at most.
const SEAL_US: u64 = 200;
const PACKETS: usize = 24;
const LOG_US: u64 = 10_000_000;

static TAKEN: AtomicBool = AtomicBool::new(false);

fn region() -> Range<usize> {
    if post::size() >= LARGE.end { LARGE } else { SMALL }
}

/// Whether recordings go where tools have their memory: then there is either one or the other.
pub fn shares_with_tools() -> bool {
    region() == SMALL
}

/// The RAM that a recording has right now.
pub fn taken() -> Option<Range<usize>> {
    TAKEN.load(Relaxed).then(region)
}

/// Where the PC is.
enum Line {
    Waits,
    /// It was asked for the proof that it has the key; so much of it is there.
    Asked { challenge: [u8; CHALLENGE], answer: [u8; HELLO], len: usize, since: u64 },
    Open(Sealer),
}

struct Running {
    recorder: Recorder<'static>,
    secret: [u8; SECRET],
    /// The SSH key of the PC, and its name.
    who: [u8; 32],
    name: String,
    line: Line,
    /// Sealed, on its way to the socket.
    out: Vec<u8>,
    sent: usize,
    begun: u64,
    /// The last event was said.
    ends: bool,
    logged: u64,
    /// Since then: microseconds of sealing, and the longest turn of it; bytes.
    seal_us: u64,
    seal_longest: u64,
    bytes: u64,
}

pub struct Tape {
    running: Option<Running>,
    /// Added with the first recording: its memory stays.
    socket: Option<SocketHandle>,
    shape: Shape,
    /// Of the signal the shape is for.
    signals: u32,
    pages: Pages,
    restart: bool,
}

/// The screen for the recorder, for one turn.
struct Tv<'a> {
    display: &'a mut Display,
    shape: Shape,
    /// What lies over the picture is only the sign that somebody controls this device: that isn't for the video.
    only_sign: bool,
    /// Where it is on each page, if there is more.
    private: &'a [Private; 2],
    pages: &'a mut Pages,
}

/// What is being packed: a page and the one over it, how far they were pulled down, before which still, and of which signal all of that is.
#[derive(Default)]
struct Pages {
    page: usize,
    over: Option<usize>,
    pulled: Pulled,
    still: u32,
    signals: u32,
}

fn signals(display: &Display) -> u32 {
    display.changes().map_or(0, |(_, signals)| signals)
}

impl Screen for Tv<'_> {
    fn shape(&self) -> Shape {
        self.shape
    }

    fn take(&mut self) {
        // QEMU has what is over it in the page already.
        let over = self.display.overlay().filter(|_| self.display.has_hardware() && !self.only_sign);
        let (pulled, still) = self.display.shown_pulled();
        *self.pages = Pages { page: self.display.shown(), over, pulled, still, signals: signals(self.display) };
    }

    fn stands(&self) -> bool {
        let p = &self.pages;
        p.signals == signals(self.display) && self.display.stands(p.page, p.over) && (p.pulled.lines == 0 || p.still == self.display.shown_pulled().1)
    }

    fn line(&mut self, y: usize, out: &mut [u32]) {
        let Pages { page, over, pulled, .. } = *self.pages;
        if !self.display.has_hardware() {
            return out.copy_from_slice(self.display.fb.seen(page, y));
        }
        self.display.seen_line(y, page, over, over.and_then(|over| self.private[over].as_deref()), pulled, out);
    }
}

/// How large a mode's picture is on a TV set that shows the standards' as they are meant: what a person has moved and stretched for their own set
/// makes up for that one.
fn shape(mode: Mode, period_ns: u64) -> Shape {
    let t = mode.timing();
    let (wide, high) = match mode {
        Mode::Scart(_) => {
            // 720 pixels of 13.5 MHz, and all lines of the standard that is next to it.
            const WIDE_NS: u64 = 53_333;
            let wide = t.h[0] as u64 * 1_000_000 / t.clock_khz as u64;
            let lines = if t.v[3] > 287 { 288 } else { 240 };
            (wide * 10_000 / WIDE_NS, t.v[0] as u64 * 10_000 / lines)
        }
        // 16:9, whatever the pixels are: as wide as the screen.
        _ => (10_000, 7500),
    };
    let part = |n: u64| n.clamp(1, 10_000) as u16;
    Shape { width: mode.width() as u16, height: mode.height() as u16, interlaced: t.interlaced, period_ns: period_ns as u32, wide: part(wide), high: part(high) }
}

/// What the kernel before has left, once.
fn take_note() -> Option<Note> {
    // SAFETY: free RAM, see NOTE; any bytes will do.
    let bytes = unsafe { core::ptr::read_volatile(NOTE as *const [u8; Note::LEN]) };
    write_note(&[0; Note::LEN]);
    Note::read(&bytes)
}

fn write_note(bytes: &[u8; Note::LEN]) {
    // SAFETY: as above.
    unsafe { core::ptr::write_volatile(NOTE as *mut [u8; Note::LEN], *bytes) };
    // A restart loses what is only in the cache.
    mmu::clean(NOTE, Note::LEN);
}

impl Running {
    /// Only while there is no other one: they all have the same memory.
    fn new(secret: [u8; SECRET], who: [u8; 32], name: String) -> Self {
        let region = region();
        TAKEN.store(true, Relaxed);
        // SAFETY: RAM that nothing else uses, mapped, and there is one of these at a time (`Tape`); any bits are numbers.
        let (before, ring) = unsafe {
            let before = core::slice::from_raw_parts_mut(region.start as *mut u32, MOST_PIXELS);
            let start = region.start + size_of_val(before);
            (before, core::slice::from_raw_parts_mut(start as *mut u8, region.end - start))
        };
        println!("record: for {name}, {} MB of memory", ring.len() >> 20);
        let now = time::micros();
        Self { recorder: Recorder::new(ring, before), secret, who, name, line: Line::Waits, out: Vec::new(), sent: 0, begun: now, ends: false, logged: now, seal_us: 0, seal_longest: 0, bytes: 0 }
    }

    fn end(&mut self, audio: &mut Audio) {
        if core::mem::replace(&mut self.ends, true) {
            return;
        }
        audio.tapped(true, |at, samples| self.recorder.sound(at, samples));
        let (samples, sum) = audio.tap_sum();
        audio.tap(false);
        self.log(time::micros());
        let end = self.recorder.end(samples, sum);
        crate::audio::tell(luneo_beam_synth::Event::Saved);
        println!("record: ends, {} pictures, {} of them dropped, {} samples, sum {:#018x}", end.shown, end.dropped, end.samples, end.sum);
    }

    fn log(&mut self, now: u64) {
        let (c, seconds) = (self.recorder.take_cost(), ((now - self.logged) / 1_000_000).max(1));
        let each = |n: u64| n / c.packed.max(1) as u64;
        println!(
            "record: {} pictures, {} packed in {} us each, {} dropped, longest turn {} us; {} KB each, at most {}; sent {} KB/s, sealing {} us a second, longest turn {} us; {} KB wait",
            c.shown, c.packed, each(c.took), c.dropped, c.longest, each(c.bytes) >> 10, c.largest >> 10, self.bytes / seconds >> 10, self.seal_us / seconds, self.seal_longest, self.recorder.ring().len() >> 10
        );
        (self.logged, self.seal_us, self.seal_longest, self.bytes) = (now, 0, 0, 0);
    }

    /// Hands the socket what it takes. True: there is nothing more.
    fn send(&mut self, socket: &mut Socket) -> bool {
        let Line::Open(sealer) = &mut self.line else { return false };
        let begin = time::micros();
        loop {
            if self.sent == self.out.len() {
                self.out.clear();
                self.sent = 0;
                let piece = self.recorder.ring().front(PIECE);
                let len = piece.len();
                if len == 0 || time::micros() - begin > SEAL_US {
                    break;
                }
                sealer.seal(piece, &mut self.out);
                self.recorder.ring().drop_front(len);
            }
            match socket.send_slice(&self.out[self.sent..]) {
                Ok(n @ 1..) => (self.sent, self.bytes) = (self.sent + n, self.bytes + n as u64),
                _ => break,
            }
        }
        let took = time::micros() - begin;
        self.seal_us += took;
        self.seal_longest = self.seal_longest.max(took);
        self.out.is_empty() && self.recorder.ring().is_empty()
    }

    /// `Some`: it is over, and why.
    fn network(&mut self, socket: &mut Socket, audio: &mut Audio) -> Option<&'static str> {
        let now = time::micros();
        match &mut self.line {
            Line::Waits => {
                if now > self.begun + LATE_US {
                    return Some("nobody came for it");
                }
                if !socket.is_open() {
                    let _ = socket.listen(PORT);
                } else if socket.may_send() {
                    let mut challenge = [0; CHALLENGE];
                    if !rng::fill(&mut challenge) {
                        return Some("no random numbers");
                    }
                    let _ = socket.send_slice(&challenge);
                    self.line = Line::Asked { challenge, answer: [0; HELLO], len: 0, since: now };
                }
            }
            Line::Asked { challenge, answer, len, since } => {
                if let Ok(n) = socket.recv_slice(&mut answer[*len..]) {
                    *len += n;
                }
                let is_whole = *len == HELLO;
                if is_whole && is_hello(&self.secret, challenge, answer) {
                    println!("record: {} is here, {} KB wait", self.name, self.recorder.ring().len() >> 10);
                    self.line = Line::Open(Sealer::new(&self.secret));
                } else if is_whole || now > *since + HELLO_US || !socket.may_recv() {
                    println!("record: somebody without the key was here");
                    socket.abort();
                    self.line = Line::Waits;
                }
            }
            Line::Open(_) => {
                if !socket.may_send() {
                    return Some("the connection is gone");
                }
                // Nothing it could say has a meaning any more, except that it hangs up.
                let _ = socket.recv(|bytes| (bytes.len(), ()));
                if !socket.may_recv() {
                    self.end(audio);
                }
                if self.send(socket) && self.ends {
                    socket.close();
                    return Some("all is sent");
                }
            }
        }
        None
    }
}

impl Tape {
    /// Before the first picture.
    pub fn new(audio: &mut Audio) -> Self {
        let mut tape = Self { running: None, socket: None, shape: Shape::default(), signals: 0, pages: Pages::default(), restart: false };
        if let Some(note) = take_note() {
            tape.begin(note.secret, note.who, "the PC that asked before the start".to_string(), audio);
        }
        tape
    }

    fn begin(&mut self, secret: [u8; SECRET], who: [u8; 32], name: String, audio: &mut Audio) {
        self.running = None;
        self.running = Some(Running::new(secret, who, name));
        audio.tap(true);
    }

    /// Who records, for people.
    pub fn name(&self) -> Option<&str> {
        self.running.as_ref().filter(|r| !r.ends).map(|r| &r.name[..])
    }

    /// Somebody wants the device to start again, for a recording from the beginning.
    pub fn take_restart(&mut self) -> bool {
        core::mem::take(&mut self.restart)
    }

    /// Call in every turn, right after `Display::vsync` and before anybody draws.
    pub fn look(&mut self, vsync: Option<display::Vsync>, (only_sign, private): (bool, &[Private; 2]), display: &mut Display, audio: &mut Audio) {
        let Some(running) = self.running.as_mut().filter(|r| !r.ends) else { return };
        audio.tapped(false, |at, samples| running.recorder.sound(at, samples));
        let Some((changes, signals)) = display.changes() else { return };
        if self.signals != signals {
            (self.signals, self.shape) = (signals, shape(display.mode(), display.period_ns()));
        }
        let is_simulated = !display.has_hardware();
        let mut tv = Tv { display, shape: self.shape, only_sign, private, pages: &mut self.pages };
        if let Some(v) = vsync {
            // QEMU has no fields: there they take turns.
            let lower = if is_simulated { v.seq & 1 == 1 } else { v.lower_field };
            running.recorder.vsync(Vsync { seq: v.seq, time_us: v.time_us, at: audio.at(v.time_us), lower, changes }, &tv);
        }
        running.recorder.turn(&mut tv, &time::micros);
        let now = time::micros();
        if now > running.logged + LOG_US {
            running.log(now);
        }
    }

    /// Call in every turn: who wants a recording, and the PC that gets it.
    pub fn poll(&mut self, sockets: &mut SocketSet, remote: &mut Remote, door: &mut Door, audio: &mut Audio) {
        remote.record(door, &mut |ask, who| self.answer(ask, who.key, &who.name, audio));
        if let Some(running) = &mut self.running {
            let handle = *self.socket.get_or_insert_with(|| {
                let buffer = |n| SocketBuffer::new(vec![0; n]);
                let mut socket = Socket::new(buffer(256), buffer(SEND));
                socket.set_nagle_enabled(false);
                socket.set_timeout(Some(GONE));
                socket.set_keep_alive(Some(ALIVE));
                sockets.add(socket)
            });
            let socket = sockets.get_mut::<Socket>(handle);
            // Until the card is read nobody is known.
            let mut over = match door.finds(&running.who) {
                None if door.ready => Some("that PC isn't let in any more"),
                Some(known) if running.name != known.name => {
                    running.name = known.name.clone();
                    None
                }
                _ => None,
            };
            over = over.or_else(|| running.network(socket, audio));
            if running.recorder.is_full() {
                over = Some("the PC takes too little");
            }
            if let Some(why) = over {
                println!("record: over: {why}");
                audio.tap(false);
                if socket.state() != State::Closed && !running.ends {
                    socket.abort();
                }
                self.running = None;
                TAKEN.store(false, Relaxed);
            }
        }
        if door.records.as_deref() != self.name() {
            door.records = self.name().map(String::from);
        }
    }

    /// `None`: ask again in the next turn.
    fn answer(&mut self, ask: Ask, who: [u8; 32], name: &str, audio: &mut Audio) -> Option<Answer> {
        let no = |why: &str| Some(Answer::No(why.to_string()));
        if self.running.is_some() {
            return no("a recording runs already");
        }
        if ask == Ask::Now && shares_with_tools() && crate::tools::are_there() {
            return no("a program has the memory for it: end it first");
        }
        if ask == Ask::Now && post::is_testing() {
            // Perhaps where the pictures go.
            return None;
        }
        let mut secret = [0; SECRET];
        if !rng::fill(&mut secret) {
            return no("the device has no random numbers");
        }
        match ask {
            Ask::Now => self.begin(secret, who, name.to_string(), audio),
            Ask::Next | Ask::Restart => {
                println!("record: {name} wants the next start");
                write_note(&Note { secret, who }.write());
                self.restart = ask == Ask::Restart;
            }
        }
        Some(Answer::Ready(PORT, secret))
    }

    /// How many packets may go in this turn: usually a socket sends one.
    pub fn packets(&self) -> usize {
        if self.running.as_ref().is_some_and(|r| matches!(r.line, Line::Open(_))) { PACKETS } else { 1 }
    }
}
