//! SID files (PSID and RSID): the music of the C64 is a program, and this is as much of a C64 as such a program needs. Processor, timers and
//! sound chips are badline's; of the picture chip there is only the line and its interrupt, and of the ROMs only the few
//! places that music calls, written anew here: nobody needs ROMs for it.
//!
//! A PSID has a routine that is called again and again, once in a picture or by a timer. An RSID makes its interrupts itself. A file has up
//! to 256 tunes, up to three chips, and doesn't know how long it is.

use alloc::{boxed::Box, format, string::String, sync::Arc, vec, vec::Vec};

use badline_core::c64::cia::{Cia, CiaModel};
use badline_core::c64::psid::SidTune;
use badline_core::c64::sid::{Mixer, Sid as Chip, SidModel, Voice};
use badline_core::c64::sids::ExtraSid;
use badline_core::cpu::{ANE_MAGIC_C64, Bus, Cpu, flags};
use badline_core::state::{self, Field, MachineKind, Snap};
use luneo_beam_tune::{Player as Tune, Song, Waves};

/// Cycles per second, per line, and lines: PAL and NTSC.
const PAL: (u64, u32, u32) = (985_249, 63, 312);
const NTSC: (u64, u32, u32) = (1_022_727, 65, 263);
/// Seconds that it gets softer at its end, and of silence that end it: after the music, and before there was any.
pub const FADE: u64 = 3;
const SILENCE: (u64, u64) = (3, 8);
/// Softer than this is silence.
const QUIET: f32 = 0.002;
/// What is left of a tune that is over may be a tone, as some never stop their samples: hardly heard with an 8580. So many seconds of it end
/// the tune, too, if it is softer than this part of the loudest so far, and each second as the one before but for this part. Soft music changes.
const DRONE: u32 = 10;
const FAINT: f32 = 0.1;
const STEADY: f32 = 0.03;
/// As loud as the other songs.
const LOUDNESS: f32 = 1.1 / Tune::LOUDNESS;

/// What programs find of the KERNAL, all else returns at once. The interrupt: registers onto the stack and through the vector; its
/// usual end; the same for the other interrupt.
const KERNAL: [(u16, &[u8]); 7] = [
    (0xEA31, &[0xE6, 0xA2, 0x4C, 0x7E, 0xEA]),
    (0xEA7E, &[0xAD, 0x0D, 0xDC, 0x68, 0xA8, 0x68, 0xAA, 0x68, 0x40]),
    (0xFE43, &[0x78, 0x6C, 0x18, 0x03, 0x48, 0x8A, 0x48, 0x98, 0x48, 0xAD, 0x0D, 0xDD, 0x4C, 0xBC, 0xFE]),
    (0xFE66, &[0x4C, 0x81, 0xEA]),
    (0xFEBC, &[0x68, 0xA8, 0x68, 0xAA, 0x68, 0x40]),
    (0xFF48, &[0x48, 0x8A, 0x48, 0x98, 0x48, 0xBA, 0xBD, 0x04, 0x01, 0x29, 0x10, 0xF0, 0x03, 0x6C, 0x16, 0x03, 0x6C, 0x14, 0x03]),
    (0xFFFA, &[0x43, 0xFE, 0xE2, 0xFC, 0x48, 0xFF]),
];
/// The vectors at $0314.
const VECTORS: [u8; 6] = [0x31, 0xEA, 0x66, 0xFE, 0x47, 0xFE];

/// Reads a file: what the player shows of it, and the rest.
pub fn read(data: &[u8]) -> Result<(Song, Arc<SidTune>), &'static str> {
    let tune = SidTune::parse(data).map_err(|_| "this SID file is damaged")?;
    if tune.flags & 1 != 0 && !tune.rsid {
        return Err("it needs Compute's Sidplayer");
    }
    if tune.flags & 2 != 0 && tune.rsid {
        return Err("it is written in BASIC");
    }
    if tune.songs > 256 || tune.data.is_empty() {
        return Err("this SID file is damaged");
    }
    let mut song = Song::silence();
    (song.title, song.tracker) = (tune.name.trim().into(), format!("{}, {}", tune.author.trim(), tune.released.trim()));
    song.channels = 3 * (1 + tune.extra_sids.len());
    song.orders = vec![0; tune.songs as usize];
    let chips = tune.extra_sids.iter().fold(String::from("Chips at $D400"), |all, (at, _)| all + &format!(", ${at:04X}"));
    song.set_names([
        tune.name.clone(),
        tune.author.clone(),
        tune.released.clone(),
        String::new(),
        format!("{}, {}, starts with {}", if tune.rsid { "RSID" } else { "PSID" }, if tune.songs == 1 { "1 tune".into() } else { format!("{} tunes", tune.songs) }, tune.start_song),
        format!("${:04X} to ${:04X}", tune.load, tune.end() - 1),
        format!("Init ${:04X}, play ${:04X}", tune.init, tune.play),
        chips,
    ]);
    Ok((song, Arc::new(tune)))
}

