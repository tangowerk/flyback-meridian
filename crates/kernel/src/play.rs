//! A game that runs here: its files from the card, its machine on core 1, its picture and sound to the TV set.
//!
//! The display sets the pace. At every vsync core 1 gets what is held and computes the next picture, which is ready long
//! before the vsync after it. The machine travels between the cores in a box, so only one of them has it at a time.

use crate::v3d::{Gpu, Progress as Drawn};
use crate::{audio::Audio, card::Shelf, cores, display::Display, osd::Keys, picture::Picture, println, time};
use alloc::{boxed::Box, format, string::{String, ToString}, vec, vec::Vec};
use core::cell::UnsafeCell;
use luneo_beam_emu::{self as emu, Emulator, Input, Progress, Roms};
use luneo_beam_games::{GameId, Load, State};
use luneo_beam_gpu::{Look, plain};
use luneo_beam_proto::{Mode, SAMPLE_RATE, Sample, Scart, dither};
use luneo_beam_usb::Buttons;

/// Drawn per turn of the main loop: with the graphics chip's help or not, sound and network never wait for a whole picture.
const LINES: usize = 32;
/// Displays this near to the machine's own rate set its pace, in 1/1000; others show some pictures twice or not at all.
const NEAR: u64 = 20;
/// While a game loads core 1 computes as many pictures as fit in this time.
const FAST_US: u64 = 14_000;
/// A game larger than this isn't one.
const LARGEST: usize = 16 << 20;

/// The machine and all that core 1 needs for its work.
struct Bench {
    order: Order,
    machine: Option<Emulator>,
    input: Input,
    /// Samples per second for the pace of the display.
    rate: u32,
    // The answers
    error: Option<emu::Error>,
    sound: Vec<Sample>,
    picture: Vec<u32>,
    /// Pictures computed, and the time all of them took.
    count: u32,
    took: u64,
}

enum Order {
    Load { system: emu::System, name: String, data: Vec<u8>, roms: Roms },
    Picture,
}

impl Bench {
    fn work(&mut self) {
        let start = time::micros();
        (self.count, self.error) = (0, None);
        self.sound.clear();
        if let Order::Load { system, name, data, roms } = core::mem::replace(&mut self.order, Order::Picture) {
            match Emulator::load(system, &name, &data, &roms, 0, None) {
                Ok(machine) => self.machine = Some(machine),
                Err(e) => self.error = Some(e),
            }
            return;
        }
        let Some(machine) = &mut self.machine else { return };
        loop {
            let fast = *machine.progress() == Progress::Starting;
            machine.set_sound_rate(if fast { 0 } else { self.rate });
            machine.run_frame(&self.input, &mut self.sound);
            self.count += 1;
            if !fast || time::micros() > start + FAST_US {
                break;
            }
        }
        let video = machine.video();
        self.picture.resize(video.width * video.height, 0);
        for (y, line) in self.picture.chunks_exact_mut(video.width).enumerate() {
            machine.line(y, line);
        }
        self.took = time::micros() - start;
    }
}

/// Where the bench lies while core 1 works at it.
struct Shared(UnsafeCell<Option<Box<Bench>>>);
// SAFETY: core 0 touches it only while core 1 isn't busy, and core 1 only while it is.
unsafe impl Sync for Shared {}
static SHARED: Shared = Shared(UnsafeCell::new(None));

fn give(bench: Box<Bench>) {
    assert!(!cores::busy());
    // SAFETY: see Shared.
    unsafe { *SHARED.0.get() = Some(bench) };
    cores::run(|| {
        // SAFETY: see Shared.
        if let Some(bench) = unsafe { &mut *SHARED.0.get() } {
            bench.work();
        }
    });
}

/// `None`: core 1 still works.
fn take() -> Option<Box<Bench>> {
    if cores::busy() {
        return None;
    }
    // SAFETY: see Shared.
    unsafe { (*SHARED.0.get()).take() }
}

/// What the game is loaded from.
struct Files {
    system: emu::System,
    /// Only its ending says something.
    name: String,
    /// The ROMs with their names, then the game, whose name is empty.
    loads: Vec<(String, Load)>,
    data: Vec<u8>,
    roms: Roms,
}

enum Stage {
    Idle,
    Files(Box<Files>),
    /// Core 1 builds the machine.
    Building,
    Running,
    /// Core 1 may still have to finish its picture.
    Ending,
}

/// For the menu, and for whoever has the TV set after the game.
pub enum Event {
    Started,
    /// It didn't start, or its system says that it can't go on.
    Failed(String),
    Ended,
}

