//! Page flips and the vertical sync.
//!
//! The firmware sets the mode up, at the start from config.txt and later on request; then the pixel valve of the HDMI port tells the time, and the address of the picture
//! is changed directly in the display list of the compositor (HVS). It reads the address when the front porch begins,
//! right after the last visible line, so a page presented before that is on the screen in the next frame. QEMU has
//! neither: there a timer stands in, and the firmware flips.
//!
//! Another mode takes a tenth of a second (`luneo-beam-signal`), and nobody waits for it: `mode` and the size of the pages are the new ones at once,
//! but there is no free page until it is there, nor anything over the picture. A timer counts the vsyncs meanwhile, for a game that goes on.

use crate::fb::{COLUMNS, Framebuffer, PAGES};
use crate::{PERIPHERALS, clock, hdmi, mailbox, mmu, println, scart, time, uart};
use alloc::vec;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use core::task::Poll;
use core::ptr::{read_volatile, write_volatile};
use luneo_beam_menu::{Cover, Settings, mix};
use luneo_beam_proto::{Mode, Place, Signal};
use luneo_beam_signal::output::{Chosen, Output};
use luneo_beam_signal::{Chip, End, Switch};

const HVS: usize = PERIPHERALS + 0x40_0000;
const LISTS: usize = HVS + 0x20;
/// The one that each channel is at: another takes over with the next picture or field.
const LISTS_NOW: usize = HVS + 0x30;
const CHANNELS: usize = HVS + 0x40;
const LIST_MEMORY: usize = HVS + 0x4000;
/// Of a plane without scaling in a display list.
const POINTER_WORD: usize = 5;
/// RAM as the GPU sees it, past its caches.
const BUS: u32 = 0xC000_0000;
/// Words of a plane without scaling, and what follows the last one.
const PLANE: usize = 8;
const END: u32 = 0x8000_0000;
/// Two pages over the picture and one that stays transparent, in RAM that nothing else uses, each large enough for 720p.
const OVERLAY: usize = 0x1200_0000;
const OVERLAY_PAGE: usize = 4 << 20;
const TRANSPARENT: usize = OVERLAY + 2 * OVERLAY_PAGE;
/// What is behind a picture that was pulled down.
const STILL: usize = OVERLAY + 3 * OVERLAY_PAGE;
/// The mouse pointer there: behind the still, which is never larger than a picture over SCART.
const POINTER: usize = STILL + (2 << 20);
const POINTER_MOST: usize = 64 * 64;
/// Lists of our own signal take turns: only the pointers in one that is on the screen may change.
const OWN_LISTS: [u32; 3] = [scart::LIST_AT, scart::LIST_AT + 0x40, scart::LIST_AT + 0x80];

/// Registers of a pixel valve: back porch and sync, front porch and visible part; pixels in pairs.
const HORIZONTAL: usize = 0x0C;
const VERTICAL: usize = 0x14;
const INTERRUPT_ENABLE: usize = 0x24;
const INTERRUPT_STATUS: usize = 0x28;
const FRONT_PORCH: u32 = 1 << 7;

/// How far the prediction may be off.
const SLACK_NS: u64 = 200_000;
/// Clearing a page goes on for this long in one turn.
const CLEAR_US: u64 = 500;
/// How long the new timing may take to appear in the pixel valve.
const SWITCH_US: u64 = 500_000;

fn read(address: usize) -> u32 {
    // SAFETY: only called with registers of the pixel valves and the HVS.
    unsafe { read_volatile(address as *const u32) }
}

fn write(address: usize, value: u32) {
    // SAFETY: as in read.
    unsafe { write_volatile(address as *mut u32, value) }
}

/// The picture stopped and the next one begins.
#[derive(Clone, Copy)]
pub struct Vsync {
    pub seq: u32,
    pub time_us: u64,
    pub period_ns: u32,
    /// The page the screen shows from now on.
    pub page: usize,
    /// Interlaced modes: the odd lines are next.
    pub lower_field: bool,
}

/// What isn't in the pages: how far the picture was pulled down, and the left upper corner of a pointer above all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pulled {
    pub lines: usize,
    pub pointer: Option<(i32, i32)>,
}

/// A part of the pointer that is on the screen: where, how large, and what of it is cut off.
struct Cut {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    left: usize,
    top: usize,
}

struct Hardware {
    pixel_valve: usize,
    /// Address of the word with the picture's address.
    pointer: usize,
    channel: usize,
    /// The list has the plane over the picture.
    has_overlay: bool,
    /// The list has the plane of the picture.
    has_picture: bool,
}

