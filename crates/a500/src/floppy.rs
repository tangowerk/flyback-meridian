//! The disk drives and the part of Paula that reads and writes. A track is a ring of bits. It is made from the 11 sectors of the image as the
//! disk would have it, when the head gets there, or comes from the image as it is (`medium.rs`). What is written is kept apart from the image,
//! whole tracks as the head left them, so that formats of their own stay, too.

use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};

use crate::board::{Board, NEVER, Taken, slot};
use crate::medium::{self, Disk, LONGEST, SILENCE, time};
use crate::state::{Keep, Keeper, kept_kinds};

pub const DISK_SIZE: usize = 80 * 2 * 11 * 512;
pub const TRACK: usize = 12_668;
/// 80 cylinders and the few more that a drive reaches.
pub const TRACKS: usize = 2 * 84;
/// Of a sector with its marks and sums, and what of it isn't computed: its four numbers, its label, its data.
const CODED: usize = 1088;
const PLAIN: usize = 4 + 16 + 512;
pub const SECTORS: usize = 11 * PLAIN;
/// Colour clocks per byte: 300 turns a minute.
const BYTE: u64 = 56;
const MS: u64 = crate::paula::CLOCK / 1000;
/// Until a transfer that was done at once says that it is over: some programs get ready for it only then.
const SOON: u64 = 4 * 227;
/// Slots until a transfer is done at once, more than a line has. DSKLEN is written twice, and often the first time already starts one, because it
/// still has its highest bit from the transfer before: a disk has no word ready in between, and there would be two transfers.
const SLOTS: u8 = 5;
const TRIED: u8 = 1;
/// Bytes of a sector and what is before it.
const SECTOR: usize = 1088;
/// Bits: some 20 lines, more than an interrupt takes that is still busy with the index before.
const BEFORE_INDEX: usize = 640;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Off,
    /// Until the word of DSKSYNC comes by.
    Waits,
    Reads,
    Writes,
}

#[derive(Clone, Debug)]
pub struct Controller {
    /// When the next byte has passed the head.
    pub at: u64,
    pub pt: u32,
    pub sync: u16,
    pub(crate) length: u16,
    state: State,
    shift: u16,
    bits: u8,
    fifo: [u8; 6],
    held: usize,
    /// The last byte, and that nobody has read it.
    byte: u16,
    /// Bits of the next one, on a disk whose bytes begin anywhere.
    frame: u8,
    synced: u64,
    /// Port B of the second CIA.
    lines: u8,
    /// Something was read or written since it was switched on.
    used: bool,
    /// What is read or written is there at once instead of after some turns of the disk.
    pub fast: bool,
    /// How far that is for this transfer: [`TRIED`], in vain perhaps, or the slots until then and one more. 0 in states of old: now.
    /// Afterwards the lines that its end was held back.
    wait: u8,
    /// The last one of a whole track that was done at once: where to, how much, which track.
    last: (u32, u16, usize),
}

impl Default for Controller {
    fn default() -> Self {
        Self { at: NEVER, pt: 0, sync: 0, length: 0, state: State::Off, shift: 0, bits: 0, fifo: [0; 6], held: 0, byte: 0, frame: 0, synced: 0, lines: 0xFF, used: false, fast: false, wait: 0, last: (0, 0, 0) }
    }
}

#[derive(Clone)]
pub struct Drive {
    /// It is there.
    pub connected: bool,
    pub disk: Option<Disk>,
    cylinder: usize,
    side: usize,
    pub motor: bool,
    /// Since when it runs or stands.
    since: u64,
    selected: bool,
    /// The disk was changed, and no step was made after it.
    changed: bool,
    stepped: u64,
    track: Vec<u8>,
    track_is: usize,
    /// Bits of the track, and which one is under the head.
    length: usize,
    offset: usize,
    pace: Arc<[u16]>,
    /// See `Ring`.
    weak: Arc<[(u32, u32)]>,
    is_uneven: bool,
    /// The track under the head isn't in `written` as it is now.
    dirty: bool,
    written: Written,
    /// Something was written since somebody took this back.
    pub wrote: bool,
    /// When the head moved, until somebody takes it back, but not without end: only to be heard, and in no state.
    pub moved: Vec<u64>,
}

