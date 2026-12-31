//! The SD card at EMMC2 (an SDHCI controller), at 50 MHz if it can do that. Block numbers have 32 bits, as in the card's commands: 2 TB.
//!
//! Blocks come and go by themselves (`Flight`) while the main loop turns: the controller copies them, or where it can't (QEMU) the CPU, some in each
//! step. Whoever reads one block after the other gets the next ones from memory (`Ahead`).
//!
//! After any fault at 50 MHz the card stays at 25 MHz until the next start of the system. Never 1.8 V, which the faster modes need: only a power cut
//! gets a card out of that again, and boards before revision 1.4 have no switch for its power. The next kernel wouldn't find it, and the
//! bootloader would have to turn everything off, memory and log included.

use crate::{PERIPHERALS, global::Global, mailbox, mmu, println, rest, seat, time, usb};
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
const ABILITIES: usize = 0x40;
const LIST: usize = 0x58;

const COMMAND_BUSY: u32 = 1;
const DATA_BUSY: u32 = 1 << 1;
const COMMAND_DONE: u32 = 1;
const TRANSFER_DONE: u32 = 1 << 1;
const CAN_WRITE: u32 = 1 << 4;
const CAN_READ: u32 = 1 << 5;
const ERRORS: u32 = 0xFFFF << 16;
/// In the host control: the timing for 50 MHz, and lists of buffers with addresses of 32 bits.
const FAST_TIMING: u32 = 1 << 2;
const BY_LIST: u32 = 2 << 3;
const CAN_LISTS: u32 = 1 << 19;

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
/// The controller fetches or stores the blocks itself.
const BY_ITSELF: u32 = 1;
const ABORT: u32 = R1_BUSY | 3 << 22;
const DATA_LINE: u32 = 1 << 20;

/// What the chip says of itself: its version is in the last byte.
const CHIP: usize = 0xFC40_4000;
const CHIP_C0: u32 = 0x20;
const EMMC2_CLOCK: u32 = 12;
/// On the firmware's GPIO expander: 1.8 V instead of 3.3 V for the card's signals.
const LOW_VOLTAGE: u32 = 128 + 4;
/// The card's power, there too.
const POWER: u32 = 128 + 6;
const GET_GPIO: u32 = 0x0003_0041;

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
    /// It isn't a card (seat.rs).
    Disk(luneo_beam_storage::Error),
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
    // SAFETY: a register of the controller; it only touches memory by the list of a `Flight`.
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
/// What was to be stored wasn't, and whoever began it doesn't know yet.
static LOST: AtomicBool = AtomicBool::new(false);
/// Somebody was told to wait for the card.
static WAITS: AtomicBool = AtomicBool::new(false);
/// The card runs at 50 MHz, and: it is never to do so again.
static FAST: AtomicBool = AtomicBool::new(false);
static SLOW: AtomicBool = AtomicBool::new(false);
/// How often reading went wrong since many blocks came at once.
static REFUSED: AtomicU8 = AtomicU8::new(0);
/// What the controller adds to addresses in RAM, or `NOT_ITSELF`: it doesn't copy, or nobody has seen yet that it does it right.
static OFFSET: AtomicU32 = AtomicU32::new(NOT_ITSELF);
const NOT_ITSELF: u32 = 1;

/// Blocks in one command: whoever needs the card for something else waits for the end of it, no more than 2 ms.
const LONG: usize = 64;
const LONG_IF_SLOW: usize = 32;
/// Written in one command while no game needs its time: each costs the card 2 ms beside its data, so short ones are 9 MB/s and these 18.
const LONGEST: usize = 512;
/// A smaller piece at the end of a file is in its folder at once.
const LARGE: usize = 16 << 10;
/// The same for those who wait in place, and the least that is read ahead.
const RUN: usize = 8;
const WAITED: usize = 32;
/// So many runs are kept: files with small clusters are read in turns with the table that says where they go on.
const RUNS: usize = 8;

/// Whole lines of the caches: the controller goes past them.
#[repr(align(64))]
struct Area([u8; LONG * 512]);

/// What was read lately, and what follows it. Whatever is written goes out of it, and every start of the card empties it, so it is never old.
struct Ahead {
    runs: [Run; RUNS],
    clock: u32,
    /// The card has refused to give many at once: one by one until it is started again.
    single: bool,
}

