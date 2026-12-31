//! How long the parts of a picture take, for kernels with the feature `bench` (scripts/bench.py). In all others `timed` only does its work.
//!
//! Such a kernel has games of our own in it, on a stick in RAM that is Beam's home: nothing is written to the card. Questions, sent as those of
//! `world::Test`: `bench|mode|288p50`, `bench|effect|tube`, `bench|clear`, `bench|parts`, `bench|alone`, `bench|heat`, `bench|clock|1800`, `bench|look|on`.

#[derive(Clone, Copy)]
pub enum Part {
    /// All that core 0 does for the pictures of a game.
    Draw,
    /// Lines into the page, by the CPU.
    Lines,
    Dither,
    Show,
    /// The picture into the chip's texture, and that out of the cache.
    Upload,
    CleanTexture,
    /// The page out of the cache, before the chip draws and after it.
    CleanBefore,
    CleanAfter,
    /// From the start of the chip to the turn that saw the end of its first half, and of all.
    Binned,
    Rendered,
}

#[cfg(not(feature = "bench"))]
#[inline(always)]
pub fn timed<T>(_: Part, work: impl FnOnce() -> T) -> T {
    work()
}

#[cfg(not(feature = "bench"))]
#[inline(always)]
pub fn note(_: Part, _us: u64) {}

#[cfg(feature = "bench")]
pub use on::*;

#[cfg(feature = "bench")]
mod on {
    use super::Part;
    use crate::{global::Global, heap, heat::Heat, mailbox, println, time, v3d::{Gpu, Progress}, world};
    use alloc::{format, string::String, vec::Vec};
    use core::arch::asm;
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
    use luneo_beam_gpu::{Effect, Fit};
    use luneo_beam_proto::{Mode, dither, dithers_alike};

    const NAMES: [&str; 10] = ["draw", "lines", "dither", "show", "upload", "clean texture", "clean before", "clean after", "binned", "rendered"];
    /// Ticks of the timer, and how often.
    static PARTS: [[AtomicU64; 2]; NAMES.len()] = [const { [const { AtomicU64::new(0) }; 2] }; NAMES.len()];
    /// Pictures that core 1 has made, its time for them, the longest one, that for fetching them, and what was done
    /// by several cores, in microseconds.
    static GUEST: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
    static MODE: Global<Option<Mode>> = Global::new(None);

    /// A stick, made by scripts/bench.py: blocks with their numbers, all others are zero.
    static STICK: &[u8] = include_bytes!(env!("LUNEO_BEAM_BENCH"));
    const STICK_AT: usize = 0x4000_0000;
    const STICK_KB: u64 = 64 << 10;
    /// RAM for `alone`, behind the sticks.
    const SPACE: usize = 0x6000_0000;

    fn ticks() -> u64 {
        let count;
        // SAFETY: reads a system register.
        unsafe { asm!("mrs {}, cntpct_el0", out(reg) count, options(nostack)) };
        count
    }

    fn per_second() -> u64 {
        let hz;
        // SAFETY: reads a system register.
        unsafe { asm!("mrs {}, cntfrq_el0", out(reg) hz, options(nostack)) };
        hz
    }

    fn add(part: Part, ticks: u64) {
        let [sum, count] = &PARTS[part as usize];
        sum.fetch_add(ticks, Relaxed);
        count.fetch_add(1, Relaxed);
    }

    pub fn timed<T>(part: Part, work: impl FnOnce() -> T) -> T {
        let begin = ticks();
        let done = work();
        add(part, ticks() - begin);
        done
    }

    pub fn note(part: Part, us: u64) {
        add(part, us * per_second() / 1_000_000);
    }

    /// As a guest, which can't write to the statics here: its room has the sum.
    pub fn shared(work: impl FnOnce()) {
        let begin = ticks();
        work();
        if let Some(room) = crate::cores::room() {
            crate::heap::Room::at(room).shared.fetch_add(ticks() - begin, Relaxed);
        }
    }

    pub fn guest(room: usize, took: u64, fetched: u64) {
        // An app's room has no such place.
        if !crate::heap::has_file(room) {
            GUEST[4].fetch_add(crate::heap::Room::at(crate::heap::start(room)).shared.swap(0, Relaxed) * 1_000_000 / per_second(), Relaxed);
        }
        GUEST[0].fetch_add(1, Relaxed);
        GUEST[1].fetch_add(took, Relaxed);
        GUEST[2].fetch_max(took, Relaxed);
        GUEST[3].fetch_add(fetched, Relaxed);
    }

    pub fn mode() -> Option<Mode> {
        // SAFETY: only core 0 comes here, and nobody keeps the reference.
        unsafe { *MODE.get() }
    }