/// Whether only a soft tone is left, second by second. It isn't kept in a state: after one it listens anew.
#[derive(Clone, Default)]
struct Drone {
    /// Of this second: samples, their sum and the loudest one.
    count: u32,
    sum: f32,
    peak: f32,
    /// Of the second before, and of all.
    mean: f32,
    loudest: f32,
    seconds: u32,
}

impl Drone {
    fn hear(&mut self, sample: f32, rate: u32) {
        self.count += 1;
        self.sum += sample;
        self.peak = self.peak.max(sample);
        if self.count >= rate {
            let mean = self.sum / self.count as f32;
            self.loudest = self.loudest.max(self.peak);
            let same = self.peak < self.loudest * FAINT && (mean - self.mean).abs() <= self.mean * STEADY;
            self.seconds = if same { self.seconds + 1 } else { 0 };
            (self.count, self.sum, self.peak, self.mean) = (0, 0.0, 0.0, mean);
        }
    }
}

/// What the processor sees.
#[derive(Clone)]
struct Board {
    ram: Box<[u8; 0x1_0000]>,
    /// The first one, and up to two more.
    chips: Vec<ExtraSid>,
    cias: [Cia; 2],
    /// Registers of the picture chip as they were written.
    video: [u8; 64],
    now: u64,
    line: u32,
    /// Of the line.
    cycle: u32,
    ntsc: bool,
    /// The processor is where it waits: at $0000, where a jump to itself is seen as long as it is executed. No place in memory is needed.
    home: bool,
}

impl Board {
    fn chip(&mut self, address: u16) -> Option<&mut Chip> {
        let i = self.chips.iter().position(|c| c.base == address & 0xFFE0).or((address < 0xD800).then_some(0))?;
        Some(&mut self.chips[i].sid)
    }

    fn port(&self) -> u8 {
        self.ram[1] | !self.ram[0]
    }

    fn sees_chips(&self) -> bool {
        self.port() & 4 != 0 && self.port() & 3 != 0
    }

    /// The interrupt of the picture chip.
    fn raster(&self) -> bool {
        self.video[0x19] & self.video[0x1A] & 1 != 0
    }

    /// One cycle further.
    fn step(&mut self) {
        self.cias.iter_mut().for_each(|c| c.clock(self.now));
        self.now += 1;
        self.cycle += 1;
        let (_, cycles, lines) = if self.ntsc { NTSC } else { PAL };
        if self.cycle == cycles {
            (self.cycle, self.line) = (0, (self.line + 1) % lines);
            if self.line == self.video[0x12] as u32 | (self.video[0x11] as u32 & 0x80) << 1 {
                self.video[0x19] |= 1;
            }
            if self.line == 0 {
                self.cias.iter_mut().for_each(Cia::tod_pulse);
            }
        }
    }

    /// The picture chip takes the bus for its letters.
    fn is_bad(&self) -> bool {
        (0x30..0xF8).contains(&self.line) && self.video[0x11] & 0x10 != 0 && (self.line as u8 ^ self.video[0x11]) & 7 == 0 && (11..54).contains(&self.cycle)
    }

    fn chips_read(&mut self, address: u16) -> u8 {
        let now = self.now;
        match address {
            0xD000..=0xD3FF => match address & 63 {
                0x11 => self.video[0x11] & 0x7F | (self.line >> 1) as u8 & 0x80,
                0x12 => self.line as u8,
                0x19 => self.video[0x19] & 1 | 0x70 | (self.raster() as u8) << 7,
                n => self.video[n as usize],
            },
            0xDC00..=0xDDFF => {
                let cia = &mut self.cias[(address >> 8 & 1) as usize];
                cia.sync(now);
                cia.read(address as u8 & 15)
            }
            0xD800..=0xDBFF => self.ram[address as usize],
            _ => self.chip(address).map_or(0xFF, |c| c.read(address as u8 & 31, now)),
        }
    }