struct Run {
    start: u32,
    count: u32,
    /// When somebody took something from it.
    used: u32,
    /// It goes on where another one ended: then the next one is read before anybody wants it.
    follows: bool,
}

static AHEAD: Global<Ahead> = Global::new(Ahead { runs: [const { Run { start: 0, count: 0, used: 0, follows: false } }; RUNS], clock: 0, single: false });

/// For each run, and at the end those for what is written.
static AREAS: Global<[Area; RUNS + LONGEST / LONG]> = Global::new([const { Area([0; LONG * 512]) }; RUNS + LONGEST / LONG]);
const OUT: usize = RUNS;

/// The controller's list: how, how much, where, for each area.
#[repr(align(64))]
struct List([[u32; 2]; LONGEST / LONG]);
static LIST_OUT: Global<List> = Global::new(List([[0; 2]; LONGEST / LONG]));

/// A game needs its time.
static CAREFUL: AtomicBool = AtomicBool::new(false);
/// Of the card that was started last, and how often it was another one than before.
static NAME: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static CARDS: AtomicU32 = AtomicU32::new(0);

fn ahead() -> &'static mut Ahead {
    // SAFETY: only core 0 uses the card, and nobody keeps the reference while calling something that asks for it again.
    unsafe { AHEAD.get() }
}

fn area(i: usize) -> &'static mut [u8; LONG * 512] {
    // SAFETY: as above; the controller has no part of one that somebody looks at, see `Flight`.
    unsafe { &mut AREAS.get()[i].0 }
}

/// All that is written in one command.
fn out() -> &'static mut [u8] {
    // SAFETY: as above.
    let areas = unsafe { &mut AREAS.get()[OUT..] };
    // SAFETY: an `Area` is nothing but its bytes, whose number is a multiple of what it is aligned to.
    unsafe { core::slice::from_raw_parts_mut(areas.as_mut_ptr().cast(), size_of_val(areas)) }
}

impl Run {
    fn has(&self, index: u32) -> bool {
        index.wrapping_sub(self.start) < self.count
    }
}

/// Blocks on their way to the card or from there. There is one at a time, and every other command waits for its end.
#[derive(Clone, Copy)]
struct Flight {
    /// `OUT`, or the run that they are for.
    area: usize,
    start: u32,
    by_itself: bool,
    follows: bool,
    feed: Feed,
}

/// So many steps from now one goes wrong, for tests.
#[cfg(feature = "test-keys")]
pub static STUMBLE: AtomicU32 = AtomicU32::new(0);

/// So many starts of the card go wrong, for tests.
#[cfg(feature = "test-keys")]
pub static REFUSE: AtomicU32 = AtomicU32::new(0);

static FLIGHT: Global<Option<Flight>> = Global::new(None);

fn flight() -> &'static mut Option<Flight> {
    // SAFETY: only core 0 uses the card, and nobody keeps the reference while calling something that asks for it again.
    unsafe { FLIGHT.get() }
}

impl Flight {
    fn index(&self) -> u32 {
        if self.area == OUT { 25 } else { 18 }
    }

    /// Goes on with it. True: all of it is there, or stored.
    fn step(&mut self) -> Result<bool, Error> {
        #[cfg(feature = "test-keys")]
        if STUMBLE.load(Relaxed) > 0 && STUMBLE.fetch_sub(1, Relaxed) == 1 {
            return Err(Error::Command(self.index(), 0xBAD));
        }
        if !self.by_itself {
            return if self.area == OUT { self.feed.step(out()) } else { self.feed.take(area(self.area)) };
        }
        let status = read(INTERRUPT);
        if status & ERRORS != 0 {
            return Err(Error::Command(self.index(), status));
        }
        if status & TRANSFER_DONE == 0 {
            return self.feed.late(self.index(), status);
        }
        write(INTERRUPT, TRANSFER_DONE);
        if self.area != OUT {
            // Lines that the processor fetched on its own meanwhile are old.
            mmu::clean_invalidate(area(self.area).as_ptr() as usize, self.feed.count as usize * 512);
        }
        Ok(true)
    }
}