/// The tracks of a disk that aren't as in its image any more.
pub type Written = BTreeMap<u8, Track>;

/// A track that was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Track {
    /// The usual 11 sectors, and where the first one begins.
    Sectors(u16, Arc<[u8]>),
    /// Anything else, as it is on the disk, and how many bits that are.
    Raw(Arc<[u8]>, usize),
}

impl Track {
    fn of(track: &[u8], bits: usize) -> Self {
        let usual = if bits == 8 * TRACK { sectors(track) } else { None };
        usual.unwrap_or_else(|| Track::Raw(track.into(), bits))
    }

    /// From a file: the size is all that can be wrong.
    pub fn sectors(turn: u16, data: &[u8]) -> Option<Self> {
        ((turn as usize) < TRACK && data.len() == SECTORS).then(|| Track::Sectors(turn, data.into()))
    }

    pub fn raw(data: &[u8], bits: usize) -> Option<Self> {
        ((1..=LONGEST).contains(&bits) && data.len() == bits.div_ceil(8)).then(|| Track::Raw(data.into(), bits))
    }

    /// How many bits it has.
    fn lay(&self, out: &mut Vec<u8>) -> usize {
        match self {
            Track::Sectors(turn, plain) => {
                lay(plain, *turn as usize, out);
                8 * TRACK
            }
            Track::Raw(raw, bits) => {
                out.clear();
                out.extend_from_slice(raw);
                *bits
            }
        }
    }
}

/// The even and the odd bits of a block apart, with room for the clock bits.
// None of these is inlined: a track is made once in a while, and that would take 25 KB.
#[inline(never)]
fn halves(block: &[u8], out: &mut Vec<u8>) {
    out.extend(block.iter().map(|b| b >> 1 & 0x55));
    out.extend(block.iter().map(|b| b & 0x55));
}

#[inline(never)]
fn sum(coded: &[u8]) -> [u8; 4] {
    coded.as_chunks::<4>().0.iter().fold([0; 4], |s, c| core::array::from_fn(|i| s[i] ^ c[i]))
}

/// A clock bit is set between two zeros. The marks break this rule on purpose: they are left out. A track is a ring.
#[inline(never)]
fn with_clock(track: &mut [u8]) {
    let mut before = track.last().copied().unwrap_or(0);
    for (i, b) in track.iter_mut().enumerate() {
        if i >= 11 * CODED || !(4..8).contains(&(i % CODED)) {
            let data = *b as u16 | (before as u16 & 1) << 8;
            *b |= (!(data << 1 | data >> 1) & 0xAA) as u8;
        }
        before = *b;
    }
}

/// The track of 11 sectors, of which the first one begins at `turn`.
fn lay(plain: &[u8], turn: usize, out: &mut Vec<u8>) {
    out.clear();
    for sector in plain.as_chunks::<PLAIN>().0 {
        let from = out.len();
        out.extend([0, 0, 0, 0, 0x44, 0x89, 0x44, 0x89]);
        halves(&sector[..4], out);
        halves(&sector[4..20], out);
        let head = sum(&out[from + 8..]);
        out.extend([0; 4]);
        out.extend(head);
        out.extend([0; 8]);
        halves(&sector[20..], out);
        let data = sum(&out[from + 64..]);
        out[from + 60..from + 64].copy_from_slice(&data);
    }
    out.resize(TRACK, 0);
    with_clock(out);
    out.rotate_right(turn);
}

/// A track of the usual sectors, `data`.
pub fn encode(data: &[u8], track: usize, out: &mut Vec<u8>) {
    let mut plain = [0; SECTORS];
    for (sector, to) in plain.as_chunks_mut::<PLAIN>().0.iter_mut().enumerate() {
        to[..4].copy_from_slice(&[0xFF, track as u8, sector as u8, 11 - sector as u8]);
        if let Some(data) = data.get(sector * 512..(sector + 1) * 512) {
            to[20..].copy_from_slice(data);
        }
    }
    lay(&plain, 0, out);
}

