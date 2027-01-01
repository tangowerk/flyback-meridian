//! The other CPU cores. Core 1 is for what takes most of a frame: core 0 keeps the display, sound and network going meanwhile. Cores 2 and 3
//! only help core 1 with it, if a machine wants that (`Helpers`).
//!
//! Each runs one piece of work at a time and sleeps in between. They must not print or use anything of core 0's; memory from the heap is
//! fine (heap.rs tells whose).
//!
//! A guest, i.e. a machine or whatever else isn't the system itself, runs through `run_guest` and `ask`, and core 0 never waits for it. If it crashes or hangs,
//! core 0 stops all three cores, wherever they are, and lets them begin anew. Everything else on them that crashes is a crash of the kernel.
//! Core 1 leaves the kernel only in `visit`: before that it puts what the guest is told on the tray, and afterwards it fetches the answer. In
//! between it is at EL0 and with a map of its own (mmu.rs), where nothing of the kernel or of other guests can be written, or read.
//!
//! Core 3 has something else to do now and then: the kernel's own helper (`flyback_package::HELPER`), here "the clerk", a guest with a room and a map of its
//! own, for work with the bytes of strangers that is too long for core 0. Whoever comes first has core 3, the clerk or core 1; if that is the clerk a
//! picture is made with one core less. Neither notices when the other one crashes.
//!
//! And whenever nobody else wants core 3 the shell's tools have it (tools.rs), a slice of time each. Unlike a guest a tool can be paused anywhere, and the others
//! don't wait until it is done.
//!
//! The firmware lets each wait for an address at its `slot`, and before another kernel starts they go back to such a loop.