    /// Pictures looked at with the CPU, and wrong pixels: [all; those looked at carelessly]. Off below 1.
    static LOOKS: [[AtomicU64; 2]; 2] = [const { [const { AtomicU64::new(0) }; 2] }; 2];
    static LOOKING: AtomicU64 = AtomicU64::new(0);

    /// A page is done by the graphics chip: whether the CPU sees it as it is, half of the time without the care of `fb::take`.
    pub fn look(fb: &mut crate::fb::Framebuffer, page: usize) {
        if LOOKING.load(Relaxed) > 0 {
            let careless = LOOKING.fetch_add(1, Relaxed) / 16 % 2 == 0;
            LOOKS[careless as usize][0].fetch_add(1, Relaxed);
            LOOKS[careless as usize][1].fetch_add(fb.wrong(page, careless) as u64, Relaxed);
        }
    }

    /// Where core 1 was when it was asked last (boot.s), 0: nobody has looked at the answer before.
    #[unsafe(no_mangle)]
    static sampled: AtomicU64 = AtomicU64::new(0);
    static SAMPLING: AtomicBool = AtomicBool::new(false);
    /// How often it was at each instruction of the kernel, in RAM behind that for `alone`.
    const PLACES: usize = SPACE + (64 << 20);
    const CODE: usize = 8 << 20;
    /// Behind the kernel's own: the memory where a guest makes code, and one place for whatever is elsewhere.
    const ELSEWHERE: usize = (CODE + heap::CODE) / 4;
    /// Where the memory for code is that was seen last.
    static ZONE: AtomicU64 = AtomicU64::new(0);

