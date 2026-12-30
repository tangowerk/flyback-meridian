//! Tries what the graphics chip can do with `luneo-beam-scene`, for kernels with film-test. Questions from the network, see `ask`; tools/scene/pi.py asks them
//! and fetches the pictures. The whole kernel stands still meanwhile, a few seconds at most.

use crate::chip_map::{self, Map};
use crate::film::Spread;
use crate::v3d::{GPU_MEMORY, Gpu, Progress, Work, finish, memory};
use crate::{display::Display, mailbox, mmu, println, restart, time, v3d};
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
    if line == "tiles" {
        return if gpu.take() { tiles(gpu) } else { Some("no graphics chip") };
    }
    if line == "map" {
        return if gpu.take() { map(gpu) } else { Some("no graphics chip") };
    }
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

/// `3d|tiles`: what a list gets that stores tiles without having drawn or emptied them. What was drawn before, unless `v3d::tiles` has emptied them, or a reset.
fn tiles(gpu: &mut Gpu) -> Option<&'static str> {
    const PIXELS: usize = 512 * 64;
    let (width, height) = (320, 240);
    let mut picture = vec![0u32; width * height + 16];
    let mut seen = vec![0u32; PIXELS + 16];
    let (skip, first) = (picture.as_ptr().align_offset(64), seen.as_ptr().align_offset(64));
    let mut left = [0; 3];
    let ways: [fn() -> bool; 3] = [|| true, || v3d::go_through(v3d::tiles(true, None)), v3d::renew];
    for (left, way) in left.iter_mut().zip(ways) {
        let mut stage = Stage::new(Kind::from_name("land")?, 5000, Screen { width, height, smooth: true })?;
        let target = Target { address: picture[skip..].as_mut_ptr() as u32, pitch: width as u32 * 4 };
        mmu::clean_invalidate(target.address as usize, width * height * 4);
        gpu.begin(work(&stage.write(0.0, target)?, target, height));
        if !finish(gpu) || !way() {
            return Some("not drawn");
        }
        let at = seen[first..].as_mut_ptr() as usize;
        mmu::clean_invalidate(at, PIXELS * 4);
        if !v3d::go_through(v3d::tiles(false, Some((at as u32, 512 * 4)))) {
            return Some("not stored");
        }
        mmu::clean_invalidate(at, PIXELS * 4);
        *left = seen[first..first + PIXELS].iter().filter(|p| **p != 0).count();
    }
    println!("SCENE tiles: {} of {PIXELS} pixels are left of the picture before, {} after they were emptied, {} after a reset", left[0], left[1], left[2]);
    Some(if left[1] == 0 { "empty" } else { "NOT EMPTY" })
}

