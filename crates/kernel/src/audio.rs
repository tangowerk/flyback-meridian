//! Sound out of the 3.5 mm jack, from where a cable goes to the Pi2SCART HAT.
//!
//! A DMA channel feeds the PWM from a ring without end; the main loop keeps it filled a little ahead. PWM, display and the
//! CPU's timer run from the same crystal, so sound and picture can't drift apart.

use crate::{PERIPHERALS, clock, display::{self, Display}, global::Global, hdmi::{self, Hdmi}, mmu, println, time};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use flyback_emu::pace::{Reserve, joint};
use flyback_intro::{Music, Sound, Spectrum};
use flyback_menu::{Player, SoundOut, Tone};
use flyback_record::Sum;
use flyback_synth::{Desk, Event};
use flyback_proto::{self as proto, AudioBuffer, AudioReport, Modulator, Sample, OVERSAMPLING, PWM_RANGE};

const GPIO_FUNCTION_4: usize = PERIPHERALS + 0x20_0010;
/// Pins 40 and 41, alternate function 0.
const PINS_MASK: u32 = 0o77;
const PINS_PWM: u32 = 0o44;

const PWM: usize = PERIPHERALS + 0x20_C800;
const PWM_DMA: usize = PWM + 0x08;
const PWM_RANGE_1: usize = PWM + 0x10;
const PWM_RANGE_2: usize = PWM + 0x20;
/// The FIFO as the DMA controller sees it.
const PWM_FIFO: u32 = 0x7E20_C818;
/// Both channels: on, from the FIFO, one pulse per period.
const PWM_ON: u32 = (1 | 1 << 5 | 1 << 7) * 0x101;
const PWM_CLEAR: u32 = 1 << 6;

/// One of the channels that the firmware leaves to the system.
const CHANNEL: u32 = 5;
const DMA: usize = PERIPHERALS + 0x7000 + CHANNEL as usize * 0x100;
const DMA_BLOCK: usize = DMA + 0x04;
const DMA_SOURCE: usize = DMA + 0x0C;
const DMA_ENABLE: usize = PERIPHERALS + 0x7FF0;
const DMA_RESET: u32 = 1 << 31;
/// Go, with high priority: a late read would crack.
const DMA_GO: u32 = 1 | 8 << 16 | 15 << 20;
/// Reads on, paced by PWM 1, waits for every write.
const DMA_KIND: u32 = 1 << 8 | 1 << 6 | 1 << 16 | 1 << 3;
/// RAM as the DMA controller sees it, past the GPU's caches.
const BUS: u32 = 0xC000_0000;

/// In samples, 21 ms.
const RING: usize = 1024;
/// How far the ring is filled ahead, 4 ms: longer than the main loop ever takes for pictures.
const AHEAD: u64 = 192;
/// The least after the main loop was away for longer.
const RESTART: u64 = 48;
/// Half of the modulator's filter.
const FILTER_DELAY: u32 = 8;

/// Pulse widths of one sample: the right channel first, as the jack is wired.
type Pulses = [[u32; 2]; OVERSAMPLING];

#[repr(C, align(64))]
struct Shared {
    ring: [Pulses; RING],
    block: Block,
}

#[repr(C, align(64))]
struct Block([u32; 8]);

// Large, and all zero so that they take no space in the kernel file.
static SHARED: Global<Shared> = Global::new(Shared { ring: [[[0; 2]; OVERSAMPLING]; RING], block: Block([0; 8]) });
static BUFFER: Global<AudioBuffer<16384>> = Global::new(AudioBuffer::new());
static TUNE: Global<Music> = Global::new(Music::new());
static SPECTRUM: Global<Spectrum> = Global::new(Spectrum::new());
/// For a recording: more than what comes in one turn of the main loop and what waits from those before.
const TAP: usize = 2048;
static TAPPED: Global<[Sample; TAP]> = Global::new([[0; 2]; TAP]);

