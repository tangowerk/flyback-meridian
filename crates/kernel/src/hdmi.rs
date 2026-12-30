//! Sound over HDMI, beside the jack: the same samples at the same time. The chip takes them from a ring of its own, with a DMA channel of its own, and
//! puts them where the picture has none. Both outputs count from the crystal, the jack 750 MHz / 5 / 3125 and this one 108 MHz / 2250: 48000 a second
//! each, so they stay together by themselves. The firmware makes the signal and leaves the sound alone.
//!
//! The registers are described nowhere but in Linux: drivers/gpu/drm/vc4/vc4_hdmi.c, vc4_hdmi_regs.h, vc4_hdmi_phy.c and vc4_regs.h,
//! drivers/clk/bcm/clk-bcm2711-dvp.c, arch/arm/boot/dts/broadcom/bcm2711.dtsi. While the signal is SCART's nothing here is touched.

use crate::{PERIPHERALS, display::{self, Display}, global::Global, mailbox, mmu, println, time};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use luneo_beam_menu::SoundOut;
use luneo_beam_proto::Sample;
use luneo_beam_signal::sound::{Edid, INFO, N, cts, more_blocks, packed, takes_sound, words};

/// Of the block for both ports: whether their 108 MHz are held.
const GATES: usize = PERIPHERALS + 0xF0_0008;
/// One of the channels that the firmware leaves to the system, as is the jack's.
const CHANNEL: usize = 4;
const DMA: usize = PERIPHERALS + 0x7000 + CHANNEL * 0x100;
const DMA_BLOCK: usize = DMA + 0x04;
const DMA_SOURCE: usize = DMA + 0x0C;
const DMA_ENABLE: usize = PERIPHERALS + 0x7FF0;
const DMA_RESET: u32 = 1 << 31;
const DMA_GO: u32 = 1 | 8 << 16 | 15 << 20;
/// Reads on, paced by the port, waits for every write.
const DMA_KIND: u32 = 1 << 8 | 1 << 6 | 1 << 3;
const BUS: u32 = 0xC000_0000;

/// Offsets from a port's control register for sound.
const THRESHOLDS: usize = 0x04;
const FORMAT: usize = 0x08;
const DATA: usize = 0x0C;
const RATE: usize = 0x10;
/// Control: two channels, whole samples, on.
const ON: u32 = 2 << 4 | 1 << 12 | 1 << 13 | 1 << 3;
const RESET: u32 = 1;
const FLUSH: u32 = 1 << 9;
/// It was late, there was nothing to read, or no room: written to be cleared.
const FAULTS: u32 = 1 << 15 | 1 << 2 | 1 << 1;

/// Offsets from a port's registers.
const CHANNELS: usize = 0x9C;
const WORDS: usize = 0xA0;
const PACKETS: usize = 0xB8;
const MESSAGES: usize = 0xBC;
const MESSAGES_NOW: usize = 0xC4;
const CLOCK: usize = 0xC8;
const SCHEDULER: usize = 0xE0;
const PLUGGED: usize = 0x1A8;
/// The memory for messages is on, and the one about the sound.
const HAS_MESSAGES: u32 = 1 << 16;
const INFO_ON: u32 = 1 << 4;
const INFO_AT: usize = 4 * 0x24;
/// It sends HDMI, not DVI.
const IS_HDMI: u32 = 1 << 1;
/// Of the port's outputs: what makes noise for the sound's packets is off.
const NOISE_OFF: u32 = 1 << 4;

/// Asks the firmware for what the display says of itself, by block and port.
const GET_EDID: u32 = 0x0003_0023;
/// After a mode the firmware may still be at it, and a display takes its time.
const SETTLES_US: u64 = 300_000;
const LOOK_US: u64 = 10_000;

/// As the jack's, in samples.
const RING: usize = 1024;
/// How far ahead of the jack it may read: its own memory is filled at once.
const TOGETHER: core::ops::RangeInclusive<i32> = -24..=40;

#[repr(C, align(64))]
struct Shared {
    ring: [[u32; 2]; RING],
    /// The rest of the first turn, then turns without end.
    blocks: [[u32; 8]; 2],
}