pub struct Display {
    pub fb: Framebuffer,
    mode: Mode,
    /// The one there is until the next start; `None`: both.
    output: Option<Chosen>,
    hardware: Option<Hardware>,
    seq: u32,
    reported: u32,
    time_ns: u64,
    period_ns: u64,
    shown: usize,
    presented: usize,
    /// Counts all that changes what is to be seen, and that of what is seen since the last vsync.
    change: u32,
    shown_change: u32,
    /// Counts the signals. Pages of the one before are gone.
    signals: u32,
    /// Somebody has drawn a page: no longer the pattern of the start.
    drawn: bool,
    /// Per page: free again from this vsync on.
    free_from: [u32; PAGES],
    /// How each mode is moved and stretched.
    places: Settings,
    /// What the TV set gets.
    signal: Option<Signal>,
    /// The one from the settings didn't work.
    refused: bool,
    /// The page over the picture.
    overlay: Option<usize>,
    /// The other one is free from this vsync on.
    overlay_from: u32,
    pulled: Pulled,
    shown_pulled: Pulled,
    /// Counts the stills that were begun.
    stills: u32,
    /// Width and height of the pointer.
    pointer: (usize, usize),
    /// The change under way.
    switch: Switch,
    /// Since when, and the mode before it, which comes back if the firmware doesn't do the new one.
    begun: u64,
    before: Mode,
    /// It is on its way back.
    returns: bool,
    /// The last changes have ended badly, and nobody has asked for it yet.
    failed: bool,
    was_refused: bool,
    /// For the change: lines of the first page that are black, whether the memory is new, the pixel valve in use, and where our page is.
    cleared: usize,
    raw: bool,
    valve: usize,
    found: Option<Hardware>,
    adapter: Option<bool>,
    /// Size of the memory that the firmware was asked for, and its answer.
    asked: (u32, u32),
    answer: Option<Result<&'static [u32; mailbox::WORDS], mailbox::Error>>,
    /// The last mode came with its own vsyncs.
    is_real: bool,
}

impl Display {
    pub fn new(fb: Framebuffer, mode: Mode) -> Self {
        let mut display = Self {
            fb,
            mode,
            output: None,
            hardware: None,
            // Not from 0: the clock goes on when a kernel starts from RAM, and a sender would take a count behind that of
            // the kernel before for old reports. Faster than any mode, so always ahead.
            seq: (time::micros() / 15_000) as u32,
            reported: 0,
            time_ns: 0,
            period_ns: 0,
            shown: 0,
            presented: 0,
            change: 0,
            shown_change: 0,
            signals: 0,
            drawn: false,
            free_from: [0; PAGES],
            places: Settings::default(),
            signal: None,
            refused: false,
            overlay: None,
            overlay_from: 0,
            pulled: Pulled::default(),
            shown_pulled: Pulled::default(),
            stills: 0,
            pointer: (0, 0),
            switch: Switch::default(),
            begun: time::micros(),
            before: mode,
            returns: false,
            failed: false,
            was_refused: false,
            cleared: 0,
            raw: false,
            valve: 0,
            found: None,
            adapter: None,
            asked: (0, 0),
            answer: None,
            is_real: false,
        };
        // SAFETY: a page of ours; nothing else refers to it. It stays like this.
        unsafe { core::ptr::write_bytes(TRANSPARENT as *mut u8, 0, OVERLAY_PAGE) };
        mmu::clean(TRANSPARENT, OVERLAY_PAGE);
        display.reported = display.seq;
        display.free_from = [display.seq; PAGES];
        display.overlay_from = display.seq;
        display.signal = display.signal(mode);
        display.period_ns = display.signal.map_or(mode.period_ns(), |s| s.period_ns());
        display.switch.follow(mode, time::micros());
        display.finish();
        display
    }

    /// The signal is there and shows page 0.
    fn attach(&mut self, hardware: Option<Hardware>, at: u64) {
        println!("vsync from {}, after {} ms", if hardware.is_some() { "the pixel valve" } else { "a timer" }, (time::micros() - self.begun) / 1000);
        self.is_real = hardware.is_some();
        self.hardware = hardware;
        if let (Mode::Scart(standard), true) = (self.mode, self.refused) {
            self.signal = Some(standard.plain());
        } else if let (Some(signal), true) = (&self.signal, self.is_real) {
            // Somebody may have moved it meanwhile.
            scart::place(signal);
        }
        // Exact: the display's clock and the CPU's timer come from the same crystal.
        self.period_ns = self.signal.map_or(self.mode.period_ns(), |s| s.period_ns());
        // The count goes on, so that the sender sees no jump back, and begins a new picture.
        self.seq = self.seq.wrapping_add(1);
        (self.reported, self.time_ns) = (self.seq, at * 1000);
        (self.free_from, self.overlay_from) = ([self.seq; PAGES], self.seq);
        self.nothing_shown();
        self.fb.come_back();
    }

