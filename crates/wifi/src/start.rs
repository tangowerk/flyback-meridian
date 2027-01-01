//! From no power to a chip whose firmware answers.

use crate::board;
use crate::bus::{Answer, BLOCK, BUS, Bus, Error, FRAMES, INSIDE, Order};
use crate::desk::{Desk, News};
use crate::talk::{CALLS, MASK, TO_CHIP_DATA, Talk, WANTS};
use alloc::{rc::Rc, string::String, vec::Vec};
use core::cell::RefCell;

/// What the chip wants of its maker, as the files are.
pub struct Files {
    pub firmware: Vec<u8>,
    /// How the board around it is made.
    pub board: Vec<u8>,
    /// Which channels may be used where, and how loud.
    pub countries: Vec<u8>,
}

/// What it says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// Its address in the network.
    pub mac: [u8; 6],
    /// Of the firmware.
    pub version: String,
    /// It does WPA2's handshake itself. Not every firmware does.
    pub has_keys: bool,
}

/// The chip of every Pi 4, and the revision that the files are for.
const CHIP: u16 = 0x4345;
const REVISION: u8 = 6;

// Registers of the bus itself.
const ENABLE: u32 = 0x02;
const READY: u32 = 0x03;
const CALL: u32 = 0x04;
const LINES: u32 = 0x07;
const PACE: u32 = 0x13;
const BLOCK_INSIDE: u32 = 0x110;
const BLOCK_FRAMES: u32 = 0x210;
// Of the way to the inside.
const WATERMARK: u32 = 0x10008;
const DEVICE: u32 = 0x10009;
const CLOCK: u32 = 0x1000E;
const PULL: u32 = 0x1000F;
const BUSY: u32 = 0x1001D;
const SLEEP: u32 = 0x1001F;
// Its clock: the slow one, the fast one; asked for, forced, there.
const SLOW_ASKED: u8 = 0x08;
const SLOW_FORCED: u8 = 0x01;
const SLOW_THERE: u8 = 0x40;
const FAST_ASKED: u8 = 0x10;
const FAST_FORCED: u8 = 0x02;
const FAST_THERE: u8 = 0x80;
const NOT_BY_ITSELF: u8 = 0x20;

const COMMON: u32 = 0x1800_0000;
/// Around its processor: whether it runs.
const PROCESSOR: u32 = 0x1810_2000;
const CONTROL: u32 = PROCESSOR + 0x408;
const RESET: u32 = PROCESSOR + 0x800;
const CLOCKED: u32 = 1;
const ALL_CLOCKED: u32 = 2;
const HALT: u32 = 0x20;
const MEMORY: u32 = 0x19_8000;
const MEMORY_SIZE: u32 = 0xC_8000;

const OFF_US: u64 = 20_000;
const ON_US: u64 = 150_000;
const FIRST_HZ: u32 = 400_000;
const SLOW_HZ: u32 = 25_000_000;
const FAST_HZ: u32 = 50_000_000;

