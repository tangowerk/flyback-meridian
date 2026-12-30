//! Tries what the graphics chip can do with `luneo-beam-scene`, for kernels with test-keys. Questions from the network, see `ask`; tools/scene/pi.py asks them
//! and fetches the pictures. The whole kernel stands still meanwhile, a few seconds at most.

use crate::v3d::{GPU_MEMORY, Gpu, Progress, Work, memory};
use crate::{display::Display, mailbox, mmu, println, restart, time};
use alloc::{vec, vec::Vec};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use luneo_beam_scene::{Frame, Screen, chip::{Chip, Job, Target}, trial::{Kind, Trial}};

/// The last picture that wasn't for the screen: address and bytes. Never given back.
pub static PICTURE: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
pub const LARGEST: usize = 720 * 576 * 4;
/// The firmware measures it.
const MEASURED_RATE: u32 = 0x0003_0047;
const V3D_CLOCK: u32 = 5;
const LONGEST_US: u64 = 8_000_000;

/// `LB-PIC` and an offset (4 bytes, little endian): bytes of the last picture from there on.
pub fn part(data: &[u8]) -> Option<&'static [u8]> {
    let at = u32::from_le_bytes(*data.strip_prefix(b"LB-PIC")?.first_chunk()?) as usize;
    let [address, len] = PICTURE.each_ref().map(|n| n.load(Relaxed));
    // SAFETY: that memory is only for this, and nothing is drawn while the network has its turn.
    let all: &[u8] = if address == 0 { &[] } else { unsafe { core::slice::from_raw_parts(address as *const u8, len) } };
    Some(all.get(at..(at + 1024).min(all.len())).unwrap_or(&[]))
}

/// Shortest, sum, longest.
#[derive(Clone, Copy)]
pub struct Spread(pub u64, pub u64, pub u64);

impl Spread {
    pub const NONE: Self = Self(u64::MAX, 0, 0);

    pub fn add(&mut self, us: u64) {
        *self = Self(self.0.min(us), self.1 + us, self.2.max(us));
    }
}

struct Stage {
    trial: Trial,
    chip: Chip,
    screen: Screen,
}

impl Stage {
    fn new(kind: Kind, triangles: usize, screen: Screen) -> Option<Self> {
        let begin = time::micros();
        let trial = Trial::new(kind, triangles);
        let made = time::micros();
        let all = memory(GPU_MEMORY.start, GPU_MEMORY.len());
        let mut chip = Chip::new(all, GPU_MEMORY.start as u32)?;
        for mesh in &trial.meshes {
            chip.load(all, mesh)?;
        }
        mmu::clean(GPU_MEMORY.start, chip.used());
        println!("SCENE {} triangles in {} meshes made in {} us, {} KB loaded in {} us", trial.meshes.iter().map(|m| m.corners.len()).sum::<usize>(), trial.meshes.len(), made - begin, chip.used() >> 10, time::micros() - made);
        Some(Self { trial, chip, screen })
    }

    /// What the CPU has to do for a picture.
    fn write(&mut self, time: f32, target: Target) -> Option<Job> {
        let start = GPU_MEMORY.start + self.chip.used().next_multiple_of(4096);
        let frame: Frame = self.trial.frame(time);
        let job = self.chip.build(memory(start, GPU_MEMORY.end - start), start as u32, &frame, self.screen, target)?;
        mmu::clean(start, job.written);
        Some(job)
    }
}

/// Its picture leaves the CPU's cache, or that would go over the new one later.
fn work(job: &Job, target: Target, lines: usize) -> Work {
    mmu::clean_invalidate(target.address as usize, target.pitch as usize * lines);
    Work { bin: job.bin, render: job.render, lists: job.lists, more: job.more, state: job.state }
}

/// `3d|KIND|TRIANGLES|WIDTH|HEIGHT|SMOOTH|TIME|COUNT`, KIND as `trial::Kind::from_name` has it, SMOOTH 1: four samples for each pixel, 2 or 3: 0 or 1
/// with so little memory for the tiles' lists that the chip has to ask for more: draws so many pictures, says how long
/// each took and keeps the last one for `part`. A WIDTH of 0: on the screen, as fast as it shows them, moving. True if it was one of these.
pub fn ask(line: &str, gpu: &mut Gpu, display: &mut Display) -> bool {
    let Some(rest) = line.strip_prefix("3d|") else { return false };
    let answer = draw(rest, gpu, display).unwrap_or("not drawn");
    println!("SCENE {line} = {answer}");
    true
}

