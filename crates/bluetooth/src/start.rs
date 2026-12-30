//! From no power to a chip that works.

use crate::radio::{Error, Radio, Wire};

const RESET: u16 = 0x0C03;
const SET_EVENTS: u16 = 0x0C01;
const SET_LE_HOST: u16 = 0x0C6D;
const READ_VERSION: u16 = 0x1001;
const READ_COMMANDS: u16 = 0x1002;
const READ_ADDRESS: u16 = 0x1009;
const READ_BUFFERS: u16 = 0x1005;
const LE_SET_EVENTS: u16 = 0x2001;
const LE_READ_BUFFERS: u16 = 0x2002;
/// The chip's own ones.
const SET_ADDRESS: u16 = 0xFC01;
const SET_SPEED: u16 = 0xFC18;
const TAKE_PATCH: u16 = 0xFC2E;

/// What it speaks without having been told otherwise.
const SLOW: u32 = 115_200;
const FAST: u32 = 3_000_000;

/// The times are those of Linux.
const OFF_US: u64 = 20_000;
const ON_US: u64 = 100_000;
const BEFORE_PATCH_US: u64 = 50_000;
const AFTER_PATCH_US: u64 = 250_000;

/// What the chip says of itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// 9 is Bluetooth 5.0.
    pub version: u8,
    pub manufacturer: u16,
    pub firmware: u16,
    /// Changes with the patch.
    pub build: u16,
    /// It computes with P-256 for us, which newer pairings need.
    pub curves: bool,
    /// Bytes in a packet and how many of them it holds: classic, and LE.
    pub room: (u16, u16),
    pub le_room: (u16, u16),
}

/// An address of our own made from that of the network socket: marked as not given by a maker, so nobody else has it.
pub fn own_address(mut mac: [u8; 6]) -> [u8; 6] {
    mac[0] = mac[0] & !1 | 2;
    mac
}

/// Starts the chip. `patch`: its firmware file, a list of commands. `address`: ours, as it is written.
pub async fn start<W: Wire>(radio: &mut Radio<W>, patch: Option<&[u8]>, address: [u8; 6]) -> Result<About, Error> {
    if patch.is_some_and(|p| commands(p).any(|c| c.is_none())) {
        return Err(Error::Patch);
    }
    radio.wire.power(false);
    radio.pause(OFF_US).await;
    radio.wire.set_speed(SLOW);
    radio.wire.power(true);
    radio.pause(ON_US).await;
    radio.clear();
    // Its first moments aren't the same each time.
    if radio.command(RESET, &[]).await.is_err() {
        radio.clear();
        radio.command(RESET, &[]).await?;
    }
    if let Some(patch) = patch {
        speed_up(radio).await?;
        radio.command(TAKE_PATCH, &[]).await?;
        radio.pause(BEFORE_PATCH_US).await;
        for (command, with) in commands(patch).flatten() {
            radio.command(command, with).await?;
        }
        // It starts anew, at its first speed.
        radio.set_speed(SLOW).await;
        radio.pause(AFTER_PATCH_US).await;
        radio.clear();
        radio.command(RESET, &[]).await?;
    }
    speed_up(radio).await?;
    let mut backwards = address;
    backwards.reverse();
    radio.command(SET_ADDRESS, &backwards).await?;
    if radio.ask::<6>(READ_ADDRESS, &[]).await? != backwards {
        return Err(Error::Refused(SET_ADDRESS, 0));
    }

    let [version, build_low, build_high, _, maker_low, maker_high, low, high] = radio.ask(READ_VERSION, &[]).await?;
    let known: [u8; 64] = radio.ask(READ_COMMANDS, &[]).await?;
    let [a, b, _, c, d, _, _] = radio.ask(READ_BUFFERS, &[]).await?;
    let [e, f, count] = radio.ask(LE_READ_BUFFERS, &[]).await?;
    // Everything of the first version, and those of LE. Of LE all of 4.2 but one that wants an answer: a device asking for
    // another rhythm.
    radio.command(SET_EVENTS, &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x1F, 0, 0x20]).await?;
    radio.command(LE_SET_EVENTS, &[0xDF, 1, 0, 0, 0, 0, 0, 0]).await?;
    radio.command(SET_LE_HOST, &[1, 0]).await?;
    Ok(About {
        version,
        manufacturer: u16::from_le_bytes([maker_low, maker_high]),
        firmware: u16::from_le_bytes([low, high]),
        build: u16::from_le_bytes([build_low, build_high]),
        curves: known[34] & 6 == 6,
        room: (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])),
        le_room: (u16::from_le_bytes([e, f]), count.into()),
    })
}

async fn speed_up<W: Wire>(radio: &mut Radio<W>) -> Result<(), Error> {
    let [a, b, c, d] = FAST.to_le_bytes();
    radio.command(SET_SPEED, &[0, 0, a, b, c, d]).await?;
    radio.set_speed(FAST).await;
    Ok(())
}

/// The commands in a patch file. `None`: it ends in the middle of one.
fn commands(mut file: &[u8]) -> impl Iterator<Item = Option<(u16, &[u8])>> {
    core::iter::from_fn(move || {
        if file.is_empty() {
            return None;
        }
        let next = file.split_first_chunk().and_then(|([low, high, len], rest)| {
            let (with, rest) = rest.split_at_checked((*len).into())?;
            file = rest;
            Some((u16::from_le_bytes([*low, *high]), with))
        });
        if next.is_none() {
            file = &[];
        }
        Some(next)
    })
}
