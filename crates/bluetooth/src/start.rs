//! From no power to a chip that works.

use crate::radio::{Error, Radio};

const RESET: u16 = 0x0C03;
const SET_EVENTS: u16 = 0x0C01;
const SET_LE_HOST: u16 = 0x0C6D;
const READ_VERSION: u16 = 0x1001;
const READ_COMMANDS: u16 = 0x1002;
const READ_ADDRESS: u16 = 0x1009;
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
/// Our own guess: one time in three nothing was heard of the first command after it.
const CHANGE_US: u64 = 30_000;

/// What the chip says of itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// Of its firmware: changes with the patch.
    pub build: u16,
    /// It computes with P-256 for us, which newer pairings need.
    pub curves: bool,
    /// Packets that it has room for.
    pub room: u8,
}

/// An address of our own made from that of the network socket: marked as not given by a maker, so nobody else has it.
pub fn own_address(mut mac: [u8; 6]) -> [u8; 6] {
    mac[0] = mac[0] & !1 | 2;
    mac
}

/// Starts the chip. `patch`: its firmware file, a list of commands. `address`: ours, as it is written.
pub async fn start(radio: &mut Radio, patch: Option<&[u8]>, address: [u8; 6]) -> Result<About, Error> {
    if patch.is_some_and(|p| commands(p).any(|c| c.is_none())) {
        return Err(Error::Patch);
    }
    // A chip that may send when it gets power waits to be told its speed, and does little else (Linux: drive_rts_on_open).
    radio.wire.hold(true);
    radio.wire.power(false);
    radio.pause(OFF_US).await;
    radio.wire.set_speed(SLOW);
    radio.wire.power(true);
    radio.pause(ON_US).await;
    radio.wire.hold(false);
    radio.clear();
    wake(radio).await?;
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
        wake(radio).await?;
    }
    speed_up(radio).await?;
    let mut backwards = address;
    backwards.reverse();
    radio.command(SET_ADDRESS, &backwards).await?;
    if radio.command(READ_ADDRESS, &[]).await? != backwards {
        return Err(Error::Refused(SET_ADDRESS, 0));
    }
    let version = radio.command(READ_VERSION, &[]).await?;
    let known = radio.command(READ_COMMANDS, &[]).await?;
    let room = radio.command(LE_READ_BUFFERS, &[]).await?;
    let ([_, low, high, ..], Some(known), [_, _, room, ..]) = (&version[..], known.get(34), &room[..]) else { return Err(Error::Short(READ_VERSION)) };
    radio.room = (*room).max(1).into();
    radio
        .commands(&[
            // Everything of the first version, and those of LE.
            (SET_EVENTS, &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x1F, 0, 0x20]),
            // Of LE all of 4.2 but one that wants an answer: a device asking for another rhythm.
            (LE_SET_EVENTS, &[0xDF, 1, 0, 0, 0, 0, 0, 0]),
            (SET_LE_HOST, &[1, 0]),
        ])
        .await?;
    Ok(About { build: u16::from_le_bytes([*low, *high]), curves: known & 6 == 6, room: *room })
}

/// Its first moments aren't the same each time.
async fn wake(radio: &mut Radio) -> Result<(), Error> {
    if radio.command(RESET, &[]).await.is_err() {
        radio.clear();
        radio.command(RESET, &[]).await?;
    }
    Ok(())
}

async fn speed_up(radio: &mut Radio) -> Result<(), Error> {
    let [a, b, c, d] = FAST.to_le_bytes();
    radio.command(SET_SPEED, &[0, 0, a, b, c, d]).await?;
    radio.set_speed(FAST).await;
    // What comes too early is lost, and the chip never answers.
    radio.pause(CHANGE_US).await;
    if radio.command(READ_ADDRESS, &[]).await.is_err() {
        radio.clear();
        radio.command(READ_ADDRESS, &[]).await?;
    }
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