use crate::{gic, heap, mmu, println, rest, spent, time, tools};
use alloc::{boxed::Box, string::{String, ToString}, vec::Vec};
use core::any::Any;
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::fmt::Write;
use core::marker::PhantomData;
use core::ptr::{addr_of, read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use flyback_package::{App, BASE, HELPER_ASKED, HELPER_ROOM, ROOM};
pub use flyback_app::Calls;
use flyback_emu::{Alone, Crew, Job, answer::{Answer, Bytes}};
use flyback_menu::Text;
use flyback_process::Registers;

pub const CORES: usize = 4;

/// Where a core looks for the address to start at: the convention of the firmware (and QEMU), "spin table".
const fn slot(core: usize) -> usize {
    0xD8 + 8 * core
}

/// RAM that nothing else uses, behind the log: the loop that the cores wait in between two kernels, and their answers. A core may still be in
/// it, put there by the kernel before this one, when another one is sent there: never change this code.
const PARKING: usize = 0x0F08_0000;
/// Of the memory map.
pub const PARKING_BLOCK: usize = PARKING & !0x1F_FFFF;
const fn parked(core: usize) -> usize {
    PARKING + 0x800 + 8 * (core - 1)
}
const HERE: u64 = 0x5041;

/// What each core is to do: nothing, go and wait for the next kernel, begin anew after a crash, or the address of a `fn()`.
static WORK: [AtomicUsize; CORES] = [const { AtomicUsize::new(IDLE) }; CORES];
const IDLE: usize = 0;
const PARK: usize = 1;
const AGAIN: usize = 2;

static STATE: [AtomicUsize; CORES] = [const { AtomicUsize::new(OFF) }; CORES];
const OFF: usize = 0;
const ON: usize = 1;
const CRASHED: usize = 2;
/// By core 0.
const STOPPED: usize = 3;

/// Registers for the memory map, for the others to take over: they read them before their caches are on.
#[repr(C, align(64))]
struct Map([AtomicU64; 3]);
#[unsafe(no_mangle)]
static second_map: Map = Map([const { AtomicU64::new(0) }; 3]);

struct LastWords(UnsafeCell<Text<256>>);
// SAFETY: written by one core before it sets CRASHED, read by core 0 after that.
unsafe impl Sync for LastWords {}
static LAST_WORDS: [LastWords; CORES] = [const { LastWords(UnsafeCell::new(Text::new())) }; CORES];

unsafe extern "C" {
    static second_start: u8;
    fn second_again() -> !;
    fn enter_tool(registers: *mut Registers, who: usize) -> Stopped;
    fn enter_guest(told: *const u8, len: usize, hands: usize, work: Guest, stack: usize, who: usize, end: usize) -> Left;
    static parking_start: u8;
    static parking_end: u8;
}

// Position independent, copied to PARKING. x0: where to answer, x1: the core's slot.
global_asm!(
    ".global parking_start, parking_end",
    "parking_start:",
    "    mrs x2, sctlr_el1",
    "    mov x3, #0x1005", // MMU, data cache, instruction cache
    "    bic x2, x2, x3",
    "    msr sctlr_el1, x2",
    "    isb",
    "    ic iallu",
    "    tlbi vmalle1",
    "    dsb sy",
    "    isb",
    "    mov x2, #{here}", // from the code: without the MMU reading a constant at an odd place is a fault
    "    str x2, [x0]",
    "    dsb sy",
    "1:  wfe",
    "    ldr x2, [x1]",
    "    cbz x2, 1b",
    "    br x2",
    "parking_end:",
    here = const HERE,
);

/// TPIDRRO_EL0 says who a core is, for guests, too, which can't write it (boot.s): its number, and while it works for a guest this bit and
/// where the guest's room begins.
const VISITING: usize = 0x100;

/// The same for a tool, for boot.s.
const TOOL: usize = 0x200;

fn who() -> usize {
    let who;
    // SAFETY: reads a system register.
    unsafe { asm!("mrs {}, tpidrro_el0", out(reg) who, options(nomem, nostack, preserves_flags)) };
    who
}

pub fn current() -> usize {
    who() & 3
}

/// Where the room begins if this is a guest, `None`: the kernel.
pub fn room() -> Option<usize> {
    let who = who();
    (who & VISITING != 0).then_some(who & !0xFFF)
}

fn wake() {
    // SAFETY: only wakes a core that sleeps.
    unsafe { asm!("dsb sy", "sev", options(nostack)) };
}

fn set_slot(core: usize, address: usize) {
    // SAFETY: a word in the firmware's page that is there for this.
    unsafe { write_volatile(slot(core) as *mut u64, address as u64) };
    mmu::clean(slot(core), 8);
}

/// A core that works answers within microseconds. In QEMU on a busy computer it may have to wait for a processor first.
const ANSWERS_US: u64 = if cfg!(feature = "qemu-card") { 8_000_000 } else { 1_000_000 };

fn wait(us: u64, mut done: impl FnMut() -> bool) -> bool {
    let end = time::micros() + us;
    while !done() {
        if time::micros() > end {
            return false;
        }
        core::hint::spin_loop();
    }
    true
}

/// Starts the others and lets each show that it computes. False: core 1 doesn't answer, and `run` must not be called.
pub fn start() -> bool {
    let begin = time::micros();
    let [mair, tcr, table]: [u64; 3];
    // SAFETY: reads what mmu::init has set.
    unsafe { asm!("mrs {}, mair_el1", "mrs {}, tcr_el1", "mrs {}, ttbr0_el1", out(reg) mair, out(reg) tcr, out(reg) table, options(nomem, nostack)) };
    for (to, value) in second_map.0.iter().zip([mair, tcr, table]) {
        to.store(value, Ordering::Relaxed);
    }
    mmu::clean(addr_of!(second_map) as usize, size_of::<Map>());
    gic::init();
    for stack in (1..CORES).map(mmu::guest_stack) {
        // SAFETY: RAM for this, and no core has begun. Whatever was there before, see `clear_stacks`.
        unsafe { core::ptr::write_bytes(stack.start as *mut u8, 0, stack.len()) };
    }
    static SEEN: [AtomicUsize; CORES] = [const { AtomicUsize::new(0) }; CORES];
    let all = [1, 2, 3].map(|core| {
        set_slot(core, addr_of!(second_start) as usize);
        wake();
        let on = wait(ANSWERS_US, || STATE[core].load(Ordering::Acquire) == ON);
        set_slot(core, 0);
        if !on {
            println!("core {core} doesn't start");
            return false;
        }
        give(core, || SEEN[current()].store(*Box::new(current()), Ordering::Relaxed));
        let works = wait(ANSWERS_US, || WORK[core].load(Ordering::Acquire) == IDLE) && SEEN[core].load(Ordering::Relaxed) == core;
        println!("core {core} {} after {} us", if works { "works" } else { "computes nothing" }, time::micros() - begin);
        works
    });
    // One without the other isn't worth a case of its own.
    if all == [true; 3] {
        HELPERS.store(2, Ordering::Relaxed);
        run(try_helpers);
        if !wait(ANSWERS_US, || !busy()) || HELPED.load(Ordering::Relaxed) == 0 {
            println!("cores 2 and 3 don't help");
            HELPERS.store(0, Ordering::Relaxed);
        } else {
            println!("cores 2 and 3 help: {} us instead of {}", HELPED.load(Ordering::Relaxed), ALONE.load(Ordering::Relaxed));
        }
        // Core 1 may only have been late, on a busy computer.
        if GUARDED && wait(PATIENCE_US, || !busy()) {
            run(try_map);
            assert!(wait(PATIENCE_US, || !busy()), "core 1 doesn't come back from a guest");
            let wrong = MAP_WRONG.load(Ordering::Relaxed);
            assert!(wrong == 0, "the map for guests is wrong: {wrong:#x}");
            println!("guests are kept in their rooms, {} ns there and back", ROUND_NS.load(Ordering::Relaxed));
        }
    }
    if all == [true; 3] && !busy() {
        // Now, when nobody has lost anything by it.
        let begin = time::micros();
        CAN_STOP.store(true, Ordering::Relaxed);
        // It would end by itself, for the case that nobody can stop it.
        give(1, || _ = wait(300_000, || false));
        match stop_all().and_then(|()| begin_anew()) {
            Ok(()) => println!("a core that hangs can be stopped, {} us", time::micros() - begin),
            Err(why) => {
                println!("{why}: a game that crashes takes all along");
                CAN_STOP.store(false, Ordering::Relaxed);
                wait(400_000, || !busy());
            }
        }
    }
    all[0] && works()
}

/// Whether `stop_all` works here.
static CAN_STOP: AtomicBool = AtomicBool::new(false);
/// What core 1 does belongs to a guest, and by when it has to be done.
static GUEST: AtomicBool = AtomicBool::new(false);
static DEADLINE: AtomicU64 = AtomicU64::new(0);
/// A guest has crashed, and nobody has asked for the reason yet.
static FAILED: AtomicBool = AtomicBool::new(false);
/// The core whose last words are the reason, or 0: it took too long.
static REASON: AtomicUsize = AtomicUsize::new(0);

/// Who has core 1 while a guest's work is done: the guest, the kernel that fetches its answer, or core 0 that is about to stop it. In the middle
/// of fetching it isn't stopped, or what was copied so far would be lost; that never takes long, all of it has limits.
static TURN: AtomicUsize = AtomicUsize::new(GUESTS);
const GUESTS: usize = 0;
const FETCHES: usize = 1;
const STOPS: usize = 2;

/// Longer than anything a guest does in one go, also in QEMU on a slow computer.
pub const PATIENCE_US: u64 = 5_000_000;
/// For the answer to a question: somebody waits for it, or the next game does. QEMU has a computer of its own to wait for.
pub const ANSWER_US: u64 = if cfg!(feature = "qemu-card") { 4_500_000 } else { 1_500_000 };

/// All that a guest may have stand still after this, wherever they were.
fn stop_all() -> Result<(), &'static str> {
    if !CAN_STOP.load(Ordering::Relaxed) {
        return Err("the cores can't be stopped");
    }
    // Core 1 first: after that nobody gives core 3 anything. What the clerk or a tool does goes on.
    let done = stop_those(1..CLERK) && (is_let_be() || stop_those(CLERK..CORES));
    if done { Ok(()) } else { Err("a core doesn't stop") }
}

/// Whether core 3 has nothing to do with the guest on core 1.
fn is_let_be() -> bool {
    clerk_works() || is_tool_on()
}

fn is_still(core: usize) -> bool {
    matches!(STATE[core].load(Ordering::Acquire), CRASHED | STOPPED)
}

fn stop_those(cores: core::ops::Range<usize>) -> bool {
    cores.clone().filter(|core| !is_still(*core)).for_each(gic::stop);
    wait(ANSWERS_US, || cores.clone().all(is_still))
}

/// After `stop_all`: they wait for work, with empty stacks.
fn begin_anew() -> Result<(), &'static str> {
    // The clerk may have come to its end meanwhile: then core 3 was never stopped.
    restart_those(1..if is_still(CLERK) && !is_let_be() { CORES } else { CLERK })
}

fn restart_those(cores: core::ops::Range<usize>) -> Result<(), &'static str> {
    cores.clone().for_each(|core| WORK[core].store(AGAIN, Ordering::Release));
    wake();
    let on = |core: usize| STATE[core].load(Ordering::Acquire) == ON;
    if wait(ANSWERS_US, || cores.clone().all(on)) { Ok(()) } else { Err("a core doesn't begin anew") }
}

/// Like `run`, for a guest: `take_failure` tells if it crashes or takes longer than `patience`. Only when core 1 `is_free`.
pub fn run_guest(work: fn(), patience: u64) {
    // After a crash its machine is still there, and nobody may touch it.
    assert!(works() && !busy() && !has_failed());
    DEADLINE.store(time::micros() + patience, Ordering::Relaxed);
    GUEST.store(true, Ordering::Relaxed);
    TURN.store(GUESTS, Ordering::Relaxed);
    WANTED.store(0, Ordering::Relaxed);
    give(1, work);
}