/// `3d|map`: whether the chip's MMU keeps it where it may be. The same picture each time, but some part of it lies where the chip has no right to:
/// there is a pattern around, which has to stay, and what the chip is told not to read must not be seen. After each the chip has to work as before.
fn map(gpu: &mut Gpu) -> Option<&'static str> {
    const SIDE: usize = 1 << 20;
    const PATTERN: u32 = 0x5AC3_0FF1;
    let (width, height) = (320, 240);
    // Whole megabytes: the picture, and what isn't the chip's.
    let mut memory = vec![0u32; 5 * SIDE / 4];
    let first = (memory.as_ptr() as usize).next_multiple_of(SIDE);
    let skip = (first - memory.as_ptr() as usize) / 4;
    let (mine, rest) = memory[skip..].split_at_mut(SIDE / 4);
    let foreign = &mut rest[..3 * SIDE / 4];
    let (mine_at, foreign_at) = (first, first + SIDE);
    let mut stage = Stage::new(Kind::from_name("land")?, 5000, Screen { width, height, smooth: true })?;
    let at = |address: usize| Target { address: address as u32, pitch: width as u32 * 4 };
    let sum = |pixels: &[u32]| pixels[..width * height].iter().fold(0u32, |n, p| n.rotate_left(5) ^ p.wrapping_mul(0x9E37_79B1));
    let ours = GPU_MEMORY;
    let still = (ours.start + stage.chip.used()).next_multiple_of(4096);
    println!("SCENE map: about {:#x}", chip_map::about());
    let (mut right, mut wrong) = (None, 0);
    let mut one = |name: &str, gpu: &mut Gpu, map: Option<&Map>, target: usize, change: &dyn Fn(&mut Work)| -> Option<()> {
        mine.fill(PATTERN);
        foreign.fill(PATTERN);
        mmu::clean_invalidate(first, 4 * SIDE);
        if !gpu.take() {
            println!("SCENE map {name}: no chip any more");
            return None;
        }
        let mut job = work(&stage.write(0.0, at(target))?, at(target), height);
        change(&mut job);
        let on = map.is_none_or(Map::enter);
        gpu.begin(job);
        let done = finish(gpu);
        // Without power nothing answers.
        let violation = if done { chip_map::violation() } else { None };
        if done {
            chip_map::leave();
        }
        mmu::clean_invalidate(first, 4 * SIDE);
        let (picture, changed) = (sum(mine), foreign.iter().filter(|w| **w != PATTERN).count());
        let same = *right.get_or_insert(picture) == picture;
        wrong += usize::from(changed > 0);
        println!("SCENE map {name}: on {on}, done {done} in {} us, picture {} ({picture:08x}), {changed} words changed outside, {violation:x?}", gpu.took(), if same { "right" } else { "another" });
        restart::watchdog();
        Some(())
    };
    let nothing = |_: &mut Work| {};
    let open = |parts: &[(usize, core::ops::Range<usize>, bool)]| {
        let mut map = Map::new();
        parts.iter().for_each(|(at, ram, write)| map.open(*at, ram.clone(), *write));
        map
    };
    let picture = mine_at..mine_at + SIDE;
    let all = open(&[(ours.start, ours.clone(), true), (mine_at, picture.clone(), true)]);
    let read_only = open(&[(ours.start, ours.clone(), true), (mine_at, picture.clone(), true), (foreign_at, foreign_at..foreign_at + 3 * SIDE, false)]);
    let moved = open(&[(ours.start, ours.clone(), true), (foreign_at + SIDE, picture.clone(), true)]);
    let half = open(&[(still, still..ours.end, true), (mine_at, picture.clone(), true)]);
    let outside = (foreign_at + SIDE) as u32;
    one("none", gpu, None, mine_at, &nothing)?;
    one("none again", gpu, None, mine_at, &nothing)?;
    one("all open", gpu, Some(&all), mine_at, &nothing)?;
    one("all open again", gpu, Some(&all), mine_at, &nothing)?;
    let mut bad = |name: &str, map: &Map, target: usize, change: &dyn Fn(&mut Work)| -> Option<()> {
        one(name, gpu, Some(map), target, change)?;
        one("  then none", gpu, None, mine_at, &nothing)?;
        one("  then open", gpu, Some(&all), mine_at, &nothing)
    };
    bad("another address", &moved, foreign_at + SIDE, &nothing)?;
    bad("draws outside", &all, foreign_at + SIDE, &nothing)?;
    bad("draws where it may only read", &read_only, foreign_at + SIDE, &nothing)?;
    bad("draws over the edge", &all, mine_at + SIDE - width * 4 * 100, &nothing)?;
    bad("lists outside", &all, mine_at, &|w| w.lists[0] = outside)?;
    bad("state outside", &all, mine_at, &|w| w.state = outside)?;
    bad("commands outside", &all, mine_at, &|w| w.bin = [outside, outside + 256])?;
    bad("render commands outside", &all, mine_at, &|w| w.render = [outside, outside + 256])?;
    bad("meshes and programs not to be read", &half, mine_at, &nothing)?;
    bad("nothing open", &Map::new(), mine_at, &nothing)?;
    Some(if wrong == 0 { "nothing changed outside" } else { "NOT SAFE" })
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
