//! What a kernel does most, for the profile that its compiler gets (scripts/profile.sh): all systems with programs of our own, driven with the
//! questions that the kernel asks, and the pictures drawn as core 0 does it. Does the same each time, whatever the machine, and says a sum
//! of all pictures, sounds and states: with the profile and without they have to be the same (scripts/profile.sh --check).
//!
//! It is compiled for the kernel's target, or its functions would have another shape than the kernel's and the profile wouldn't fit: `core` for Linux
//! can unwind, that for no system can't. scripts/profile.sh links it with musl's libc into a program for Linux.
#![no_std]

extern crate alloc;

use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::alloc::{GlobalAlloc, Layout};
use core::cell::{Cell, RefCell};

use flyback_emu::answer::{Answer, Bytes, Report};
use flyback_emu::ask::{Ask, Run, Start};
use flyback_emu::desk::{Desk, Host};
use flyback_emu::{Alone, Core, Crew, Input, Mouse, Pad, System, Told, Wish, Zone, all};
use flyback_emu_check::{Hash, neogeo, roms, samples};
use flyback_gpu::Fit;
use flyback_proto::{dither, dithers_alike};

unsafe extern "C" {
    fn aligned_alloc(align: usize, bytes: usize) -> *mut u8;
    fn free(at: *mut u8);
    fn mmap(at: *mut u8, bytes: usize, may: i32, how: i32, file: i32, from: i64) -> *mut u32;
    fn write(file: i32, text: *const u8, len: usize) -> isize;
    fn exit(code: i32) -> !;
}

struct Memory;

// SAFETY: hands on to that of the libc.
unsafe impl GlobalAlloc for Memory {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let align = layout.align().max(16);
        unsafe { aligned_alloc(align, layout.size().next_multiple_of(align)) }
    }

    unsafe fn dealloc(&self, at: *mut u8, _: Layout) {
        unsafe { free(at) }
    }
}

#[global_allocator]
static MEMORY: Memory = Memory;

fn say(text: &str) {
    // SAFETY: reads so many bytes.
    unsafe { write(1, text.as_ptr(), text.len()) };
    unsafe { write(1, b"\n".as_ptr(), 1) };
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    say(&format!("{info}"));
    // SAFETY: doesn't come back.
    unsafe { exit(1) }
}

/// Bytes of memory for translated code.
const CODE: usize = 4 << 20;
/// Pictures of each program, about as many seconds for a slow system as for a quick one.
const PICTURES: u32 = 150;

/// Whose pictures are drawn, too: for the kernel's profile (scripts/profile.sh). None that has one of its own, for in the apps nobody draws.
const DRAWN: [System; 2] = [System::Viewer, System::Ringlet];

struct Here {
    clock: Cell<u64>,
    canvas: RefCell<Vec<u32>>,
}

impl Host for Here {
    fn canvas(&self, _: usize, pixels: usize) -> Option<&'static mut [u32]> {
        let mut canvas = self.canvas.borrow_mut();
        let most = canvas.len().max(pixels);
        canvas.resize(most, 0);
        // SAFETY: nobody else has one while the desk draws, and it is only made larger here, before it is given away.
        Some(unsafe { core::slice::from_raw_parts_mut(canvas.as_mut_ptr(), pixels) })
    }

    // Not the real time, or each profile would be another one.
    fn micros(&self) -> u64 {
        self.clock.set(self.clock.get() + 300);
        self.clock.get()
    }

    fn used(&self) -> usize {
        0
    }

    fn free(&self) -> usize {
        24 << 20
    }

    fn crew(&self) -> &dyn Crew {
        &Alone
    }

    fn zone(&self) -> Option<Zone> {
        let (read_write_run, private_new) = (7, 0x22);
        // SAFETY: new memory each time, as large as that, which may be run.
        unsafe {
            let at = mmap(core::ptr::null_mut(), CODE, read_write_run, private_new, -1, 0);
            assert!(at as isize > 0, "no memory for code");
            Some(Zone::new(at, CODE / 4))
        }
    }
}

/// All systems, also the one that `all` doesn't have.
fn known(system: System) -> Option<Core> {
    if system == System::NeoGeo { Some(Core::NEOGEO) } else { all(system) }
}