    fn nothing_shown(&mut self) {
        (self.shown, self.presented, self.overlay) = (0, 0, None);
        (self.pulled, self.shown_pulled) = Default::default();
        (self.change, self.signals) = (self.change.wrapping_add(1), self.signals.wrapping_add(1));
        self.shown_change = self.change;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Not QEMU. While the mode changes that of before counts.
    pub fn has_hardware(&self) -> bool {
        self.is_real
    }

    /// Another mode is on its way.
    pub fn is_changing(&self) -> bool {
        self.switch.is_busy()
    }

    /// Once: the firmware didn't do the last mode, and the one before comes back.
    pub fn take_failed(&mut self) -> bool {
        core::mem::take(&mut self.failed)
    }

    /// Once: the TV set got the standard's signal instead of the one from the settings.
    pub fn take_refused(&mut self) -> bool {
        core::mem::take(&mut self.was_refused)
    }

    /// Vsyncs so far.
    pub fn count(&self) -> u32 {
        self.seq
    }

    /// Microseconds since the last vsync that was seen.
    pub fn since_vsync(&self) -> u64 {
        time::micros().saturating_sub(self.time_ns / 1000)
    }

    /// Of a picture, interlaced of a field.
    pub fn period_ns(&self) -> u64 {
        self.period_ns
    }

    pub fn line_ns(&self) -> u64 {
        let t = self.mode.timing();
        self.signal.map_or(t.h[3] as u64 * 1_000_000 / t.clock_khz as u64, |s| s.line_ns())
    }

    /// Where the picture of this mode is, as set in the menu.
    pub fn place(&self) -> Place {
        self.places.place(self.mode)
    }

    /// A preset's, or that of the system whose games have this mode.
    pub fn mode_name(&self) -> Option<&'static str> {
        self.places.name(self.mode)
    }

    /// Moves the picture to where the settings have it. False: that needs another signal, so set the mode again.
    pub fn set_places(&mut self, places: Settings) -> bool {
        self.places = places;
        self.follow()
    }

    fn follow(&mut self) -> bool {
        let signal = self.signal(self.mode);
        if let (Some(new), Some(old)) = (signal, self.signal) {
            if !new.same_raster(&old) {
                return false;
            }
            if self.hardware.is_some() {
                scart::place(&new);
            }
        }
        self.signal = signal;
        true
    }

    /// The signal of a mode over SCART, with the picture in its place.
    fn signal(&self, mode: Mode) -> Option<Signal> {
        mode.placed(self.places.place(mode))
    }

    /// The page over the picture; `None` after every change of the mode, too.
    pub fn overlay(&self) -> Option<usize> {
        self.overlay
    }

    /// Whether the other page is off the screen.
    pub fn overlay_is_shown(&self) -> bool {
        !self.is_changing() && self.seq.wrapping_sub(self.overlay_from) as i32 >= 0
    }

    /// Address of a page over the picture and bytes from line to line, for the graphics chip.
    pub fn overlay_page(&self, page: usize) -> (usize, usize) {
        assert!(page < 2 && self.fb.width * self.fb.height * 4 <= OVERLAY_PAGE);
        (OVERLAY + page * OVERLAY_PAGE, self.fb.width * 4)
    }

    /// Nothing of a page is in the CPU's caches any more: before and after the graphics chip draws it.
    pub fn clean_overlay(&self, page: usize) {
        let (address, pitch) = self.overlay_page(page);
        mmu::clean_invalidate(address, pitch * self.fb.height);
    }

    pub fn overlay_line(&mut self, page: usize, y: usize) -> &mut [u32] {
        let width = self.fb.width;
        assert!(page < 2 && y < self.fb.height && width * self.fb.height * 4 <= OVERLAY_PAGE);
        // SAFETY: inside the page, which only this type hands out, one line at a time.
        unsafe { core::slice::from_raw_parts_mut((OVERLAY + page * OVERLAY_PAGE + y * width * 4) as *mut u32, width) }
    }

    /// Puts a page over the picture from the next vsync on, or none.
    pub fn show_overlay(&mut self, page: Option<usize>) {
        if self.is_changing() {
            return;
        }
        if let Some(page) = page {
            mmu::clean(OVERLAY + page * OVERLAY_PAGE, self.fb.width * self.fb.height * 4);
        }
        self.tick();
        self.overlay = page;
        if self.pulled != Pulled::default() && self.hardware.as_ref().is_some_and(|h| !h.has_overlay) {
            // Another list has it from the beginning.
            if page.is_some() {
                self.hardware.iter_mut().for_each(|h| h.has_overlay = true);
                self.arrange();
            }
        } else if let Some(h) = &mut self.hardware {
            h.show_overlay(page.map(|p| OVERLAY + p * OVERLAY_PAGE), &self.fb);
        }
        self.tick();
        self.change = self.change.wrapping_add(1);
        self.overlay_from = self.seq.wrapping_add(1);
    }

    /// Whether the picture can be pulled down: only over SCART, where the compositor's lists are our own.
    pub fn can_pull(&self) -> bool {
        self.mode.is_scart() && self.fb.width * self.fb.height * 4 <= POINTER - STILL
    }