/// Starts the chip. On the way it says in `desk` how far it is.
pub(crate) async fn start(mut bus: Bus, files: &Files, desk: Rc<RefCell<Desk>>) -> Result<(Talk, About), Error> {
    let board = board::pack(&files.board).ok_or(Error::File("the board's file"))?;
    // Its first word is where the processor begins: a jump in ARM code.
    let first = files.firmware.first_chunk().map(|b| u32::from_le_bytes(*b)).ok_or(Error::File("the firmware"))?;
    if files.firmware.len() + board.len() > MEMORY_SIZE as usize || files.firmware.len() < 100_000 {
        return Err(Error::File("the firmware"));
    }
    let say = |step| desk.borrow_mut().tell(News::Step(step));
    bus.slot.power(false);
    bus.pause(OFF_US).await;
    bus.slot.speed(FIRST_HZ, false);
    bus.slot.power(true);
    bus.pause(ON_US).await;
    find(&mut bus).await?;
    say("the chip is there");

    // A slow clock is enough to look around.
    let asked = NOT_BY_ITSELF | SLOW_ASKED;
    bus.put(INSIDE, CLOCK, asked).await?;
    bus.until(INSIDE, CLOCK, 1_000_000, "its slow clock", |c| c & (SLOW_THERE | FAST_THERE) != 0).await?;
    bus.put(INSIDE, CLOCK, NOT_BY_ITSELF | SLOW_FORCED).await?;
    bus.pause(65).await;
    bus.put(INSIDE, PULL, 0).await?;
    let id = bus.read(COMMON).await?;
    let (chip, revision) = (id as u16, (id >> 16) as u8 & 15);
    if (chip, revision) != (CHIP, REVISION) {
        return Err(Error::Chip(chip, revision));
    }
    // Its side of the bus never sleeps: that saves little, and is a step more each time.
    let sleep = bus.get(INSIDE, SLEEP).await?;
    bus.put(INSIDE, SLEEP, sleep | 1).await?;

    processor(&mut bus, HALT, HALT).await?;
    say("its firmware goes in");
    bus.store(MEMORY, &files.firmware).await?;
    bus.store(MEMORY + MEMORY_SIZE - board.len() as u32, &board).await?;
    // Or the firmware takes what was before for a wish of ours.
    bus.write(WANTS, !0).await?;
    bus.write(0, first).await?;
    processor(&mut bus, HALT, 0).await?;
    say("its firmware starts");

    bus.put(INSIDE, CLOCK, FAST_ASKED).await?;
    let clock = bus.until(INSIDE, CLOCK, 1_000_000, "its clock", |c| c & FAST_THERE != 0).await?;
    bus.put(INSIDE, CLOCK, clock & 0x1F | FAST_FORCED).await?;
    // The version of what we speak with it.
    bus.write(TO_CHIP_DATA, 4 << 16).await?;
    bus.put(BUS, ENABLE, 1 << INSIDE | 1 << FRAMES).await?;
    bus.until(BUS, READY, 3_000_000, "its frames", |r| r & 1 << FRAMES != 0).await?;
    bus.write(MASK, CALLS).await?;
    // As in Linux for this chip: how full its queue is before it goes on.
    bus.put(INSIDE, WATERMARK, 0x60).await?;
    let device = bus.get(INSIDE, DEVICE).await?;
    bus.put(INSIDE, DEVICE, device | 0x10).await?;
    bus.put(INSIDE, BUSY, 0x80 | 0x50).await?;

    let mut talk = Talk::new(bus, desk);
    let about = set_up(&mut talk, &files.countries).await?;
    Ok((talk, about))
}

/// On the bus: gives it a number, four lines and its pace.
async fn find(bus: &mut Bus) -> Result<(), Error> {
    const VOLTAGE: u32 = 0x30_0000;
    const IS_READY: u32 = 1 << 31;
    let mut plain = async |index, argument, answer| bus.order(Order { index, argument, answer, data: None }, &mut []).await;
    plain(0, 0, Answer::None).await?;
    plain(5, 0, Answer::Plain).await?;
    let mut tries = 0;
    while plain(5, VOLTAGE, Answer::Plain).await? & IS_READY == 0 {
        tries += 1;
        if tries > 1000 {
            return Err(Error::Start("its voltage"));
        }
    }
    let number = plain(3, 0, Answer::Checked).await? & 0xFFFF_0000;
    plain(7, number, Answer::Busy).await?;
    // Four lines, and no pull-up at the one that says that a card is there.
    bus.put(BUS, LINES, 0x80 | 2).await?;
    let pace = bus.get(BUS, PACE).await?;
    let is_fast = pace & 1 != 0;
    if is_fast {
        bus.put(BUS, PACE, pace | 2).await?;
    }
    bus.slot.speed(if is_fast { FAST_HZ } else { SLOW_HZ }, true);
    for at in [BLOCK_INSIDE, BLOCK_FRAMES] {
        bus.put(BUS, at, BLOCK as u8).await?;
        bus.put(BUS, at + 1, 0).await?;
    }
    bus.put(BUS, ENABLE, 1 << INSIDE).await?;
    bus.until(BUS, READY, 500_000, "its inside", |r| r & 1 << INSIDE != 0).await?;
    // It may call for both parts.
    bus.put(BUS, CALL, 7).await
}