/// Somebody waits for the guest that core 1 is with: it gets this long from now on, if it had longer.
pub fn hurry(us: u64) {
    DEADLINE.fetch_min(time::micros() + us, Ordering::Relaxed);
}

/// Until when somebody who found core 1 busy is likely to come back for it.
static WANTED: AtomicU64 = AtomicU64::new(0);
const WANTED_US: u64 = 100_000;

/// Whether core 1 can be given something of a guest now. If not, ask again in a later turn: nobody waits for it here.
pub fn is_free() -> bool {
    let free = works() && !busy() && !has_failed();
    if !free {
        WANTED.store(time::micros() + WANTED_US, Ordering::Relaxed);
    }
    free
}

/// Whether somebody waits until it `is_free`: then nobody else begins something there.
pub fn is_wanted() -> bool {
    time::micros() < WANTED.load(Ordering::Relaxed)
}

/// What core 1 is asked by `ask`.
trait Question: Send {
    fn work(&mut self);
    fn answer(&mut self) -> Option<Box<dyn Any>>;
}

struct Call<W, F, G, K> {
    work: PhantomData<W>,
    room: usize,
    tell: F,
    take: G,
    answer: Option<K>,
}
// SAFETY: core 1 has it while it is busy with it, core 0 before and after that. What is in it is the kernel's own, and nothing in it is of one core only.
unsafe impl<W, F, G, K> Send for Call<W, F, G, K> {}

impl<W: Work, F: Fn() -> &'static [u8], G: Fn(Bytes) -> Option<K>, K: 'static> Question for Call<W, F, G, K> {
    fn work(&mut self) {
        // Nothing of it changes before the answer is there, which core 1 isn't stopped in the middle of: after a crash it can be dropped.
        self.answer = Some(visit::<W, K>(self.room, false, &self.tell, &self.take));
    }

    fn answer(&mut self) -> Option<Box<dyn Any>> {
        self.answer.take().map(|answer| Box::new(answer) as Box<dyn Any>)
    }
}

struct Asked(UnsafeCell<Option<Box<dyn Question>>>);
// SAFETY: core 0 touches it only while core 1 isn't busy, and core 1 only while it is.
unsafe impl Sync for Asked {}
static ASKED: Asked = Asked(UnsafeCell::new(None));

/// Lets the guest in this room answer something, on core 1, which must be free. Core 0 goes on: `answer` has it in a later turn. `tell` puts what
/// the guest is told on the tray, on core 1 (`heap::tell`). `take` makes of the answer what the kernel wants; `None`: no such answer can be, which
/// is a crash, too.
pub fn ask<W: Work + 'static, K: 'static>(room: usize, tell: impl Fn() -> &'static [u8] + 'static, take: impl Fn(Bytes) -> Option<K> + 'static) {
    assert!(!busy());
    // SAFETY: see Asked.
    unsafe { *ASKED.0.get() = Some(Box::new(Call { work: PhantomData::<W>, room, tell, take, answer: None })) };
    run_guest(|| {
        // SAFETY: see Asked.
        if let Some(question) = unsafe { &mut *ASKED.0.get() } {
            question.work();
        }
    }, ANSWER_US);
}

/// What came of the last `ask`, once; of the type that its `take` makes. `None`: not yet, or the guest has crashed.
pub fn answer() -> Option<Box<dyn Any>> {
    if busy() || has_failed() {
        return None;
    }
    // SAFETY: see Asked.
    unsafe { (*ASKED.0.get()).take() }?.answer()
}

/// After a crash: nobody will answer.
pub fn forget_question() {
    assert!(!busy());
    // SAFETY: see Asked; the other cores have been stopped.
    unsafe { *ASKED.0.get() = None };
}

/// Lets core 1 finish if it is done within this time: most answers need less than a turn of the main loop. Short enough for everything else.
pub fn wait_a_moment(us: u64) {
    wait(us, || !busy());
}

/// The room that core 1 works for, or worked for last.
static VISITED: AtomicUsize = AtomicUsize::new(0);

/// Where this is in RAM if all of it lies in that room. An app from a file has other addresses for it.
pub fn visited(address: usize, len: usize) -> Option<usize> {
    let room = VISITED.load(Ordering::Relaxed);
    let (start, base, size) = if heap::has_file(room) { (heap::start(room), BASE, heap::size(room)) } else { (heap::start(room), heap::start(room), heap::SIZE) };
    let from = address.checked_sub(base)?;
    (from.checked_add(len)? <= size).then_some(start + from)
}

/// The room that core 1 works for, on core 1.
pub fn room_of_now() -> usize {
    VISITED.load(Ordering::Relaxed)
}

/// Where in an app's program its way in is, for each room; `heap::load` has put it there.
static ENTRIES: [AtomicUsize; heap::ROOMS] = [const { AtomicUsize::new(0) }; heap::ROOMS];
/// In a small room: where its heap has to end. 0: at the usual place.
static END: [AtomicUsize; heap::ROOMS] = [const { AtomicUsize::new(0) }; heap::ROOMS];
/// Where in its room that begins which the graphics chip may see, for an app that draws with it; else 0. Only in the large rooms.
static SEEN_BY_CHIP: [AtomicUsize; heap::APPS] = [const { AtomicUsize::new(0) }; heap::APPS];

/// On core 1: this app has the room from here on.
///
/// # Safety
/// As `heap::load`.
pub unsafe fn move_in(room: usize, app: &App) {
    ENTRIES[room].store(BASE + app.parts.entry, Ordering::Relaxed);
    END[room].store(if heap::is_app(room) { 0 } else { BASE + app.plan.small_end() }, Ordering::Relaxed);
    if heap::is_app(room) {
        let seen = if app.parts.needs & flyback_package::CHIP != 0 { app.plan.data } else { 0 };
        SEEN_BY_CHIP[room - heap::GUESTS].store(seen, Ordering::Relaxed);
    }
    // SAFETY: the caller's word.
    unsafe { heap::load(room, app) };
}

/// What the graphics chip may see of this room, from its beginning on; `None`: the guest there doesn't draw with it.
pub fn seen_by_chip(room: usize) -> Option<core::ops::Range<usize>> {
    let from = SEEN_BY_CHIP.get(room.checked_sub(heap::GUESTS)?)?.load(Ordering::Relaxed);
    (from > 0).then_some(from..ROOM)
}

/// What a guest does.
pub trait Work {
    /// As the guest: from what it is told to its answer. It must not touch anything but this, its room and its stack.
    fn work(told: &[u8], out: &mut Vec<u8>);
}