    /// Moves the picture and what lies over it down, from the next vsync on; behind it the still comes out. At the full height only that is seen.
    /// Not while the mode changes, and with the new one nothing is pulled.
    pub fn pull(&mut self, pulled: Pulled) {
        // An interlaced picture goes down by even lines, or its fields change places. The same is true for the pointer.
        let even = !(self.mode.timing().interlaced as usize);
        let pulled = Pulled { lines: pulled.lines.min(self.fb.height) & even, pointer: pulled.pointer.map(|(x, y)| (x, y & even as i32)) };
        if !self.can_pull() || self.is_changing() || pulled == self.pulled {
            return;
        }
        self.pulled = pulled;
        self.arrange();
        self.tick();
        self.change = self.change.wrapping_add(1);
    }

    pub fn pulled(&self) -> Pulled {
        self.pulled
    }

    /// The same for what is on the screen since the last vsync, and the number of the still that belongs to it.
    pub fn shown_pulled(&self) -> (Pulled, u32) {
        (self.shown_pulled, self.stills)
    }

    /// The still is drawn anew.
    pub fn begin_still(&mut self) {
        self.stills = self.stills.wrapping_add(1);
    }

    /// A line of the still behind the picture. What is drawn there is seen after `show_still`.
    pub fn still_line(&mut self, y: usize) -> &mut [u32] {
        let width = self.fb.width;
        assert!(y < self.fb.height && width * self.fb.height * 4 <= POINTER - STILL);
        // SAFETY: inside the page, which only this function hands out, one line at a time.
        unsafe { core::slice::from_raw_parts_mut((STILL + y * width * 4) as *mut u32, width) }
    }

    pub fn show_still(&self) {
        mmu::clean(STILL, self.fb.width * self.fb.height * 4);
    }

    /// How the pointer of `pull` looks, 0xAARRGGBB.
    pub fn set_pointer(&mut self, width: usize, pixels: &[u32]) {
        assert!(width > 0 && pixels.len() <= POINTER_MOST);
        // SAFETY: RAM of ours, read only by the compositor and `pointer_line`.
        unsafe { core::ptr::copy_nonoverlapping(pixels.as_ptr(), POINTER as *mut u32, pixels.len()) };
        mmu::clean(POINTER, pixels.len() * 4);
        self.pointer = (width, pixels.len() / width);
    }

    /// What of a pointer is on the screen.
    fn cut(&self, at: Option<(i32, i32)>) -> Option<Cut> {
        let ((x, y), (width, height)) = (at?, self.pointer);
        let cut = |at: i32, len: usize, most: usize| {
            let (from, to) = (at.max(0) as usize, (at.max(-(len as i32)) + len as i32) as usize);
            (from, to.min(most).checked_sub(from).filter(|l| *l > 0), from as i32 - at)
        };
        let ((x, w, left), (y, h, top)) = (cut(x, width, self.fb.width), cut(y, height, self.fb.height));
        Some(Cut { x, y, width: w?, height: h?, left: left as usize, top: top as usize })
    }

    /// The compositor gets a new list.
    fn arrange(&mut self) {
        let cut = self.cut(self.pulled.pointer);
        let overlay = self.overlay.map(|p| OVERLAY + p * OVERLAY_PAGE);
        let (pointer, lines) = (self.pointer.0, self.pulled.lines);
        if let Some(hardware) = &mut self.hardware {
            hardware.arrange(&self.fb, self.presented, overlay, lines, cut, pointer);
        }
    }

    /// Line `y` of the screen: the still, a page with the one over it, and the pointer. `cover`: a sign in the page over it that is left out.
    pub fn seen_line(&mut self, y: usize, page: usize, over: Option<usize>, cover: Option<&Cover>, pulled: Pulled, out: &mut [u32]) {
        match y.checked_sub(pulled.lines) {
            None => out.copy_from_slice(self.still_line(y)),
            Some(y) => {
                out.copy_from_slice(self.fb.seen(page, y));
                if let Some(over) = over {
                    let line = self.overlay_line(over, y);
                    let (across, under) = cover.and_then(|c| Some((c.across.clone(), c.line(y)?))).unwrap_or((0..0, &[]));
                    for (at, from) in [(0..across.start, &line[..across.start]), (across.clone(), under), (across.end..line.len(), &line[across.end..])] {
                        out[at].iter_mut().zip(from).for_each(|(p, o)| *p = mix(*o, *p));
                    }
                }
            }
        }
        if let Some(cut) = self.cut(pulled.pointer).filter(|c| (c.y..c.y + c.height).contains(&y)) {
            let from = POINTER + ((cut.top + y - cut.y) * self.pointer.0 + cut.left) * 4;
            // SAFETY: `cut` is within what `set_pointer` wrote.
            let line = unsafe { core::slice::from_raw_parts(from as *const u32, cut.width) };
            out[cut.x..].iter_mut().zip(line).for_each(|(p, o)| *p = mix(*o, *p));
        }
    }

    pub fn set_output(&mut self, output: Option<Chosen>) {
        self.output = output;
    }

    pub fn output(&self) -> Option<Chosen> {
        self.output
    }

    pub fn has(&self, output: Output) -> bool {
        self.output.is_none_or(|o| o.output == output)
    }

