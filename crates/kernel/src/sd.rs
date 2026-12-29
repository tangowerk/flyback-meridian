//! The SD card at EMMC2 (an SDHCI controller): single blocks, or many while something else goes on, copied by the CPU, 25 MHz. Block numbers have
//! 32 bits, as in the card's commands: 2 TB.
//! Whoever reads one block after the other gets the next ones from memory (`Ahead`).

use crate::{PERIPHERALS, global::Global, mailbox, time};
use alloc::rc::Rc;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use luneo_beam_files::Device;

// QEMU has the card at the older controller, with the same registers. On a Pi 4 that one serves the wireless chip.
const BASE: usize = PERIPHERALS + if cfg!(feature = "qemu-card") { 0x30_0000 } else { 0x34_0000 };
// The controller only takes 32 bit accesses.
const BLOCK_SIZE_COUNT: usize = 0x04;
const ARGUMENT: usize = 0x08;
const COMMAND: usize = 0x0C;
const RESPONSE: usize = 0x10;
const DATA: usize = 0x20;
const PRESENT: usize = 0x24;
const HOST_CONTROL: usize = 0x28;
const CLOCK: usize = 0x2C;
const INTERRUPT: usize = 0x30;
const INTERRUPT_ENABLE: usize = 0x34;
const SIGNAL_ENABLE: usize = 0x38;

const COMMAND_BUSY: u32 = 1;
const DATA_BUSY: u32 = 1 << 1;
const COMMAND_DONE: u32 = 1;
const TRANSFER_DONE: u32 = 1 << 1;
const CAN_WRITE: u32 = 1 << 4;
const CAN_READ: u32 = 1 << 5;
const ERRORS: u32 = 0xFFFF << 16;

// Response types and checks, in the place of the command register.
const NONE: u32 = 0;
const R2: u32 = 0x09 << 16;
const R3: u32 = 0x02 << 16;
const R1: u32 = 0x1A << 16;
const R1_BUSY: u32 = 0x1B << 16;
const READ: u32 = R1 | 1 << 21 | 1 << 4;
const WRITE: u32 = R1 | 1 << 21;
/// Many blocks, counted by the controller, which also sends the command that ends them.
const WRITE_MANY: u32 = WRITE | 1 << 5 | 1 << 2 | 1 << 1;
const READ_MANY: u32 = READ | 1 << 5 | 1 << 2 | 1 << 1;
const ABORT: u32 = R1_BUSY | 3 << 22;
const DATA_LINE: u32 = 1 << 20;

const EMMC2_CLOCK: u32 = 12;
/// On the firmware's GPIO expander: 1.8 V instead of 3.3 V for the card's signals.
const LOW_VOLTAGE: u32 = 128 + 4;

#[derive(Debug)]
#[allow(dead_code)] // read by Debug
pub enum Error {
    /// The controller doesn't answer.
    Controller,
    /// The interrupt status after this command.
    Command(u32, u32),
    NoCard,
    /// Somebody else started the card anew.
    Interrupted,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        core::fmt::Debug::fmt(self, f)
    }
}
impl core::error::Error for Error {}

fn read(register: usize) -> u32 {
    // SAFETY: a register of the controller.
    unsafe { read_volatile((BASE + register) as *const u32) }
}

fn write(register: usize, value: u32) {
    // SAFETY: a register of the controller; it only touches memory by DMA, which is never used.
    unsafe { write_volatile((BASE + register) as *mut u32, value) }
}

fn wait(us: u64, mut done: impl FnMut() -> bool) -> Result<(), Error> {
    let end = time::micros() + us;
    while !done() {
        if time::micros() > end {
            return Err(Error::Controller);
        }
    }
    Ok(())
}

/// What the last start of the card found out, for the next one who needs it.
static STARTED: AtomicU8 = AtomicU8::new(NOT);
const NOT: u8 = 0;
const BYTES: u8 = 1;
const BLOCKS: u8 = 2;

/// What the card says of itself: its address in the high half, and how many blocks it has.
static ADDRESS: AtomicU32 = AtomicU32::new(0);
static SIZE: AtomicU64 = AtomicU64::new(0);

/// Commands for reading, the blocks they read, commands for writing, and those blocks: for tests.
pub static COUNTS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

fn count(at: usize, blocks: u32) {
    COUNTS[at].fetch_add(1, Relaxed);
    COUNTS[at + 1].fetch_add(blocks, Relaxed);
}

