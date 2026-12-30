//! From no power to a chip that works.

use crate::radio::{Error, Radio};

const RESET: u16 = 0x0C03;
const SET_EVENTS: u16 = 0x0C01;
const SET_LE_HOST: u16 = 0x0C6D;
const SET_CLASS: u16 = 0x0C24;
const SET_INQUIRY: u16 = 0x0C45;
const SET_SIMPLE_PAIRING: u16 = 0x0C56;
/// How often it listens for those that call, and for how long; and that it does so on two channels at once.
const SET_CALLS: u16 = 0x0C1C;
const SET_CALLS_HOW: u16 = 0x0C47;
const SET_NEW_LINKS: u16 = 0x080F;
/// Longer keys for classic devices, if both know them. Not every chip does.
const SET_LONG_KEYS: u16 = 0x0C7A;
const READ_BUFFERS: u16 = 0x1005;
const READ_VERSION: u16 = 0x1001;
const READ_COMMANDS: u16 = 0x1002;
const READ_ADDRESS: u16 = 0x1009;
const LE_SET_EVENTS: u16 = 0x2001;
const LE_READ_BUFFERS: u16 = 0x2002;
/// The chip's own ones.
const SET_ADDRESS: u16 = 0xFC01;
const SET_SPEED: u16 = 0xFC18;
const TAKE_PATCH: u16 = 0xFC2E;
#[cfg(feature = "count")]
const LE_ENCRYPT: u16 = 0x2017;

/// What it speaks without having been told otherwise.
const SLOW: u32 = 115_200;
/// For the Pi 4 in Linux (max-speed in bcm283x-rpi-wifi-bt.dtsi).
const FAST: u32 = 2_000_000;

// The order and the times are those of Linux (hci_bcm.c, btbcm.c).
const OFF_US: u64 = 100_000;
const ON_US: u64 = 100_000;
/// Behind the answer to a reset, which comes before the chip is through with it.
const RESET_US: u64 = 100_000;
const BEFORE_PATCH_US: u64 = 50_000;
const AFTER_PATCH_US: u64 = 250_000;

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
pub async fn start(radio: &mut Radio, patch: &[u8], address: [u8; 6]) -> Result<About, Error> {
    if patch.is_empty() || commands(patch).any(|c| c.is_none()) {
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
    // The speed goes before the reset, which leaves it as it is.
    speed_up(radio).await?;
    reset(radio).await?;
    radio.command(TAKE_PATCH, &[]).await?;
    radio.pause(BEFORE_PATCH_US).await;
    for (command, with) in commands(patch).flatten() {
        radio.command(command, with).await?;
    }
    // It starts anew, at its first speed.
    radio.pause(AFTER_PATCH_US).await;
    radio.set_speed(SLOW).await;
    radio.clear();
    speed_up(radio).await?;
    reset(radio).await?;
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
    let classic = radio.command(READ_BUFFERS, &[]).await?;
    let classic = classic.get(3..5).map_or(1, |b| u16::from_le_bytes([b[0], b[1]]));
    radio.room = [(*room).into(), classic].map(|r: u16| r.max(1));
    radio
        .commands(&[
            // Everything of the first version, names with what is around, those of pairing with a code, and those of LE.
            (SET_EVENTS, &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x5F, 0x2F, 0x24]),
            // Of LE all of 4.2 but one that wants an answer: a device asking for another rhythm.
            (LE_SET_EVENTS, &[0xDF, 1, 0, 0, 0, 0, 0, 0]),
            (SET_LE_HOST, &[1, 0]),
            (SET_SIMPLE_PAIRING, &[1]),
            // A desktop computer.
            (SET_CLASS, &[4, 1, 0]),
            (SET_INQUIRY, &[2]),
            // 640 and 11 ms.
            (SET_CALLS, &[0, 4, 0x12, 0]),
            (SET_CALLS_HOW, &[1]),
            // They may sleep between two reports, and change who sets the pace.
            (SET_NEW_LINKS, &[5, 0]),
        ])
        .await?;
    radio.or_refused(SET_LONG_KEYS, &[1]).await?;
    Ok(About { build: u16::from_le_bytes([*low, *high]), curves: known & 6 == 6, room: *room })
}

async fn reset(radio: &mut Radio) -> Result<(), Error> {
    radio.command(RESET, &[]).await?;
    radio.pause(RESET_US).await;
    Ok(())
}

async fn speed_up(radio: &mut Radio) -> Result<(), Error> {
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

/// Many starts, for a test, with much to say after each and something to encrypt: what became of them.
#[cfg(feature = "count")]
pub(crate) async fn drill(radio: &mut Radio, times: u8, patch: &[u8], address: [u8; 6]) -> alloc::string::String {
    let mut all = alloc::string::String::new();
    let (mut good, damaged) = (0, radio.wire.damaged());
    for n in 0..times {
        let mut done = start(radio, patch, address).await.map(|_| ());
        for (command, with) in [(READ_COMMANDS, &[][..]), (LE_ENCRYPT, &[7; 32])].repeat(50) {
            if done.is_ok() {
                done = radio.command(command, with).await.map(|_| ());
            }
        }
        // With its own point as that of the other end: it is as good as any.
        if done.is_ok() {
            done = radio.computes().await;
        }
        match done {
            Ok(()) => good += 1,
            Err(why) => all += &alloc::format!("; {n}: {why}"),
        }
    }
    alloc::format!("{good} of {times} starts good, {} bytes damaged{all}", radio.wire.damaged() - damaged)
}