    fn chips_write(&mut self, address: u16, value: u8) {
        let now = self.now;
        match address {
            0xD000..=0xD3FF => match address & 63 {
                0x19 => self.video[0x19] &= !value,
                n => self.video[n as usize] = value,
            },
            0xDC00..=0xDDFF => {
                let cia = &mut self.cias[(address >> 8 & 1) as usize];
                cia.sync(now);
                cia.write(address as u8 & 15, value);
            }
            0xD800..=0xDBFF => {}
            _ => _ = self.chip(address).map(|c| c.write(address as u8 & 31, value, now)),
        }
    }
}

impl Bus for Board {
    fn read(&mut self, address: u16) -> u8 {
        match address {
            0..=2 if self.home => [0x4C, 0, 0][address as usize],
            1 => self.port(),
            0xD000..=0xDFFF if self.sees_chips() => self.chips_read(address),
            // BASIC and the KERNAL.
            0xA000..=0xBFFF if self.port() & 3 == 3 => 0x60,
            0xE000.. if self.port() & 2 != 0 => KERNAL.iter().find_map(|(at, code)| code.get(address.checked_sub(*at)? as usize)).copied().unwrap_or(0x60),
            _ => self.ram[address as usize],
        }
    }

    fn write(&mut self, address: u16, value: u8) {
        match address {
            0xD000..=0xDFFF if self.sees_chips() => self.chips_write(address, value),
            _ => self.ram[address as usize] = value,
        }
    }
}

/// $01 for a routine at this place: it is seen, and as much else as possible.
fn bank(address: u16) -> u8 {
    match address {
        0..=0x9FFF => 0x37,
        0xA000..=0xCFFF => 0x36,
        0xD000..=0xDFFF => 0x34,
        _ => 0x35,
    }
}

#[derive(Clone)]
pub struct Sid {
    tune: Arc<SidTune>,
    cpu: Cpu,
    board: Board,
    /// From 0.
    song: usize,
    /// The first routine is through.
    ready: bool,
    /// It is time to call the other one.
    due: bool,
    /// Of a sample, in cycles times the rate.
    phase: u64,
    rate: u32,
    /// Samples without a sound, and whether there was one.
    quiet: u32,
    heard: bool,
    drone: Drone,
    /// 0: the chip that the file asks for; 6581, 8580.
    pub model: u8,
    pub muted: u32,
    pub width: u8,
    /// Seconds until it is over; 0: never.
    pub limit: u16,
}

impl Sid {
    pub fn new(tune: Arc<SidTune>, rate: u32) -> Self {
        let board = Board { ram: Box::new([0; 0x1_0000]), chips: Vec::new(), cias: [CiaModel::Old; 2].map(Cia::new), video: [0; 64], now: 0, line: 0, cycle: 0, ntsc: tune.ntsc_only(), home: false };
        let song = (tune.start_song.clamp(1, tune.songs) - 1) as usize;
        let mut sid = Self { tune, cpu: Cpu::new(), board, song, ready: false, due: false, phase: 0, rate, quiet: 0, heard: false, drone: Drone::default(), model: 0, muted: 0, width: 50, limit: 0 };
        sid.start(song);
        sid
    }