/// Grows whenever the card is started: it may be another one since.
static STARTS: AtomicU32 = AtomicU32::new(0);
/// A `Stream` has begun and not ended.
static STREAMING: AtomicBool = AtomicBool::new(false);
/// The card has a block of `Device::begin` and stores it.
static STORING: AtomicBool = AtomicBool::new(false);
/// That went wrong, and whoever began it doesn't know yet.
static LOST: AtomicBool = AtomicBool::new(false);
/// When it began: the lower half of the timer.
static SINCE: AtomicU32 = AtomicU32::new(0);
const STORE_US: u32 = 1_000_000;

/// Blocks of `Device::begin_many`: whoever wants the card first waits for them, a few ms.
const MANY: usize = 32;

/// Those that are on their way to the card. Only core 0 uses the card.
struct Many {
    data: Rc<[u8]>,
    /// Its first byte.
    from: usize,
    feed: Feed,
}

static ON_THE_WAY: Global<Option<Many>> = Global::new(None);

fn on_the_way() -> &'static mut Option<Many> {
    // SAFETY: only core 0 uses the card, and nobody keeps the reference while calling something that asks for it again.
    unsafe { ON_THE_WAY.get() }
}

/// Blocks that are read at once: more would take too long for one turn of the main loop.
const RUN: usize = 8;
/// So many runs are kept: files with small clusters are read in turns with the table that says where they go on.
const RUNS: usize = 4;

/// What was read lately, and what follows it. Every command that writes, and every start of the card, empties it, so it is never old.
struct Ahead {
    runs: [Run; RUNS],
    /// The run that makes room next.
    next: usize,
    /// The card has refused to give many at once: one by one until it is started again.
    single: bool,
}

struct Run {
    start: u32,
    count: u32,
    data: [[u8; 512]; RUN],
}

static AHEAD: Global<Ahead> = Global::new(Ahead { runs: [const { Run { start: 0, count: 0, data: [[0; 512]; RUN] } }; RUNS], next: 0, single: false });

fn ahead() -> &'static mut Ahead {
    // SAFETY: only core 0 uses the card, and nobody keeps the reference while calling something that asks for it again.
    unsafe { AHEAD.get() }
}

impl Run {
    fn has(&self, index: u32) -> bool {
        index.wrapping_sub(self.start) < self.count
    }
}

pub fn starts() -> u32 {
    STARTS.load(Relaxed)
}

pub struct Card {
    /// Addresses count blocks, not bytes (SDHC and later).
    blocks: bool,
}

impl Card {
    /// The card as it is, if it was started and has answered since. Starting it stops everything for some 10 ms, too long for the sound.
    pub fn started() -> Result<Self, Error> {
        match STARTED.load(Relaxed) {
            NOT => Self::new(),
            how => Ok(Self { blocks: how == BLOCKS }),
        }
    }

    /// Starts the card from the beginning, whatever the firmware left.
    pub fn new() -> Result<Self, Error> {
        STARTED.store(NOT, Relaxed);
        STARTS.fetch_add(1, Relaxed);
        if STORING.swap(false, Relaxed) {
            let _ = event(24, TRANSFER_DONE, STORE_US as u64);
        }
        if on_the_way().is_some() && !finish_many() {
            STREAMING.store(true, Relaxed);
        }
        if STREAMING.swap(false, Relaxed) {
            // It is in the middle of writing, and gets the time to store what it has.
            let _ = command(12, ABORT, 0);
            let _ = reset_lines();
            let _ = wait(500_000, || read(PRESENT) & DATA_LINE != 0);
        }
        let _ = mailbox::property(mailbox::SET_GPIO, [LOW_VOLTAGE, 0]);
        time::sleep(5000);
        write(CLOCK, 1 << 24);
        wait(100_000, || read(CLOCK) & 1 << 24 == 0)?;
        write(HOST_CONTROL, 0x0F << 8); // 3.3 V, on
        write(SIGNAL_ENABLE, 0);
        write(INTERRUPT_ENABLE, !0);
        clock(400_000)?;
        time::sleep(2000);

        command(0, NONE, 0)?;
        let version2 = command(8, R1, 0x1AA).is_ok();
        if !version2 {
            reset_lines()?;
        }
        let end = time::micros() + 1_000_000;
        let ocr = loop {
            command(55, R1, 0).map_err(|_| Error::NoCard)?;
            let ocr = command(41, R3, 0x00FF_8000 | (version2 as u32) << 30)?;
            if ocr & 1 << 31 != 0 {
                break ocr;
            }
            if time::micros() > end {
                return Err(Error::NoCard);
            }
            time::sleep(1000);
        };
        command(2, R2, 0)?;
        let address = command(3, R1, 0)? & 0xFFFF_0000;
        ADDRESS.store(address, Relaxed);
        // One that doesn't say it can be used all the same.
        SIZE.store(command(9, R2, address).map_or(0, |_| size(core::array::from_fn(|i| read(RESPONSE + 4 * i)))), Relaxed);
        command(7, R1_BUSY, address)?;
        command(16, R1, 512)?;
        command(55, R1, address)?;
        command(6, R1, 2)?;
        write(HOST_CONTROL, read(HOST_CONTROL) | 1 << 1); // 4 data lines
        clock(25_000_000)?;
        let blocks = ocr & 1 << 30 != 0;
        STARTED.store(if blocks { BLOCKS } else { BYTES }, Relaxed);
        Ok(Self { blocks })
    }