/// Events that nobody has heard yet, a bit each.
static TOLD: AtomicU32 = AtomicU32::new(0);
/// When this kernel began, in seconds: the timer goes on from one kernel to the next.
static BEGAN: AtomicU32 = AtomicU32::new(0);
/// What is plugged in when Flyback starts, or comes soon after that, is nothing new.
const SETTLED_S: u32 = 12;

fn seconds() -> u32 {
    (time::micros() / 1_000_000) as u32
}

/// Something has happened that can be heard, soon: for all parts of the kernel. The same twice in one turn is one.
pub fn tell(event: Event) {
    let is_there_already = matches!(event, Event::DiskIn | Event::DiskOut | Event::ControllerIn | Event::ControllerOut) && seconds().wrapping_sub(BEGAN.load(Relaxed)) < SETTLED_S;
    if !is_there_already {
        TOLD.fetch_or(1 << event as u8, Relaxed);
    }
}

/// Everything that goes to the jack, once more for a recording.
struct Tap {
    on: bool,
    samples: &'static mut [Sample; TAP],
    len: usize,
    /// The number of the first one.
    at: u64,
    /// From this one on they go on with another number: the main loop was away.
    cut: Option<(usize, u64)>,
    count: u64,
    sum: Sum,
}

impl Tap {
    fn push(&mut self, at: u64, sample: Sample) {
        if !self.on || self.len == TAP {
            return;
        }
        // The sum also counts what a second cut would lose: then the PC says so.
        self.count += 1;
        self.sum.add(sample);
        match self.cut {
            _ if self.len == 0 => self.at = at,
            None if at != self.at + self.len as u64 => self.cut = Some((self.len, at)),
            Some((from, second)) if at != second + (self.len - from) as u64 => return,
            _ => {}
        }
        self.samples[self.len] = sample;
        self.len += 1;
    }
}

/// The music comes slowly (2 s) and goes fast (20 ms), of 1 << 16 per sample.
const FADE_IN: i32 = 1;
const FADE_OUT: i32 = 68;
const FULL: i32 = 1 << 16;

pub struct Audio {
    buffer: &'static mut AudioBuffer<16384>,
    gaps: u32,
    /// Since the start.
    pub all_gaps: u32,
    /// How often the main loop was away for so long that the output had nothing to play.
    away: u32,
    ring: &'static mut [Pulses; RING],
    modulator: Modulator,
    tune: &'static mut Music,
    spectrum: &'static mut Spectrum,
    music: bool,
    /// A program is heard behind the shell: no other music then.
    pub is_taken: bool,
    /// Of the music, up to FULL.
    volume: i32,
    /// Of everything, up to FULL, and where it is going: a jump would crack.
    gain: i32,
    gain_to: i32,
    player: Player,
    /// What Flyback itself has to say, over all others.
    pub desk: Desk,
    /// False in QEMU, which has no PWM: time passes, nothing is heard.
    hardware: bool,
    /// Samples since the start: played, and written to the ring.
    played: u64,
    written: u64,
    last_poll: u64,
    /// Position of the next sample of a game.
    game: u32,
    /// What keeps its reserve.
    kept: Reserve,
    tap: Tap,
    pub hdmi: Hdmi,
}

impl Audio {
    /// # Safety
    /// Once.
    pub unsafe fn new() -> Self {
        // SAFETY: the caller calls once.
        let (shared, buffer, tune, spectrum, samples) = unsafe { (SHARED.get(), BUFFER.get(), TUNE.get(), SPECTRUM.get(), TAPPED.get()) };
        let hardware = display::port().is_some();
        // Slowly from zero to the middle, as a step would crack.
        for (i, pulses) in shared.ring.iter_mut().enumerate() {
            *pulses = [[PWM_RANGE / 2 * i as u32 / RING as u32; 2]; OVERSAMPLING];
        }
        if hardware {
            start(shared);
        }
        let last_poll = time::micros();
        Self {
            buffer,
            gaps: 0,
            all_gaps: 0,
            away: 0,
            ring: &mut shared.ring,
            modulator: Modulator::default(),
            tune,
            spectrum,
            music: false,
            is_taken: false,
            volume: 0,
            gain: FULL,
            gain_to: FULL,
            player: Player::new(),
            desk: { BEGAN.store(seconds(), Relaxed); Desk::new() },
            hardware,
            played: 0,
            written: RING as u64,
            last_poll,
            game: 0,
            kept: Reserve::default(),
            tap: Tap { on: false, samples, len: 0, at: 0, cut: None, count: 0, sum: Sum::default() },
            // SAFETY: as above.
            hdmi: unsafe { Hdmi::new() },
        }
    }