/// How the pictures come out.
struct Pace {
    /// The machine's period in ns.
    machine: u64,
    display: u64,
    /// Every vsync shows a new one.
    locked: bool,
    /// Time that has passed on the display and not in the machine.
    behind: u64,
    /// The next picture may be begun.
    due: bool,
    vsyncs: u32,
}

#[derive(Default)]
struct Stats {
    pictures: u32,
    took: u64,
    longest: u64,
    /// Vsyncs at which core 1 hadn't finished the picture before.
    late: u32,
}

enum Drawing {
    None,
    /// Page, next line, mode the page is for.
    Lines(usize, usize, Mode),
    /// By the graphics chip.
    Chip(usize, Mode),
}

pub struct Play {
    stage: Stage,
    /// To be started next.
    wanted: Option<GameId>,
    game: Option<GameId>,
    title: String,
    /// `None` while core 1 has it.
    bench: Option<Box<Bench>>,
    /// The last picture, not drawn yet if `fresh`.
    picture: Vec<u32>,
    size: (usize, usize),
    fresh: bool,
    drawing: Drawing,
    pace: Pace,
    /// The mode before the game.
    before: Option<Mode>,
    hands: Hands,
    failed: bool,
    began: u64,
    stats: Stats,
}

impl Play {
    pub fn new() -> Self {
        Self {
            stage: Stage::Idle, wanted: None, game: None, title: String::new(), bench: None, picture: Vec::new(), size: (0, 0), fresh: false, drawing: Drawing::None,
            pace: Pace { machine: 1, display: 1, locked: false, behind: 0, due: false, vsyncs: 0 }, before: None, hands: Hands::default(), failed: false, began: 0, stats: Stats::default(),
        }
    }

    /// The game in place of the one that runs, if there is one.
    pub fn start(&mut self, game: GameId) {
        self.wanted = Some(game);
        self.end();
    }

    pub fn reset(&mut self) {
        if let Some(game) = self.game {
            self.start(game);
        }
    }

    pub fn end(&mut self) {
        if !matches!(self.stage, Stage::Idle) {
            self.stage = Stage::Ending;
        }
    }

    pub fn swap_ports(&mut self) {
        self.hands.swapped ^= true;
    }

    pub fn swapped(&self) -> bool {
        self.hands.swapped
    }

    /// The name of the game that has the TV set.
    pub fn title(&self) -> Option<&str> {
        self.before.map(|_| self.title.as_str())
    }