/// The other way, if every bit of the track comes out again.
fn sectors(track: &[u8]) -> Option<Track> {
    const MARK: [u8; 4] = [0x44, 0x89, 0x44, 0x89];
    let byte = |at: usize| track[at % TRACK];
    let mark = |at: usize| (0..4).all(|i| byte(at + i) == MARK[i]);
    let first = (0..TRACK).find(|at| mark(*at) && !mark(at + TRACK - CODED))?;
    let start = (first + TRACK - 4) % TRACK;
    let mut plain = Vec::with_capacity(SECTORS);
    for sector in 0..11 {
        let from = start + sector * CODED;
        if !mark(from + 4) {
            return None;
        }
        for (at, n) in [(8, 4), (16, 16), (64, 512)] {
            plain.extend((from + at..from + at + n).map(|at| (byte(at) & 0x55) << 1 | byte(at + n) & 0x55));
        }
    }
    let mut again = Vec::new();
    lay(&plain, start, &mut again);
    (again == track).then(|| Track::Sectors(start as u16, plain.into()))
}

impl Controller {
    /// The next byte to be written.
    fn next(&mut self) -> Option<u8> {
        self.held = self.held.checked_sub(1)?;
        let byte = self.fifo[0];
        self.fifo.copy_within(1.., 0);
        Some(byte)
    }

    pub(crate) fn fits(&self) -> bool {
        self.held <= self.fifo.len() && self.bits < 8 && self.frame < 8
    }
}

impl Drive {
    pub(crate) fn fits(&self) -> bool {
        self.cylinder <= 83 && self.side <= 1 && self.offset < self.length && self.length <= LONGEST
    }

    pub fn new(connected: bool) -> Self {
        Self {
            connected,
            disk: None,
            cylinder: 0,
            side: 0,
            motor: false,
            since: 0,
            selected: false,
            changed: true,
            stepped: 0,
            track: Vec::new(),
            track_is: usize::MAX,
            length: 8 * TRACK,
            offset: 0,
            pace: medium::no_pace(),
            weak: medium::no_pace(),
            is_uneven: false,
            dirty: false,
            written: Written::new(),
            wrote: false,
            moved: Vec::new(),
        }
    }

    /// Another disk or none, as in its image.
    pub fn insert(&mut self, disk: Option<Disk>) {
        self.holds(disk, Written::new());
        self.changed = true;
    }

    /// The disk that is in it all along, as after a state was loaded.
    pub fn holds(&mut self, disk: Option<Disk>, written: Written) {
        (self.disk, self.written, self.track_is, self.dirty) = (disk, written, usize::MAX, false);
    }

    /// All that was written to this disk.
    pub fn written(&mut self) -> &Written {
        if core::mem::take(&mut self.dirty) {
            self.written.insert(self.track_is as u8, Track::of(&self.track, self.length));
        }
        &self.written
    }

    /// Where the head is.
    pub fn track(&self) -> usize {
        2 * self.cylinder + self.side
    }

    fn turns(&self) -> bool {
        self.connected && self.selected && self.motor
    }

    fn step(&mut self, now: u64, out: bool) {
        if self.disk.is_some() {
            self.changed = false;
        }
        if now - self.stepped < MS / 25 {
            return;
        }
        self.stepped = now;
        let from = self.cylinder;
        self.cylinder = if out { from.saturating_sub(1) } else { (from + 1).min(83) };
        if self.cylinder != from && self.moved.len() < 64 {
            self.moved.push(now);
        }
    }

    /// The track under the head is that of the disk.
    fn follow(&mut self) {
        let track = self.track();
        if self.track_is == track {
            return;
        }
        let Some(disk) = self.disk.clone() else { return };
        let ring = disk.bits(track);
        let written = self.written().get(&(track as u8)).cloned();
        self.weak = ring.as_ref().filter(|_| written.is_none()).map_or_else(medium::no_pace, |r| r.weak.clone());
        let length = match (written, &ring) {
            (Some(written), _) => written.lay(&mut self.track),
            (None, Some(ring)) => {
                self.track.clear();
                self.track.extend_from_slice(&ring.bits);
                ring.len
            }
            (None, None) => {
                match disk.sectors(track) {
                    Some(data) => encode(data, track, &mut self.track),
                    None => {
                        self.track.clear();
                        self.track.resize(SILENCE / 8, 0);
                    }
                }
                SILENCE
            }
        };
        // Whoever writes doesn't change how fast the bits go by.
        let ring = ring.filter(|r| r.len == length);
        self.is_uneven = ring.as_ref().is_some_and(|r| r.is_uneven);
        self.pace = ring.map_or_else(medium::no_pace, |r| r.pace);
        if length != self.length {
            // The disk hasn't turned meanwhile.
            self.offset = self.offset * length / self.length;
            self.length = length;
        }
        self.track_is = track;
    }