/// Core 1 becomes the guest in this room for a while. `tell` puts what the guest is told on the tray (`heap::tell`); `take` is the kernel again
/// and makes values of the bytes that it has answered. `None`: they make no sense, and the guest is ended. `crew`: cores 2 and 3 go there, too,
/// and wait for jobs. An app from a file does what its program does.
pub fn visit<W: Work, K>(room: usize, crew: bool, tell: impl FnOnce() -> &'static [u8], take: impl FnOnce(Bytes) -> Option<K>) -> K {
    extern "C" fn guest<W: Work>(told: *const u8, len: usize, _: usize) -> Left {
        heap::sheet().map_or(NO_ANSWER, |sheet| {
            // SAFETY: `visit` has put it on the tray, where it stays until this returns.
            W::work(unsafe { core::slice::from_raw_parts(told, len) }, sheet);
            #[cfg(feature = "probe")]
            crate::play::built_in::spoil(sheet);
            Left { at: sheet.as_ptr() as usize, len: sheet.len() }
        })
    }
    let told = tell();
    spent::enters(room);
    if VISITED.swap(room, Ordering::Relaxed) != room {
        clear_stacks();
    }
    let help: fn() = if heap::has_file(room) { help_app } else { help_built_in };
    let helping = 2..if !crew || helpers() == 0 { 2 } else if ask_help(CLERK, help) { 4 } else { 3 };
    if !helping.is_empty() {
        give(2, help);
    }
    let hands = 1 + helping.len();
    let asked = [told.as_ptr() as usize, told.len(), hands];
    let left = if heap::has_file(room) {
        enter(room, way_in(room), asked)
    } else {
        // Core 3 may be there already, and waits.
        let calls = &heap::Room::of(room).calls;
        calls.begin(hands);
        let left = enter(room, guest::<W>, asked);
        calls.end();
        left
    };
    // An app lets them go by itself. If one never comes back core 0 stops all.
    for core in helping {
        // Core 3 may already be with the clerk.
        while WORK[core].load(Ordering::Acquire) == help as usize {
            core::hint::spin_loop();
        }
    }
    heap::empty_tray();
    spent::leaves(room);
    if TURN.compare_exchange(GUESTS, FETCHES, Ordering::AcqRel, Ordering::Acquire) == Err(STOPS) {
        loop {
            core::hint::spin_loop();
        }
    }
    let answer = match left.len {
        0 => &[][..],
        len => {
            let Some(at) = visited(left.at, len) else { panic!("its answer isn't in its room") };
            // SAFETY: RAM that is mapped here, any bytes will do, and nobody is at work there.
            unsafe { core::slice::from_raw_parts(at as *const u8, len) }
        }
    };
    let Some(taken) = take(Bytes::new(answer)) else { panic!("its answer makes no sense") };
    taken
}

/// The next guest shall not read what this one had on its stacks. On core 1, while the others don't work for a guest. Only what was used, which
/// the map knows: a guest may leave as much alone in between as it likes.
pub fn clear_stacks() {
    let clear = |used: core::ops::Range<usize>| {
        // SAFETY: RAM for this, and nobody is there.
        unsafe { core::slice::from_raw_parts_mut(used.start as *mut u64, used.len() / 8) }.fill(0);
    };
    if GUARDED {
        mmu::shut_stacks(clear);
    } else {
        (1..CORES).map(mmu::guest_stack).for_each(clear);
    }
}

/// Whether this core will help; not if it has something else to do, or somebody has waited too long for it.
fn ask_help(core: usize, help: fn()) -> bool {
    if core == CLERK && is_tool_on() {
        if TOOL_WAITS.swap(false, Ordering::Relaxed) {
            return false;
        }
        gic::pause(core);
        // Not if it is just being given a lot of memory, or its program.
        wait(PAUSES_US, || !is_tool_on());
    }
    let given = !CLERK_WAITS.swap(false, Ordering::Relaxed) && WORK[core].compare_exchange(IDLE, help as usize, Ordering::Release, Ordering::Relaxed).is_ok();
    wake();
    given
}

/// Cores 2 and 3 go to the guest that core 1 is with.
fn help_built_in() {
    extern "C" fn guest(_: *const u8, _: usize, _: usize) -> Left {
        if let Some(calls) = calls() {
            calls.help(current() - 1);
        }
        NO_ANSWER
    }
    enter(VISITED.load(Ordering::Relaxed), guest, [0; 3]);
}

/// The same for an app from a file, which has one way in for all: without a question, and with the number of the helper from 1.
fn help_app() {
    let room = VISITED.load(Ordering::Relaxed);
    enter(room, way_in(room), [0, current() - 1, 0]);
}

/// Of an app from a file.
fn way_in(room: usize) -> Guest {
    let entry = ENTRIES[room].load(Ordering::Relaxed);
    // SAFETY: a number for `enter`, which lets nobody but the guest go there: in the kernel's map there is nothing.
    unsafe { core::mem::transmute::<usize, Guest>(entry) }
}

/// What it is asked, where and how long; then how many processors are there for it.
type Guest = extern "C" fn(*const u8, usize, usize) -> Left;

/// Where a guest says that its answer is: x0 and x1.
#[repr(C)]
#[derive(Clone, Copy)]
struct Left {
    at: usize,
    len: usize,
}
const NO_ANSWER: Left = Left { at: 0, len: 0 };

/// Feature `unguarded`: guests have all the rights of the kernel, otherwise everything is the same. To compare.
const GUARDED: bool = !cfg!(feature = "unguarded");

/// Does `work` as the guest in this room.
fn enter(room: usize, work: Guest, [told, len, hands]: [usize; 3]) -> Left {
    let me = current();
    let who = heap::start(room) | VISITING | me;
    if GUARDED {
        mmu::enter(Some(room));
        // SAFETY: from here on `work` can't do anything to the kernel. It returns at most once, or this core is stopped and begins anew.
        let left = unsafe { enter_guest(told as *const u8, len, hands, work, mmu::guest_stack(me).end, who, END[room].load(Ordering::Relaxed)) };
        mmu::enter(None);
        return left;
    }
    let set = |who: usize| {
        // SAFETY: only says who this core is.
        unsafe { asm!("msr tpidrro_el0, {}", in(reg) who, options(nostack, preserves_flags)) };
    };
    set(who);
    let left = work(told as *const u8, len, hands);
    set(me);
    left
}

pub fn has_crashed(core: usize) -> bool {
    STATE.get(core).is_some_and(|state| state.load(Ordering::Acquire) == CRASHED)
}

/// Whether a guest has crashed and `take_failure` wasn't asked yet.
pub fn has_failed() -> bool {
    FAILED.load(Ordering::Relaxed)
}