    /// If the mode only differs in the place of the picture: moves it and goes on.
    pub fn move_picture(&mut self, mode: Mode) -> bool {
        let (Mode::Scart(old), Mode::Scart(new)) = (self.mode, mode) else { return false };
        if !old.same_raster(&new) {
            return false;
        }
        let before = core::mem::replace(&mut self.mode, mode);
        if !self.follow() {
            self.mode = before;
            return false;
        }
        true
    }

    /// Changes the mode, also in the middle of another change. `poll` does it.
    pub fn set_mode(&mut self, mode: Mode) {
        if !self.is_changing() {
            (self.begun, self.before) = (time::micros(), self.mode);
        }
        self.returns = false;
        self.begin(mode);
    }

    fn begin(&mut self, mode: Mode) {
        (self.mode, self.hardware, self.refused) = (mode, None, false);
        self.signal = self.signal(mode);
        self.period_ns = self.signal.map_or(mode.period_ns(), |s| s.period_ns());
        self.fb.go_away(mode.width(), mode.height());
        self.nothing_shown();
        self.switch.set(mode, self.signal);
    }

    /// Call in every turn of the main loop: the next step of a change.
    pub fn poll(&mut self) {
        if self.is_changing() && self.step() {
            println!("mode {} after {} ms", self.mode, (time::micros() - self.begun) / 1000);
        }
    }

    /// True: the mode is there.
    fn step(&mut self) -> bool {
        let mut switch = core::mem::take(&mut self.switch);
        let end = switch.poll(self);
        self.switch = switch;
        let Poll::Ready(end) = end else { return false };
        let scart = self.mode.is_scart();
        match end {
            End::Shown { at } | End::Refused { at } => {
                self.refused = matches!(end, End::Refused { .. });
                self.was_refused |= self.refused;
                let hardware = if scart { Some(Hardware { pixel_valve: scart::PIXEL_VALVE, pointer: scart::pointer(POINTER_WORD), channel: 0, has_overlay: false, has_picture: true }) } else { self.found.take() };
                self.attach(hardware, at);
            }
            End::Blind => {
                if port().is_some() {
                    println!("no vsync, or not our picture");
                    log_lists(&self.fb);
                }
                self.attach(None, time::micros());
            }
            End::Failed if !self.returns => {
                println!("mode {} failed after {} ms", self.mode, (time::micros() - self.begun) / 1000);
                (self.failed, self.returns) = (true, true);
                self.begin(self.before);
                return false;
            }
            End::Failed => self.attach(None, time::micros()),
        }
        true
    }

    /// At the start of the kernel, when there is nothing else to do: waits for the change. False: the mode before is back.
    pub fn finish(&mut self) -> bool {
        while self.is_changing() {
            self.step();
        }
        !self.take_failed()
    }

    /// Call often: returns the latest vsync if it is a new one.
    pub fn vsync(&mut self) -> Option<Vsync> {
        self.tick();
        if self.is_changing() {
            // Nobody sees anything.
            self.reported = self.seq;
        }
        if self.seq == self.reported {
            return None;
        }
        self.reported = self.seq;
        Some(Vsync {
            seq: self.seq,
            time_us: self.time_ns / 1000,
            period_ns: self.period_ns as u32,
            page: self.shown,
            lower_field: self.is_real && self.mode.timing().interlaced && scart::lower_field(),
        })
    }

    fn tick(&mut self) {
        let now = time::micros() * 1000;
        match &self.hardware {
            Some(h) => {
                if read(h.pixel_valve + INTERRUPT_STATUS) & FRONT_PORCH == 0 {
                    return;
                }
                write(h.pixel_valve + INTERRUPT_STATUS, FRONT_PORCH);
            }
            None if now < self.time_ns + self.period_ns => return,
            None => {}
        }
        // Several may have passed unseen. A call can only be late, never early, and the period is well known, so the
        // earlier of time and prediction is right. The extra microsecond makes up for the period's small error.
        let passed = ((now - self.time_ns + SLACK_NS) / self.period_ns).max(1);
        self.seq = self.seq.wrapping_add(passed as u32);
        self.time_ns = now.min(self.time_ns + passed * self.period_ns + 1000);
        (self.shown, self.shown_pulled) = (self.presented, self.pulled);
        self.shown_change = self.change;
    }

    /// A page that is neither on the screen nor about to be.
    pub fn free_page(&self) -> Option<usize> {
        if self.is_changing() {
            return None;
        }
        // QEMU takes an offset to the right for bytes: only the left pages there.
        let step = if self.hardware.is_some() { 1 } else { COLUMNS };
        (0..PAGES).step_by(step).find(|&p| p != self.presented && self.seq.wrapping_sub(self.free_from[p]) as i32 >= 0)
    }

    pub fn presented(&self) -> usize {
        self.presented
    }

    /// The page on the screen since the last vsync.
    pub fn shown(&self) -> usize {
        self.shown
    }