    fn places() -> &'static mut [u32] {
        // SAFETY: RAM that nobody else uses, and only core 0 comes here, never twice at once.
        unsafe { core::slice::from_raw_parts_mut(PLACES as *mut u32, ELSEWHERE + 1) }
    }

    fn place(at: usize) -> usize {
        let zones = heap::start(0)..heap::start(0) + heap::GUESTS * heap::SIZE;
        match (at % heap::SIZE).checked_sub(heap::SIZE - heap::CODE) {
            _ if at < CODE => at / 4,
            Some(within) if zones.contains(&at) => {
                ZONE.store((at - within) as u64, Relaxed);
                (CODE + within) / 4
            }
            _ => ELSEWHERE,
        }
    }

    /// 32 words of the code that a guest has made, from this byte of its memory for code on: for scripts/bench.py, which shows what it is.
    fn made(from: &str) -> String {
        let zone = ZONE.load(Relaxed) as usize;
        let from = usize::from_str_radix(from, 16).unwrap_or(0) & !127;
        if zone == 0 || from >= heap::CODE {
            return "none".into();
        }
        // SAFETY: a guest's memory for code, which is always mapped; these are only numbers, whatever the guest writes there meanwhile.
        let words = (0..32).map(|i| unsafe { ((zone + from) as *const u32).add(i).read_volatile() });
        words.map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ")
    }

    /// Call in every turn of the main loop.
    pub fn sample() {
        if SAMPLING.load(Relaxed) {
            let at = sampled.swap(0, Relaxed) as usize;
            if at > 0 {
                places()[place(at)] += 1;
            }
            crate::gic::sample(1);
        }
    }

    /// `on`, `off`, or a number: so many of the places where it was most, after so many others.
    fn samples(what: &str) -> String {
        if what == "on" {
            places().fill(0);
        }
        SAMPLING.store(what == "on", Relaxed);
        let mut found: Vec<(u32, usize)> = places().iter().enumerate().filter(|(_, n)| **n > 0).map(|(i, n)| (*n, 4 * i)).collect();
        found.sort_unstable_by(|a, b| b.cmp(a));
        let all: u32 = found.iter().map(|(n, _)| n).sum();
        if let Ok(skip) = what.parse::<usize>() {
            let words: Vec<String> = found.iter().skip(skip).take(40).map(|(n, at)| format!("{at:x}:{n}")).collect();
            return words.join(" ");
        }
        format!("{all} samples at {} places", found.len())
    }

    fn clear() {
        PARTS.iter().flatten().chain(&GUEST).for_each(|n| n.store(0, Relaxed));
        world::PARTS.iter().for_each(|n| n.store(0, Relaxed));
    }

    /// Microseconds of each part per picture of the guest.
    fn parts() -> String {
        let [pictures, took, longest, fetched, shared] = GUEST.each_ref().map(|n| n.load(Relaxed));
        let each = |us: u64| us / pictures.max(1);
        let mut line = format!("pictures {pictures} | guest {} | longest {longest} | shared {} | fetch {}", each(took), each(shared), each(fetched));
        for (name, [sum, _]) in NAMES.iter().zip(&PARTS) {
            line += &format!(" | {name} {}", each(sum.load(Relaxed) * 1_000_000 / per_second()));
        }
        line + &format!(" | turn {}", world::PARTS[0].load(Relaxed))
    }

    /// The stick into RAM; its size in KB for `usb_sim::plug`.
    fn unpack() -> u64 {
        // SAFETY: RAM that only `usb_sim` uses, and it isn't plugged in yet.
        let ram = unsafe { core::slice::from_raw_parts_mut(STICK_AT as *mut u8, STICK_KB as usize * 1024) };
        ram.fill(0);
        for piece in STICK.chunks_exact(516) {
            let at = u32::from_le_bytes([piece[0], piece[1], piece[2], piece[3]]) as usize * 512;
            ram[at..at + 512].copy_from_slice(&piece[4..]);
        }
        STICK_KB
    }

    /// Each part alone, `times` times in a row, with made-up pictures; pages lie in RAM of our own, with lines as long as those of the display.
    fn alone(gpu: &mut Gpu, effect: Effect) {
        let us = |ticks: u64, times: u64| ticks * 1_000_000 / per_second() / times;
        let space = |at: usize, len: usize| {
            // SAFETY: free RAM, and each caller below has a part of its own.
            unsafe { core::slice::from_raw_parts_mut((SPACE + at) as *mut u32, len) }
        };
        for (width, height) in [(384, 272), (720, 285), (720, 288), (360, 288)] {
            let from: Vec<u32> = (0..width * height).map(|i| (i as u32).wrapping_mul(0x9E37_79B9) >> 8).collect();
            for (size, interlaced) in [((720, 288), false), ((720, 576), true)] {
                let (pitch, times) = (size.0 * 2, 10);
                let page = space(0, pitch * size.1);
                let (mut lines, mut dithers, mut shows) = (0, 0, 0);
                for _ in 0..times {
                    let picture = Fit::lines((width, height), size);
                    for y in 0..size.1 {
                        let a = ticks();
                        let (mut b, repeats) = (a, picture.repeats(y) && dithers_alike(y, y - 1, interlaced));
                        if repeats {
                            page.copy_within((y - 1) * pitch..(y - 1) * pitch + size.0, y * pitch);
                            b = ticks();
                        }
                        let out = &mut page[y * pitch..][..size.0];
                        if !repeats {
                            picture.line(&from, y, out);
                            b = ticks();
                            dither(out, y, interlaced);
                        }
                        let c = ticks();
                        crate::mmu::clean(out.as_ptr() as usize, size.0 * 4);
                        (lines, dithers, shows) = (lines + b - a, dithers + c - b, shows + ticks() - c);
                    }
                }
                println!("ALONE fit {width}x{height} to {}x{} | lines {} | dither {} | show {}", size.0, size.1, us(lines, times), us(dithers, times), us(shows, times));
            }
            let size = (1280, 720);
            let page = space(0, size.0 * 2 * size.1);
            let begin = ticks();
            let fit = Fit::wide((width, height), size);
            for y in 0..size.1 {
                if fit.repeats(y) {
                    page.copy_within((y - 1) * size.0 * 2..(y - 1) * size.0 * 2 + size.0, y * size.0 * 2);
                } else {
                    fit.line(&from, y, &mut page[y * size.0 * 2..][..size.0]);
                }
            }
            println!("ALONE plain {width}x{height} to 1280x720 | lines {}", us(ticks() - begin, 1));
            clear();
            let look = effect.standard();
            let times = 20;
            let begin = ticks();
            let mut started = 0;
            for _ in 0..times {
                let a = ticks();
                if !gpu.start(look, (width, height), size, (SPACE, size.0 * 2 * 4), &from) {
                    println!("ALONE chip: not started");
                    return;
                }
                started += ticks() - a;
                while gpu.poll() == Progress::Busy {}
            }
            let all = us(ticks() - begin, times);
            let mut line = format!("ALONE chip {width}x{height} to 1280x720 | all {all} | start {}", us(started, times));
            for (name, [sum, count]) in NAMES.iter().zip(&PARTS).skip(4) {
                line += &format!(" | {name} {}", us(sum.load(Relaxed), count.load(Relaxed).max(1)));
            }
            println!("{line}");
        }
        for kb in [4, 32, 256, 4096] {
            let (len, times) = (kb << 8, (16 << 10) / kb as u64);
            let (a, b) = (space(0, len), space(0x80_0000, len));
            let begin = ticks();
            (0..times).for_each(|_| core::hint::black_box(&mut *b).copy_from_slice(core::hint::black_box(a)));
            let copied = ticks() - begin;
            let begin = ticks();
            (0..times).for_each(|_| core::hint::black_box(&mut *b).fill(0));
            let zeroed = ticks() - begin;
            // Not on a border of 16 bytes, and pieces as they lie in files.
            let bytes = |s: &mut [u32]| -> &'static mut [u8] {
                // SAFETY: the same memory; nobody uses the words meanwhile.
                unsafe { core::slice::from_raw_parts_mut(s.as_mut_ptr().cast(), s.len() * 4) }
            };
            let (from, to) = (bytes(a), bytes(b));
            let n = from.len() - 8;
            let begin = ticks();
            (0..times).for_each(|_| core::hint::black_box(&mut to[1..n]).copy_from_slice(core::hint::black_box(&from[4..n + 3])));
            let odd = ticks() - begin;
            to.copy_from_slice(from);
            let begin = ticks();
            let same = (0..times).filter(|_| core::hint::black_box(&*to) == core::hint::black_box(&*from)).count();
            let compared = ticks() - begin;
            let speed = |ticks: u64| ((16u64 << 20) * per_second() / ticks.max(1)) >> 20;
            println!("ALONE copy {kb} KB | copy {} | odd {} | zero {} | compare {}{}", speed(copied), speed(odd), speed(zeroed), speed(compared), if same as u64 == times { "" } else { " and WRONG" });
        }
        clear();
    }

    fn heat() -> String {
        let begin = time::micros();
        let heat = Heat::now();
        let asked = time::micros() - begin;
        let most = mailbox::property(mailbox::MAX_CLOCK_RATE, [3, 0]).map_or(0, |[_, hz]| hz / 1_000_000);
        format!("{heat}, at most {most} MHz, measured {} MHz, limits {:#x}, asked in {asked} us", cycles_in_a_ms() / 1000, heat.limits)
    }

    /// What the processor's own counter says, whatever the firmware thinks.
    fn cycles_in_a_ms() -> u64 {
        let count = || {
            let n: u64;
            // SAFETY: reads a system register.
            unsafe { asm!("isb", "mrs {}, pmccntr_el0", out(reg) n, options(nostack)) };
            n
        };
        // SAFETY: switches the counter of cycles on; nothing else uses it.
        unsafe { asm!("msr pmcr_el0, {0}", "msr pmccfiltr_el0, xzr", "msr pmcntenset_el0, {1}", "isb", in(reg) 0x41u64, in(reg) 1u64 << 31, options(nostack)) };
        let (begin, end) = (count(), time::micros() + 1000);
        while time::micros() < end {}
        count() - begin
    }

    static PLUGGED: AtomicU64 = AtomicU64::new(0);

    /// Call in every turn. Takes a question that is for the bench; others are given back.
    pub fn poll(line: Option<String>, effect: &mut dyn FnMut(Effect), gpu: &mut Gpu, sticks: &crate::sticks::Sticks) -> Option<String> {
        if PLUGGED.swap(1, Relaxed) == 0 {
            let done = crate::usb_sim::plug(sticks, 0, unpack());
            println!("BENCH stick {}", done.is_some());
        }
        let line = line?;
        let Some(ask) = line.strip_prefix("bench|") else { return Some(line) };
        let (verb, what) = ask.split_once('|').unwrap_or((ask, ""));
        let known = Effect::ALL.into_iter().find(|e| format!("{e:?}").eq_ignore_ascii_case(what));
        let answer = match verb {
            "mode" => {
                // SAFETY: see `mode`.
                unsafe { *MODE.get() = Mode::from_name(what) };
                format!("{:?}", mode())
            }
            "effect" => {
                effect(known.unwrap_or(Effect::Off));
                format!("{known:?}")
            }
            "clear" => {
                clear();
                "done".into()
            }
            "parts" => parts(),
            "alone" => {
                while gpu.poll() == Progress::Busy {}
                alone(gpu, known.unwrap_or(Effect::Tube));
                "done".into()
            }
            "look" => {
                LOOKING.store((what == "on") as u64, Relaxed);
                format!("[pages, wrong pixels] careful {:?}, careless {:?}", LOOKS[0], LOOKS[1])
            }
            "heat" => heat(),
            "samples" => samples(what),
            "made" => made(what),
            // Whether the firmware gives more than what its configuration says.
            "clock" => {
                let hz = what.parse::<u32>().unwrap_or(1500) * 1_000_000;
                let answer = mailbox::property(mailbox::SET_CLOCK_RATE, [3, hz, 0]);
                format!("{answer:?}, {}", heat())
            }
            // Another clock of the chip: `rate|46:250`, 0: off.
            "rate" => {
                let mut numbers = what.split(':').map(|n| n.parse::<u32>().unwrap_or(0));
                let (id, mhz) = (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0));
                let begin = time::micros();
                let state = mailbox::property(0x0003_8001, [id, (mhz > 0) as u32]);
                let answer = mailbox::property(mailbox::SET_CLOCK_RATE, [id, mhz * 1_000_000, 0]);
                format!("{state:?} {answer:?} in {} us", time::micros() - begin)
            }
            _ => "?".into(),
        };
        println!("BENCH {ask} = {answer}");
        None
    }
}