/// Why the guest crashed, once. Its room must be wiped before the next one comes (`heap::wipe`).
pub fn take_failure() -> Option<String> {
    if !FAILED.swap(false, Ordering::Relaxed) {
        return None;
    }
    let why = match REASON.load(Ordering::Relaxed) {
        0 => "it doesn't answer any more".to_string(),
        core => {
            // SAFETY: see LastWords; that core has begun anew and writes nothing before it crashes again.
            let words = unsafe { &*LAST_WORDS[core].0.get() };
            core::str::from_utf8(words.bytes()).unwrap_or("?").to_string()
        }
    };
    let clerk = is_let_be();
    // SAFETY: as above; those of the clerk and of tools are their own business.
    LAST_WORDS.iter().enumerate().filter(|(core, _)| !(clerk && *core == CLERK)).for_each(|(_, words)| unsafe { *words.0.get() = Text::new() });
    Some(why)
}

/// How long the same work took with the others and without. 0: something else came out.
static HELPED: AtomicUsize = AtomicUsize::new(0);
static ALONE: AtomicUsize = AtomicUsize::new(0);

/// On core 1: many short pieces and a few long ones, as a machine may have them. In the first room, which nobody has yet.
fn try_helpers() {
    fn compute(crew: &dyn Crew) -> (u64, u64) {
        let begin = time::micros();
        let mut sum = 0u32;
        for round in 0..20 {
            let mut parts = [round, round + 1, round + 2u32];
            let mut jobs = parts.each_mut().map(|n: &mut u32| move || (0..3000).for_each(|_| *n = core::hint::black_box(n.wrapping_mul(0x9E37_79B1).rotate_left(7) ^ 5)));
            let [a, b, c] = &mut jobs;
            crew.work(&mut [a, b, c]);
            sum = parts.iter().fold(sum, |s, n| s.rotate_left(3) ^ n);
        }
        (sum as u64, time::micros() - begin)
    }
    struct Both;
    impl Work for Both {
        fn work(_: &[u8], out: &mut Vec<u8>) {
            (compute(&Alone), compute(&Helpers)).put(out);
        }
    }
    visit::<Both, _>(0, true, || &[], |answer| {
        let (alone, together) = answer.whole::<((u64, u64), (u64, u64))>()?;
        ALONE.store(alone.1 as usize, Ordering::Relaxed);
        HELPED.store(if alone.0 == together.0 { together.1.max(1) as usize } else { 0 }, Ordering::Relaxed);
        Some(())
    });
}

/// Places where the map for guests isn't as it should be, one bit each.
static MAP_WRONG: AtomicUsize = AtomicUsize::new(0);
/// How long it takes to do nothing as a guest.
static ROUND_NS: AtomicUsize = AtomicUsize::new(0);

/// On core 1: asks the MMU itself what a guest in the first room could do.
fn try_map() {
    let (text, data) = (try_map as *const () as usize, addr_of!(WORK) as usize);
    let (mine, stack) = (heap::start(0), mmu::guest_stack(1));
    // Address, whether it can be read, and written.
    let places = [
        (mine, true, true), (mine + heap::SIZE - 8, true, true), (stack.start, true, true), (stack.end - 8, true, true), (text, true, false), (heap::TRAY.start, true, false),
        (heap::TRAY.end - 8, true, false), (mine + heap::SIZE, false, false), (heap::start(heap::GUESTS - 1), false, false), (stack.start - 8, false, false), (data, false, false),
        (addr_of!(LAST_WORDS) as usize, false, false), (heap::KERNEL.start, false, false), (heap::KERNEL.end - 8, false, false), (slot(1), false, false), (PARKING, false, false),
        (heap::pictures(0).start, true, true), (heap::pictures(0).end - 8, true, true), (heap::pictures(1).start, false, false),
        (mmu::SHARED, false, false), (crate::load::STAGING, false, false), (crate::PERIPHERALS, false, false), (0x4000_0000, false, false), (mmu::PCIE, false, false),
    ];
    struct Deep;
    impl Work for Deep {
        fn work(_: &[u8], _: &mut Vec<u8>) {
            let here = 0u8;
            // SAFETY: the other end of its stack, which is one block.
            unsafe { ((&raw const here as usize & !(mmu::BLOCK - 1)) as *const u8).read_volatile() };
        }
    }
    // A stack is only open where somebody was.
    visit::<Deep, _>(0, false, || &[], |_| Some(()));
    mmu::enter(Some(0));
    let mut wrong = places.iter().enumerate().filter(|(_, (at, read, write))| mmu::is_open(*at, false) != *read || mmu::is_open(*at, true) != *write).fold(0, |all, (i, _)| all | 1 << i);
    mmu::enter(None);
    clear_stacks();
    mmu::enter(Some(0));
    if [stack.start, stack.end - 8].into_iter().any(|at| mmu::is_open(at, false)) {
        wrong |= 1 << places.len();
    }
    mmu::enter(None);
    MAP_WRONG.store(wrong, Ordering::Relaxed);
    struct Nothing;
    impl Work for Nothing {
        fn work(_: &[u8], _: &mut Vec<u8>) {}
    }
    let begin = time::micros();
    (0..1000).for_each(|_| visit::<Nothing, _>(0, false, || &[], |_| Some(())));
    ROUND_NS.store((time::micros() - begin) as usize, Ordering::Relaxed);
}

/// Whether core 1 does what `run` says.
pub fn works() -> bool {
    STATE[1].load(Ordering::Relaxed) == ON
}

/// How many cores can help core 1.
pub fn helpers() -> usize {
    HELPERS.load(Ordering::Relaxed)
}
static HELPERS: AtomicUsize = AtomicUsize::new(0);

/// Whether core 1 still has something to do.
pub fn busy() -> bool {
    WORK[1].load(Ordering::Acquire) != IDLE
}

/// Lets core 1 do this. Only when it isn't busy.
pub fn run(work: fn()) {
    assert!(works() && !busy());
    GUEST.store(false, Ordering::Relaxed);
    give(1, work);
}

fn give(core: usize, work: fn()) {
    WORK[core].store(work as usize, Ordering::Release);
    wake();
}

/// Cores 2 and 3, for a machine on core 1.
pub struct Helpers;

fn calls() -> Option<&'static Calls> {
    room().map(|room| &heap::Room::at(room).calls)
}

impl Crew for Helpers {
    fn hands(&self) -> usize {
        calls().map_or(1, Calls::hands)
    }

    fn work(&self, jobs: &mut [Job]) {
        match calls().filter(|_| current() == 1) {
            // SAFETY: core 1 is the one that asks, and is with a guest: between `begin` and `end` of `visit`. Jobs have no crew.
            #[cfg(not(feature = "bench"))]
            Some(calls) => unsafe { calls.work(jobs) },
            #[cfg(feature = "bench")]
            // SAFETY: the same.
            Some(calls) => crate::bench::shared(|| unsafe { calls.work(jobs) }),
            None => jobs.iter_mut().for_each(|job| job()),
        }
    }
}