    /// Switches the machine on with one of the tunes.
    pub fn start(&mut self, song: usize) {
        if song >= self.tune.songs as usize {
            return;
        }
        let (tune, clock) = (self.tune.clone(), self.clock());
        (self.song, self.ready, self.due, self.quiet, self.heard, self.phase) = (song, false, false, 0, false, 0);
        self.drone = Drone::default();
        let ntsc = self.board.ntsc;
        let ram = &mut self.board.ram;
        ram.fill(0);
        ram[0x314..][..6].copy_from_slice(&VECTORS);
        ram[0x2A6] = !ntsc as u8;
        ram[tune.load as usize..][..tune.data.len()].copy_from_slice(&tune.data);
        (ram[0], ram[1]) = (0x2F, if tune.rsid { 0x37 } else { bank(tune.init) });
        (self.board.now, self.board.line, self.board.cycle) = (0, 0, 0);
        self.board.video = [0; 64];
        (self.board.video[0x11], self.board.video[0x12]) = (0x1B, 0xFF);
        // It ran before: its line has come by, which a program that switches the interrupt on is told at once.
        self.board.video[0x19] = 1;

        let mut first = Chip::new();
        first.set_clock(clock);
        first.set_sample_rate(self.rate);
        first.scope.on = true;
        self.board.chips = vec![ExtraSid { base: 0xD400, sid: first }];
        for (base, _) in &tune.extra_sids {
            let mut chip = ExtraSid::new(*base, SidModel::Mos6581, &self.board.chips[0].sid);
            chip.sid.scope.on = true;
            self.board.chips.push(chip);
        }
        self.settle();
        self.board.chips.iter_mut().for_each(|c| c.sid.write(0x18, 15, 0));

        // The first timer runs as the KERNAL leaves it, 60 times a second.
        self.board.cias = [CiaModel::Old; 2].map(Cia::new);
        let [low, high] = if ntsc { 0x4295u16 } else { 0x4025 }.to_le_bytes();
        for (at, value) in [(4, low), (5, high), (13, 0x81), (14, 0x11)] {
            self.board.cias[0].write(at, value);
        }
        self.cpu = Cpu::new();
        self.cpu.ane_magic = ANE_MAGIC_C64;
        self.call(tune.init, song as u8);
    }

    /// As if from the place where it waits.
    fn call(&mut self, address: u16, a: u8) {
        self.board.ram[0x1FE..0x200].fill(0xFF);
        (self.cpu.a, self.cpu.x, self.cpu.y, self.cpu.s, self.cpu.p) = (a, 0, 0, 0xFD, flags::U | flags::I);
        self.cpu.set_pc(address);
    }

    /// A PSID with a routine to be called.
    fn is_called(&self) -> bool {
        !self.tune.rsid && self.tune.play != 0
    }

    fn by_timer(&self) -> bool {
        !self.is_called() || self.tune.uses_cia(self.song as u16 + 1)
    }

    /// The first routine is through.
    fn begin(&mut self) {
        self.ready = true;
        let (called, by_timer) = (self.is_called(), self.by_timer());
        let cia = &mut self.board.cias[0];
        cia.sync(self.board.now);
        if !called {
            self.cpu.p &= !flags::I;
        } else if by_timer {
            cia.write(13, 0x81);
            cia.write(14, cia.peek(14) & 0xEF | 1);
        } else {
            cia.write(13, 0x7F);
        }
    }

    fn cycle(&mut self) {
        if self.is_called() && self.ready {
            if !self.by_timer() {
                self.due |= self.board.line == 0 && self.board.cycle == 0;
            } else if self.board.cias[0].irq {
                self.due = true;
                self.board.cias[0].sync(self.board.now);
                self.board.cias[0].read(13);
            }
        }
        self.cpu.irq = !self.is_called() && (self.board.raster() || self.board.cias[0].irq);
        self.cpu.nmi = self.board.cias[1].irq;
        if self.cpu.at_instruction_boundary() {
            self.board.home = self.cpu.pc == 0;
            if self.board.home && !self.cpu.sequence_next() {
                if !self.ready {
                    self.begin();
                }
                if self.due {
                    (self.due, self.board.home) = (false, false);
                    self.board.ram[1] = bank(self.tune.play);
                    self.call(self.tune.play, 0);
                } else if !self.cpu.irq && !self.cpu.nmi {
                    // Nothing happens until somebody interrupts.
                    return self.board.step();
                }
            }
        }
        self.cpu.rdy = !self.board.is_bad();
        self.cpu.tick(&mut self.board);
        self.board.step();
    }

    /// What people have set, for all chips.
    fn settle(&mut self) {
        let own = if self.tune.flags >> 4 & 3 == 2 { SidModel::Mos8580 } else { SidModel::Mos6581 };
        for (i, chip) in self.board.chips.iter_mut().enumerate() {
            let model = match self.model {
                0 => i.checked_sub(1).and_then(|i| self.tune.extra_sids[i].1).unwrap_or(own),
                1 => SidModel::Mos6581,
                _ => SidModel::Mos8580,
            };
            if chip.sid.model() != model {
                chip.sid.set_model(model);
            }
            chip.sid.set_mixer(Mixer { on: !(self.muted >> (3 * i)) as u8 & 7 | 8, pan: None });
        }
    }