    pub fn push(&mut self, packet: &proto::Audio) {
        self.buffer.push(packet.position, packet.lead, packet.data);
    }

    /// Another game has the TV set from now on, or one that has stood still: neither what is left of the sound before nor its gaps are its own.
    pub fn begin(&mut self) {
        self.buffer.stop();
        self.gaps = 0;
    }

    /// The next samples of a game that runs here, played after `lead` samples at first. If the reserve grows or shrinks, one
    /// sample less or more in a picture brings it back, which nobody hears. If it is used up, one gap brings it back at once:
    /// otherwise the end of every picture would come too late for seconds. With a picture too much in it the next one is left out.
    pub fn play(&mut self, samples: &[Sample], lead: u16) {
        if !samples.is_empty() && self.reserve() < 0 {
            self.buffer.stop();
            self.gaps += 1;
            self.all_gaps = self.all_gaps.wrapping_add(1);
        }
        let (Some(&first), off) = (samples.first(), self.buffer.position().map_or(0, |p| self.game.wrapping_sub(p) as i32 - lead as i32)) else { return };
        let shorter = Reserve::is_too_much(off, samples.len()).then(|| joint(samples));
        let samples = shorter.as_ref().map_or(samples, |s| s);
        let (again, samples) = match self.kept.more(off) {
            1 => (Some(first), samples),
            -1 => (None, &samples[1..]),
            _ => (None, samples),
        };
        let mut bytes = [[0; 4]; 128];
        for piece in again.as_slice().chunks(128).chain(samples.chunks(128)) {
            for (to, [l, r]) in bytes.iter_mut().zip(piece) {
                let ([a, b], [c, d]) = (l.to_le_bytes(), r.to_le_bytes());
                *to = [a, b, c, d];
            }
            self.buffer.push(self.game, lead, bytes[..piece.len()].as_flattened());
            self.game = self.game.wrapping_add(piece.len() as u32);
        }
    }

    /// Samples of the game that wait for their turn.
    pub fn reserve(&self) -> i32 {
        self.buffer.position().map_or(0, |p| self.game.wrapping_sub(p) as i32)
    }

    /// How often it was used up since the last call.
    pub fn gaps(&mut self) -> u32 {
        core::mem::take(&mut self.gaps)
    }

    /// How often the main loop came too late for the output, since the last call.
    #[cfg(feature = "test-keys")]
    pub fn away(&mut self) -> u32 {
        core::mem::take(&mut self.away)
    }

    /// The own music, from the beginning each time.
    pub fn music(&mut self, on: bool) {
        let on = on && !self.is_taken;
        if on && !self.music && self.volume == 0 {
            self.tune.restart();
        }
        self.music = on;
    }

    /// What the music does now. Once per picture.
    pub fn look(&mut self) -> Sound {
        if self.volume > 0 { Sound { levels: self.tune.levels(), bars: self.spectrum.look() } } else { Sound::default() }
    }

    /// In percent. The ear hears powers: half of it is a quarter of the amplitude.
    pub fn set_volume(&mut self, percent: u8) {
        // Nobody wants to hear a bench, least of all at night. All sounds are still made.
        let percent = if cfg!(feature = "bench") { 0 } else { percent };
        self.gain_to = FULL * percent as i32 / 100 * percent as i32 / 100;
    }