fn told(wish: Wish, name: &str, file: &[u8]) -> Told {
    let from = |data: &[u8], from: u64, len: usize| data[data.len().min(from as usize)..data.len().min(from as usize + len)].to_vec();
    match wish {
        Wish::Names => Told::Names(vec![(name.into(), file.len() as u64)]),
        Wish::Read { file, from: at, len } if file.starts_with("/roms/") => Told::Read(from(&neogeo::board(), at, len)),
        Wish::Journal => Told::Journal { size: 8 << 20, whose: 1, seed: 1, note: String::new() },
        Wish::Read { file: name, from, len } => {
            let mut out = file.get(from as usize..).unwrap_or_default().to_vec();
            out.resize(len, 0);
            Told::Read(if name == flyback_emu::JOURNAL { vec![0; len] } else { out })
        }
        Wish::Time => Told::Time { now: 1_800_000_000, zone: 0 },
        Wish::Notes => Told::Notes(String::new()),
        Wish::Call { .. } | Wish::Secure { .. } => Told::Failed("no network".into()),
        _ => Told::Written,
    }
}

/// Somebody who plays: both sticks, keys and the mouse, nothing at all now and then.
fn held(i: u32) -> Input {
    let mut input = Input::default();
    if i / 50 % 3 != 2 {
        input.pads = [Pad(1 << (i / 9 % 9)), Pad(1 << (i / 7 % 5))];
        input.mouse = Mouse { x: (i % 7) as i16 - 3, y: (i % 5) as i16 - 2, left: i / 20 % 4 == 0, ..Default::default() };
        input.keys.set(0x04 + (i / 10 % 30) as u8, i % 10 < 5);
    }
    input
}

struct Player<'a> {
    desk: Desk,
    host: &'a Here,
    name: &'a str,
    file: &'a [u8],
    told: Option<Told>,
}

impl Player<'_> {
    fn ask(&mut self, ask: Ask) -> (Report, Vec<u8>) {
        let (mut question, mut out) = (Vec::new(), Vec::new());
        ask.put(&mut question);
        self.desk.answer(&question, self.host, &mut out);
        let mut bytes = Bytes::new(&out);
        let mut report = Report::get(&mut bytes).expect("a report");
        self.told = report.wish.take().map(|wish| told(wish, self.name, self.file));
        (report, out)
    }
}

/// What core 0 does with a picture: over SCART in the modes that are used, and on a display as far as it is no work for the graphics chip.
fn draw(from: &[u32], size: (usize, usize), page: &mut [u32]) {
    for (to, wide) in [(size, false), ((720, 288), false), ((720, 576), false), ((1280, 720), true)] {
        let fit = if wide { Fit::wide(size, to) } else { Fit::lines(size, to) };
        let interlaced = to.1 == 576;
        for y in 0..to.1 {
            if y > 0 && fit.repeats(y) && (wide || dithers_alike(y, y - 1, interlaced)) {
                page.copy_within((y - 1) * to.0..y * to.0, y * to.0);
                continue;
            }
            let out = &mut page[y * to.0..][..to.0];
            fit.line(from, y, out);
            if !wide {
                dither(out, y, interlaced);
            }
        }
    }
}

fn hard_disk(program: &[u8]) -> Vec<u8> {
    let mut disk = program.to_vec();
    disk.resize(1 << 20, 0);
    disk
}

