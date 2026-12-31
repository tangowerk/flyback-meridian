//! The part of config.txt that decides which kernel the firmware starts (there are two; an update goes to the other one),
//! and our own settings, comments to the firmware.

use crate::MAX_CONFIG;

pub const KERNELS: [&str; 2] = ["kernel8.img", "kernelb.img"];
const KERNEL: &[u8] = b"kernel=";
const BUILD: &[u8] = b"# build ";
const START: &[u8] = b"# start ";
const OUTPUT: &[u8] = b"# output ";
const RECEIVE: &[u8] = b"# receive";
const NAME: &[u8] = b"# name ";
/// The firmware starts the watchdog before the kernel, which has 15 seconds to take it over: a damaged one may hang before it could do anything
/// for itself, and nobody may be there to pull the plug.
const WATCHDOG: &[u8] = b"kernel_watchdog_timeout=";
const SECONDS: &[u8] = b"15";
/// The lines for 1800 MHz: as the maker of the board allows it, and against that.
pub const FASTER: [&str; 2] = ["arm_boost=1", "arm_freq=1800"];
/// Whoever writes one of these by hand knows better.
const BY_HAND: [&[u8]; 4] = [b"arm_boost", b"arm_freq", b"over_voltage", b"force_turbo"];

fn lines(config: &[u8]) -> impl Iterator<Item = &[u8]> {
    config.split(|&b| b == b'\n').map(<[u8]>::trim_ascii)
}

/// Which of `KERNELS` this config starts.
pub fn kernel(config: &[u8]) -> Option<usize> {
    let name = lines(config).find_map(|l| l.strip_prefix(KERNEL))?;
    KERNELS.iter().position(|k| k.as_bytes() == name)
}

/// The build that `make` noted, 0 if none.
pub fn build(config: &[u8]) -> u64 {
    lines(config)
        .find_map(|l| l.strip_prefix(BUILD))
        .and_then(|l| core::str::from_utf8(l).ok()?.parse().ok())
        .unwrap_or(0)
}

/// Name of the mode after power on, if one is set.
pub fn start(config: &[u8]) -> Option<&str> {
    lines(config).find_map(|l| l.strip_prefix(START)).and_then(|l| core::str::from_utf8(l).ok())
}

/// Which output the device has, in whatever words, if a line says so.
pub fn output(config: &[u8]) -> Option<&str> {
    lines(config).find_map(|l| l.strip_prefix(OUTPUT)).and_then(|l| core::str::from_utf8(l).ok())
}

/// Whether pictures from the network are shown from the start, without anybody asking for it.
pub fn receive(config: &[u8]) -> bool {
    lines(config).any(|l| l == RECEIVE)
}