    /// A test sound in place of all others.
    pub fn tone(&mut self, tone: Option<Tone>) {
        self.player.play(tone);
    }

    /// As long as it takes to hear it.
    pub fn try_tone(&mut self, tone: Tone) {
        self.player.play_for(tone, tone.seconds());
    }

    fn sample(&mut self) -> Sample {
        let sample = self.mix();
        self.gain += (self.gain_to - self.gain).clamp(-FADE_OUT, FADE_OUT);
        if self.gain == FULL {
            return sample;
        }
        sample.map(|s| ((s as i32 * (self.gain >> 1)) >> 15) as i16)
    }

    fn mix(&mut self) -> Sample {
        let own = self.desk.sample();
        let others = self.others();
        if own == 0 { others } else { others.map(|s| s.saturating_add(own)) }
    }

    fn others(&mut self) -> Sample {
        let received = self.buffer.pop();
        self.volume = if self.music { (self.volume + FADE_IN).min(FULL) } else { (self.volume - FADE_OUT).max(0) };
        if !self.player.is_silent() {
            return self.player.sample();
        }
        if self.volume == 0 {
            return received;
        }
        let music = self.tune.sample().map(|s| ((s as i32 * (self.volume >> 1)) >> 15) as i16);
        self.spectrum.push(music);
        core::array::from_fn(|i| received[i].saturating_add(music[i]))
    }

    /// Sound goes to the display as well, or no more. Call often.
    pub fn follow_display(&mut self, display: &Display, wanted: SoundOut) {
        if self.hardware {
            self.follow();
            self.hdmi.poll(display, wanted, self.played);
        }
    }

    /// Follows the output and fills the ring. Call often.
    pub fn poll(&mut self) {
        self.follow();
        let told = TOLD.swap(0, Relaxed);
        self.desk.set_others(self.buffer.position().is_some() || self.music || !self.player.is_silent());
        for event in Event::ALL.into_iter().filter(|e| told >> *e as u8 & 1 != 0) {
            let is_heard = self.desk.tell(event);
            println!("sound: {}{}", event.name(), if is_heard { "" } else { ", not now" });
        }
        if self.written < self.played + RESTART {
            // Away for too long. The stream goes on where it would be by now.
            self.away = self.away.wrapping_add(1);
            for _ in self.written..self.played + RESTART {
                self.buffer.pop();
            }
            self.written = self.played + RESTART;
        }
        while self.written < self.played + AHEAD {
            let at = self.written as usize % RING;
            self.ring[at] = {
                let sample = self.sample();
                self.tap.push(self.written, sample);
                self.hdmi.put(self.written, sample);
                self.modulator.push(if self.hdmi.is_alone() { [0; 2] } else { sample })
            }.map(|[left, right]| [right, left]);
            mmu::clean(self.ring[at].as_ptr() as usize, size_of::<Pulses>());
            self.written += 1;
        }
    }

    fn follow(&mut self) {
        let now = time::micros();
        let expected = (now - self.last_poll) * proto::SAMPLE_RATE as u64 / 1_000_000;
        if !self.hardware {
            // From the time since the start: what is rounded away in every turn would add up.
            self.played = now * proto::SAMPLE_RATE as u64 / 1_000_000;
            self.last_poll = self.played * 1_000_000 / proto::SAMPLE_RATE as u64;
            return;
        }
        self.last_poll = now;
        let at = (read(DMA_SOURCE) & !BUS) as usize;
        let at = (at.saturating_sub(self.ring.as_ptr() as usize) / size_of::<Pulses>()).min(RING - 1) as u64;
        let ring = RING as u64;
        let passed = (at + ring - self.played % ring) % ring;
        // Whole turns that went unseen.
        let turns = (expected + ring / 2).saturating_sub(passed) / ring;
        self.played += passed + turns * ring;
    }

    /// What comes out of the jack now.
    pub fn report(&mut self) -> Option<AudioReport> {
        self.follow();
        let position = self.buffer.position()?.wrapping_sub(self.written.saturating_sub(self.played) as u32 + FILTER_DELAY);
        Some(AudioReport { position, missing: self.buffer.missing() })
    }