fn draw(line: &str, gpu: &mut Gpu, display: &mut Display) -> Option<&'static str> {
    if line == "hang" {
        return if gpu.take() { hang(gpu) } else { Some("no graphics chip") };
    }
    let mut parts = line.split('|');
    let kind = Kind::from_name(parts.next()?)?;
    let [triangles, width, height, smooth, time, count] = core::array::from_fn(|_| parts.next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0));
    if !gpu.take() {
        return Some("no graphics chip");
    }
    let (smooth, short) = (smooth & 1 != 0, smooth & 2 != 0);
    if width == 0 {
        return show(kind, triangles, smooth, count, gpu, display);
    }
    if width * height * 4 > LARGEST || width % 8 != 0 || height == 0 {
        return None;
    }
    let mut stage = Stage::new(kind, triangles, Screen { width, height, smooth })?;
    if PICTURE[0].load(Relaxed) == 0 || crate::heap::GUEST.contains(&PICTURE[0].load(Relaxed)) {
        let pixels: &'static mut [u32] = Vec::leak(vec![0; LARGEST / 4 + 1024]);
        PICTURE[0].store((pixels.as_ptr() as usize).next_multiple_of(4096), Relaxed);
    }
    PICTURE[1].store(width * height * 4, Relaxed);
    let target = Target { address: PICTURE[0].load(Relaxed) as u32, pitch: width as u32 * 4 };
    let [mut cpu, mut bin, mut render] = [Spread::NONE; 3];
    let mut last = Job::default();
    let begin = time::micros();
    let mut done = 0;
    while done < count.max(1) && time::micros() < begin + LONGEST_US {
        let start = time::micros();
        last = stage.write(time as f32 + done as f32 * 0.02, target)?;
        if short {
            // Only what there has to be at the start, and what every tile gets.
            let least = (width.div_ceil(32) * height.div_ceil(32) * 128).next_multiple_of(4096) as u32 + 8192;
            last.more = [last.lists[0] + least, last.lists[1] - least + last.more[1]];
            last.lists[1] = least;
        }
        cpu.add(time::micros() - start);
        gpu.begin(work(&last, target, height));
        if !finish(gpu) {
            return Some("the graphics chip gave up");
        }
        let (binned, _) = gpu.binned();
        bin.add(binned);
        render.add(gpu.took() - binned);
        done += 1;
        restart::watchdog();
    }
    // What the CPU read ahead meanwhile is old.
    mmu::clean_invalidate(target.address as usize, width * height * 4);
    let n = done as u64;
    let rate = mailbox::property(MEASURED_RATE, [V3D_CLOCK, 0]).map_or(0, |[_, hz]| hz / 1_000_000);
    println!(
        "SCENE {} draws, {} triangles, {} KB for the frame, {} KB of lists asked for, {rate} MHz, us least/middle/most: cpu {}/{}/{} bin {}/{}/{} render {}/{}/{}",
        last.draws, last.triangles, last.written >> 10, gpu.binned().1 >> 10, cpu.0, cpu.1 / n, cpu.2, bin.0, bin.1 / n, bin.2, render.0, render.1 / n, render.2,
    );
    Some("done")
}

/// `3d|hang`: a list for binning that never says it is finished. What comes after has to work again.
fn hang(gpu: &mut Gpu) -> Option<&'static str> {
    const NOTHING: u8 = 1;
    let start = GPU_MEMORY.start;
    memory(start, 4096).fill(NOTHING);
    mmu::clean(start, 4096);
    let first = start as u32;
    gpu.begin(Work { bin: [first, first + 64], render: [first, first + 64], lists: [first + 0x10000, 0x10000], more: [0; 2], state: first + 0x2000 });
    Some(if finish(gpu) { "it didn't hang" } else { "the graphics chip gave up" })
}

/// Waits for the picture.
pub fn finish(gpu: &mut Gpu) -> bool {
    loop {
        match gpu.poll() {
            Progress::Busy => {}
            Progress::Done => return true,
            Progress::Failed => return false,
        }
    }
}

/// For `seconds`: a new picture for every vsync, always on a page that isn't on the screen.
fn show(kind: Kind, triangles: usize, smooth: bool, seconds: usize, gpu: &mut Gpu, display: &mut Display) -> Option<&'static str> {
    let screen = Screen { width: display.fb.width, height: display.fb.height, smooth };
    let mut stage = Stage::new(kind, triangles, screen)?;
    let (begin, first) = (time::micros(), display.count());
    let end = begin + (seconds as u64 * 1_000_000).min(LONGEST_US);
    let (mut pictures, mut seen, mut same) = (0, 0u32, 0);
    let mut drawing: Option<usize> = None;
    let mut shown = 0;
    while time::micros() < end {
        if display.vsync().is_some() {
            seen += 1;
            // No new one since the last vsync.
            same += u32::from(display.shown() == shown);
            shown = display.shown();
        }
        match (gpu.poll(), drawing) {
            (Progress::Failed, _) => return Some("the graphics chip gave up"),
            (Progress::Done, Some(page)) => {
                display.present(page);
                pictures += 1;
                drawing = None;
            }
            (Progress::Done, None) if let Some(page) = display.free_page() => {
                let target = Target { address: display.fb.page_address(page) as u32, pitch: display.fb.pitch as u32 };
                let job = stage.write((time::micros() - begin) as f32 / 1e6, target)?;
                gpu.begin(work(&job, target, screen.height));
                drawing = Some(page);
            }
            _ => {}
        }
        restart::watchdog();
    }
    finish(gpu);
    println!("SCENE {} smooth {smooth}: {pictures} pictures in {} vsyncs, {seen} seen, {same} without a new one, {} ns each", display.mode(), display.count().wrapping_sub(first), display.period_ns());
    Some("shown")
}