/// What the device calls itself in the network, if it is to be something else than usual: letters, digits and hyphens.
pub fn name(config: &[u8]) -> Option<&str> {
    let name = lines(config).find_map(|l| l.strip_prefix(NAME))?;
    let good = matches!(name, [a, .., z] if name.len() <= 32 && a.is_ascii_alphanumeric() && z.is_ascii_alphanumeric());
    core::str::from_utf8(name).ok().filter(|_| good && name.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-'))
}

/// Which of `FASTER` a board with this revision code needs. `None`: it isn't a Pi 4 B, and nobody has looked.
pub fn faster(revision: u32) -> Option<usize> {
    // The newer way to write it, the kind of board, and how often that was changed.
    let is_4b = revision >> 23 & 1 == 1 && revision >> 4 & 0xFF == 0x11;
    is_4b.then_some((revision & 15 < 4) as usize)
}

/// Whether this config has one of `FASTER`.
pub fn is_fast(config: &[u8]) -> bool {
    lines(config).any(|l| FASTER.iter().any(|f| f.as_bytes() == l))
}

/// Whether somebody has set the clock or the voltage: nobody else changes it then.
pub fn is_by_hand(config: &[u8]) -> bool {
    lines(config).any(|l| !is_fast(l) && BY_HAND.iter().any(|b| l.starts_with(b)))
}

/// Copies a config with this one of `FASTER`, or without any. `None` as with `make`, and if `is_by_hand`.
pub fn with_clock(from: &[u8], faster: Option<usize>, out: &mut [u8; MAX_CONFIG]) -> Option<usize> {
    if is_by_hand(from) {
        return None;
    }
    let (kernel, build, clock) = (self::kernel(from)?, self::build(from), Some(faster.map(|i| FASTER[i])));
    copy(from, kernel, build, Change { clock, ..Change::default() }, out)
}

/// Copies a config with a line for this output, or with none: then what is on the pins decides. A mode to start with goes with it, as it would
/// say something about the output, too. `None` as with `make`.
pub fn with_output(from: &[u8], output: Option<&str>, out: &mut [u8; MAX_CONFIG]) -> Option<usize> {
    copy(from, self::kernel(from)?, self::build(from), Change { output: Some(output), ..Change::default() }, out)
}

/// Copies a config, with another kernel and build, and with another mode after power on if `start` is given. Leaves out
/// comments if it would get too long otherwise. `None` if that isn't enough, or without a line for the kernel.
pub fn make(from: &[u8], kernel: usize, build: u64, start: Option<&str>, out: &mut [u8; MAX_CONFIG]) -> Option<usize> {
    self::kernel(from)?;
    let change = Change { start, ..Change::default() };
    copy(from, kernel, build, Change { watched: true, ..change }, out).or_else(|| copy(from, kernel, build, change, out))
}

#[derive(Clone, Copy, Default)]
struct Change<'a> {
    /// A mode to start with. It says which output it is for, so another line about that goes.
    start: Option<&'a str>,
    /// This line instead of those of `FASTER`.
    clock: Option<Option<&'a str>>,
    /// Another output, or none.
    output: Option<Option<&'a str>>,
    /// With the line for the watchdog, if there is room for it.
    watched: bool,
}

fn copy(from: &[u8], kernel: usize, build: u64, change: Change, out: &mut [u8; MAX_CONFIG]) -> Option<usize> {
    copy_with(from, kernel, build, change, true, out).or_else(|| copy_with(from, kernel, build, change, false, out))
}

fn copy_with(from: &[u8], kernel: usize, build: u64, change: Change, comments: bool, out: &mut [u8; MAX_CONFIG]) -> Option<usize> {
    let Change { start, clock, output, watched } = change;
    let mut len = 0;
    let mut add = |part: &[u8]| {
        out.get_mut(len..len + part.len())?.copy_from_slice(part);
        len += part.len();
        Some(())
    };
    let watched = watched && !lines(from).any(|l| l.starts_with(WATCHDOG));
    for line in from.trim_ascii_end().split(|&b| b == b'\n').map(<[u8]>::trim_ascii) {
        if line.starts_with(BUILD) || (start.is_some() || output.is_some()) && (line.starts_with(START) || line.starts_with(OUTPUT)) {
            continue;
        }
        if clock.is_some() && is_fast(line) {
            continue;
        }
        if !comments && (line.is_empty() || line.starts_with(b"#") && ![START, OUTPUT, NAME].iter().any(|ours| line.starts_with(ours)) && line != RECEIVE) {
            continue;
        }
        if line.starts_with(KERNEL) {
            add(KERNEL)?;
            add(KERNELS[kernel].as_bytes())?;
            // Here and not at the end: whatever part of the file that is, it counts for this board.
            if let Some(Some(clock)) = clock {
                add(b"\n")?;
                add(clock.as_bytes())?;
            }
            if watched {
                add(b"\n")?;
                add(WATCHDOG)?;
                add(SECONDS)?;
            }
        } else {
            add(line)?;
        }
        add(b"\n")?;
    }
    for (name, value) in [(START, start), (OUTPUT, output.flatten())] {
        if let Some(value) = value {
            add(name)?;
            add(value.as_bytes())?;
            add(b"\n")?;
        }
    }
    add(BUILD)?;
    let (mut digits, mut at, mut rest) = ([0; 20], 20, build);
    loop {
        at -= 1;
        digits[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    add(&digits[at..])?;
    add(b"\n")?;
    Some(len)
}