    /// Another number whenever the vsync brought something else to the screen, and another one for every start of a signal. `None`: there is
    /// only the pattern of the start.
    pub fn changes(&self) -> Option<(u32, u32)> {
        self.drawn.then_some((self.shown_change, self.signals))
    }

    /// See `changes`.
    pub fn signals(&self) -> u32 {
        self.signals
    }

    /// Whether a page that was on the screen is still as it was, and the one over it. What `free_page` gives away isn't.
    pub fn stands(&self, page: usize, overlay: Option<usize>) -> bool {
        let is_mine = page == self.presented || page == self.shown || (self.seq.wrapping_sub(self.free_from[page]) as i32) < 0;
        !self.is_changing() && is_mine && (overlay.is_none() || overlay == self.overlay || !self.overlay_is_shown())
    }

    /// Without the compositor what lies over the picture is drawn into it, and moved with it. A standing picture doesn't get it; that is
    /// enough for QEMU.
    fn blend(&mut self, page: usize) {
        if self.overlay.is_none() && self.pulled == Pulled::default() {
            return;
        }
        let mut line = vec![0; self.fb.width];
        // From below: what is above it is still as it was.
        for y in (0..self.fb.height).rev() {
            self.seen_line(y, page, self.overlay, None, self.pulled, &mut line);
            self.fb.line(page, y).copy_from_slice(&line);
        }
        self.fb.show_lines(page, 0, self.fb.height);
    }

    /// Shows the page from the next vsync on.
    pub fn present(&mut self, page: usize) {
        if page == self.presented || self.is_changing() {
            return;
        }
        self.tick();
        match &self.hardware {
            // Without the plane the next list has it.
            Some(h) if !h.has_picture => (),
            Some(h) => write(h.pointer, self.fb.page_address(page) as u32 | BUS),
            None => {
                self.blend(page);
                self.fb.pan(page);
            }
        }
        // If a vsync came just now, the change may have missed it: count it for the old page, which then stays for one
        // more.
        self.tick();
        self.free_from[self.presented] = self.seq.wrapping_add(1);
        self.presented = page;
        self.change = self.change.wrapping_add(1);
        self.drawn = true;
    }
}

/// Firmware id and pixel valve of the active HDMI port; `None` in QEMU. The firmware is asked once: it stays the same.
pub fn port() -> Option<(u32, usize)> {
    static ID: AtomicU32 = AtomicU32::new(0);
    if ID.load(Relaxed) == 0 {
        // QEMU says 0, and is asked again.
        ID.store(mailbox::property(mailbox::DISPLAY_ID, [0]).map_or(0, |[id]| id), Relaxed);
    }
    match ID.load(Relaxed) {
        2 => Some((2, PERIPHERALS + 0x20_A000)),
        7 => Some((7, PERIPHERALS + 0x21_6000)),
        _ => None,
    }
}

/// What the compositor shows instead of our picture.
fn log_lists(fb: &Framebuffer) {
    for c in 0..3 {
        let list = read(LISTS + c * 4) as usize & 0xFFF;
        let words: [u32; 9] = core::array::from_fn(|i| read(LIST_MEMORY + (list + i) * 4));
        println!("channel {c}: control {:#x}, list {list:#x} {words:x?}, not {:#x}", read(CHANNELS + c * 16), fb.page_address(0) as u32 | BUS);
    }
}

impl Chip for Display {
    fn now(&self) -> u64 {
        time::micros()
    }

    fn has_scart(&self) -> bool {
        scart::present()
    }

    fn ask_timing(&mut self, mode: Mode, anew: bool) -> bool {
        let Some((id, valve)) = port() else { return false };
        if !anew && has_timing(valve, mode) {
            return false;
        }
        self.answer = None;
        hdmi::stop();
        mailbox::send(mailbox::message(mailbox::SET_TIMING, timing(id, mode)));
        true
    }

    fn has_timing(&self, mode: Mode) -> bool {
        port().is_none_or(|(_, valve)| has_timing(valve, mode))
    }

    fn flush(&mut self) -> bool {
        self.fb.flush_part()
    }

    fn ask_buffer(&mut self, width: usize, height: usize) {
        (self.asked, self.answer) = ((width as u32, height as u32), None);
        mailbox::send(Framebuffer::request(width as u32, height as u32));
    }

    fn is_answered(&mut self) -> bool {
        if self.answer.is_none() {
            self.answer = mailbox::answer();
        }
        // To a timing it says nothing, so there is nothing to be kept.
        self.answer.is_some()
    }

    fn take_buffer(&mut self) -> bool {
        let (width, height) = self.asked;
        let fb = match self.answer.take() {
            Some(Ok(answer)) => Framebuffer::from_answer(answer, width, height),
            Some(Err(e)) => Err(e),
            None => Err(mailbox::Error::NoAnswer),
        };
        let Ok(fb) = fb else { return false };
        self.fb = fb;
        self.fb.go_away(self.mode.width(), self.mode.height());
        self.raw = true;
        true
    }