    /// How many blocks the card says it has; 0: it says something that nobody understands.
    pub fn size() -> u64 {
        SIZE.load(Relaxed)
    }

    /// Waits until the card has stored all that it was given, and has nothing to complain about.
    pub fn settle(&self) -> Result<(), Error> {
        const READY: u32 = 1 << 8;
        const TRANSFER: u32 = 4;
        // All that tells of something that went wrong.
        const WRONG: u32 = 0xFDF9_8008;
        if !finish_many() {
            return Err(Error::Interrupted);
        }
        let end = time::micros() + 2_000_000;
        loop {
            let status = command(13, R1, ADDRESS.load(Relaxed))?;
            if status & WRONG != 0 || time::micros() > end {
                return Err(Error::Command(13, status));
            }
            if status & READY != 0 && status >> 9 & 15 == TRANSFER {
                return Ok(());
            }
            time::sleep(100);
        }
    }

    /// Up to 256 blocks at once, whole ones. For the time before the main loop runs.
    pub fn read_all(&self, at: u32, data: &mut [u8]) -> Result<(), Error> {
        self.read_into(at, data.len() / 512, data.as_chunks_mut().0.iter_mut())
    }

    /// The same for writing.
    pub fn write_all(&self, at: u32, data: &[u8]) -> Result<(), Error> {
        let mut feed = Feed::begin(self, at, (data.len() / 512) as u32)?;
        while !feed.step(data)? {}
        Ok(())
    }

    fn address(&self, block: u32) -> u32 {
        if self.blocks { block } else { block * 512 }
    }
}

/// What the card and the controller say of themselves, and how long reading takes without anything above: for tests.
#[cfg(feature = "test-keys")]
impl Card {
    pub fn about(&self) -> alloc::string::String {
        let caps = [read(0x40), read(0x44), read(0xFC), read(CLOCK), read(HOST_CONTROL), read(0x3C)];
        let scr = self.short_data::<8>(51, true, 0);
        let modes = self.short_data::<64>(6, false, 0x00FF_FFFF);
        let gpio = mailbox::property(0x0003_0041, [LOW_VOLTAGE, 0]);
        let power = mailbox::property(0x0003_0041, [128 + 6, 0]);
        let base = mailbox::property(mailbox::CLOCK_RATE, [EMMC2_CLOCK, 0]);
        alloc::format!("blocks {} of {}, controller {caps:x?}, scr {scr:x?}, modes {modes:x?}, low voltage {gpio:?}, power {power:?}, base {base:?}", self.blocks, Self::size())
    }

    /// An answer of a few bytes on the data lines.
    fn short_data<const N: usize>(&self, index: u32, of_application: bool, argument: u32) -> Result<[u8; N], Error> {
        if of_application {
            command(55, R1, ADDRESS.load(Relaxed))?;
        }
        finish_many();
        write(BLOCK_SIZE_COUNT, 1 << 16 | N as u32);
        command(index, READ, argument)?;
        event(index, CAN_READ, 500_000)?;
        let mut out = [0; N];
        for word in out.as_chunks_mut().0 {
            *word = read(DATA).to_le_bytes();
        }
        event(index, TRANSFER_DONE, 500_000)?;
        Ok(out)
    }