static SHARED: Global<Shared> = Global::new(Shared { ring: [[0; 2]; RING], blocks: [[0; 8]; 2] });
/// Whoever changes the signal, or ends the kernel, has to end this first.
static RUNS: AtomicBool = AtomicBool::new(false);

struct Port {
    id: u32,
    sound: usize,
    core: usize,
    outputs: usize,
    messages: usize,
    /// Of the DMA controller.
    pace: u32,
    gate: u32,
}

fn port() -> Option<Port> {
    let at = |offset: usize| PERIPHERALS + 0xF0_0000 + offset;
    Some(match display::port()?.0 {
        id @ 2 => Port { id, sound: at(0x2_0010), core: at(0x0700), outputs: at(0x0F04), messages: at(0x1B00), pace: 10, gate: 1 << 3 },
        id => Port { id, sound: at(0x2_0030), core: at(0x5700), outputs: at(0x5F04), messages: at(0x6B00), pace: 17, gate: 1 << 4 },
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Off,
    Settles(u64),
    /// For this block of so many.
    Asks(usize, usize),
    /// Its message is taken away, as an old one may be there.
    Clears(u64),
    On,
    /// Nobody there who wants it, until the next mode or display.
    Unwanted,
}

pub struct Hdmi {
    shared: &'static mut Shared,
    state: State,
    /// The jack is silent.
    alone: bool,
    plugged: bool,
    looked: u64,
    #[cfg(feature = "test-keys")]
    seen: Seen,
}

#[cfg(feature = "test-keys")]
#[derive(Default)]
struct Seen {
    since: u64,
    at: usize,
    samples: u64,
    off: Option<(i32, i32)>,
    faults: u32,
    apart: u32,
}

impl Hdmi {
    /// # Safety
    /// Once.
    pub unsafe fn new() -> Self {
        // SAFETY: the caller calls once.
        let shared = unsafe { SHARED.get() };
        Self { shared, state: State::Off, alone: false, plugged: false, looked: 0, #[cfg(feature = "test-keys")] seen: Seen::default() }
    }

    /// Whether the jack has to be silent.
    pub fn is_alone(&self) -> bool {
        self.alone && self.state == State::On
    }

    /// The sample with this number, of which the ring has some still to come.
    pub fn put(&mut self, at: u64, sample: Sample) {
        if self.state == State::On {
            let place = &mut self.shared.ring[at as usize % RING];
            *place = words(at, sample);
            mmu::clean(place.as_ptr() as usize, size_of_val(place));
        }
    }

    /// All of it, from the sample that is played now.
    pub fn silence(&mut self, played: u64) {
        (played..played + RING as u64).for_each(|at| self.shared.ring[at as usize % RING] = words(at, [0; 2]));
        mmu::clean(self.shared.ring.as_ptr() as usize, size_of_val(&self.shared.ring));
    }

    /// Once per turn. `played`: the sample that comes out of the jack now.
    pub fn poll(&mut self, display: &Display, wanted: SoundOut, played: u64) {
        let now = time::micros();
        let is_on = wanted != SoundOut::Jack && !display.mode().is_scart() && !display.is_changing();
        self.alone = wanted == SoundOut::Hdmi;
        let asks = matches!(self.state, State::Asks(..));
        if !is_on {
            stop();
            // The answer has to be fetched all the same: until then nobody else can ask the firmware anything. There is none if the display was first.
            if !asks || mailbox::answer_aside().is_some() {
                self.state = State::Off;
            }
            return;
        }
        // Another one has stopped it: for another mode, which is there now.
        if self.state == State::On && !RUNS.load(Relaxed) {
            self.state = State::Off;
        }
        let waits = matches!(self.state, State::On | State::Unwanted | State::Settles(_));
        if waits && now < self.looked + LOOK_US {
            return;
        }
        self.looked = now;
        let Some(port) = port() else { return };
        // While it asks: afterwards.
        let plugged = if asks { self.plugged } else { read(port.core + PLUGGED) & 1 != 0 };
        if plugged && !core::mem::replace(&mut self.plugged, plugged) && self.state != State::Off {
            // Another one, perhaps.
            stop();
            self.state = State::Off;
        }
        self.plugged = plugged;
        self.state = match self.state {
            State::Off => State::Settles(now),
            State::Settles(since) if now < since + SETTLES_US => return,
            State::Settles(_) => self.ask(&port, 0, 1),
            State::Asks(block, blocks) => {
                let Some(answer) = mailbox::answer_aside() else { return };
                let edid = answer.ok().map(|m| edid(m));
                match edid {
                    Some(edid) if block == 0 && let Some(more) = more_blocks(&edid) => self.ask(&port, 1, 1 + more.min(3)),
                    Some(edid) if block > 0 && takes_sound(&edid) => clear(&port, now),
                    Some(_) if block > 0 => self.ask(&port, block + 1, blocks),
                    // It says nothing at all, or there is none. Who says that it goes there has to know.
                    _ if self.alone => clear(&port, now),
                    _ => State::Unwanted,
                }
            }
            State::Clears(since) if read(port.core + MESSAGES_NOW) & INFO_ON != 0 && now < since + 100_000 => return,
            State::Clears(_) => {
                if read(port.core + SCHEDULER) & IS_HDMI == 0 || read(port.core + MESSAGES) & HAS_MESSAGES == 0 {
                    println!("hdmi: the signal has no room for sound");
                    State::Unwanted
                } else {
                    self.start(&port, display.mode().timing().clock_khz, played);
                    State::On
                }
            }
            State::On => return self.watch(&port, played),
            State::Unwanted => return,
        };
        if self.state == State::Unwanted {
            println!("hdmi: no display that takes sound");
        }
    }

    fn ask(&self, port: &Port, block: usize, blocks: usize) -> State {
        if block >= blocks {
            return State::Unwanted;
        }
        let mut args = [0; 34];
        (args[0], args[1]) = (block as u32, port.id);
        // Else somebody else is at the firmware: then later.
        if mailbox::send_aside(mailbox::message(GET_EDID, args)) { State::Asks(block, blocks) } else { self.state }
    }

    fn start(&mut self, port: &Port, clock_khz: u32, played: u64) {
        write(GATES, read(GATES) & !port.gate);
        write(port.sound, RESET | FLUSH | FAULTS);
        write(port.outputs, read(port.outputs) & !NOISE_OFF);
        // 108 MHz / 2250.
        write(port.sound + RATE, 2250 << 8);
        write(port.sound, ON);
        // Numbers, at 48 kHz.
        write(port.sound + FORMAT, 2 << 16 | 9 << 8);
        write(port.sound + THRESHOLDS, 0x1010_1C1C);
        write(port.core + WORDS, 1 << 27 | 1 << 26 | 0b11);
        write(port.core + CHANNELS, 0x10);
        // A block begins with the kind of word that `words` has for that.
        write(port.core + PACKETS, 1 << 29 | 1 << 24 | 8 << 10 | 0b11);
        write(port.core + CLOCK, 1 << 24 | N);
        write(port.core + CLOCK + 4, cts(clock_khz));
        write(port.core + CLOCK + 8, cts(clock_khz));
        for (i, word) in packed(&INFO).into_iter().enumerate() {
            write(port.messages + INFO_AT + i * 4, word);
        }
        write(port.core + MESSAGES, read(port.core + MESSAGES) | INFO_ON);

        self.silence(played);
        self.go(port, played);
        #[cfg(feature = "test-keys")]
        {
            self.seen = Seen { since: time::micros(), at: self.at(), ..Seen::default() };
        }
        println!("hdmi: sound, {} at {clock_khz} kHz", if self.alone { "only here" } else { "and the jack" });
    }

    /// Begins to read where the jack is.
    fn go(&mut self, port: &Port, played: u64) {
        let bus = |address: usize| address as u32 | BUS;
        let (ring, blocks) = (self.shared.ring.as_ptr() as usize, self.shared.blocks.as_ptr() as usize);
        let (from, len) = (played as usize % RING * 8, RING * 8);
        let block = |from: usize| [DMA_KIND | port.pace << 16, bus(ring + from), (port.sound + DATA - PERIPHERALS) as u32 | 0x7E00_0000, (len - from) as u32, 0, bus(blocks + 32), 0, 0];
        self.shared.blocks = [block(from), block(0)];
        mmu::clean(&raw const *self.shared as usize, size_of::<Shared>());
        write(DMA_ENABLE, read(DMA_ENABLE) | 1 << CHANNEL);
        write(DMA, DMA_RESET);
        time::sleep(10);
        write(DMA_BLOCK, bus(blocks));
        write(DMA, DMA_GO);
        RUNS.store(true, Relaxed);
    }

    /// Where in the ring it reads.
    fn at(&self) -> usize {
        ((read(DMA_SOURCE) & !BUS) as usize).saturating_sub(self.shared.ring.as_ptr() as usize) / 8 % RING
    }

    /// Both outputs together, or it begins once more.
    fn watch(&mut self, port: &Port, played: u64) {
        let at = self.at();
        let half = RING as i32 / 2;
        let off = (at as i32 - (played % RING as u64) as i32 + half).rem_euclid(RING as i32) - half;
        let faults = read(port.sound) & FAULTS;
        if faults != 0 {
            // Written back they are gone, and it stays on.
            write(port.sound, ON | faults);
        }
        #[cfg(feature = "test-keys")]
        {
            let s = &mut self.seen;
            s.samples += ((at + RING - core::mem::replace(&mut s.at, at)) % RING) as u64;
            // With the first look comes what the start has left.
            if s.samples > 1000 {
                s.faults += (faults != 0) as u32;
                s.off = Some(s.off.map_or((off, off), |(least, most)| (least.min(off), most.max(off))));
            }
        }
        if !TOGETHER.contains(&off) {
            println!("hdmi: {off} samples from the jack, begins once more");
            write(DMA, DMA_RESET);
            write(port.sound, ON | FLUSH);
            self.go(port, played);
            #[cfg(feature = "test-keys")]
            {
                (self.seen.apart, self.seen.at) = (self.seen.apart + 1, self.at());
            }
        }
    }

    /// For a trial without anybody who hears it.
    #[cfg(feature = "test-keys")]
    pub fn tell(&self) -> alloc::string::String {
        let Some(port) = port() else { return "no HDMI".into() };
        let (s, us) = (&self.seen, time::micros() - self.seen.since);
        let regs = [DATA, FORMAT, THRESHOLDS, RATE].map(|r| if r == DATA { read(port.sound) } else { read(port.sound + r) });
        let core = [WORDS, CHANNELS, PACKETS, MESSAGES, MESSAGES_NOW, CLOCK, CLOCK + 4, SCHEDULER, PLUGGED].map(|r| read(port.core + r));
        let info: [u32; 4] = core::array::from_fn(|i| read(port.messages + INFO_AT + i * 4));
        alloc::format!("{:?} {us} us {} samples off {:?} faults {} apart {}, sound {regs:x?} core {core:x?} info {info:x?} noise {:x} gates {:x}", self.state, s.samples, s.off, s.faults, s.apart, read(port.outputs), read(GATES))
    }
}

/// Takes the old message about sound away, which takes up to a picture.
fn clear(port: &Port, now: u64) -> State {
    write(port.core + MESSAGES, read(port.core + MESSAGES) & !INFO_ON);
    State::Clears(now)
}

fn edid(m: &[u32; mailbox::WORDS]) -> Edid {
    core::array::from_fn(|i| m[7 + i / 4].to_le_bytes()[i % 4])
}

/// Before the signal changes, or another kernel takes over the memory. If there is no sound it touches nothing.
pub fn stop() {
    if !RUNS.swap(false, Relaxed) {
        return;
    }
    write(DMA, DMA_RESET);
    let Some(port) = port() else { return };
    write(port.core + MESSAGES, read(port.core + MESSAGES) & !INFO_ON);
    write(port.sound, RESET);
    write(port.sound, FAULTS);
    write(port.sound, FLUSH);
    write(port.outputs, read(port.outputs) | NOISE_OFF);
}

fn read(address: usize) -> u32 {
    // SAFETY: only called with registers of the HDMI ports and the DMA controller.
    unsafe { read_volatile(address as *const u32) }
}

fn write(address: usize, value: u32) {
    // SAFETY: as in read.
    unsafe { write_volatile(address as *mut u32, value) }
}