/// Goes on with what is on its way, if there is something. `Ok(true)`: nothing is any more.
fn go_on() -> Result<bool, Error> {
    let Some(f) = flight() else { return Ok(true) };
    let done = f.step();
    if matches!(done, Ok(false)) {
        return done;
    }
    let f = *f;
    *flight() = None;
    if let Err(e) = &done {
        // The card may still want the rest of what was to be written.
        STREAMING.fetch_or(f.area == OUT, Relaxed);
        write(INTERRUPT, !0);
        let _ = reset_lines();
        failed(e);
    } else if f.area != OUT {
        if f.feed.count > 1 {
            REFUSED.store(0, Relaxed);
        }
        let ahead = ahead();
        ahead.runs[f.area] = Run { start: f.start, count: f.feed.count, used: ahead.clock, follows: f.follows };
    }
    done
}

/// Waits until nothing is on its way.
fn finish() -> Result<(), Error> {
    while let Some(f) = flight() {
        let stores = f.area == OUT;
        if let Err(e) = go_on() {
            // Whoever has begun it doesn't know yet. What was read may be read again.
            LOST.fetch_or(stores, Relaxed);
            return Err(e);
        }
    }
    Ok(())
}

/// A fault may be one of the line, and slower is safer.
fn failed(why: &Error) {
    if FAST.swap(false, Relaxed) {
        SLOW.store(true, Relaxed);
        STARTED.store(NOT, Relaxed);
        println!("card: {why} at 50 MHz, from now on 25 MHz");
    }
}

/// Nothing goes to memory any more: before another kernel starts.
pub fn stop() {
    let _ = finish();
}

/// The last start of the card went wrong: there is none, or it can't be used.
static MISSING: AtomicBool = AtomicBool::new(false);

pub fn is_missing() -> bool {
    MISSING.load(Relaxed)
}

/// Somebody has to wait. If the CPU copies, asking again is what makes it go on.
fn waits() {
    WAITS.fetch_or(flight().is_some_and(|f| f.by_itself), Relaxed);
    rest::not_for(rest::STEP_US);
}

/// Whether somebody had to wait for the card since this was asked: then it is no use to ask again in the same turn.
pub fn take_waits() -> bool {
    WAITS.swap(false, Relaxed) | matches!(seat::part(), Some(Ok(part)) if part.disk().take_waits())
}

/// Whether what was written is there for good. Else ask again, and only then it will be.
pub fn is_stored() -> Result<bool, Error> {
    match seat::part() {
        Some(part) => part?.disk().is_stored().map_err(Error::Disk).map(later),
        None => Ok(true),
    }
}

/// What isn't there yet comes when USB goes on, also for those who wait in a loop.
fn later(done: bool) -> bool {
    if !done {
        usb::turn();
    }
    done
}

/// Whatever was known of the one before isn't true any more.
pub fn is_another() {
    CARDS.fetch_add(1, Relaxed);
    STARTS.fetch_add(1, Relaxed);
}

/// Its CID register, all zero as long as there was none: see `luneo_beam_post::card_name`.
pub fn cid() -> [u32; 4] {
    NAME.each_ref().map(|n| n.load(Relaxed))
}

/// Another number: another card.
pub fn cards() -> u32 {
    CARDS.load(Relaxed)
}