    /// Call in every turn of the main loop. `paused`: somebody is in the menu.
    #[expect(clippy::too_many_arguments, reason = "all of them belong to the main loop")]
    pub fn poll(
        &mut self, paused: bool, tv: bool, look: Look, keys: &Keys, gpu: &mut Gpu, shelf: &mut Shelf, display: &mut Display, picture: &mut Picture, audio: &mut Audio,
    ) -> Option<Event> {
        if self.bench.is_none() {
            self.bench = take();
        }
        match &mut self.stage {
            Stage::Idle => {
                // The ROMs are known when the whole list is.
                if self.wanted.is_none() || shelf.library().state() == State::Reading {
                    return None;
                }
                let game = self.wanted.take()?;
                match self.open(game, shelf) {
                    Ok(files) => (self.stage, self.began) = (Stage::Files(files), time::micros()),
                    Err(why) => return self.fail(why, display, picture, audio),
                }
                None
            }
            Stage::Files(files) => match files.poll(shelf) {
                Ok(false) => None,
                Ok(true) => {
                    let Files { system, name, data, roms, .. } = core::mem::replace(&mut **files, Files::nothing());
                    let ms = (time::micros() - self.began) / 1000;
                    #[cfg(feature = "test-keys")]
                    println!("{} bytes from the card, sum {:08x}, after {ms} ms", data.len(), sum(&data));
                    #[cfg(not(feature = "test-keys"))]
                    println!("{} bytes from the card after {ms} ms", data.len());
                    give(Box::new(Bench {
                        order: Order::Load { system, name, data, roms }, machine: None, input: Input::default(), rate: SAMPLE_RATE, error: None, sound: Vec::new(),
                        picture: Vec::new(), count: 0, took: 0,
                    }));
                    self.stage = Stage::Building;
                    None
                }
                Err(why) => self.fail(why, display, picture, audio),
            },
            Stage::Building => {
                let bench = self.bench.as_mut()?;
                if let Some(e) = bench.error.take() {
                    self.bench = None;
                    return self.fail(e.to_string(), display, picture, audio);
                }
                let video = bench.machine.as_ref()?.video();
                self.size = (video.width, video.height);
                self.pace.machine = video.ticks as u64 * 1_000_000_000 / video.clock as u64;
                let mode = match tv {
                    true => Scart::fitting(video.width as u16, video.height as u16, (1_000_000_000_000 / self.pace.machine) as u32).map(Mode::Scart),
                    false => Some(Mode::Hdmi720p50),
                };
                self.before.get_or_insert(display.mode());
                picture.playing = true;
                audio.music(false);
                if let Some(mode) = mode.filter(|m| *m != display.mode())
                    && !picture.hold(mode, display, audio)
                {
                    println!("no {mode} for the game");
                }
                keys.forget_typed();
                self.hands = Hands { swapped: self.hands.swapped, ..Hands::default() };
                (self.fresh, self.drawing, self.failed, self.stats) = (false, Drawing::None, false, Stats::default());
                (self.pace.vsyncs, self.pace.due, self.pace.display) = (display.count(), true, 0);
                self.stage = Stage::Running;
                println!("game in {} of {}x{}, {} ms after its choice", display.mode(), video.width, video.height, (time::micros() - self.began) / 1000);
                Some(Event::Started)
            }
            Stage::Running => {
                let event = self.answers(audio);
                self.hands.read(keys, paused);
                self.pace.follow(display, &mut self.stats);
                if !paused
                    && self.pace.due
                    && let Some(mut bench) = self.bench.take()
                {
                    self.pace.due = false;
                    (bench.input, bench.rate) = (self.hands.input(), self.pace.rate());
                    give(bench);
                }
                self.draw(paused, look, gpu, display, picture);
                event
            }
            Stage::Ending => {
                if cores::busy() || matches!(self.drawing, Drawing::Chip(..)) && gpu.poll() == Drawn::Busy {
                    return None;
                }
                (self.bench, self.drawing, self.stage) = (None, Drawing::None, Stage::Idle);
                // The next one takes over the TV set.
                if self.wanted.is_some() { None } else { self.leave(display, picture, audio) }
            }
        }
    }

    fn fail(&mut self, why: String, display: &mut Display, picture: &mut Picture, audio: &mut Audio) -> Option<Event> {
        println!("game not started: {why}");
        self.stage = Stage::Idle;
        self.leave(display, picture, audio);
        Some(Event::Failed(why))
    }

    /// Gives the TV set back.
    fn leave(&mut self, display: &mut Display, picture: &mut Picture, audio: &mut Audio) -> Option<Event> {
        let before = self.before.take()?;
        picture.playing = false;
        picture.hold(before, display, audio);
        Some(Event::Ended)
    }

    fn open(&mut self, id: GameId, shelf: &Shelf) -> Result<Box<Files>, String> {
        let library = shelf.library();
        let game = library.game(id).ok_or("the list of games is a new one")?;
        let stored = library.disks(id).next().ok_or("no file")?.stored;
        self.game = Some(id);
        self.title = game.title.to_string();
        let name = format!("game.{}", game.kind.name());
        println!("play {:?} ({}, {} files, {} bytes)", game.title, game.system.name(), game.disks, library.disks(id).map(|d| d.stored.size).sum::<u32>());
        if !cores::works() {
            return Err("the second core doesn't work".to_string());
        }
        let system = emu::System::of_file(&name).ok_or("no emulator for it")?;
        let mut loads = Vec::new();
        for rom in system.roms().iter().filter(|r| r.needed_by(&name)) {
            let found = library.roms().find(|f| f.system == game.system && f.stored.size as usize == rom.size && rom.files.iter().any(|n| n.eq_ignore_ascii_case(f.name)));
            // The short name: the long ones are for those who have them already.
            let short = rom.files.iter().find(|n| n.ends_with(".rom")).or(rom.files.first()).unwrap_or(&"");
            let found = found.ok_or_else(|| format!("missing: roms/{}/{short}", game.system.folder()))?;
            loads.push((found.name.to_string(), Load::new(found.stored)));
        }
        loads.push((String::new(), Load::new(stored)));
        loads.reverse();
        if stored.size as usize > LARGEST {
            return Err("the file is too large".to_string());
        }
        Ok(Box::new(Files { system, name, loads, data: Vec::new(), roms: Roms::default() }))
    }