fn play(system: System, name: &str, data: &[u8]) {
    let (host, all_roms) = (Here { clock: Cell::new(0), canvas: RefCell::default() }, roms());
    // These read their file themselves.
    let reads = matches!(system, System::Pc | System::NeoGeo);
    let roms = system.roms().iter().filter_map(|rom| Some((rom, all_roms.get(rom)?))).collect();
    let empty: &[u8] = &[];
    let disks = if name.is_empty() { Vec::new() } else { vec![if reads { empty } else { data }] };
    let mut player = Player { desk: Desk::new(known), host: &host, name, file: data, told: None };
    let (report, _) = player.ask(Ask::Load(Start { system, name, disks, first: 0, options: vec![], roms, state: None, changes: None, words: "" }));
    if let Err(why) = report.done {
        return say(&format!("{}/{name}: {why:?}", system.name()));
    }
    let mut page = vec![0; 1280 * 720];
    let (mut made, mut sum) = (0, Hash::default());
    for i in 0..PICTURES * 4 {
        if made >= PICTURES {
            break;
        }
        let (input, told) = (held(i), player.told.take());
        // As in the kernel: usually one picture and a mark, now and then the one after it, quickly forward, or back. Half of the time with whole pictures from two fields.
        let (fast, back) = (i % 50 > 46, if i % 60 > 56 { 2 } else { 0 });
        let ask = if i % 4 == 3 {
            Ask::Picture { input, rate: 48_000, drive_sound: 1, side: 0, told }
        } else {
            Ask::Run(Run { input, later: Vec::new(), rate: 48_000, drive_sound: 1, side: 0, told, time: 16_000, fast, marks: true, back, ahead: (i % 8 == 1) as u32, weave: i % 50 >= 25, ..Run::default() })
        };
        let (report, _) = player.ask(ask);
        made += !report.facts.starting as u32;
        sum.add(report.sound.iter().flatten().flat_map(|s| s.to_le_bytes()));
        if let Some(video) = report.video.filter(|_| i % 40 == 39) {
            let picture = host.canvas.borrow();
            if DRAWN.contains(&system) {
                draw(&picture[..video.width * video.height], (video.width, video.height), &mut page);
            }
            sum.add(picture[..video.width * video.height].iter().chain(&page).flat_map(|p| p.to_le_bytes()));
        }
    }
    let (_, kept) = player.ask(Ask::Keep(0, false));
    sum.add(kept);
    say(&format!("{}/{name}: {made} pictures, {:016x}", system.name(), sum.0));
}

/// Only systems that don't find what is counted by its sections need these two. Linux does, and the library doesn't know that it runs there.
#[unsafe(no_mangle)]
extern "C" fn __llvm_profile_register_function(_: *const u8) {}
#[unsafe(no_mangle)]
extern "C" fn __llvm_profile_register_names_function(_: *const u8, _: u64) {}

/// `train [WORD...]`: only programs with such a word in `system/name`; `-WORD`: none with it. Of `SYSTEM/` and `-SYSTEM/` the others aren't even made.
#[unsafe(no_mangle)]
unsafe extern "C" fn main(count: i32, words: *const *const core::ffi::c_char) -> i32 {
    // SAFETY: as the libc gives them.
    let words: Vec<&str> = unsafe { (1..count as usize).map(|i| core::ffi::CStr::from_ptr(*words.add(i)).to_str().unwrap_or_default()).collect() };
    let (not, only): (Vec<&str>, Vec<&str>) = words.iter().partition(|w| w.starts_with('-'));
    let is_in = |name: &str| (only.is_empty() || only.iter().any(|w| name.contains(w))) && !not.iter().any(|w| name.contains(&w[1..]));
    let is_made = |system: System| {
        let name = format!("{}/", system.name());
        !not.iter().any(|w| name == w[1..]) && (only.iter().any(|w| !w.ends_with('/') || name == *w) || only.is_empty())
    };
    // Those that need the network wait for it nearly all the time. The Vectrex, the Atari 2600, the Spectrum and the Mega Drive are apps without a profile.
    for system in System::ALL.iter().copied().filter(|s| !matches!(s, System::Probe | System::Weather | System::Radio | System::Vectrex | System::A2600 | System::Spectrum | System::MegaDrive | System::Story) && is_made(*s)) {
        let mut programs: Vec<(String, Vec<u8>)> = samples(system).into_iter().map(|(name, data)| (name.to_string(), data)).collect();
        if system == System::Pc {
            programs.extend([("heavy.img".into(), hard_disk(include_bytes!("../../pc/heavy.bin"))), ("heavy32.img".into(), hard_disk(include_bytes!("../../../pc/tests/heavy.bin")))]);
        }
        if system == System::NeoGeo {
            programs.push(("busy.zip".into(), neogeo::busy()));
        }
        for (name, data) in programs.iter().filter(|(name, _)| is_in(&format!("{}/{name}", system.name()))) {
            play(system, name, data);
        }
    }
    0
}
