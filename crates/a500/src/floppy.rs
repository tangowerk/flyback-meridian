//! The disk drives and the part of Paula that reads and writes. A track is made from the 11 sectors of the image as the disk
//! would have it, when the head gets there. What is written is kept apart from the image, whole tracks as the head left them, so
//! that formats of their own stay, too.

use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};

use crate::board::{Board, NEVER, Taken, slot};
use crate::state::{Keep, Keeper, kept, kept_kinds};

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
    length: u16,
    state: State,
    shift: u16,
    bits: u8,
    fifo: [u8; 6],
    held: usize,
    /// The last byte, and that nobody has read it.
    byte: u16,
    synced: u64,
    /// Port B of the second CIA.
    lines: u8,
    /// Something was read or written since it was switched on.
    used: bool,
    /// What is read or written is there at once instead of after some turns of the disk.
    pub fast: bool,
    /// In vain, for this transfer.
    tried: bool,
}

impl Default for Controller {
    fn default() -> Self {
        Self { at: NEVER, pt: 0, sync: 0, length: 0, state: State::Off, shift: 0, bits: 0, fifo: [0; 6], held: 0, byte: 0, synced: 0, lines: 0xFF, used: false, fast: false, tried: false }
    }
}

#[derive(Clone)]
pub struct Drive {
    /// It is there.
    pub connected: bool,
    pub disk: Option<Arc<[u8]>>,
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
    offset: usize,
    /// The track under the head isn't in `written` as it is now.
    dirty: bool,
    written: Written,
    /// Something was written since somebody took this back.
    pub wrote: bool,
}

/// The tracks of a disk that aren't as in its image any more.
pub type Written = BTreeMap<u8, Track>;

/// A track that was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Track {
    /// The usual 11 sectors, and where the first one begins.
    Sectors(u16, Arc<[u8]>),
    /// Anything else, as it is on the disk.
    Raw(Arc<[u8]>),
}

impl Track {
    fn of(track: &[u8]) -> Self {
        sectors(track).unwrap_or_else(|| Track::Raw(track.into()))
    }

    /// From a file: the size is all that can be wrong.
    pub fn new(turn: Option<u16>, data: &[u8]) -> Option<Self> {
        match turn {
            Some(turn) => ((turn as usize) < TRACK && data.len() == SECTORS).then(|| Track::Sectors(turn, data.into())),
            None => (data.len() == TRACK).then(|| Track::Raw(data.into())),
        }
    }