    /// Scaled to the HDMI mode, so the address is not where it is otherwise.
    fn shows_buffer(&self) -> bool {
        let want = self.fb.page_address(0) as u32 | BUS;
        let list = LIST_MEMORY + (read(LISTS) as usize & 0xFFF) * 4;
        (POINTER_WORD..POINTER_WORD + 4).any(|i| read(list + i * 4) == want)
    }

    fn clear(&mut self) -> bool {
        if self.raw {
            self.raw = !self.fb.flush_part();
            return false;
        }
        let end = time::micros() + CLEAR_US;
        while self.cleared < self.fb.height && time::micros() < end {
            for y in self.cleared..(self.cleared + 8).min(self.fb.height) {
                self.fb.clear_line(0, y);
            }
            self.cleared = (self.cleared + 8).min(self.fb.height);
        }
        self.cleared == self.fb.height
    }

    fn clear_anew(&mut self) {
        self.cleared = 0;
    }

    fn dark(&mut self) {
        hdmi::stop();
        self.adapter = None;
        if let Some((_, valve)) = port() {
            scart::dark(valve);
        }
    }

    fn take_over(&mut self) {
        if let Some((_, valve)) = port() {
            scart::take_over(valve);
        }
        self.adapter = Some(scart::cable());
    }

    fn clock_stands(&self) -> bool {
        clock::stands(clock::DPI)
    }

    fn run(&mut self, signal: &Signal) -> bool {
        let runs = scart::run(&self.fb, signal);
        self.watch(scart::PIXEL_VALVE);
        if !runs {
            println!("no clock for {signal:?}");
        }
        write(self.valve + INTERRUPT_STATUS, FRONT_PORCH);
        runs
    }

    fn field(&mut self) -> bool {
        let seen = read(self.valve + INTERRUPT_STATUS) & FRONT_PORCH != 0;
        if seen {
            write(self.valve + INTERRUPT_STATUS, FRONT_PORCH);
        }
        seen
    }

    fn halt(&mut self) {
        println!("not this signal: {:?}", self.signal);
        scart::halt();
    }

    fn pins(&mut self, now: bool) -> bool {
        let adapter = self.adapter == Some(true);
        let good = now || adapter || uart::is_quiet();
        if good {
            scart::pins(adapter);
        }
        good
    }

    fn give_back(&mut self) {
        scart::give_back();
    }

    fn finds_page(&mut self) -> Option<bool> {
        let (_, valve) = port().filter(|_| !self.mode.is_scart())?;
        self.watch(valve);
        self.found = Hardware::look(valve, self.fb.page_address(0) as u32 | BUS);
        Some(self.found.is_some())
    }
}

impl Display {
    /// The status only shows enabled interrupts. None reach the CPU: they are masked there.
    fn watch(&mut self, valve: usize) {
        self.valve = valve;
        write(valve + INTERRUPT_ENABLE, FRONT_PORCH);
    }
}

fn wanted(mode: Mode) -> [(usize, u32); 4] {
    let t = mode.timing();
    let [h, v] = [t.h, t.v].map(|t| t.map(u32::from));
    let pair = |high: u32, low: u32, unit: u32| ((high / unit) << 16) | (low / unit);
    let porches = |t: [u32; 4], unit| [pair(t[3] - t[2], t[2] - t[1], unit), pair(t[1] - t[0], t[0], unit)];
    let ([h0, h1], [v0, v1]) = (porches(h, 2), porches(v, 1));
    [(HORIZONTAL, h0), (HORIZONTAL + 4, h1), (VERTICAL, v0), (VERTICAL + 4, v1)]
}

fn has_timing(valve: usize, mode: Mode) -> bool {
    wanted(mode).iter().all(|&(register, value)| read(valve + register) == value)
}

/// What SET_TIMING wants.
fn timing(id: u32, mode: Mode) -> [u32; 9] {
    let t = mode.timing();
    let [h, v] = [t.h, t.v].map(|t| t.map(u32::from));
    const WIDE: u32 = 2 << 4;
    // What displays expect in these modes, and what the firmware does on its own.
    const LIMITED_RANGE: u32 = 1 << 8;
    let sync = if t.positive_sync { 0b11 } else { 0 };
    [
        id | (t.code as u32) << 16,
        t.clock_khz,
        h[0] | h[1] << 16,
        h[2] | h[3] << 16,
        v[0] << 16,
        v[1] | v[2] << 16,
        v[3],
        (1_000_000_000 / mode.period_ns()) as u32,
        sync | WIDE | LIMITED_RANGE,
    ]
}

/// Changes the signal to an HDMI mode and waits for it, before there is a `Display`; the framebuffer has to follow. False: it didn't change.
pub fn set_timing(mode: Mode) -> bool {
    let Some((id, valve)) = port() else { return true };
    // The kernel before may have left in the middle of a change.
    let dark = scart::stop() || !scart::runs(valve);
    if !dark && has_timing(valve, mode) {
        return true;
    }
    // The firmware answers when it is done, after more than a second, but not whether it did it: only the pixel valve tells.
    let _ = mailbox::property(mailbox::SET_TIMING, timing(id, mode));
    let deadline = time::micros() + SWITCH_US;
    while !has_timing(valve, mode) {
        if time::micros() > deadline {
            return false;
        }
    }
    true
}

