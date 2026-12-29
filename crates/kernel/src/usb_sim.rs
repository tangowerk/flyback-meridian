//! Made-up USB sticks for tests in QEMU, which has no USB here: images that QEMU loads into RAM, behind the same driver for storage as real ones.
//! scripts/qemu-test.py plugs them in and pulls them out with questions to the world.

use crate::{global::Global, sticks::Sticks};
use alloc::{format, string::String};
use luneo_beam_storage::{Drive, Plugged, Answer, Job, sim::{Device, Medium, Unit}};

const FIRST: usize = 0x4000_0000;
const ROOM: usize = 0x0800_0000;
const COUNT: usize = 4;
/// The end of the last one: for each how many KB it has if it is plugged in from the start, else 0. QEMU puts that there, too.
const SIZES: usize = FIRST + COUNT * ROOM - 4096;
/// As a stick at a USB 3 socket: per command, and per byte.
const COMMAND_US: u64 = 250;
const BYTES_PER_US: u64 = 40;
/// Emptying the cache.
const STORE_US: u64 = 3000;

/// An image in RAM.
struct Ram {
    at: usize,
    blocks: u64,
}

impl Ram {
    fn block(&self, at: u64) -> *mut [u8; 512] {
        assert!(at < self.blocks);
        (self.at + at as usize * 512) as *mut _
    }
}

impl Medium for Ram {
    fn blocks(&self) -> u64 {
        self.blocks
    }

    fn read(&self, at: u64, to: &mut [u8; 512]) {
        // SAFETY: RAM behind everything else, of which only core 0 knows; the block was checked.
        *to = unsafe { self.block(at).read() };
    }

    fn write(&mut self, at: u64, from: &[u8; 512]) {
        // SAFETY: see `read`.
        unsafe { self.block(at).write(*from) };
    }
}

struct Stick {
    device: Device<Ram>,
    drive: Drive,
    /// What is being done, and until when.
    job: Option<(Job, u64)>,
}

static STICKS: Global<[Option<Stick>; COUNT]> = Global::new([const { None }; COUNT]);

fn sockets() -> &'static mut [Option<Stick>; COUNT] {
    // SAFETY: only the main loop of core 0 comes here, and nobody keeps the reference.
    unsafe { STICKS.get() }
}

fn slot(n: usize) -> u8 {
    n as u8 + 1
}

/// Those that are there from the start.
pub fn begin(sticks: &Sticks) {
    for n in 0..COUNT {
        // SAFETY: RAM, see `Ram`; no image is that long.
        let kb = unsafe { ((SIZES + n * 4) as *const u32).read_volatile() };
        if kb > 0 {
            plug(sticks, n, kb.into());
        }
    }
}

/// An image of so many KB is in RAM for this socket.
pub fn plug(sticks: &Sticks, n: usize, kb: u64) -> Option<()> {
    let socket = sockets().get_mut(n)?;
    if socket.is_some() || kb * 1024 > ROOM as u64 {
        return None;
    }
    let ram = Ram { at: FIRST + n * ROOM, blocks: kb * 2 };
    *socket = Some(Stick { device: Device::new([Unit::new(Some(ram))].into()), drive: Drive::new(), job: None });
    sticks.plug(Plugged { slot: slot(n), name: format!("Test Stick {n}"), storage: true, speed: "USB 3", milliamperes: 224 });
    Some(())
}

/// Out it goes, whatever it is doing: of what is in its cache only every other block gets to the medium.
#[cfg_attr(not(feature = "test-keys"), allow(dead_code))]
pub fn pull(sticks: &Sticks, n: usize) -> Option<String> {
    let mut stick = sockets().get_mut(n)?.take()?;
    let mut cached = 0;
    for unit in &mut stick.device.units {
        cached += unit.cached();
        unit.cut(|i| i % 2 == 0);
    }
    stick.drive.end();
    sticks.attend(&mut stick.drive, slot(n));
    sticks.unplug(slot(n));
    Some(format!("{cached} blocks in its cache"))
}

/// In every turn of the main loop.
pub fn poll(sticks: &Sticks, now: u64) {
    for (n, socket) in sockets().iter_mut().enumerate() {
        let Some(stick) = socket else { continue };
        if let Some((job, _)) = stick.job.take_if(|(_, end)| now >= *end) {
            let answer: Answer = stick.device.run(job);
            stick.drive.answer(answer);
        }
        if stick.job.is_none() && let Some(job) = stick.drive.poll(now) {
            let us = match &job {
                Job::Exchange { command, data, .. } => {
                    // The command of SCSI behind the head of the packet: SYNCHRONIZE CACHE.
                    let stores = command.get(15) == Some(&0x35);
                    COMMAND_US + data.len() as u64 / BYTES_PER_US + if stores { STORE_US } else { 0 }
                }
                _ => COMMAND_US,
            };
            stick.job = Some((job, now + us));
        }
        sticks.attend(&mut stick.drive, slot(n));
    }
}