    /// Reads `count` times `each` blocks: microseconds, and a sum of what came. `far`: not one after the other.
    pub fn measure(&self, start: u32, each: usize, count: u32, far: bool) -> Result<(u64, u64), Error> {
        let mut data = alloc::vec![0; each * 512];
        let (mut us, mut sum, mut at) = (0, 0u64, start);
        for i in 0..count {
            let begin = time::micros();
            self.read_all(at, &mut data)?;
            us += time::micros() - begin;
            sum = crate::measure::sum(sum, &data);
            at = if far { start + (i + 1).wrapping_mul(7919) % 12000 * 8 } else { at + each as u32 };
        }
        crate::restart::watchdog();
        Ok((us, sum))
    }
}

/// Blocks, by the card's CSD, whose last 8 bits the controller leaves out.
fn size(csd: [u32; 4]) -> u64 {
    let csd = csd.iter().rev().fold(0u128, |all, part| all << 32 | *part as u128);
    let bits = |from: u32, count: u32| (csd >> (from - 8)) as u64 & ((1 << count) - 1);
    match bits(126, 2) {
        0 => (bits(62, 12) + 1) << (bits(47, 3) + 2 + bits(80, 4)) >> 9,
        1 => (bits(48, 22) + 1) << 10,
        2 => (bits(48, 28) + 1) << 10,
        _ => 0,
    }
}

fn clock(hz: u32) -> Result<(), Error> {
    let base = match mailbox::property(mailbox::CLOCK_RATE, [EMMC2_CLOCK, 0]) {
        Ok([_, base]) if base > 0 => base,
        _ => 100_000_000,
    };
    let divider = base.div_ceil(2 * hz).min(1023);
    let value = 0xE << 16 | (divider & 0xFF) << 8 | (divider >> 8) << 6;
    write(CLOCK, value);
    write(CLOCK, value | 1);
    wait(100_000, || read(CLOCK) & 2 != 0)?;
    write(CLOCK, value | 1 | 4);
    time::sleep(100);
    Ok(())
}

/// After an error: lets the command and data lines start over.
fn reset_lines() -> Result<(), Error> {
    write(CLOCK, read(CLOCK) | 3 << 25);
    wait(100_000, || read(CLOCK) & 3 << 25 == 0)
}

/// Waits for one of the bits in the interrupt status and clears it.
fn event(index: u32, bits: u32, us: u64) -> Result<(), Error> {
    let mut status = 0;
    let waited = wait(us, || {
        status = read(INTERRUPT);
        status & (bits | ERRORS) != 0
    });
    if waited.is_err() || status & ERRORS != 0 {
        write(INTERRUPT, !0);
        let _ = reset_lines();
        return Err(Error::Command(index, status));
    }
    write(INTERRUPT, bits);
    Ok(())
}

/// Waits until the card has all that `begin_many` gave it. False: it hasn't.
fn finish_many() -> bool {
    loop {
        let Some(many) = on_the_way() else { return true };
        match many.feed.step(&many.data[many.from..]) {
            Ok(false) => (),
            done => {
                *on_the_way() = None;
                if done.is_err() {
                    write(INTERRUPT, !0);
                    let _ = reset_lines();
                    // Whoever has begun it doesn't know yet.
                    LOST.store(true, Relaxed);
                }
                return done.is_ok();
            }
        }
    }
}

fn command(index: u32, kind: u32, argument: u32) -> Result<u32, Error> {
    finish_many();
    if STORING.swap(false, Relaxed) && event(24, TRANSFER_DONE, STORE_US as u64).is_err() {
        // Somebody else wants the card first.
        LOST.store(true, Relaxed);
    }
    if matches!(index, 0 | 24 | 25) {
        let ahead = ahead();
        ahead.runs.iter_mut().for_each(|r| r.count = 0);
        ahead.single &= index != 0;
    }
    let data = kind & 1 << 21 != 0 || kind == R1_BUSY;
    wait(1_000_000, || read(PRESENT) & (COMMAND_BUSY | if data { DATA_BUSY } else { 0 }) == 0)?;
    write(INTERRUPT, !0);
    write(ARGUMENT, argument);
    write(COMMAND, index << 24 | kind);
    event(index, COMMAND_DONE, 100_000)?;
    if kind == R1_BUSY {
        event(index, TRANSFER_DONE, 1_000_000)?;
    }
    Ok(read(RESPONSE))
}