    /// Keeps all samples from now on for `tapped`, or no more.
    pub fn tap(&mut self, on: bool) {
        (self.tap.on, self.tap.len, self.tap.cut, self.tap.count, self.tap.sum) = (on, 0, None, 0, Sum::default());
    }

    /// Gives what came since the last call, each time with the number of the first sample. `all`: also if it is only little.
    pub fn tapped(&mut self, all: bool, mut take: impl FnMut(u64, &[Sample])) {
        const ENOUGH: usize = 480;
        let tap = &mut self.tap;
        if tap.len == 0 || !all && tap.len < ENOUGH && tap.cut.is_none() {
            return;
        }
        let samples = &tap.samples[..tap.len];
        match tap.cut.take() {
            None => take(tap.at, samples),
            Some((from, second)) => {
                take(tap.at, &samples[..from]);
                take(second, &samples[from..]);
            }
        }
        tap.len = 0;
    }

    /// How many samples were kept since `tap`, and their sum.
    pub fn tap_sum(&self) -> (u64, u64) {
        (self.tap.count, self.tap.sum.0)
    }

    /// The number of the sample that was or will be heard at this time, by the numbers of `tapped`.
    pub fn at(&mut self, time_us: u64) -> u64 {
        self.follow();
        let off = (time_us as i64 - self.last_poll as i64) * proto::SAMPLE_RATE as i64 / 1_000_000;
        self.played.saturating_add_signed(off)
    }

    pub fn missing(&self) -> u32 {
        self.buffer.missing()
    }

    /// Before the main loop is away for long: otherwise the ring would repeat what it holds.
    pub fn silence(&mut self) {
        self.buffer.stop();
        self.volume = 0;
        self.modulator = Modulator::default();
        self.ring.fill(core::array::from_fn(|i| [PWM_RANGE / 2 + i as u32 % 2; 2]));
        mmu::clean(self.ring.as_ptr() as usize, size_of_val(self.ring));
        self.hdmi.silence(self.played);
    }
}

fn read(address: usize) -> u32 {
    // SAFETY: only called with registers of the PWM, the DMA controller and the pins.
    unsafe { read_volatile(address as *const u32) }
}

fn write(address: usize, value: u32) {
    // SAFETY: as in read.
    unsafe { write_volatile(address as *mut u32, value) }
}

fn start(shared: &mut Shared) {
    let bus = |address: usize| address as u32 | BUS;
    let block = bus(shared.block.0.as_ptr() as usize);
    // The block follows itself.
    shared.block.0 = [DMA_KIND, bus(shared.ring.as_ptr() as usize), PWM_FIFO, size_of_val(&shared.ring) as u32, 0, block, 0, 0];
    mmu::clean(&raw const *shared as usize, size_of::<Shared>());

    write(PWM, 0);
    clock::start(clock::PWM, clock::Source::Fast, 750_000_000 / proto::PWM_CLOCK);
    write(PWM_RANGE_1, PWM_RANGE);
    write(PWM_RANGE_2, PWM_RANGE);
    write(PWM, PWM_CLEAR);
    write(PWM_DMA, 1 << 31 | 7 << 8 | 7);
    write(GPIO_FUNCTION_4, read(GPIO_FUNCTION_4) & !PINS_MASK | PINS_PWM);
    write(DMA_ENABLE, read(DMA_ENABLE) | 1 << CHANNEL);
    write(DMA, DMA_RESET);
    time::sleep(10);
    write(DMA_BLOCK, block);
    write(DMA, DMA_GO);
    write(PWM, PWM_ON);
    println!("audio on the jack, {} Hz", proto::SAMPLE_RATE);
}

/// Before a restart, or before another kernel takes over the memory.
pub fn stop() {
    hdmi::stop();
    if display::port().is_some() {
        write(DMA, DMA_RESET);
        write(PWM, 0);
    }
}