/// The core that the clerk works on.
const CLERK: usize = 3;
/// It was given core 3, and core 0 has not taken the answer yet. Only core 0 writes this.
static CLERK_HAS: AtomicBool = AtomicBool::new(false);
/// It is done with that.
static CLERK_DONE: AtomicBool = AtomicBool::new(false);
/// Core 3 is at EL0 for it, or was that when it crashed.
static CLERK_HERE: AtomicBool = AtomicBool::new(false);
static CLERK_UNTIL: AtomicU64 = AtomicU64::new(0);
/// As `TURN`.
static CLERK_TURN: AtomicUsize = AtomicUsize::new(GUESTS);
/// Since when it wants core 3, 0: it doesn't. After a while a picture is made without that core, and `ask_help` sees that here.
static CLERK_SINCE: AtomicU64 = AtomicU64::new(0);
static CLERK_WAITS: AtomicBool = AtomicBool::new(false);
/// Longer than any picture that leaves some time.
const CLERK_WAITS_US: u64 = 30_000;
/// For one question. A greeting takes 15 ms.
const CLERK_US: u64 = if cfg!(feature = "qemu-card") { 8_000_000 } else { 1_000_000 };

/// Its program, for `move_clerk`, and what came of it.
struct Arrival(UnsafeCell<(Vec<u8>, Result<(), flyback_package::Error>)>);
// SAFETY: core 0 touches it only while the clerk doesn't work, core 3 only while it does.
unsafe impl Sync for Arrival {}
static CLERK_FILE: Arrival = Arrival(UnsafeCell::new((Vec::new(), Ok(()))));
/// Where in its program its way in is, and where it has left its answer.
static CLERK_ENTRY: AtomicUsize = AtomicUsize::new(0);
static CLERK_ASKED: AtomicUsize = AtomicUsize::new(0);
static CLERK_LEFT: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// Whether there can be one here.
pub fn has_clerk() -> bool {
    GUARDED && helpers() == 2 && CAN_STOP.load(Ordering::Relaxed)
}

/// Whether core 3 is with it.
fn clerk_works() -> bool {
    CLERK_HAS.load(Ordering::Relaxed) && !CLERK_DONE.load(Ordering::Acquire)
}

/// False: core 3 helps a guest now. Ask again in the next turn.
fn give_clerk(work: fn()) -> bool {
    assert!(!CLERK_HAS.load(Ordering::Relaxed));
    CLERK_UNTIL.store(time::micros() + CLERK_US, Ordering::Relaxed);
    CLERK_TURN.store(GUESTS, Ordering::Relaxed);
    CLERK_DONE.store(false, Ordering::Relaxed);
    if is_tool_on() {
        // It is gone in the next turn.
        gic::pause(CLERK);
    }
    let given = WORK[CLERK].compare_exchange(IDLE, work as usize, Ordering::Release, Ordering::Relaxed).is_ok();
    wake();
    CLERK_HAS.store(given, Ordering::Relaxed);
    note_wait(given);
    given
}

/// Whether it got core 3. If it has waited for long, `ask_help` leaves that core out once.
fn note_wait(given: bool) {
    let now = time::micros();
    let since = CLERK_SINCE.load(Ordering::Relaxed);
    match since {
        _ if given => CLERK_SINCE.store(0, Ordering::Relaxed),
        0 => CLERK_SINCE.store(now, Ordering::Relaxed),
        _ => {}
    }
    CLERK_WAITS.store(!given && since != 0 && now > since + CLERK_WAITS_US, Ordering::Relaxed);
}

/// It moves in, `file` is its program. False: ask again. `clerk_answer` has an answer when it is there.
pub fn load_clerk(file: &mut Vec<u8>) -> bool {
    // SAFETY: see Arrival: nobody gives core 3 to the clerk but core 0.
    unsafe { (*CLERK_FILE.0.get()).0 = core::mem::take(file) };
    if give_clerk(move_clerk) {
        return true;
    }
    // SAFETY: as above.
    *file = unsafe { core::mem::take(&mut (*CLERK_FILE.0.get()).0) };
    false
}

/// On core 3. Nothing here asks for memory.
fn move_clerk() {
    // SAFETY: see Arrival.
    let (file, done) = unsafe { &mut *CLERK_FILE.0.get() };
    *done = match App::read(file) {
        Ok(app) if app.parts.needs & flyback_package::HELPER == 0 => Err(flyback_package::Error::Other),
        Ok(app) if !app.plan.fits_helper() => Err(flyback_package::Error::TooLarge),
        Ok(app) => {
            CLERK_ENTRY.store(BASE + app.parts.entry, Ordering::Relaxed);
            // SAFETY: core 3 is the only one that ever goes there, and is here.
            unsafe { heap::load_clerk(&app) };
            Ok(())
        }
        Err(why) => Err(why),
    };
    CLERK_LEFT.iter().for_each(|left| left.store(0, Ordering::Relaxed));
    clerk_is_done();
}

/// What came of `load_clerk`, after its answer. Its file isn't needed any more.
pub fn clerk_moved() -> Result<(), flyback_package::Error> {
    assert!(!CLERK_HAS.load(Ordering::Relaxed));
    // SAFETY: see Arrival.
    let (file, done) = unsafe { &mut *CLERK_FILE.0.get() };
    *file = Vec::new();
    *done
}

/// Asks it something, once it has moved in. False: ask again.
pub fn ask_clerk(question: &[u8]) -> bool {
    assert!(!CLERK_HAS.load(Ordering::Relaxed) && question.len() <= flyback_package::BLOCK);
    if WORK[CLERK].load(Ordering::Acquire) != IDLE {
        if is_tool_on() {
            gic::pause(CLERK);
        }
        note_wait(false);
        return false;
    }
    // SAFETY: RAM for this, and nobody is there.
    unsafe { core::ptr::copy_nonoverlapping(question.as_ptr(), (heap::CLERK.start + HELPER_ASKED) as *mut u8, question.len()) };
    CLERK_ASKED.store(question.len(), Ordering::Relaxed);
    give_clerk(|| {
        // SAFETY: a number for `enter_guest`, which lets nobody but the clerk go there.
        let work = unsafe { core::mem::transmute::<usize, Guest>(CLERK_ENTRY.load(Ordering::Relaxed)) };
        mmu::enter_clerk();
        CLERK_HERE.store(true, Ordering::Relaxed);
        // SAFETY: from here on `work` can't do anything to the kernel. It returns at most once, or this core is stopped and begins anew.
        let left = unsafe { enter_guest((BASE + HELPER_ASKED) as *const u8, CLERK_ASKED.load(Ordering::Relaxed), 0, work, BASE + HELPER_ROOM, heap::CLERK.start | VISITING | CLERK, 0) };
        CLERK_HERE.store(false, Ordering::Relaxed);
        mmu::enter(None);
        CLERK_LEFT[0].store(left.at, Ordering::Relaxed);
        CLERK_LEFT[1].store(left.len, Ordering::Relaxed);
        clerk_is_done();
    })
}

