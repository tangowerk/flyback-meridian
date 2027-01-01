//! The disk that Flyback was started from, if that isn't the SD card: `sd::Card` leads there then, and all above it finds its files as on a card.
//!
//! Which one it is the bootloader doesn't tell, only that it was one at USB: it is the one with this very kernel. Whatever else is plugged
//! in stays as it is, and an SD card that comes later is not touched.

use crate::{global::Global, println, restart::{self, Origin, Start}, sd, sticks::Medium, time, usb};
use alloc::{string::String, vec, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::task::Poll;
use embedded_sdmmc::{Block, BlockDevice, BlockIdx};
use flyback_files::{Device, Files};
use flyback_storage::{DOUBT_US, Error, Part, Taken};
use flyback_update::{MAX_CONFIG, config};

/// Disks with motors take their time, and the bootloader has cut their power.
const LONGEST_US: u64 = 15_000_000;
/// If none has this kernel: so long after one that Flyback at least could start from.
const SECOND_US: u64 = 3_000_000;
/// One that says nothing for so long won't.
const SILENT_US: u64 = 10_000_000;
/// Compared at two places of the kernel.
const SAMPLE: usize = 32 << 10;

/// The firmware started this kernel, or the one that loaded it, from USB.
static USB: AtomicBool = AtomicBool::new(false);
static SEAT: Global<Option<Taken>> = Global::new(None);
/// Somebody was told that it is gone.
static TOLD: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Match {
    No,
    /// Flyback could start from it.
    Flyback,
    Same,
}

fn seat() -> &'static mut Option<Taken> {
    // SAFETY: only core 0 comes here, and nobody keeps the reference.
    unsafe { SEAT.get() }
}

/// Whether the SD card has nothing to do with this start.
pub fn is_usb() -> bool {
    USB.load(Relaxed)
}

/// What its volume is known by: 0 for a card, or while there is none.
pub fn identity() -> u64 {
    seat().as_ref().map_or(0, |s| s.identity)
}

/// Its volume, with a table of partitions as on a card. `None`: it is the card.
pub fn part() -> Option<Result<Part, sd::Error>> {
    is_usb().then(|| match seat() {
        Some(seat) => seat.part.disk().why_dead().map_or_else(|| Ok(seat.part.clone()), |why| Err(sd::Error::Disk(why))),
        None => Err(sd::Error::NoCard),
    })
}

/// Goes on with USB until something is done.
fn wait<T>(mut done: impl FnMut() -> Result<Option<T>, Error>) -> Result<T, sd::Error> {
    let end = time::micros() + SILENT_US;
    loop {
        if let Some(done) = done().map_err(sd::Error::Disk)? {
            return Ok(done);
        }
        usb::turn();
        if time::micros() > end {
            return Err(sd::Error::Disk(Error::Gone));
        }
    }
}

pub fn read(part: &Part, blocks: &mut [Block], start: u32) -> Result<(), sd::Error> {
    for (block, index) in blocks.iter_mut().zip(start..) {
        wait(|| part.fetch(core::slice::from_mut(block), BlockIdx(index)).map(|there| there.then_some(())))?;
    }
    Ok(())
}

/// One after the other, as the card does it: whoever comes this way counts on that.
pub fn write(part: &Part, blocks: &[Block], start: u32) -> Result<(), sd::Error> {
    for (block, index) in blocks.iter().zip(start..) {
        wait(|| part.stored().map(|room| room.then_some(())))?;
        part.write(core::slice::from_ref(block), BlockIdx(index)).map_err(sd::Error::Disk)?;
        part.barrier();
    }
    Ok(())
}

/// Whether everything is there for good. A card has stored what it has taken.
pub fn is_stored() -> Result<bool, sd::Error> {
    part().map_or(Ok(true), |part| part?.disk().is_stored().map_err(sd::Error::Disk))
}

/// Waits for that.
pub fn store() -> Result<(), sd::Error> {
    let Some(part) = part() else { return Ok(()) };
    let part = part?;
    wait(|| part.disk().is_stored().map(|done| done.then_some(())))
}

/// Before the power of the sockets goes.
pub fn park() {
    let done = store().and_then(|()| match part() {
        Some(part) => {
            let part = part?;
            wait(|| Ok(part.disk().park().then_some(())))
        }
        None => Ok(()),
    });
    if let Err(why) = done {
        println!("start disk: not everything stored: {why}");
    }
}

/// After something that must not be lost: the disk stops, gets time, and is read from anew by whoever comes next, not from our memory.
pub fn doubt() -> Result<(), sd::Error> {
    let Some(part) = part() else { return Ok(()) };
    let part = part?;
    store()?;
    wait(|| Ok(part.disk().park().then_some(())))?;
    let end = time::micros() + DOUBT_US;
    while time::micros() < end {
        restart::watchdog();
        usb::turn();
    }
    wait(|| Ok(part.disk().forget().then_some(())))
}