impl BlockDevice for Card {
    type Error = Error;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Error> {
        let done = self.read_blocks(blocks, start);
        if done.is_err() {
            STARTED.store(NOT, Relaxed);
        }
        done
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), Error> {
        for (block, index) in blocks.iter().zip(start.0..) {
            self.hand_over(block, index)?;
            // Until the card has stored it.
            event(24, TRANSFER_DONE, 1_000_000)?;
        }
        Ok(())
    }

    fn num_blocks(&self) -> Result<BlockCount, Error> {
        Ok(BlockCount(u32::MAX))
    }
}

impl Device for Card {
    fn begin(&self, block: &Block, at: BlockIdx) -> Result<(), Error> {
        self.hand_over(block, at.0)?;
        SINCE.store(time::micros() as u32, Relaxed);
        LOST.store(false, Relaxed);
        STORING.store(true, Relaxed);
        Ok(())
    }

    fn begin_many(&self, data: &Rc<[u8]>, from: usize, count: usize, at: BlockIdx) -> Result<(), Error> {
        LOST.store(false, Relaxed);
        let feed = Feed::begin(self, at.0, count as u32)?;
        *on_the_way() = Some(Many { data: data.clone(), from, feed });
        Ok(())
    }

    fn reads(&self) -> usize {
        RUN
    }

    fn writes(&self) -> usize {
        MANY
    }

    fn stored(&self) -> Result<bool, Error> {
        if LOST.swap(false, Relaxed) {
            return Err(Error::Interrupted);
        }
        if let Some(many) = on_the_way() {
            let done = many.feed.step(&many.data[many.from..]);
            if !matches!(done, Ok(false)) {
                *on_the_way() = None;
            }
            if done.is_err() {
                write(INTERRUPT, !0);
                let _ = reset_lines();
            }
            return done;
        }
        if !STORING.load(Relaxed) {
            return Ok(true);
        }
        let status = read(INTERRUPT);
        if status & ERRORS != 0 || (time::micros() as u32).wrapping_sub(SINCE.load(Relaxed)) > STORE_US {
            STORING.store(false, Relaxed);
            write(INTERRUPT, !0);
            let _ = reset_lines();
            return Err(Error::Command(24, status));
        }
        if status & TRANSFER_DONE == 0 {
            return Ok(false);
        }
        write(INTERRUPT, TRANSFER_DONE);
        STORING.store(false, Relaxed);
        Ok(true)
    }
}

impl Card {
    fn hand_over(&self, block: &Block, at: u32) -> Result<(), Error> {
        finish_many();
        count(2, 1);
        write(BLOCK_SIZE_COUNT, 1 << 16 | 512);
        command(24, WRITE, self.address(at))?;
        event(24, CAN_WRITE, 500_000)?;
        for word in block.contents.as_chunks().0 {
            write(DATA, u32::from_le_bytes(*word));
        }
        Ok(())
    }