    /// The next byte passes the head, and is another one afterwards if one is written. Also whether the disk begins anew.
    fn pass(&mut self, new: Option<u8>, now: u64) -> (u8, bool) {
        if self.disk.is_none() {
            return (0, false);
        }
        self.follow();
        let (at, length) = (self.offset, self.length);
        let whole = at.is_multiple_of(8) && at + 8 <= length;
        if let Some(new) = new {
            if whole {
                self.track[at / 8] = new;
            } else {
                for i in 0..8 {
                    let (at, bit) = ((at + i) % length, new << i & 0x80);
                    let byte = &mut self.track[at / 8];
                    *byte = *byte & !(0x80 >> (at % 8)) | bit >> (at % 8);
                }
            }
            (self.dirty, self.wrote) = (true, true);
            // All of the track is as it was read last then.
            self.weak = medium::no_pace();
        }
        let byte = if whole {
            self.track[at / 8]
        } else {
            (0..8).map(|i| (at + i) % length).fold(0, |b, at| b << 1 | self.track[at / 8] >> (7 - at % 8) & 1)
        };
        let byte = if self.weak.is_empty() { byte } else { byte ^ self.doubt(now) };
        let over = at + 8 >= length;
        self.offset = if over { at + 8 - length } else { at + 8 };
        (byte, over)
    }