/// Finds it, before anything else is read. Without one there are neither settings nor files, until it comes.
pub fn find(start: &Start) {
    if !start.usb {
        return;
    }
    USB.store(true, Relaxed);
    usb::want_disk(true);
    search(start);
    usb::want_disk(false);
}

fn search(start: &Start) {
    let (_, sticks) = usb::host();
    let (begun, mut seen, mut second) = (time::micros(), Vec::new(), None);
    loop {
        restart::watchdog();
        usb::turn();
        let now = time::micros();
        sticks.poll(now);
        let new = sticks.mounts.borrow().iter().find(|m| !seen.contains(&m.mount)).map(|m| m.mount);
        if let Some(mount) = new {
            seen.push(mount);
            match look(mount, start.origin) {
                Match::Same => return sit(mount, begun, ""),
                Match::Flyback if start.origin == Origin::Ram => return sit(mount, begun, ""),
                Match::Flyback => second = second.or(Some((mount, now))),
                Match::No => {}
            }
        } else if let Some((mount, _)) = second.filter(|(_, at)| now > at + SECOND_US) {
            return sit(mount, begun, ", which has another kernel");
        } else if now > begun + LONGEST_US {
            return println!("start disk: not found, {} volumes looked at", seen.len());
        }
    }
}

fn sit(mount: u32, begun: u64, but: &str) {
    let Some(taken) = usb::host().1.take(mount) else { return println!("start disk: somebody has it") };
    println!("start disk: {}, {}, {} MB{but}, after {} ms", taken.name, taken.kind, taken.part.num_blocks().map_or(0, |n| n.0 >> 11), (time::micros() - begun) / 1000);
    *seat() = Some(taken);
    TOLD.store(false, Relaxed);
    sd::is_another();
}

/// In every turn of the main loop: one that was pulled out may come back.
pub fn poll(origin: Origin) {
    if !matches!(part(), Some(Err(_))) {
        return;
    }
    let (_, sticks) = usb::host();
    if !TOLD.swap(true, Relaxed) {
        sticks.tell(String::from("The disk that Flyback was started from isn't there: nothing can be saved until it is back"));
    }
    let found = match seat() {
        Some(seat) => sticks.mounts.borrow().iter().find(|m| m.identity == seat.identity).map(|m| m.mount),
        None => {
            let all: Vec<u32> = sticks.mounts.borrow().iter().map(|m| m.mount).collect();
            all.into_iter().find(|m| look(*m, origin) == Match::Same)
        }
    };
    if let Some(mount) = found {
        sit(mount, time::micros(), "");
        sticks.tell(String::from("The disk that Flyback was started from is there"));
    }
}

/// Reads only.
fn look(mount: u32, origin: Origin) -> Match {
    let is_fat = usb::host().1.mounts.borrow().iter().any(|m| m.mount == mount && m.kind != "exFAT");
    let Some(part) = usb::host().1.part(mount).filter(|_| is_fat) else { return Match::No };
    let mut files = Files::new(Medium::from(part));
    let mut read = |path: &str, from: u64, data: &mut [u8]| {
        wait(|| match files.read(path, from, data) {
            Poll::Pending => Ok(None),
            Poll::Ready(Ok(n)) => Ok(Some(n)),
            Poll::Ready(Err(flyback_files::Error::Fault(_))) => Ok(Some(0)),
            Poll::Ready(Err(flyback_files::Error::Card(_))) => Err(Error::Gone),
        }).unwrap_or(0)
    };
    let mut text = [0; MAX_CONFIG];
    let name = match origin {
        // A Pi that was started from its card: any stick with this file.
        _ if cfg!(feature = "seat-test") => "/seattest.txt",
        Origin::Trial => "/tryboot.txt",
        _ => "/config.txt",
    };
    let n = read(name, 0, &mut text);
    let Some(kernel) = config::kernel(&text[..n]) else { return Match::No };
    let path = alloc::format!("/{}", config::KERNELS[kernel]);
    let (image, constants) = image();
    let mut data = vec![0; SAMPLE];
    let mut is_same = |at: usize| {
        let mut got = 0;
        while got < SAMPLE {
            match read(&path, (at + got) as u64, &mut data[got..]) {
                0 => return false,
                n => got += n,
            }
        }
        image.get(at..at + SAMPLE) == Some(&data[..])
    };
    if is_same(0) && is_same(constants) { Match::Same } else { Match::Flyback }
}

/// The part of this kernel that never changes, and where its constants begin.
fn image() -> (&'static [u8], usize) {
    unsafe extern "C" {
        static __image_start: u8;
        static __text_end: u8;
        static __constants_end: u8;
    }
    let [start, constants, end] = [&raw const __image_start, &raw const __text_end, &raw const __constants_end].map(|p| p as usize);
    // SAFETY: code and constants, which nobody writes to.
    (unsafe { core::slice::from_raw_parts(start as *const u8, end - start) }, constants - start)
}