    fn read_blocks(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Error> {
        let known = ahead();
        if blocks.len() > 1 && !known.single && !known.runs.iter().any(|r| r.has(start.0)) {
            if self.read_into(start.0, blocks.len(), blocks.iter_mut().map(|b| &mut b.contents)).is_ok() {
                return Ok(());
            }
            self.refused();
        }
        for (block, index) in blocks.iter_mut().zip(start.0..) {
            let ahead = ahead();
            let at = match ahead.runs.iter().position(|r| r.has(index)) {
                Some(at) => at,
                None => {
                    let follows = !ahead.single && ahead.runs.iter().any(|r| r.count > 0 && r.start + r.count == index);
                    self.read_run(index, if follows { RUN } else { 1 })?
                }
            };
            let run = &self::ahead().runs[at];
            block.contents = run.data[(index - run.start) as usize];
        }
        Ok(())
    }

    /// Reads blocks that follow each other to the place of an older run.
    fn read_run(&self, start: u32, count: usize) -> Result<usize, Error> {
        let ahead = ahead();
        // The run before this one has done its duty; else it is the oldest one's turn.
        let at = ahead.runs.iter().position(|r| r.count > 0 && r.start + r.count == start).unwrap_or(ahead.next);
        if at == ahead.next {
            ahead.next = (at + 1) % RUNS;
        }
        ahead.runs[at].count = 0;
        match self.read_into(start, count, ahead.runs[at].data[..count].iter_mut()) {
            Err(_) if count > 1 => {
                self.refused();
                self.read_into(start, 1, ahead.runs[at].data[..1].iter_mut())?;
                (ahead.runs[at].start, ahead.runs[at].count) = (start, 1);
            }
            done => {
                done?;
                (ahead.runs[at].start, ahead.runs[at].count) = (start, count as u32);
            }
        }
        Ok(at)
    }

    /// After reading many at once went wrong: there may be no more blocks, or the card can't do it.
    fn refused(&self) {
        let _ = command(12, ABORT, 0);
        let _ = reset_lines();
        ahead().single = true;
    }

    fn read_into<'a>(&self, start: u32, count: usize, data: impl Iterator<Item = &'a mut [u8; 512]>) -> Result<(), Error> {
        let (index, kind) = if count > 1 { (18, READ_MANY) } else { (17, READ) };
        finish_many();
        self::count(0, count as u32);
        write(BLOCK_SIZE_COUNT, (count as u32) << 16 | 512);
        command(index, kind, self.address(start))?;
        for block in data {
            event(index, CAN_READ, 500_000)?;
            for word in block.as_chunks_mut().0 {
                *word = read(DATA).to_le_bytes();
            }
        }
        event(index, TRANSFER_DONE, 500_000)
    }
}

/// Blocks that follow each other, handed over to the card as fast as it takes them.
struct Feed {
    count: u32,
    done: u32,
    /// When the last step was done.
    since: u64,
}

impl Feed {
    fn begin(card: &Card, start: u32, count: u32) -> Result<Self, Error> {
        finish_many();
        self::count(2, count);
        write(BLOCK_SIZE_COUNT, count << 16 | 512);
        command(25, WRITE_MANY, card.address(start))?;
        Ok(Self { count, done: 0, since: time::micros() })
    }

    /// Hands the card what it takes now of `data`, which has all blocks. True: everything is stored.
    fn step(&mut self, data: &[u8]) -> Result<bool, Error> {
        // A few at once, for a fast card.
        for _ in 0..4 {
            let status = read(INTERRUPT);
            if status & ERRORS != 0 || time::micros() > self.since + 2_000_000 {
                return Err(Error::Command(25, status));
            }
            if self.done == self.count {
                if status & TRANSFER_DONE == 0 {
                    return Ok(false);
                }
                write(INTERRUPT, TRANSFER_DONE);
                return Ok(true);
            }
            if status & CAN_WRITE == 0 {
                return Ok(false);
            }
            write(INTERRUPT, CAN_WRITE);
            for word in data[self.done as usize * 512..][..512].as_chunks().0 {
                write(DATA, u32::from_le_bytes(*word));
            }
            self.done += 1;
            self.since = time::micros();
        }
        Ok(false)
    }
}

/// Writes blocks that follow each other, without waiting for the card: 100 times as fast as one by one. Nobody else may use
/// the card meanwhile, except for starting it anew.
pub struct Stream {
    start: u32,
    count: u32,
    feed: Option<Feed>,
    /// Of the card's starts.
    number: u32,
}

impl Stream {
    /// Up to 65535 blocks.
    pub fn new(start: u32, count: u32) -> Self {
        Self { start, count, feed: None, number: starts() }
    }

    /// Hands the card what it takes now of `data`, which is as long as all blocks. True: everything is stored.
    pub fn poll(&mut self, data: &[u8]) -> Result<bool, Error> {
        if self.number != starts() {
            return Err(Error::Interrupted);
        }
        let result = self.step(data);
        if !matches!(result, Ok(false)) {
            STREAMING.store(false, Relaxed);
        }
        if result.is_err() {
            write(INTERRUPT, !0);
            let _ = reset_lines();
            STARTED.store(NOT, Relaxed);
        }
        result
    }

    fn step(&mut self, data: &[u8]) -> Result<bool, Error> {
        let feed = match &mut self.feed {
            Some(feed) => feed,
            None => {
                let card = Card::started()?;
                // It may have to be started for this.
                self.number = starts();
                let feed = Feed::begin(&card, self.start, self.count);
                STREAMING.store(true, Relaxed);
                self.feed.insert(feed?)
            }
        };
        feed.step(data)
    }
}