    /// Which bits of the next byte are the other way round this time. By the time, so that it is the same again after a state.
    #[cold]
    fn doubt(&self, now: u64) -> u8 {
        let n = self.weak.partition_point(|w| w.0 as usize <= self.offset);
        let is_weak = |at: usize| self.weak[n.saturating_sub(1)..].iter().take(9).chain(self.weak.first()).any(|w| (w.0..w.0 + w.1).contains(&(at as u32)));
        let mask = (0..8).fold(0, |m, i| m << 1 | is_weak((self.offset + i) % self.length) as u8);
        // The end of splitmix64, by Sebastiano Vigna, in the public domain.
        let x = (now << 20 ^ self.offset as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
        let x = (x ^ x >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let x = (x ^ x >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        mask & (x >> 40) as u8
    }

    /// Until the next byte has passed.
    fn time(&self) -> u64 {
        if self.pace.is_empty() || self.disk.is_none() { BYTE } else { time(&self.pace, self.length, self.offset) }
    }

    fn is_loose(&self) -> bool {
        self.disk.as_ref().is_some_and(Disk::is_loose)
    }
}

impl Board {
    /// A program has begun with a disk.
    pub fn used_disk(&self) -> bool {
        self.disk.used
    }

    /// The lines /RDY, /TK0, /WPRO and /CHNG.
    pub(crate) fn drives_say(&self) -> u8 {
        let mut lines = 0x3C;
        for (i, d) in self.drives.iter().enumerate().filter(|(_, d)| d.connected && d.selected) {
            if !d.motor {
                // An outer drive tells its kind bit by bit: all ones; the inner one nothing.
                if i > 0 {
                    lines &= !0x20;
                }
            } else if d.disk.is_some() && (self.disk.fast || self.now - d.since >= 380 * MS) {
                lines &= !0x20;
            }
            if d.cylinder == 0 {
                lines &= !0x10;
            }
            if d.changed {
                lines &= !4;
            }
        }
        lines
    }

    /// Port B of the second CIA.
    pub(crate) fn drives_hear(&mut self, lines: u8) {
        let old = core::mem::replace(&mut self.disk.lines, lines);
        for (i, d) in self.drives.iter_mut().enumerate() {
            let select = 8 << i;
            d.selected = lines & select == 0;
            if old & select != 0 && d.selected {
                let motor = lines & 0x80 == 0 || old & 0x80 == 0;
                if d.motor != motor {
                    (d.motor, d.since) = (motor, self.now);
                }
            }
            if old & 1 == 0 && lines & 1 != 0 && old & select == 0 {
                d.step(self.now, lines & 2 != 0);
            }
            d.side = (lines & 4 == 0) as usize;
        }
        if self.disk.at == NEVER && self.drives.iter().any(Drive::turns) {
            self.disk.at = self.now + BYTE;
            self.soon(self.disk.at);
        }
    }

    pub(crate) fn disk_byte(&mut self) {
        let Some(drive) = self.drives.iter_mut().find(|d| d.turns()) else {
            self.disk.at = NEVER;
            return;
        };
        let d = &mut self.disk;
        let new = (d.state == State::Writes).then(|| d.next()).flatten();
        let (byte, index) = drive.pass(new, d.at);
        d.at += drive.time();
        let loose = drive.is_loose();
        if d.state == State::Writes {
            if d.held == 0 && d.length & 0x3FFF == 0 {
                d.state = State::Off;
            }
        } else {
            self.disk_reads(byte, loose);
        }
        if index {
            self.cias[1].flag(self.now);
        }
    }

    /// The head has read a byte. `loose`: those of the disk begin anywhere, and each sync word tells where.
    fn disk_reads(&mut self, byte: u8, loose: bool) {
        if !loose {
            self.disk.byte = 0x8000 | byte as u16;
        }
        let again = loose && self.adkcon & 0x400 != 0;
        for i in (0..8).rev() {
            let d = &mut self.disk;
            d.shift = d.shift << 1 | (byte >> i & 1) as u16;
            d.frame = (d.frame + 1) % 8;
            if loose && d.frame == 0 {
                d.byte = 0x8000 | d.shift & 0xFF;
            }
            d.bits += 1;
            if d.bits == 8 {
                d.bits = 0;
                if d.held == d.fifo.len() {
                    d.fifo.copy_within(2.., 0);
                    d.held -= 2;
                }
                d.fifo[d.held] = d.shift as u8;
                d.held += 1;
            }
            if d.shift == d.sync {
                d.synced = self.now;
                if d.state == State::Waits {
                    (d.bits, d.held, d.state) = (0, 0, State::Reads);
                }
                if again {
                    // Half a word before it is lost.
                    (d.bits, d.frame, d.held) = (0, 0, d.held & !1);
                }
                self.request(12);
            }
        }
    }

    /// One of the three slots of a line.
    pub(crate) fn disk_slot(&mut self) {
        let d = &self.disk;
        if d.state == State::Off || d.length & 0x3FFF == 0 {
            return;
        }
        if d.fast && d.wait != TRIED {
            if d.wait > TRIED + 1 {
                self.disk.wait -= 1;
            } else {
                self.disk_at_once();
            }
        } else if self.disk_word() {
            self.request(1);
        }
    }

    /// A word on its way between memory and drive. True: it was the last one.
    fn disk_word(&mut self) -> bool {
        let d = &mut self.disk;
        let at = d.pt;
        match d.state {
            State::Reads if d.held >= 2 => {
                let word = u16::from_be_bytes([d.fifo[0], d.fifo[1]]);
                d.fifo.copy_within(2.., 0);
                d.held -= 2;
                self.set_chip(at, word);
            }
            State::Writes if d.held + 2 <= d.fifo.len() => {
                let word = self.fetch_chip(at).to_be_bytes();
                let d = &mut self.disk;
                d.fifo[d.held..d.held + 2].copy_from_slice(&word);
                d.held += 2;
            }
            _ => return false,
        }
        self.taken = Taken::Slot(slot::DISK);
        let d = &mut self.disk;
        d.pt = at.wrapping_add(2);
        d.length -= 1;
        let over = d.length & 0x3FFF == 0;
        if over && d.state == State::Reads {
            d.state = State::Off;
        }
        over
    }

    /// The whole transfer, if there is a disk and the word it waits for.
    #[cold]
    fn disk_at_once(&mut self) {
        self.disk.wait = TRIED;
        let Some(n) = self.drives.iter().position(|d| d.turns() && d.disk.is_some()) else { return };
        let mut index = false;
        let mut over = false;
        // Two turns to find the word, then all there is.
        self.drives[n].follow();
        let loose = self.drives[n].is_loose();
        if self.drives[n].is_uneven {
            // Somebody measures.
            return;
        }
        // Whoever wants the same track again at the same place didn't believe that it was there so soon: some loaders count the time. Now it takes as
        // long as it does.
        if 32 * (self.disk.length & 0x3FFF) as usize >= self.drives[n].length {
            let this = (self.disk.pt, self.disk.length, 2 * self.drives[n].cylinder + self.drives[n].side);
            if core::mem::replace(&mut self.disk.last, this) == this {
                return;
            }
        }
        let most = 2 * self.drives[n].length.div_ceil(8) + 2 * (self.disk.length & 0x3FFF) as usize;
        let mut left = most;
        // Whoever hears the index may end the transfer there, and see by its length how long the track is: from shortly before it on, all goes as
        // fast as the disk turns.
        let until = if self.cias[1].hears_flag() { self.drives[n].length.saturating_sub(BEFORE_INDEX) } else { usize::MAX };
        while self.disk.state != State::Off && left > 0 && self.drives[n].offset < until {
            left -= 1;
            if self.disk.state == State::Writes {
                while self.disk.length & 0x3FFF != 0 && self.disk.held + 2 <= self.disk.fifo.len() {
                    over |= self.disk_word();
                }
                let new = self.disk.next();
                index |= self.drives[n].pass(new, self.now).1;
                if self.disk.held == 0 {
                    self.disk.state = State::Off;
                }
            } else {
                let (byte, anew) = self.drives[n].pass(None, self.now);
                index |= anew;
                self.disk_reads(byte, loose);
                over |= self.disk_word();
            }
        }
        if index {
            self.cias[1].flag(self.now);
        }
        if over {
            self.irq_at[1] = self.now + SOON;
            self.soon(self.irq_at[1]);
            // The disk is ahead of its time and waits there: whoever reads sector by sector finds the next one, as if all had taken as long as it
            // does. Otherwise it would always be the one after that, and some never.
            self.disk.at = self.now + (most - left).min(SECTOR) as u64 * BYTE;
        }
    }

    /// Some interrupts of the picture end by taking back all that was requested meanwhile, and the program waits for its disk forever. A disk seldom
    /// hits that moment; one that is always there at once does so again and again. Not for long: a program without interrupts never takes them back.
    #[cold]
    pub(crate) fn disk_waits_for_the_picture(&mut self) -> bool {
        let waits = self.disk.fast && self.disk.wait < 100 && self.intena & 0x4000 != 0 && self.intena & self.intreq & 0x70 != 0;
        self.disk.wait += waits as u8;
        waits
    }

    /// DSKLEN: it has to be written twice.
    pub(crate) fn set_disk_length(&mut self, value: u16) {
        let waits = self.adkcon & 0x400 != 0;
        let d = &mut self.disk;
        let before = core::mem::replace(&mut d.length, value);
        if value & 0x8000 == 0 {
            (d.state, d.held) = (State::Off, 0);
        } else if before & 0x8000 != 0 {
            if value & 0x3FFF == 0 {
                self.request(1);
            } else {
                let writes = value & 0x4000 != 0;
                (d.held, d.used, d.wait) = (0, true, SLOTS);
                d.state = if writes { State::Writes } else if waits { State::Waits } else { State::Reads };
            }
        }
    }

    pub(crate) fn disk_status(&mut self) -> u16 {
        let on = self.dma(0x10) && self.disk.state != State::Off;
        let d = &mut self.disk;
        let status = d.byte | (on as u16) << 14 | (d.length & 0x4000) >> 1 | ((self.now - d.synced <= 7) as u16) << 12;
        d.byte &= 0x7FFF;
        status
    }
}

kept_kinds!(State { Off Waits Reads Writes });
impl Keep for Controller {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { at, pt, sync, length, state, shift, bits, fifo, held, byte, synced, lines, used, fast, wait, last, frame } = self;
        at.keep(k); pt.keep(k); sync.keep(k); length.keep(k); state.keep(k); shift.keep(k); bits.keep(k); fifo.keep(k); held.keep(k); byte.keep(k); synced.keep(k); lines.keep(k);
        if k.version == 0 {
            (*used, *fast, *wait) = (true, false, 0);
        } else {
            used.keep(k); fast.keep(k); wait.keep(k);
        }
        // Not worth a new kind of state: at worst a track is read once more.
        *last = (0, 0, 0);
        if k.version >= RINGS {
            frame.keep(k);
        } else {
            *frame = 0;
        }
    }
}
impl Keep for Drive {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { connected, cylinder, side, motor, since, selected, changed, stepped, offset, length, disk: _, track: _, track_is: _, pace: _, weak: _, is_uneven: _, dirty: _, written: _, wrote: _, moved: _ } = self;
        connected.keep(k); cylinder.keep(k); side.keep(k); motor.keep(k); since.keep(k); selected.keep(k); changed.keep(k); stepped.keep(k);
        if k.version >= RINGS {
            offset.keep(k); length.keep(k);
        } else {
            // In bytes, of which every track had as many.
            let mut byte = *offset / 8;
            byte.keep(k);
            (*offset, *length) = (byte.saturating_mul(8), 8 * TRACK);
        }
    }
}
/// The version of a state since when tracks have a length.
const RINGS: u8 = 2;

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::medium::{Medium, Ring, TRACK_DATA};