    /// Whether it stops here, where somebody else is to come.
    fn is_over(&self) -> bool {
        self.limit > 0 && self.time() >= self.limit as u64 * 1_000_000 || self.is_silent()
    }

    fn is_silent(&self) -> bool {
        self.quiet as u64 >= if self.heard { SILENCE.0 } else { SILENCE.1 } * self.rate as u64 || self.drone.seconds >= DRONE
    }

    /// As [`Tune::play`], but the end is looked for only at the start of `out`.
    pub fn play(&mut self, out: &mut [[f32; 2]], waves: Option<&mut Waves>, to_end: bool) -> usize {
        if to_end && self.is_over() {
            return 0;
        }
        if !to_end && self.is_silent() && self.heard {
            // A short one, again and again.
            self.start(self.song);
        }
        self.settle();
        let rate = self.rate as u64;
        let cycles = (out.len() as u64 * self.clock() - self.phase).div_ceil(rate);
        self.phase = self.phase + cycles * rate - out.len() as u64 * self.clock();
        // Before its time is over it gets softer.
        let left = (self.limit as u64 * 1_000_000).saturating_sub(self.time()) as f32 / 1e6;
        let loud = if to_end && self.limit > 0 { (left / FADE as f32).min(1.0) } else { 1.0 };
        (0..cycles).for_each(|_| self.cycle());

        let count = self.board.chips.len();
        // The first one more on the left, the second one on the right, a third one in the middle.
        let apart = if count > 1 { self.width as f32 / 100.0 } else { 0.0 };
        let level = LOUDNESS * loud * if count == 3 { 0.7 } else { 1.0 };
        let mut most = vec![0.0f32; out.len()];
        for (chip, side) in self.board.chips.iter_mut().zip([-apart, apart, 0.0]) {
            chip.sid.clock_to(self.board.now);
            for ((to, most), s) in out.iter_mut().zip(&mut most).zip(chip.sid.take_samples()) {
                *most += s.abs();
                to[0] += s * level * (1.0 - side);
                to[1] += s * level * (1.0 + side);
            }
        }
        for s in most {
            let sounds = s > QUIET;
            self.heard |= sounds;
            self.quiet = if sounds { 0 } else { self.quiet.saturating_add(1) };
            self.drone.hear(s, self.rate);
        }
        let scopes = self.board.chips.iter_mut().flat_map(|c| &mut c.sid.scope.voices);
        match waves {
            Some(waves) => waves.put(scopes.map(|v| core::mem::take(v).into_iter().map(|s| (s >> 8) as i8))),
            None => scopes.for_each(Vec::clear),
        }
        out.len()
    }

    pub fn set_rate(&mut self, rate: u32) {
        if rate != self.rate {
            (self.rate, self.phase) = (rate, 0);
            let now = self.board.now;
            for chip in &mut self.board.chips {
                chip.sid.clock_to(now);
                chip.sid.set_sample_rate(rate);
                chip.sid.take_samples();
            }
        }
    }

    pub fn song(&self) -> usize {
        self.song
    }

    pub fn clock(&self) -> u64 {
        if self.board.ntsc { NTSC.0 } else { PAL.0 }
    }

    /// Microseconds since its start.
    pub fn time(&self) -> u64 {
        self.board.now * 1_000_000 / self.clock()
    }

    pub fn chips(&self) -> impl Iterator<Item = &Chip> {
        self.board.chips.iter().map(|c| &c.sid)
    }

    pub fn voice(&self, i: usize) -> Option<&Voice> {
        self.board.chips.get(i / 3).map(|c| &c.sid.voices[i % 3])
    }

    /// Hertz of an oscillator.
    pub fn hertz(&self, voice: &Voice) -> f32 {
        voice.freq as f32 * self.clock() as f32 / (1 << 24) as f32
    }