impl Hardware {
    /// Where our picture is in a display list.
    fn look(pixel_valve: usize, want: u32) -> Option<Self> {
        (0..3).filter(|c| read(CHANNELS + c * 16) >> 31 == 1).find_map(|channel| {
            let list = read(LISTS + channel * 4) as usize & 0xFFF;
            let pointer = LIST_MEMORY + (list + POINTER_WORD) * 4;
            (read(pointer) == want).then_some(Self { pixel_valve, pointer, channel, has_overlay: false, has_picture: true })
        })
    }

    /// Shows other pixels in the plane over the picture; `None`: transparent ones.
    fn show_overlay(&mut self, address: Option<usize>, fb: &Framebuffer) {
        if self.has_picture && (self.has_overlay || address.is_some() && self.add_overlay(fb)) {
            // Only this word: the compositor keeps in others where it is in the picture, and reads this one for the next.
            write(self.pointer + PLANE * 4, address.unwrap_or(TRANSPARENT) as u32 | BUS);
        }
    }

    /// A new list of our own: the still down to `lines`, the picture below it with what lies over that, and the pointer. It takes over with the
    /// next vsync; moving a plane in the list that is on the screen would tear it.
    fn arrange(&mut self, fb: &Framebuffer, page: usize, overlay: Option<usize>, lines: usize, pointer: Option<Cut>, pointer_width: usize) {
        // At most two of the three.
        let taken = [LISTS_NOW, LISTS].map(|r| read(r + self.channel * 4) & 0xFFF);
        let Some(list) = OWN_LISTS.into_iter().find(|l| !taken.contains(l)) else { return };
        let (width, below) = (fb.width, fb.height - lines);
        // Format and size, position, alpha, source size, status, address, status, pitch: as in scart.rs.
        let plane = |(x, y): (usize, usize), (width, height): (usize, usize), alpha: u32, address: usize, pitch: usize| -> [u32; PLANE] {
            [scart::PLANE_FORMAT, (y as u32) << 16 | x as u32, alpha, (height as u32) << 16 | width as u32, 0, address as u32 | BUS, 0, pitch as u32]
        };
        const OPAQUE: u32 = 0x4000_FFF0;
        const MIXED: u32 = 0xFFF0;
        let planes = [
            (lines > 0).then(|| plane((0, 0), (width, lines), OPAQUE, STILL, width * 4)),
            (below > 0).then(|| plane((0, lines), (width, below), OPAQUE, fb.page_address(page), fb.pitch)),
            (below > 0 && self.has_overlay).then(|| plane((0, lines), (width, below), MIXED, overlay.unwrap_or(TRANSPARENT), width * 4)),
            pointer.map(|c| plane((c.x, c.y), (c.width, c.height), MIXED, POINTER + (c.top * pointer_width + c.left) * 4, pointer_width * 4)),
        ];
        let start = LIST_MEMORY + list as usize * 4;
        let words = planes.into_iter().flatten().flatten().chain([END]);
        words.enumerate().for_each(|(i, word)| write(start + i * 4, word));
        self.pointer = start + ((lines > 0) as usize * PLANE + POINTER_WORD) * 4;
        self.has_picture = below > 0;
        write(LISTS + self.channel * 4, list);
    }

    /// Adds a second plane to the display list, while there is only the picture's, as large as the picture and mixed by its own alpha. It stays until the
    /// next mode.
    fn add_overlay(&mut self, fb: &Framebuffer) -> bool {
        let mut list = self.pointer - POINTER_WORD * 4;
        let own = LIST_MEMORY + scart::LIST_AT as usize * 4;
        if list < own {
            // The firmware's list has no room behind it: a copy of our own takes over.
            if read(list) >> 24 & 0x3F != PLANE as u32 {
                return false;
            }
            for i in 0..PLANE {
                write(own + i * 4, read(list + i * 4));
            }
            write(own + PLANE * 4, END);
            write(LISTS + self.channel * 4, scart::LIST_AT);
            list = own;
            self.pointer = own + POINTER_WORD * 4;
        }
        let over = list + PLANE * 4;
        let size = (fb.height as u32) << 16 | fb.width as u32;
        // As in scart.rs, but with the alpha of each pixel.
        let words = [scart::PLANE_FORMAT, 0, 0xFFF0, size, 0, TRANSPARENT as u32 | BUS, 0, fb.width as u32 * 4];
        write(over + PLANE * 4, END);
        for (i, word) in words.into_iter().enumerate().skip(1) {
            write(over + i * 4, word);
        }
        // Last: until now the list ended here.
        write(over, words[0]);
        self.has_overlay = true;
        true
    }
}