    /// What core 1 has done.
    fn answers(&mut self, audio: &mut Audio) -> Option<Event> {
        let bench = self.bench.as_mut()?;
        if bench.count == 0 {
            return None;
        }
        audio.play(&bench.sound, if self.pace.locked { LEAD } else { LEAD_UNLOCKED });
        core::mem::swap(&mut self.picture, &mut bench.picture);
        self.fresh = true;
        let s = &mut self.stats;
        s.pictures += 1;
        s.took += bench.took;
        s.longest = s.longest.max(bench.took);
        bench.count = 0;
        if self.stats.pictures == 500 || self.stats.pictures == 3000 {
            let Stats { pictures, took, longest, late } = core::mem::take(&mut self.stats);
            println!("game: {pictures} pictures, {} us each, longest {longest} us, {late} late, {} samples in reserve", took / pictures as u64, audio.reserve());
            // Now and then from here on.
            self.stats.pictures = if pictures == 500 { 0 } else { 501 };
        }
        match bench.machine.as_ref()?.progress() {
            Progress::Failed(why) if !self.failed => {
                self.failed = true;
                println!("game: {why}");
                Some(Event::Failed(why.clone()))
            }
            _ => None,
        }
    }

    fn draw(&mut self, paused: bool, look: Look, gpu: &mut Gpu, display: &mut Display, picture: &mut Picture) {
        let (mode, size) = (display.mode(), (display.fb.width, display.fb.height));
        match self.drawing {
            Drawing::Lines(.., m) if m != mode => self.drawing = Drawing::None,
            Drawing::Chip(page, m) => match gpu.poll() {
                Drawn::Busy => return,
                _ if m != mode => self.drawing = Drawing::None,
                Drawn::Done => {
                    self.drawing = Drawing::None;
                    show(page, display, picture);
                }
                Drawn::Failed => self.drawing = Drawing::Lines(page, 0, mode),
            },
            _ => {}
        }
        // The menu needs the chip for itself, and after it the last picture is still there.
        if matches!(self.drawing, Drawing::None) && self.fresh && !paused {
            // The chip may be drawing a page of the menu.
            if gpu.poll() == Drawn::Busy {
                return;
            }
            let Some(page) = display.free_page() else { return };
            self.fresh = false;
            let (width, from) = (self.size.0, &self.picture);
            let target = (display.fb.page_address(page), display.fb.pitch);
            let line = |y: usize, out: &mut [u32]| out[..width].copy_from_slice(&from[y * width..][..width]);
            let chip = display.has_hardware() && !mode.is_scart() && gpu.start(look, self.size, size, target, line);
            self.drawing = if chip { Drawing::Chip(page, mode) } else { Drawing::Lines(page, 0, mode) };
        }
        let Drawing::Lines(page, first, _) = self.drawing else { return };
        let last = (first + LINES).min(size.1);
        let width = self.size.0;
        for y in first..last {
            let out = display.fb.line(page, y);
            let from = |y: usize| &self.picture[y * width..][..width];
            if self.size == size {
                out.copy_from_slice(from(y));
            } else if mode.is_scart() {
                let line = from(y * self.size.1 / size.1);
                out.iter_mut().enumerate().for_each(|(x, p)| *p = line[x * width / size.0]);
            } else {
                plain(self.size, size, y, out, &mut [0; 1024], |y, line| line.copy_from_slice(from(y)));
            }
            // The SCART output only has the upper 6 bits per colour.
            if mode.is_scart() {
                dither(out, y, mode.timing().interlaced);
            }
        }
        display.fb.show_lines(page, first, last - first);
        self.drawing = if last < size.1 { Drawing::Lines(page, last, mode) } else { Drawing::None };
        if last == size.1 {
            show(page, display, picture);
        }
    }
}

/// Adler-32, to see that a file arrives as it is.
#[cfg(feature = "test-keys")]
fn sum(data: &[u8]) -> u32 {
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), &x| ((a + x as u32) % 65521, (b + a + x as u32) % 65521));
    b << 16 | a
}

fn show(page: usize, display: &mut Display, picture: &mut Picture) {
    picture.forget(page);
    display.present(page);
}

/// Samples kept in reserve for the picture that takes longest, 10 ms; without a common pace a picture may stay for two vsyncs.
const LEAD: u16 = 480;
const LEAD_UNLOCKED: u16 = 1200;