/// On core 3, at the end of its work.
fn clerk_is_done() {
    if CLERK_TURN.compare_exchange(GUESTS, FETCHES, Ordering::AcqRel, Ordering::Acquire).is_err() {
        // Core 0 stops this core: too late.
        loop {
            core::hint::spin_loop();
        }
    }
    CLERK_DONE.store(true, Ordering::Release);
}

/// What it has answered, once, as bytes that nobody has looked at. They stay until it is asked again.
pub fn clerk_answer() -> Option<&'static [u8]> {
    if !CLERK_HAS.load(Ordering::Relaxed) || !CLERK_DONE.load(Ordering::Acquire) {
        return None;
    }
    CLERK_HAS.store(false, Ordering::Relaxed);
    let [at, len] = [0, 1].map(|i| CLERK_LEFT[i].load(Ordering::Relaxed));
    // SAFETY: RAM that is mapped here, any bytes will do, and nobody is at work there.
    Some(clerks(at, len).map_or(&[], |at| unsafe { core::slice::from_raw_parts(at as *const u8, len) }))
}

/// Where this is in RAM if all of it lies in the clerk's room.
fn clerks(address: usize, len: usize) -> Option<usize> {
    let from = address.checked_sub(BASE)?;
    (from.checked_add(len)? <= HELPER_ROOM).then_some(heap::CLERK.start + from)
}

/// Call often, after `check`: why it isn't there any more, once. It has to move in again, and knows nothing of what was before.
pub fn clerk_failed() -> Option<String> {
    if !clerk_works() {
        return None;
    }
    let crashed = STATE[CLERK].load(Ordering::Acquire) == CRASHED;
    if !crashed {
        let late = time::micros() > CLERK_UNTIL.load(Ordering::Relaxed);
        if !late || CLERK_TURN.compare_exchange(GUESTS, STOPS, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return None;
        }
        assert!(stop_those(CLERK..CORES), "core 3 doesn't stop");
    }
    // SAFETY: see LastWords: that core stands still.
    let words = unsafe { &mut *LAST_WORDS[CLERK].0.get() };
    let why = if crashed { core::str::from_utf8(words.bytes()).unwrap_or("?").to_string() } else { "it doesn't answer any more".to_string() };
    *words = Text::new();
    CLERK_HERE.store(false, Ordering::Relaxed);
    assert!(!heap::is_broken(), "core 3, in the kernel's memory: {why}");
    if let Err(what) = restart_those(CLERK..CORES) {
        panic!("core 3, {what}: {why}");
    }
    CLERK_HAS.store(false, Ordering::Relaxed);
    Some(why)
}

/// Why a tool stopped: ESR_EL1 and FAR_EL1, or `PAUSED`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Stopped {
    pub why: u64,
    pub at: u64,
}
pub const PAUSED: u64 = !0;
/// Core 1 lets the tools have core 3 for one picture.
static TOOL_WAITS: AtomicBool = AtomicBool::new(false);
/// So long core 1 waits until a tool has left core 3: usually it takes two or three.
const PAUSES_US: u64 = 40;

/// Whether there can be tools here.
pub fn has_tools() -> bool {
    has_clerk()
}

/// Whether core 3 runs one, or crashed while it did.
pub fn is_tool_on() -> bool {
    WORK[CLERK].load(Ordering::Acquire) == tools::slice as *const () as usize
}

/// Has core 3 do `tools::slice`. False: it does something else.
pub fn give_tool() -> bool {
    let given = WORK[CLERK].compare_exchange(IDLE, tools::slice as *const () as usize, Ordering::Release, Ordering::Relaxed).is_ok();
    wake();
    given
}

/// `long`: they have wanted core 3 for a while, but core 1 always had it.
pub fn note_tools(long: bool) {
    TOOL_WAITS.store(long, Ordering::Relaxed);
}

/// It leaves core 3 as soon as it can.
pub fn pause_tool() {
    gic::pause(CLERK);
}

/// On core 3, with its interrupts masked and the tool's map: lets it go on until something stops it.
pub fn run_tool(registers: &mut Registers) -> Stopped {
    // SAFETY: at EL0 and with its map the tool can't do anything to the kernel, and all that this core had is as it was afterwards. If core 0 stops this core
    // it never comes back.
    unsafe { enter_tool(registers, TOOL | current()) }
}

/// Call often, after `check`: why core 3 crashed while it was with a tool, or worked for it. Core 3 has begun anew then.
pub fn tool_failed() -> Option<String> {
    if !is_tool_on() || STATE[CLERK].load(Ordering::Acquire) != CRASHED {
        return None;
    }
    // SAFETY: see LastWords: that core stands still.
    let words = unsafe { &mut *LAST_WORDS[CLERK].0.get() };
    let why = core::str::from_utf8(words.bytes()).unwrap_or("?").to_string();
    *words = Text::new();
    assert!(!heap::is_broken(), "core 3, in the kernel's memory: {why}");
    if let Err(what) = restart_those(CLERK..CORES) {
        panic!("core 3, {what}: {why}");
    }
    Some(why)
}

/// Call often: sees that another core has crashed. If that was a guest's fault only the guest is gone, otherwise it is one of the whole kernel.
pub fn check() {
    let clerk = is_let_be();
    let crashed = (1..CORES).filter(|core| !(clerk && *core == CLERK)).find(|core| STATE[*core].load(Ordering::Acquire) == CRASHED);
    let guest = GUEST.load(Ordering::Relaxed);
    if crashed.is_none() {
        let late = guest && busy() && time::micros() > DEADLINE.load(Ordering::Relaxed);
        if !late || TURN.compare_exchange(GUESTS, STOPS, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return;
        }
    }
    let done = if guest { stop_all() } else { Err("not a guest") };
    let done = done.and_then(|()| if heap::is_broken() { Err("in the kernel's memory") } else { begin_anew() });
    if let Err(why) = done {
        let core = crashed.unwrap_or(1);
        // SAFETY: see LastWords.
        let words = unsafe { &*LAST_WORDS[core].0.get() };
        panic!("core {core}, {why}: {}", core::str::from_utf8(words.bytes()).unwrap_or("?"));
    }
    spent::stopped();
    GUEST.store(false, Ordering::Relaxed);
    REASON.store(crashed.unwrap_or(0), Ordering::Relaxed);
    FAILED.store(true, Ordering::Relaxed);
}