    #[test]
    fn a_written_track_is_kept_whole() {
        let disk: Vec<u8> = (0..DISK_SIZE).map(|i| (i * 11 + i / 512) as u8).collect();
        let mut track = Vec::new();
        encode(&disk[90 * TRACK_DATA..], 90, &mut track);
        for turn in [0, 1, 7000, TRACK - 1, TRACK - 6] {
            let mut turned = track.clone();
            turned.rotate_right(turn);
            let kept = Track::of(&turned, 8 * TRACK);
            assert!(matches!(kept, Track::Sectors(at, _) if at as usize == turn), "{turn}");
            let mut again = Vec::new();
            kept.lay(&mut again);
            assert_eq!(again, turned);
            // One bit in the gap is enough to keep all as it is.
            turned[(turn + TRACK - 9) % TRACK] ^= 4;
            assert_eq!(Track::of(&turned, 8 * TRACK), Track::Raw(turned.into(), 8 * TRACK));
        }
        let mut drive = Drive::new(true);
        drive.insert(Some(disk.into()));
        assert!(drive.written().is_empty());
        let before = drive.pass(None, 0).0;
        (1..TRACK).for_each(|_| _ = drive.pass(None, 0));
        drive.pass(Some(!before), 0);
        let written = drive.written().clone();
        assert!(drive.wrote && written.len() == 1);
        // Away and back again.
        drive.cylinder = 3;
        drive.pass(None, 0);
        (drive.cylinder, drive.offset) = (0, 0);
        assert_eq!(drive.pass(None, 0).0, !before);
        assert_eq!(*drive.written(), written);
    }