/// Whether a game needs its time: whoever wants something else of the card must not wait for long.
pub fn be_careful(careful: bool) {
    CAREFUL.store(careful, Relaxed);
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
        if let Some(part) = seat::part() {
            return part.map(|_| Self { blocks: true });
        }
        match STARTED.load(Relaxed) {
            NOT => Self::new(),
            how => Ok(Self { blocks: how == BLOCKS }),
        }
    }

    /// Starts the card from the beginning, whatever the firmware left.
    pub fn new() -> Result<Self, Error> {
        if let Some(part) = seat::part() {
            STARTS.fetch_add(1, Relaxed);
            return part.map(|_| Self { blocks: true });
        }
        let card = Self::start()?;
        if SLOW.load(Relaxed) {
            return Ok(card);
        }
        let Err(why) = card.hurry() else { return Ok(card) };
        // Out of whatever it is in now.
        FAST.store(false, Relaxed);
        SLOW.store(true, Relaxed);
        println!("card: it doesn't get faster than 25 MHz: {why}");
        Self::start()
    }

    /// What no reset of the controller helps against may go away with the card's power: the second try begins with that, and is slower. Whoever asks
    /// again after both went wrong gets one try each time, so that a card that comes later is found and a Pi without one isn't held up.
    fn start() -> Result<Self, Error> {
        let begin = time::micros();
        let was_missing = is_missing();
        let mut done = Self::start_once(400_000);
        if let Err(e) = &done
            && !was_missing
        {
            tell(e);
            power_cycle();
            done = Self::start_once(200_000);
            let ms = (time::micros() - begin) / 1000;
            match &done {
                Ok(_) => println!("card: started with the second try, after {ms} ms"),
                Err(e) => println!("card: not started with two tries, {ms} ms: {e}"),
            }
        }
        MISSING.store(done.is_err(), Relaxed);
        if was_missing && done.is_ok() {
            println!("card: it is there now");
        }
        done
    }

    /// `hz`: until the card has a number.
    fn start_once(hz: u32) -> Result<Self, Error> {
        #[cfg(feature = "test-keys")]
        if REFUSE.load(Relaxed) > 0 {
            REFUSE.fetch_sub(1, Relaxed);
            STARTED.store(NOT, Relaxed);
            return Err(Error::Command(0, 0xBAD));
        }
        STARTED.store(NOT, Relaxed);
        STARTS.fetch_add(1, Relaxed);
        let _ = finish();
        LOST.store(false, Relaxed);
        FAST.store(false, Relaxed);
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
        write(HOST_CONTROL, 0x0F << 8 | BY_LIST); // 3.3 V, on
        write(SIGNAL_ENABLE, 0);
        write(INTERRUPT_ENABLE, !0);
        clock(hz)?;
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
        let name: [u32; 4] = core::array::from_fn(|i| read(RESPONSE + 4 * i));
        if NAME.iter().zip(name).fold(false, |other, (n, new)| n.swap(new, Relaxed) != new || other) {
            CARDS.fetch_add(1, Relaxed);
        }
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

    /// As fast as the card and the controller can do it. An error: the card must be started again, and be left as it is.
    fn hurry(&self) -> Result<(), Error> {
        // What every card has, to compare: it ends with 55 AA.
        let mut known = [[0; 512]];
        self.read_into(0, 1, known.iter_mut())?;
        if OFFSET.load(Relaxed) == NOT_ITSELF && read(ABILITIES) & CAN_LISTS != 0 {
            self.prove(&known[0]);
        }
        // Cards before version 1.10 don't know the question for modes.
        let version = self.short_data::<8>(51, true, 0)?[0] & 15;
        if version > 0 && self.short_data::<64>(6, false, 0x00FF_FFF1)?[13] & 2 != 0 {
            FAST.store(true, Relaxed);
            if self.short_data::<64>(6, false, 0x80FF_FFF1)?[16] & 15 != 1 {
                return Err(Error::Command(6, 0));
            }
            write(HOST_CONTROL, read(HOST_CONTROL) | FAST_TIMING);
            clock(50_000_000)?;
            let mut again = [Block::new()];
            self.read_blocks(&mut again, 0)?;
            if again[0].contents != known[0] {
                return Err(Error::Command(17, 0));
            }
        }
        Ok(())
    }

    /// Whether the controller copies to where it should. The first chips show it the RAM at 3 GB, those from C0 on where it is. Never to be found out by
    /// trying: at the wrong place there is no memory with 2 GB, and with more of it any list, that sends the controller anywhere.
    fn prove(&self, known: &[u8; 512]) {
        // SAFETY: a register without side effects, on every Pi 4.
        let chip = unsafe { read_volatile(CHIP as *const u32) };
        let offset = if chip & 0xFF < CHIP_C0 { 0xC000_0000 } else { 0 };
        for _ in 0..2 {
            area(0)[..512].fill(0xA5);
            OFFSET.store(offset, Relaxed);
            let done = self.launch(0, 0, 1, false).and_then(|()| finish());
            // Not to be taken for what is on the card before it is compared.
            ahead().runs[0].count = 0;
            if done.is_ok() && area(0)[..512] == *known {
                return;
            }
            println!("card: the controller doesn't copy by itself, chip {chip:#x}: {done:?}");
            // The card goes on sending, and the next command would get that for its answer.
            time::sleep(1000);
        }
        OFFSET.store(NOT_ITSELF, Relaxed);
    }

    /// An answer of a few bytes on the data lines. `special`: of the commands that come after another one.
    fn short_data<const N: usize>(&self, index: u32, special: bool, argument: u32) -> Result<[u8; N], Error> {
        if special {
            command(55, R1, ADDRESS.load(Relaxed))?;
        }
        let _ = finish();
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

    /// Begins to read blocks for a run, or to write those that are in `OUT`.
    fn launch(&self, area: usize, start: u32, count: usize, follows: bool) -> Result<(), Error> {
        let _ = finish();
        if STARTED.load(Relaxed) == NOT {
            return Err(Error::Interrupted);
        }
        let writes = area == OUT;
        if writes {
            forget(start, count as u32);
        } else {
            ahead().runs[area].count = 0;
        }
        self::count(if writes { 2 } else { 0 }, count as u32);
        let (index, mut kind) = match (writes, count) {
            (true, 1) => (24, WRITE),
            (true, _) => (25, WRITE_MANY),
            (false, 1) => (17, READ),
            (false, _) => (18, READ_MANY),
        };
        let offset = OFFSET.load(Relaxed);
        let by_itself = offset != NOT_ITSELF;
        if by_itself {
            let (address, len) = (self::area(area).as_ptr() as usize, count * 512);
            // SAFETY: only core 0 uses the card, and the controller has nothing to do.
            let list = unsafe { LIST_OUT.get() };
            let parts = count.div_ceil(LONG);
            for (i, line) in list.0.iter_mut().enumerate().take(parts) {
                let at = i * LONG * 512;
                // With data, and valid; the last one says so.
                *line = [0x21 | if i + 1 == parts { 2 } else { 0 } | ((len - at).min(LONG * 512) as u32) << 16, (address + at) as u32 + offset];
            }
            let list = &raw const *list as usize;
            mmu::clean(list, size_of::<List>());
            mmu::clean_invalidate(address, len);
            write(LIST, list as u32 + offset);
            kind |= BY_ITSELF;
        }
        write(BLOCK_SIZE_COUNT, (count as u32) << 16 | 512);
        command(index, kind, self.address(start))?;
        *flight() = Some(Flight { area, start, by_itself, follows, feed: Feed { count: count as u32, done: 0, since: time::micros() } });
        Ok(())
    }

    /// Reads a block and what is wanted with it, unless that is under way.
    fn bring(&self, index: u32, wanted: usize, most: usize) -> Result<(), Error> {
        if flight().is_some_and(|f| f.area != OUT && index.wrapping_sub(f.start) < f.feed.count) {
            return Ok(());
        }
        let ahead = ahead();
        let before = ahead.runs.iter().find(|r| r.count > 0 && r.start + r.count == index).map(|r| r.count as usize);
        let count = before.map_or(wanted, |n| (n * 4).clamp(RUN, most).max(wanted));
        self.launch(oldest(), index, self.limited(index, count), before.is_some())
    }

    /// As many as there are, and as may be read at once.
    fn limited(&self, index: u32, count: usize) -> usize {
        let left = match Self::size() {
            0 if count > RUN => RUN,
            0 => count,
            size => size.saturating_sub(index as u64).min(count as u64) as usize,
        };
        if ahead().single { 1 } else { left.clamp(1, self.long()) }
    }

    fn long(&self) -> usize {
        if FAST.load(Relaxed) { LONG } else { LONG_IF_SLOW }
    }

    /// Copies a block that is there, and has the next ones read if somebody reads one after the other.
    fn copy(&self, index: u32, to: &mut Block, most: usize) -> bool {
        let ahead = ahead();
        let Some(at) = ahead.runs.iter().position(|r| r.has(index)) else { return false };
        ahead.clock += 1;
        let run = &mut ahead.runs[at];
        run.used = ahead.clock;
        let from = (index - run.start) as usize * 512;
        to.contents.copy_from_slice(&area(at)[from..][..512]);
        let (end, count) = (run.start + run.count, (run.count as usize * 4).clamp(RUN, most));
        let goes_on = run.follows && flight().is_none() && !ahead.single && (end as u64) < Self::size() && !ahead.runs.iter().any(|r| r.has(end));
        if goes_on {
            // If nothing comes of it, whoever wants it hears of that.
            let _ = self.launch(oldest(), end, self.limited(end, count), true);
        }
        true
    }

    /// After reading many at once went wrong: there may be no more blocks, or the card can't do it.
    fn refused(&self) {
        let _ = command(12, ABORT, 0);
        let _ = reset_lines();
        ahead().single = true;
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
        finish()?;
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
        let gpio = mailbox::property(GET_GPIO, [LOW_VOLTAGE, 0]);
        let power = mailbox::property(GET_GPIO, [POWER, 0]);
        let base = mailbox::property(mailbox::CLOCK_RATE, [EMMC2_CLOCK, 0]);
        alloc::format!("blocks {} of {}, controller {caps:x?}, scr {scr:x?}, modes {modes:x?}, fast {}, offset {:#x}, low voltage {gpio:?}, power {power:?}, base {base:?}", self.blocks, Self::size(), FAST.load(Relaxed), OFFSET.load(Relaxed))
    }

    /// Reads `count` times `each` blocks: microseconds, and a sum of what came. `how`: `far`, not one after the other; `self`, copied by the
    /// controller (up to `LONG`).
    pub fn measure(&self, start: u32, each: usize, count: u32, how: &str) -> Result<(u64, u64), Error> {
        let far = how.contains("far");
        let mut data = alloc::vec![0; each * 512];
        let (mut us, mut sum, mut at) = (0, 0u64, start);
        for i in 0..count {
            let begin = time::micros();
            if how.contains("self") {
                self.launch(0, at, each, false)?;
                finish()?;
                ahead().runs[0].count = 0;
                data.copy_from_slice(&area(0)[..each * 512]);
            } else {
                self.read_all(at, &mut data)?;
            }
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

/// Without power for 20 ms, also none from the controller's lines. Boards before revision 1.4 have no switch: there nothing happens.
fn power_cycle() {
    // Never while the card stores something. The lines of a missing one are high.
    let _ = wait(250_000, || read(PRESENT) & DATA_LINE != 0);
    write(CLOCK, 1 << 24);
    let _ = wait(10_000, || read(CLOCK) & 1 << 24 == 0);
    let _ = mailbox::property(mailbox::SET_GPIO, [POWER, 0]);
    time::sleep(20_000);
    let _ = mailbox::property(mailbox::SET_GPIO, [POWER, 1]);
    time::sleep(5000);
}

/// What may tell why the card doesn't start.
fn tell(why: &Error) {
    let line = |id: u32| mailbox::property(GET_GPIO, [id, 0]).map_or(9, |[_, level]| level);
    let base = mailbox::property(mailbox::CLOCK_RATE, [EMMC2_CLOCK, 0]).map_or(0, |[_, hz]| hz);
    if cfg!(feature = "qemu-card") {
        println!("card: this kernel is built for QEMU, on a Pi it finds no card");
    }
    println!("card: {why}, lines {:#x}, clock {:#x} of {base}, control {:#x} {:#x}, power {}, low voltage {}", read(PRESENT), read(CLOCK), read(HOST_CONTROL), read(0x3C), line(POWER), line(LOW_VOLTAGE));
}

fn clock(hz: u32) -> Result<(), Error> {
    let base = match mailbox::property(mailbox::CLOCK_RATE, [EMMC2_CLOCK, 0]) {
        // It is 100 MHz. A lower one that isn't true would make the card's clock too fast.
        Ok([_, base]) if base >= 50_000_000 => base,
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
        let why = Error::Command(index, status);
        failed(&why);
        return Err(why);
    }
    write(INTERRUPT, bits);
    Ok(())
}

/// The run that makes room next: one that is empty, or that nobody has used for the longest time. Not one whose last block was taken: a block of
/// the table is one of those at once, and is needed again for each block of the file.
fn oldest() -> usize {
    let runs = &ahead().runs;
    (0..RUNS).min_by_key(|i| (runs[*i].count > 0, runs[*i].used)).unwrap_or(0)
}

/// What is written to these blocks isn't what was read there before.
fn forget(start: u32, count: u32) {
    for run in &mut ahead().runs {
        if run.start < start.saturating_add(count) && start < run.start + run.count {
            run.count = 0;
        }
    }
}

fn command(index: u32, kind: u32, argument: u32) -> Result<u32, Error> {
    let _ = finish();
    if index == 0 {
        let ahead = ahead();
        ahead.runs.iter_mut().for_each(|r| r.count = 0);
        ahead.single = false;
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
        if let Some(part) = seat::part() {
            return seat::read(&part?, blocks, start.0);
        }
        let fast = FAST.load(Relaxed);
        match self.read_blocks(blocks, start.0) {
            // Slower it may be right.
            Err(_) if fast => Self::new()?.read_blocks(blocks, start.0),
            done => done,
        }
        .inspect_err(|_| STARTED.store(NOT, Relaxed))
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), Error> {
        if let Some(part) = seat::part() {
            return seat::write(&part?, blocks, start.0);
        }
        for (block, index) in blocks.iter().zip(start.0..) {
            let fast = FAST.load(Relaxed);
            // Until the card has stored it.
            match self.store(block, index).and_then(|()| finish()) {
                Err(_) if fast => {
                    Self::new()?.store(block, index)?;
                    finish()?;
                }
                done => done?,
            }
        }
        Ok(())
    }

    fn num_blocks(&self) -> Result<BlockCount, Error> {
        Ok(BlockCount(u32::MAX))
    }
}

impl Device for Card {
    fn begin(&self, block: &Block, at: BlockIdx) -> Result<(), Error> {
        if let Some(part) = seat::part() {
            return part?.begin(block, at).map_err(Error::Disk);
        }
        self.store(block, at.0)
    }

    fn begin_many(&self, data: &Rc<[u8]>, from: usize, count: usize, at: BlockIdx) -> Result<(), Error> {
        if let Some(part) = seat::part() {
            return part?.begin_many(data, from, count, at).map_err(Error::Disk);
        }
        let _ = finish();
        out()[..count * 512].copy_from_slice(&data[from..][..count * 512]);
        self.launch(OUT, at.0, count, false)
    }

    fn fetch(&self, blocks: &mut [Block], at: BlockIdx) -> Result<bool, Error> {
        if let Some(part) = seat::part() {
            return part?.fetch(blocks, at).map_err(Error::Disk).map(later);
        }
        let stores = flight().is_some_and(|f| f.area == OUT);
        if go_on().is_err() {
            LOST.fetch_or(stores, Relaxed);
            // Whatever it was for: who still wants it asks for it now, and a card that was too fast has to be started again.
            if STARTED.load(Relaxed) == NOT || REFUSED.fetch_add(1, Relaxed) == 0 {
                STARTED.store(NOT, Relaxed);
                return Err(Error::Interrupted);
            }
            self.refused();
        }
        if ahead().single {
            // More of them than there are runs to keep them.
            return self.read_blocks(blocks, at.0).map(|()| true);
        }
        let mut have = [false; LONG];
        let known = ahead();
        for (have, index) in have.iter_mut().zip(at.0..).take(blocks.len()) {
            *have = known.runs.iter().any(|r| r.has(index));
        }
        if let Some(missing) = have[..blocks.len()].iter().position(|h| !h) {
            if flight().is_none() {
                self.bring(at.0 + missing as u32, blocks.len() - missing, LONG)?;
            }
            waits();
            return Ok(false);
        }
        // Copying the last one may begin to read what follows, in the place of one that is done.
        for (block, index) in blocks.iter_mut().zip(at.0..) {
            if !self.copy(index, block, LONG) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn reads(&self) -> usize {
        if let Some(Ok(part)) = seat::part() {
            return part.reads();
        }
        // One by one they take longer than a turn should.
        if ahead().single { RUN } else { self.long() }
    }

    fn writes(&self) -> usize {
        if let Some(Ok(part)) = seat::part() {
            return part.writes();
        }
        if FAST.load(Relaxed) && !CAREFUL.load(Relaxed) { LONGEST } else { self.long() }
    }

    fn is_lazy(&self, len: usize) -> bool {
        len >= LARGE || seat::is_usb()
    }

    fn barrier(&self) {
        if let Some(Ok(part)) = seat::part() {
            part.barrier();
        }
    }

    fn is_free(&self) -> bool {
        if let Some(part) = seat::part() {
            return part.is_ok_and(|p| p.is_free());
        }
        // A fault of what is read ahead is found again by whoever wants it.
        if flight().is_some_and(|f| f.area != OUT) && matches!(go_on(), Ok(false)) {
            waits();
            return false;
        }
        true
    }

    fn stored(&self) -> Result<bool, Error> {
        if let Some(part) = seat::part() {
            return part?.stored().map_err(Error::Disk).map(later);
        }
        if LOST.swap(false, Relaxed) {
            return Err(Error::Interrupted);
        }
        if flight().is_none_or(|f| f.area != OUT) {
            return Ok(true);
        }
        let done = go_on()?;
        if !done {
            waits();
        }
        Ok(done)
    }
}

impl Card {
    fn store(&self, block: &Block, at: u32) -> Result<(), Error> {
        let _ = finish();
        area(OUT)[..512].copy_from_slice(&block.contents);
        self.launch(OUT, at, 1, false)
    }

    /// Waits for every block that isn't there.
    fn read_blocks(&self, blocks: &mut [Block], start: u32) -> Result<(), Error> {
        for (block, index) in blocks.iter_mut().zip(start..) {
            while !self.copy(index, block, WAITED) {
                let many = !ahead().single;
                let done = self.bring(index, 1, WAITED).and_then(|()| finish());
                if done.is_err() && (!many || STARTED.load(Relaxed) == NOT) {
                    return done;
                } else if done.is_err() {
                    self.refused();
                }
            }
        }
        Ok(())
    }

    fn read_into<'a>(&self, start: u32, count: usize, data: impl Iterator<Item = &'a mut [u8; 512]>) -> Result<(), Error> {
        let (index, kind) = if count > 1 { (18, READ_MANY) } else { (17, READ) };
        let _ = finish();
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

/// Blocks that follow each other, handed over to the card as fast as it takes them, or taken from there.
#[derive(Clone, Copy)]
struct Feed {
    count: u32,
    done: u32,
    /// When the last step was done.
    since: u64,
}

impl Feed {
    /// Nothing has come yet: whether it still may. What is there is never late, even if nobody has asked for it for long.
    fn late(&self, index: u32, status: u32) -> Result<bool, Error> {
        if time::micros() > self.since + 2_000_000 { Err(Error::Command(index, status)) } else { Ok(false) }
    }

    fn begin(card: &Card, start: u32, count: u32) -> Result<Self, Error> {
        let _ = finish();
        if STARTED.load(Relaxed) == NOT {
            return Err(Error::Interrupted);
        }
        forget(start, count);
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
            if status & ERRORS != 0 {
                return Err(Error::Command(25, status));
            }
            if self.done == self.count {
                if status & TRANSFER_DONE == 0 {
                    return self.late(25, status);
                }
                write(INTERRUPT, TRANSFER_DONE);
                return Ok(true);
            }
            if status & CAN_WRITE == 0 {
                return self.late(25, status);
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

    /// Takes what the card has for us now. True: everything is there.
    fn take(&mut self, data: &mut [u8]) -> Result<bool, Error> {
        for _ in 0..4 {
            let status = read(INTERRUPT);
            if status & ERRORS != 0 {
                return Err(Error::Command(18, status));
            }
            let is_last = self.done == self.count;
            let bit = if is_last { TRANSFER_DONE } else { CAN_READ };
            if status & bit == 0 {
                return self.late(18, status);
            }
            write(INTERRUPT, bit);
            if is_last {
                return Ok(true);
            }
            for word in data[self.done as usize * 512..][..512].as_chunks_mut().0 {
                *word = read(DATA).to_le_bytes();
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
    /// Blocks that a disk has taken.
    sent: u32,
    /// Of the card's starts.
    number: u32,
}

impl Stream {
    /// Up to 65535 blocks.
    pub fn new(start: u32, count: u32) -> Self {
        Self { start, count, feed: None, sent: 0, number: starts() }
    }

    /// Hands the card what it takes now of `data`, which is as long as all blocks. True: everything is stored.
    pub fn poll(&mut self, data: &[u8]) -> Result<bool, Error> {
        if self.number != starts() {
            return Err(Error::Interrupted);
        }
        if let Some(part) = seat::part() {
            return self.send(&part?, data);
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

    /// The same for a disk: a piece in every turn.
    fn send(&mut self, part: &luneo_beam_storage::Part, data: &[u8]) -> Result<bool, Error> {
        const PIECE: u32 = 256;
        let count = PIECE.min(self.count - self.sent);
        if count == 0 {
            return is_stored();
        }
        if part.stored().map_err(Error::Disk).map(later)? {
            let from = self.sent as usize * 512;
            part.begin_many(&Rc::from(&data[from..from + count as usize * 512]), 0, count as usize, BlockIdx(self.start + self.sent)).map_err(Error::Disk)?;
            self.sent += count;
        }
        Ok(false)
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