impl Pace {
    /// Looks for vsyncs. The mode may have changed.
    fn follow(&mut self, display: &Display, stats: &mut Stats) {
        if self.display != display.period_ns() {
            self.display = display.period_ns();
            self.locked = self.display.abs_diff(self.machine) * 1000 < self.machine * NEAR;
            self.behind = 0;
        }
        let passed = display.count().wrapping_sub(self.vsyncs);
        if passed == 0 {
            return;
        }
        self.vsyncs = display.count();
        if self.locked {
            stats.late += self.due as u32;
            self.due = true;
            return;
        }
        // What can't be made up for soon is forgotten.
        self.behind = (self.behind + passed as u64 * self.display).min(2 * self.machine);
        if self.behind >= self.machine && !self.due {
            (self.behind, self.due) = (self.behind - self.machine, true);
        }
    }

    /// As many samples per picture as the output plays in its time.
    fn rate(&self) -> u32 {
        if self.locked { ((SAMPLE_RATE as u64 * self.display + self.machine / 2) / self.machine) as u32 } else { SAMPLE_RATE }
    }
}

impl Files {
    fn nothing() -> Self {
        Self { system: emu::System::C64, name: String::new(), loads: Vec::new(), data: Vec::new(), roms: Roms::default() }
    }

    /// True: all are there.
    fn poll(&mut self, shelf: &mut Shelf) -> Result<bool, String> {
        let Some((name, load)) = self.loads.last_mut() else { return Ok(true) };
        if self.data.len() != load.len() {
            self.data = vec![0; load.len()];
        }
        match shelf.load(load, &mut self.data) {
            Ok(false) => return Ok(false),
            Ok(true) => {}
            Err(e) => {
                println!("{name}: {e:?}");
                return Err("the card can't be read".to_string());
            }
        }
        if !name.is_empty() {
            self.roms.add(name, &self.data);
            self.data.clear();
        }
        self.loads.pop();
        Ok(self.loads.is_empty())
    }
}

/// What the players hold.
#[derive(Default)]
struct Hands {
    keys: emu::Keys,
    /// Went down since the last picture: also a key let go before it counts for one.
    tapped: emu::Keys,
    pads: [emu::Pad; 2],
    sticks: [Buttons; 2],
    swapped: bool,
}

/// Keys that are the first player's joystick, too: the arrows with the right control key, the keypad, and a remote's.
const JOYSTICK: [(u8, emu::Pad); 15] = {
    use emu::Pad;
    [
        (0x52, Pad::UP), (0x51, Pad::DOWN), (0x50, Pad::LEFT), (0x4F, Pad::RIGHT), (0xE4, Pad::FIRE),
        (0x60, Pad::UP), (0x5A, Pad::DOWN), (0x5C, Pad::LEFT), (0x5E, Pad::RIGHT), (0x62, Pad::FIRE), (0x5D, Pad::DOWN),
        (0x5F, Pad::UP_LEFT), (0x61, Pad::UP_RIGHT), (0x59, Pad::DOWN_LEFT), (0x5B, Pad::DOWN_RIGHT),
    ]
};

impl Hands {
    fn read(&mut self, keys: &Keys, paused: bool) {
        if paused {
            // What is held for the menu isn't meant for the game.
            keys.forget_typed();
            (self.keys, self.tapped, self.pads) = Default::default();
            (0..2).for_each(|i| _ = keys.pad(i));
            return;
        }
        keys.typed(|usage, down| {
            self.keys.set(usage, down);
            if down {
                self.tapped.set(usage, true);
            }
        });
        for i in 0..2 {
            let Some(look) = keys.pad(i) else {
                (self.pads[i], self.sticks[i]) = Default::default();
                continue;
            };
            self.sticks[i] = look.pad.left.directions(self.sticks[i]);
            let held = look.pad.buttons | self.sticks[i];
            let map = [(Buttons::UP, emu::Pad::UP), (Buttons::DOWN, emu::Pad::DOWN), (Buttons::LEFT, emu::Pad::LEFT), (Buttons::RIGHT, emu::Pad::RIGHT), (Buttons::A, emu::Pad::FIRE)];
            // Until the next picture is begun: a short press counts.
            self.pads[i] = map.iter().filter(|(b, _)| held.has(*b)).fold(self.pads[i], |all, (_, p)| all | *p);
        }
    }

    /// For the next picture.
    fn input(&mut self) -> Input {
        let mut input = Input { pads: core::mem::take(&mut self.pads), keys: self.keys };
        (0..=u8::MAX).filter(|&u| self.tapped.has(u)).for_each(|u| input.keys.set(u, true));
        self.tapped = emu::Keys::default();
        for (usage, pad) in JOYSTICK {
            if input.keys.has(usage) {
                input.pads[0] = input.pads[0] | pad;
                input.keys.set(usage, false);
            }
        }
        if self.swapped {
            input.pads.swap(0, 1);
        }
        input
    }
}