/// Resets its processor, and leaves it halted or lets it go.
async fn processor(bus: &mut Bus, before: u32, after: u32) -> Result<(), Error> {
    if bus.read(RESET).await? & 1 == 0 {
        bus.write(CONTROL, before | ALL_CLOCKED | CLOCKED).await?;
        bus.read(CONTROL).await?;
        bus.write(RESET, 1).await?;
        bus.pause(20).await;
    }
    bus.write(CONTROL, after | ALL_CLOCKED | CLOCKED).await?;
    bus.read(CONTROL).await?;
    let mut tries = 0;
    while bus.read(RESET).await? & 1 != 0 {
        bus.write(RESET, 0).await?;
        bus.pause(50).await;
        tries += 1;
        if tries > 50 {
            return Err(Error::Start("its processor"));
        }
    }
    bus.write(CONTROL, after | CLOCKED).await?;
    bus.read(CONTROL).await.map(drop)
}

pub(crate) const UP: u32 = 2;
const SAVES_POWER: u32 = 86;
const EVENTS: [u32; 7] = [crate::frame::SET_NAME, crate::frame::DEAUTH, crate::frame::DEAUTH_BY, crate::frame::LEFT_BY, crate::frame::LINK, crate::frame::KEYS, crate::frame::SCANNED];

/// After what makes its firmware start something.
pub(crate) const SETTLE_US: u64 = 100_000;

async fn set_up(talk: &mut Talk, countries: &[u8]) -> Result<About, Error> {
    // One frame at a time, not several in one.
    talk.set_word("bus:txglom", 0).await?;
    load_countries(talk, countries).await?;
    let mac = talk.get("cur_etheraddr", 6).await?;
    let mac = *mac.first_chunk().ok_or(Error::Start("its address"))?;
    let version = talk.get("ver", 128).await?;
    let version: String = version.iter().take_while(|b| (b' '..=b'~').contains(b)).map(|b| char::from(*b)).collect();
    // Everywhere in the world: what some countries forbid is only listened to.
    talk.set("country", &[b'X', b'X', 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, b'X', b'X', 0, 0]).await?;
    // It is busy with that, and wouldn't answer what comes next.
    talk.wait(SETTLE_US).await?;
    let mut events = [0; 16];
    EVENTS.iter().for_each(|e| events[*e as usize / 8] |= 1 << (e % 8));
    talk.set("event_msgs", &events).await?;
    talk.wait(SETTLE_US).await?;
    talk.command(UP, true, &[]).await?;
    talk.wait(SETTLE_US).await?;
    talk.tell(SAVES_POWER, 0).await?;
    // Only a firmware that does the handshake itself knows this.
    let has_keys = talk.get("sup_wpa", 4).await.is_ok();
    Ok(About { mac, version, has_keys })
}

async fn load_countries(talk: &mut Talk, file: &[u8]) -> Result<(), Error> {
    const PIECE: usize = 1024;
    const KIND: u16 = 2;
    if file.is_empty() || file.len() > 64 << 10 {
        return Err(Error::File("the countries' file"));
    }
    let last = file.len().div_ceil(PIECE) - 1;
    for (i, piece) in file.chunks(PIECE).enumerate() {
        let marks = 0x1000 | if i == 0 { 2 } else { 0 } | if i == last { 4 } else { 0 };
        let mut data = Vec::with_capacity(12 + piece.len());
        data.extend_from_slice(&u16::to_le_bytes(marks));
        data.extend_from_slice(&KIND.to_le_bytes());
        data.extend_from_slice(&(piece.len() as u32).to_le_bytes());
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(piece);
        talk.set("clmload", &data).await?;
    }
    match talk.get("clmload_status", 4).await?.first_chunk().map(|b| u32::from_le_bytes(*b)) {
        Some(0) => Ok(()),
        _ => Err(Error::File("the countries' file")),
    }
}