    #[test]
    fn tracks_of_any_length_go_round() {
        let ring = |len: usize| Ring::new(&(0..len.div_ceil(8)).map(|i| (i * 37 + i / 256 + len) as u8).collect::<Vec<_>>(), len).unwrap();
        let rings = [100_123, 110_001, 95_008];
        let bit = |bits: &[u8], at: usize| bits[at / 8] >> (7 - at % 8) & 1;
        let tracks = rings.map(|len| Medium::Bits(ring(len)));
        let mut drive = Drive::new(true);
        drive.insert(Some(Disk::Tracks(tracks.to_vec().into())));
        // Three turns, and the index once in each.
        let (mut at, mut turns, first) = (0, 0, ring(rings[0]));
        while turns < 3 {
            let (byte, over) = drive.pass(None, 0);
            for i in (0..8).rev() {
                assert_eq!(byte >> i & 1, bit(&first.bits, at % rings[0]));
                at += 1;
            }
            assert_eq!(over, at / rings[0] > turns);
            turns = at / rings[0];
        }
        // Another track under the head at the same angle.
        (0..rings[0] / 16).for_each(|_| _ = drive.pass(None, 0));
        drive.side = 1;
        drive.pass(None, 0);
        assert!(drive.offset.abs_diff(rings[1] / 2) < 50 && drive.length == rings[1], "{}", drive.offset);
        // Written over the end, and back again. The rest stays.
        drive.offset = rings[1] - 13;
        (0..4).for_each(|_| _ = drive.pass(Some(0xA5), 0));
        let written = drive.written()[&1].clone();
        let Track::Raw(bits, len) = &written else { panic!() };
        assert_eq!(*len, rings[1]);
        for at in 0..rings[1] {
            let since = (at + 13) % rings[1];
            let wanted = if since < 32 { bit(&[0xA5], since % 8) } else { bit(&ring(rings[1]).bits, at) };
            assert_eq!(bit(bits, at), wanted, "{at}");
        }
        assert_eq!(Track::raw(bits, *len).as_ref(), Some(&written));
        assert!(Track::raw(bits, len + 8).is_none() && Track::raw(&[], 0).is_none());
    }