    fn lay(&self, out: &mut Vec<u8>) {
        match self {
            Track::Sectors(turn, plain) => lay(plain, *turn as usize, out),
            Track::Raw(raw) => {
                out.clear();
                out.extend_from_slice(raw);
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

pub(crate) fn encode(disk: &[u8], track: usize, out: &mut Vec<u8>) {
    let mut plain = [0; SECTORS];
    for (sector, to) in plain.as_chunks_mut::<PLAIN>().0.iter_mut().enumerate() {
        to[..4].copy_from_slice(&[0xFF, track as u8, sector as u8, 11 - sector as u8]);
        let start = (track * 11 + sector) * 512;
        if let Some(data) = disk.get(start..start + 512) {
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
        self.held <= self.fifo.len() && self.bits < 8
    }
}

impl Drive {
    pub(crate) fn fits(&self) -> bool {
        self.cylinder <= 83 && self.side <= 1 && self.offset < TRACK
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
            offset: 0,
            dirty: false,
            written: Written::new(),
            wrote: false,
        }
    }

    /// Another disk or none, as in its image.
    pub fn insert(&mut self, disk: Option<Arc<[u8]>>) {
        self.holds(disk, Written::new());
        self.changed = true;
    }

    /// The disk that is in it all along, as after a state was loaded.
    pub fn holds(&mut self, disk: Option<Arc<[u8]>>, written: Written) {
        (self.disk, self.written, self.track_is, self.dirty) = (disk, written, usize::MAX, false);
    }

    /// All that was written to this disk.
    pub fn written(&mut self) -> &Written {
        if core::mem::take(&mut self.dirty) {
            self.written.insert(self.track_is as u8, Track::of(&self.track));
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
        self.cylinder = if out { self.cylinder.saturating_sub(1) } else { (self.cylinder + 1).min(83) };
    }

    /// The next byte passes the head, and is another one afterwards if one is written. Also whether the disk begins anew.
    fn pass(&mut self, new: Option<u8>) -> (u8, bool) {
        let Some(disk) = &self.disk else { return (0, false) };
        let track = self.track();
        if self.track_is != track {
            let disk = disk.clone();
            match self.written().get(&(track as u8)).cloned() {
                Some(written) => written.lay(&mut self.track),
                None => encode(&disk, track, &mut self.track),
            }
            self.track_is = track;
        }
        if let Some(new) = new {
            self.track[self.offset] = new;
            (self.dirty, self.wrote) = (true, true);
        }
        let byte = self.track[self.offset];
        self.offset = (self.offset + 1) % TRACK;
        (byte, self.offset == 0)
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
        d.at += BYTE;
        let new = (d.state == State::Writes).then(|| d.next()).flatten();
        let (byte, index) = drive.pass(new);
        if d.state == State::Writes {
            if d.held == 0 && d.length & 0x3FFF == 0 {
                d.state = State::Off;
            }
        } else {
            self.disk_reads(byte);
        }
        if index {
            self.cias[1].flag(self.now);
        }
    }

    /// The head has read a byte.
    fn disk_reads(&mut self, byte: u8) {
        self.disk.byte = 0x8000 | byte as u16;
        for i in (0..8).rev() {
            let d = &mut self.disk;
            d.shift = d.shift << 1 | (byte >> i & 1) as u16;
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
        if d.fast && !d.tried {
            self.disk_at_once();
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
        self.disk.tried = true;
        let Some(n) = self.drives.iter().position(|d| d.turns() && d.disk.is_some()) else { return };
        let mut index = false;
        let mut over = false;
        // Two turns to find the word, then all there is.
        let mut left = 2 * TRACK + 2 * (self.disk.length & 0x3FFF) as usize;
        while self.disk.state != State::Off && left > 0 {
            left -= 1;
            if self.disk.state == State::Writes {
                while self.disk.length & 0x3FFF != 0 && self.disk.held + 2 <= self.disk.fifo.len() {
                    over |= self.disk_word();
                }
                let new = self.disk.next();
                index |= self.drives[n].pass(new).1;
                if self.disk.held == 0 {
                    self.disk.state = State::Off;
                }
            } else {
                let (byte, anew) = self.drives[n].pass(None);
                index |= anew;
                self.disk_reads(byte);
                over |= self.disk_word();
            }
        }
        if index {
            self.cias[1].flag(self.now);
        }
        if over {
            self.irq_at[1] = self.now + SOON;
            self.soon(self.irq_at[1]);
        }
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
                (d.held, d.used, d.tried) = (0, true, false);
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
        let Self { at, pt, sync, length, state, shift, bits, fifo, held, byte, synced, lines, used, fast, tried } = self;
        at.keep(k); pt.keep(k); sync.keep(k); length.keep(k); state.keep(k); shift.keep(k); bits.keep(k); fifo.keep(k); held.keep(k); byte.keep(k); synced.keep(k); lines.keep(k);
        if k.old {
            (*used, *fast, *tried) = (true, false, false);
        } else {
            used.keep(k); fast.keep(k); tried.keep(k);
        }
    }
}
kept!(Drive { connected cylinder side motor since selected changed stepped offset; disk track track_is dirty written wrote });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_track_is_kept_whole() {
        let disk: Vec<u8> = (0..DISK_SIZE).map(|i| (i * 11 + i / 512) as u8).collect();
        let mut track = Vec::new();
        encode(&disk, 90, &mut track);
        for turn in [0, 1, 7000, TRACK - 1, TRACK - 6] {
            let mut turned = track.clone();
            turned.rotate_right(turn);
            let kept = Track::of(&turned);
            assert!(matches!(kept, Track::Sectors(at, _) if at as usize == turn), "{turn}");
            let mut again = Vec::new();
            kept.lay(&mut again);
            assert_eq!(again, turned);
            // One bit in the gap is enough to keep all as it is.
            turned[(turn + TRACK - 9) % TRACK] ^= 4;
            assert_eq!(Track::of(&turned), Track::Raw(turned.into()));
        }
        let mut drive = Drive::new(true);
        drive.insert(Some(disk.into()));
        assert!(drive.written().is_empty());
        let before = drive.pass(None).0;
        (1..TRACK).for_each(|_| _ = drive.pass(None));
        drive.pass(Some(!before));
        let written = drive.written().clone();
        assert!(drive.wrote && written.len() == 1);
        // Away and back again.
        drive.cylinder = 3;
        drive.pass(None);
        (drive.cylinder, drive.offset) = (0, 0);
        assert_eq!(drive.pass(None).0, !before);
        assert_eq!(*drive.written(), written);
    }

    #[test]
    fn a_track_can_be_read_back() {
        let disk: Vec<u8> = (0..DISK_SIZE).map(|i| (i * 7 + i / 512) as u8).collect();
        let mut track = Vec::new();
        encode(&disk, 33, &mut track);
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