    /// The chip, the colour system, and how often its routine is called.
    pub fn about(&self) -> String {
        let (clock, cycles, lines) = if self.board.ntsc { NTSC } else { PAL };
        let timer = (self.board.cias[0].ta.latch as u32 + 1).max(1);
        let by_picture = if self.is_called() { !self.by_timer() } else { self.board.video[0x1A] & 1 != 0 };
        let calls = if by_picture { cycles * lines } else { timer };
        let model = self.board.chips[0].sid.model() == SidModel::Mos8580;
        format!("{}  {}  {} HZ", if model { "8580" } else { "6581" }, if self.board.ntsc { "NTSC" } else { "PAL" }, (clock as u32 + calls / 2) / calls)
    }

    /// The whole machine, packed.
    pub fn save(&self) -> Vec<u8> {
        let mut copy = self.clone();
        state::save(MachineKind::C64, |s| copy.fields(s))
    }

    /// False: it wasn't one of this file.
    pub fn load(&mut self, from: &[u8]) -> bool {
        let rate = self.rate;
        let is = state::load(from, MachineKind::C64, |s| self.fields(s)).is_ok() && self.song < self.tune.songs as usize && self.rate > 0;
        self.set_rate(rate);
        self.drone = Drone::default();
        is
    }

    fn fields(&mut self, s: &mut Snap) {
        let Self { tune: _, cpu, board, song, ready, due, phase, rate, quiet, heard, drone: _, model, muted, width, limit } = self;
        let Board { ram, chips, cias, video, now, line, cycle, ntsc: _, home } = board;
        cpu.field(s);
        s.bytes(ram.as_mut_slice());
        s.bytes(video);
        chips.iter_mut().for_each(|c| c.sid.field(s));
        cias.iter_mut().for_each(|c| c.field(s));
        now.field(s);
        [line, cycle, rate, quiet, muted].into_iter().for_each(|n| n.field(s));
        [ready, due, heard, home].into_iter().for_each(|b| b.field(s));
        [model, width].into_iter().for_each(|b| b.field(s));
        song.field(s);
        phase.field(s);
        limit.field(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with this program at $1000, called at its start, and once in a picture at `play`.
    fn file(program: &[u8], play: u16, flags: u16) -> Vec<u8> {
        let mut file = b"PSID".to_vec();
        for word in [2, 0x7C, 0x1000, 0x1000, play, 1, 1, 0, 0] {
            file.extend(u16::to_be_bytes(word));
        }
        file.resize(0x76, 0);
        file.extend(flags.to_be_bytes());
        file.extend([0; 4]);
        file.extend(program);
        file
    }

    /// What it has written to $C000 after some pictures.
    fn ran(program: &[u8], play: u16, flags: u16, cycles: u32) -> [u8; 4] {
        let mut sid = Sid::new(read(&file(program, play, flags)).unwrap().1, 48_000);
        (0..cycles).for_each(|_| sid.cycle());
        *sid.board.ram[0xC000..].first_chunk().unwrap()
    }

    #[test]
    fn is_called_once_in_a_picture() {
        // init: RTS; play: INC $C000, RTS.
        let program = [0x60, 0xEE, 0x00, 0xC0, 0x60];
        assert_eq!(ran(&program, 0x1001, 0b0100, 63 * 312 * 50 + 1000)[0], 50);
        // NTSC has shorter ones.
        assert_eq!(ran(&program, 0x1001, 0b1000, 65 * 263 * 60 + 1000)[0], 60);
    }

    /// Without a play routine the KERNAL's interrupt runs, 60 times a second, through the vector.
    #[test]
    fn the_kernals_interrupt() {
        // The vector to $1010, RTS; there INC $C000, JMP $EA31.
        let mut program = vec![0xA9, 0x10, 0x8D, 0x14, 0x03, 0x8D, 0x15, 0x03, 0x60];
        program.resize(16, 0);
        program.extend([0xEE, 0x00, 0xC0, 0x4C, 0x31, 0xEA]);
        assert_eq!(ran(&program, 0, 0, 985_249 + 2000)[0], 60);
    }

    /// Damaged ones: an error or odd sounds, never a panic, and never for ever.
    #[test]
    fn survives_damage() {
        let mut random = 1u32;
        let mut next = || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            random >> 8
        };
        for _ in 0..300 {
            let program: Vec<u8> = (0..300).map(|_| next() as u8).collect();
            let mut bad = file(&program, 0x1000 + (next() % 300) as u16, next() as u16 & !1);
            for _ in 0..next() % 4 {
                let at = next() as usize % 0x7C;
                bad[at] = next() as u8;
            }
            if let Ok((_, tune)) = read(&bad) {
                let mut sid = Sid::new(tune, 48_000);
                for _ in 0..5 {
                    sid.play(&mut [[0.0; 2]; 958], None, true);
                }
                sid.about();
            }
        }
        for len in 0..0x80 {
            let _ = read(&file(&[0x60], 0, 0)[..len.min(0x7D)]);
        }
        assert!(read(&file(&[0x60], 0, 1)).is_err());
    }

    /// The tunes of crates/emu-check, called in one of four ways.
    fn tunes(init: u16, play: u16, song: u16) -> SidTune {
        let mut file = file(include_bytes!("../../../emu-check/c64/tunes.bin"), play, 0b10_01_00);
        file[10..12].copy_from_slice(&init.to_be_bytes());
        file[14..16].copy_from_slice(&3u16.to_be_bytes());
        file[16..18].copy_from_slice(&song.to_be_bytes());
        // The third one goes by the timer.
        file[0x15] = 0b100;
        SidTune::parse(&file).unwrap()
    }

    /// What a chip is told in five seconds: when, which register, what.
    fn told(mut next: impl FnMut() -> [u8; 25]) -> Vec<(i64, usize, u8)> {
        let (mut all, mut old) = (Vec::new(), [0; 25]);
        for at in 0..5 * PAL.0 as i64 {
            let new = next();
            if new != old {
                all.extend((0..25).filter(|i| new[*i] != old[*i]).map(|i| (at, i, new[i])));
                old = new;
            }
        }
        all
    }

    /// The same as in badline's whole C64, which starts a tune in a way of its own.
    #[test]
    fn chips_are_told_the_same_as_in_a_whole_c64() {
        use badline_core::c64::{C64, Roms};
        let mut kernal = vec![0x60; 0x2000];
        KERNAL.iter().for_each(|(at, code)| kernal[*at as usize - 0xE000..][..code.len()].copy_from_slice(code));
        for (init, play, song) in [(0x1000, 0x1003, 1), (0x1000, 0x1003, 2), (0x1000, 0x1003, 3), (0x1006, 0, 1), (0x1009, 0, 1)] {
            let tune = tunes(init, play, song);
            let mut whole = C64::new(Roms::new(&[0; 0x2000], &kernal, &[0; 0x1000]).unwrap());
            whole.bus.write(0xD011, 0x1B);
            [(0xDC04, 0x25), (0xDC05, 0x40), (0xDC0D, 0x81), (0xDC0E, 0x11)].into_iter().for_each(|(at, value)| whole.bus.write(at, value));
            if play == 0 {
                // Its own routine before the tune takes 19 cycles.
                whole.run_cycles(312 * 63 - 19);
            }
            whole.start_sid_tune(&tune, song).unwrap();
            let theirs = told(|| {
                whole.tick();
                whole.bus.sid.regs()
            });
            let mut sid = Sid::new(Arc::new(tune), 48_000);
            let ours = told(|| {
                sid.cycle();
                sid.board.chips[0].sid.regs()
            });
            // The volume and the samples share the last one, the samples without a filter: which is first may differ.
            for (register, samples) in (0..25).map(|r| (r, false)).chain([(24, true)]) {
                let of = |all: &[(i64, usize, u8)]| {
                    let mut all: Vec<_> = all.iter().filter(|w| w.1 == register && (register < 24 || (w.2 < 16) == samples)).map(|w| (w.0, w.2)).collect();
                    all.dedup_by_key(|w| w.1);
                    all
                };
                // Only the player's chip is told a volume before the tune begins.
                let (ours, theirs) = (of(&ours[ours.iter().take_while(|w| w.0 == 0).count()..]), of(&theirs));
                assert!(ours.iter().map(|w| w.1).eq(theirs.iter().map(|w| w.1)), "{init:04x} {song}: register {register}, {} and {} times", ours.len(), theirs.len());
                // Theirs has that much to do before; a line in which the picture chip takes the bus may lie between, and a sample.
                let late = ours.iter().zip(&theirs).map(|(a, b)| b.0 - a.0);
                assert!(late.clone().all(|l| (-200..200).contains(&l)), "{init:04x} {song}: register {register}, {:?} to {:?} cycles later", late.clone().min(), late.max());
            }
        }
    }
}