    #[test]
    fn weak_bits_differ_at_each_turn() {
        let len = 50_003usize;
        let mut ring = Ring::new(&vec![0x5A; len.div_ceil(8)], len).unwrap();
        ring.weak = vec![(0, 3), (20_004, 50), (40_000, 7), (50_000, 3)].into();
        let is_weak = |at: usize| ring.weak.iter().any(|w| (w.0..w.0 + w.1).contains(&(at as u32)));
        let mut drive = Drive::new(true);
        drive.insert(Some(Disk::Tracks(vec![Medium::Bits(ring.clone())].into())));
        let bits = |drive: &mut Drive, begin: u64| -> Vec<u8> {
            drive.offset = 0;
            (0..len / 8).flat_map(|i| {
                let byte = drive.pass(None, begin + 56 * i as u64).0;
                (0..8).rev().map(move |i| byte >> i & 1)
            }).collect()
        };
        let turns: Vec<_> = (0..40).map(|turn| bits(&mut drive, 709_379 * turn)).collect();
        for at in 0..turns[0].len() {
            let ones = turns.iter().filter(|t| t[at] != 0).count();
            let wanted = 0x5A >> (7 - at % 8) & 1;
            assert!(if is_weak(at) { (5..=35).contains(&ones) } else { ones == 40 * wanted }, "{at}: {ones}");
        }
        // The same at the same time, as after a state.
        assert!(bits(&mut drive, 709_379 * 3) == turns[3]);
        // Written over once it stays.
        drive.offset = 0;
        drive.pass(Some(0xFF), 0);
        assert!(bits(&mut drive, 1) == bits(&mut drive, 709_379));
    }

    #[test]
    fn a_track_can_be_read_back() {
        let disk: Vec<u8> = (0..DISK_SIZE).map(|i| (i * 7 + i / 512) as u8).collect();
        let mut track = Vec::new();
        encode(&disk[33 * TRACK_DATA..], 33, &mut track);
        assert_eq!(track.len(), TRACK);
        for sector in 0..11 {
            let t = &track[sector * 1088..][..1088];
            assert_eq!(&t[..8], &[t[0], 0xAA, 0xAA, 0xAA, 0x44, 0x89, 0x44, 0x89]);
            let decode = |at: usize, n: usize| -> Vec<u8> { (0..n).map(|i| (t[at + i] & 0x55) << 1 | t[at + n + i] & 0x55).collect() };
            assert_eq!(decode(8, 4), [0xFF, 33, sector as u8, 11 - sector as u8]);
            assert_eq!(decode(64, 512), &disk[(33 * 11 + sector) * 512..][..512]);
            for (sum_at, from, to) in [(48, 8, 48), (56, 64, 1088)] {
                let s = sum(&t[from..to]).map(|b| b & 0x55);
                assert_eq!(decode(sum_at, 4), s);
            }
        }
        // Never two ones side by side, never more than three zeros between them, but for the marks.
        let bits: Vec<u8> = track[64..1088].iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1)).collect();
        assert!(bits.windows(2).all(|w| w != [1, 1]) && bits.windows(4).all(|w| w != [0; 4]));
    }
}