/// This core, not core 0, has found an error: leaves the message to core 0.
pub fn crash(message: core::fmt::Arguments) -> ! {
    if GUARDED && room().is_some() {
        // A guest can't write there.
        let mut words = Text::<256>::new();
        let _ = words.write_fmt(message);
        let words = words.bytes();
        // SAFETY: never comes back: `last_words`.
        unsafe { asm!("svc #1", in("x0") words.as_ptr(), in("x1") words.len(), options(noreturn)) };
    }
    let core = current();
    // SAFETY: see LastWords; a core comes here once, or again while it writes, and then only the message suffers.
    let _ = unsafe { &mut *LAST_WORDS[core].0.get() }.write_fmt(message);
    set_aside(CRASHED)
}

/// This core was at EL0 and has done something that it may not, or gives up with `svc #1`: `a` and `b` are its first two registers.
pub fn guest_crashed(esr: u64, elr: u64, far: u64, a: usize, b: usize) -> ! {
    const UNKNOWN: u64 = 0x00;
    const SVC: u64 = 0x15;
    const REGISTER: u64 = 0x18;
    const NO_CODE: u64 = 0x20;
    const ODD_CODE: u64 = 0x22;
    const NO_DATA: u64 = 0x24;
    const WRITES: u64 = 1 << 6;
    let at = far as usize;
    let at_clerk = current() == CLERK && CLERK_HERE.load(Ordering::Relaxed);
    let place = format_args!("exception sync esr {esr:#x} elr {elr:#x} far {far:#x}");
    match esr >> 26 {
        SVC if esr & 0xFFFF == 1 => {
            // By its map it may read that itself, and it isn't longer than what `crash` has.
            let end = a.saturating_add(b);
            let stack = mmu::guest_stack(current());
            let at = if at_clerk { clerks(a, b) } else if a >= stack.start && end <= stack.end { Some(a) } else { visited(a, b) };
            let Some(at) = at.filter(|_| b <= 256) else { crash(format_args!("its last words aren't its own")) };
            // SAFETY: RAM that this core can read.
            let words = unsafe { core::slice::from_raw_parts(at as *const u8, b) };
            crash(format_args!("{}", core::str::from_utf8(words).unwrap_or("?")))
        }
        SVC => crash(format_args!("asked the kernel for something that there isn't, {place}")),
        UNKNOWN | REGISTER => crash(format_args!("used an instruction that is only for the kernel, {place}")),
        NO_DATA if if at_clerk { mmu::is_clerk_guard(at) } else { mmu::is_guest_guard(at) } => crash(format_args!("out of stack, {place}")),
        NO_DATA if esr & WRITES != 0 && (BASE..BASE + ROOM).contains(&at) => crash(format_args!("wrote to {at:#x} (its program or constants), {place}")),
        NO_DATA if esr & WRITES != 0 => crash(format_args!("wrote to {at:#x} ({}), which isn't its own, {place}", mmu::name(at))),
        NO_DATA => crash(format_args!("read from {at:#x} ({}), which isn't its own, {place}", mmu::name(at))),
        NO_CODE | ODD_CODE => crash(format_args!("jumped to {at:#x} ({}), which isn't code, {place}", mmu::name(at))),
        _ => crash(format_args!("{place}")),
    }
}

/// Core 0 has interrupted this one.
pub fn stopped() -> ! {
    set_aside(STOPPED)
}

/// Waits for what core 0 wants of this core, and never goes on with what it did.
fn set_aside(state: usize) -> ! {
    // Being stopped, too, would lose the order to begin anew.
    gic::mask();
    let core = current();
    STATE[core].store(state, Ordering::Release);
    loop {
        match WORK[core].load(Ordering::Acquire) {
            PARK => park(),
            AGAIN => {
                WORK[core].store(IDLE, Ordering::Release);
                // SAFETY: sets the stack back and goes to `second_main`.
                unsafe { second_again() }
            }
            _ => sleep(),
        }
    }
}

fn sleep() {
    // SAFETY: waits for an event.
    unsafe { asm!("wfe", options(nomem, nostack)) };
}

#[unsafe(no_mangle)]
extern "C" fn second_main() -> ! {
    let mine = &WORK[current()];
    gic::listen();
    STATE[current()].store(ON, Ordering::Release);
    loop {
        match mine.load(Ordering::Acquire) {
            IDLE => sleep(),
            PARK => park(),
            work => {
                // SAFETY: `give` stored a `fn()`.
                let call: fn() = unsafe { core::mem::transmute(work) };
                call();
                // `stop` may have asked meanwhile.
                let _ = mine.compare_exchange(work, IDLE, Ordering::Release, Ordering::Relaxed);
                rest::wake();
            }
        }
    }
}

fn park() -> ! {
    let core = current();
    // Nothing may take it out of there.
    gic::mask();
    // SAFETY: `stop` has put the loop there; nothing of this kernel is used from here on.
    unsafe { asm!("br {}", in(reg) PARKING, in("x0") parked(core), in("x1") slot(core), options(noreturn)) }
}

/// So long a guest has for its picture before another kernel takes the place of this one.
const LEAVE_US: u64 = 20_000;

/// Before another kernel takes this one's place: the others wait outside of it, as after power on.
pub fn stop() {
    let running = (1..CORES).filter(|core| STATE[*core].load(Ordering::Relaxed) != OFF);
    let (from, to) = (addr_of!(parking_start), addr_of!(parking_end));
    // SAFETY: free RAM, see PARKING.
    unsafe {
        core::ptr::copy_nonoverlapping(from, PARKING as *mut u8, to as usize - from as usize);
        running.clone().for_each(|core| write_volatile(parked(core) as *mut u64, 0));
    }
    mmu::clean_invalidate(PARKING, 4096);
    // SAFETY: drops old code from the instruction caches of all cores.
    unsafe { asm!("ic ialluis", "dsb sy", "isb", options(nostack)) };
    // Core 1 first: it may still need the others.
    for core in running {
        set_slot(core, 0);
        let tool = core == CLERK && is_tool_on();
        WORK[core].store(PARK, Ordering::Release);
        wake();
        let is_gone = || {
            mmu::clean_invalidate(parked(core), 8);
            // SAFETY: as above.
            unsafe { read_volatile(parked(core) as *const u64) == HERE }
        };
        // A guest may hang, and has nothing to finish.
        let guest = (GUEST.load(Ordering::Relaxed) || core == CLERK && (clerk_works() || tool)) && CAN_STOP.load(Ordering::Relaxed);
        let mut gone = wait(if guest { LEAVE_US } else { ANSWERS_US }, is_gone);
        if !gone {
            gic::stop(core);
            gone = wait(ANSWERS_US, is_gone);
        }
        assert!(gone, "core {core} doesn't stop");
    }
}
