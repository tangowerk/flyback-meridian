//! Plays a film of `luneo_beam_scene::film` to its music: reads its data file from a card or a disk, in pieces between the other work, and then draws each picture
//! on the graphics chip for the moment in which it is seen. File and room lie in the guests' last four rooms, so only while no game is open; afterwards they are wiped.

use crate::audio::Audio;
use crate::card::{Shelf, User};
use crate::display::Display;
use crate::v3d::{Gpu, Progress, Work, finish};
use crate::{heap, mmu, println, restart, time};
use alloc::{boxed::Box, collections::VecDeque, string::String, vec, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_proto::Mode;
use luneo_beam_scene::film::{Film, Land, Moment, Mood, Script, Surface, Task};

pub const FIRST: usize = heap::GUESTS / 2;
/// The file may have so much of the memory, the rest is the room.
pub const FILE: usize = 88 << 20;
/// At a time from the card.
const PIECE: usize = 64 << 10;
pub const SIZE: [usize; 2] = [720, 288];

/// Shortest, sum, longest.
#[derive(Clone, Copy)]
pub struct Spread(pub u64, pub u64, pub u64);

impl Spread {
    pub const NONE: Self = Self(u64::MAX, 0, 0);

    pub fn add(&mut self, us: u64) {
        *self = Self(self.0.min(us), self.1 + us, self.2.max(us));
    }
}

/// Of the rooms from `FIRST` on, while `Loader` has them.
pub fn memory(from: usize, len: usize) -> &'static mut [u8] {
    let start = heap::start(FIRST);
    assert!(from + len <= heap::GUEST.end - start);
    // SAFETY: RAM of guests that aren't there (`Loader` has looked), and the callers let go of it before the next call for the same part.
    unsafe { core::slice::from_raw_parts_mut((start + from) as *mut u8, len) }
}

/// When all that was in it is over.
pub fn wipe() {
    // SAFETY: nobody runs there (`Loader` has looked), and nobody has a part of it any more.
    (FIRST..heap::GUESTS).for_each(|n| unsafe { heap::wipe(n) });
}

/// A data file on its way into `memory`. Whoever has it whole calls `wipe` in the end.
pub struct Loader {
    path: String,
    done: usize,
    began: u64,
}

impl Loader {
    pub fn new(path: &str) -> Self {
        Self { path: path.into(), done: 0, began: time::micros() }
    }

    /// The next piece. Ready: how many bytes there are, or why not.
    pub fn poll(&mut self, games: bool, shelf: &mut Shelf) -> Poll<Result<usize, &'static str>> {
        let answer = if games || heap::guests() < heap::GUESTS {
            Err("a game is open, or there is too little memory")
        } else {
            let mut piece = vec![0; PIECE];
            match ready!(shelf.at(User::Film, &self.path, |t, p| t.read(p, self.done as u64, &mut piece))) {
                Err(why) => {
                    println!("SCENE film: {why:?}");
                    Err("no such file")
                }
                Ok(0) => {
                    println!("SCENE film: {} KB in {} ms", self.done >> 10, (time::micros() - self.began) / 1000);
                    Ok(self.done)
                }
                Ok(got) if self.done + got <= FILE => {
                    memory(self.done, got).copy_from_slice(&piece[..got]);
                    self.done += got;
                    return Poll::Pending;
                }
                Ok(_) => Err("the file is too large"),
            }
        };
        if answer.is_err() && self.done > 0 {
            wipe();
        }
        Poll::Ready(answer)
    }
}

/// What to play: from where on and how long, in 1/100 s, and whether one hears it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Part {
    pub from: usize,
    pub length: usize,
    pub loud: bool,
    /// With the chip's MMU on, which only shows it the film's memory and the screen's pages.
    #[cfg(feature = "film-test")]
    pub map: bool,
}

#[derive(Default)]
pub struct Show {
    loading: Option<Loader>,
    /// The file lies there, so many bytes: `play` may begin.
    ready: Option<usize>,
    part: Part,
    /// What it is called in the log.
    line: String,
}

impl Show {
    /// `poll` loads it, then `play` plays it.
    #[cfg_attr(not(feature = "film-test"), expect(dead_code, reason = "how people start it isn't decided"))]
    pub fn start(&mut self, path: &str, part: Part, line: &str) {
        *self = Self { loading: Some(Loader::new(path)), ready: None, part, line: line.into() };
    }

    pub fn poll(&mut self, games: bool, shelf: &mut Shelf) {
        let Some(Poll::Ready(answer)) = self.loading.as_mut().map(|l| l.poll(games, shelf)) else { return };
        self.loading = None;
        match answer {
            Ok(file) => self.ready = Some(file),
            Err(why) => println!("SCENE {} = {why}", self.line),
        }
    }

    /// Plays what `poll` has loaded, to its end or until `stop`, which is asked about once a millisecond and has the network and the keys meanwhile.
    pub fn play(&mut self, gpu: &mut Gpu, display: &mut Display, audio: &mut Audio, stop: &mut dyn FnMut() -> bool) {
        let Some(file) = self.ready.take() else { return };
        // In the mode it is made for, and then back.
        let before = display.mode();
        let change = |display: &mut Display, mode| {
            display.set_mode(mode);
            display.finish()
        };
        let fits = before == Mode::SCART_576I50 || change(display, Mode::SCART_576I50);
        let answer = if fits { play(file, self.part, gpu, display, audio, stop) } else { Some("no 576i50") };
        if before != display.mode() && !change(display, before) {
            println!("SCENE play: the mode before doesn't come back");
        }
        wipe();
        println!("SCENE {} = {}", self.line, answer.unwrap_or("not drawn"));
    }
}

/// Metres the near materials reach.
pub const NEAR: f32 = 250.0;

/// A line of a field lies a quarter of the distance between two of them above or below the middle of its pixels: how far the picture is moved for it, of its height.
pub fn half_line(lower: bool) -> f32 {
    let lines = if lower { -0.25 } else { 0.25 };
    lines / SIZE[1] as f32
}

/// A frame of the music: all have the same length, 192 kbit/s at 48000 Hz.
const FRAME: usize = 576;
const SAMPLES: usize = 1152;
/// The first sound of the file comes so many samples late: the encoder's and the decoder's filters.
const LATE: i64 = 1105;
/// Frames before the first one that is heard: they take from the ones before them.
const WARM: usize = 8;
/// Samples that wait: 100 ms. The first ones wait as long: with less the buffer would take the later ones for a stream that begins anew.
const RESERVE: u16 = 4800;

/// The music, decoded a little ahead. It is the clock of the pictures, too.
struct Music<'a> {
    file: &'a [u8],
    decoder: Box<nanomp3_core::Decoder>,
    frame: usize,
    /// Position of a sample in the output, and which one of the piece it is.
    known: Option<(u32, i64)>,
    us: Spread,
    frames: u64,
}

impl<'a> Music<'a> {
    fn new(file: &'a [u8], from: f32) -> Self {
        let first = ((from * 48000.0) as i64 + LATE).max(0) as usize / SAMPLES;
        let mut music = Self { file, decoder: Box::new(nanomp3_core::Decoder::new()), frame: first.saturating_sub(WARM), known: None, us: Spread::NONE, frames: 0 };
        while music.frame < first {
            music.next();
        }
        music
    }

    fn next(&mut self) -> [[i16; 2]; SAMPLES] {
        let mut out = [[0; 2]; SAMPLES];
        let begin = time::micros();
        let at = self.frame * FRAME;
        // Some more, because it looks whether another one follows.
        if let Some(bytes) = self.file.get(at..(at + 4 * FRAME).min(self.file.len())) {
            _ = self.decoder.decode(bytes, out.as_flattened_mut());
        }
        self.frame += 1;
        self.frames += 1;
        self.us.add(time::micros() - begin);
        out
    }

    fn poll(&mut self, audio: &mut Audio) {
        if self.known.is_none() || audio.reserve() < i32::from(RESERVE) {
            let place = (self.frame * SAMPLES) as i64 - LATE;
            let samples = self.next();
            let position = audio.stream(&samples, RESERVE);
            self.known.get_or_insert((position, place));
        }
    }

    /// Which second of the piece is heard at a time.
    fn seconds(&self, audio: &mut Audio, us: u64) -> Option<f64> {
        let (position, place) = self.known?;
        let heard = audio.report()?.position.wrapping_sub(position) as i32 as i64;
        let ahead = us as i64 - time::micros() as i64;
        Some((heard + place) as f64 / 48000.0 + ahead as f64 / 1e6)
    }
}

/// A picture on its way: for which vsync, on which page, its passes, which of them the chip draws, and when it began.
struct Drawing {
    seq: u32,
    page: usize,
    tasks: Vec<Task>,
    at: usize,
    chip: u64,
}

/// Plays a part of the film to its music: each field is drawn for the moment in which it is seen. Nothing else runs meanwhile.
fn play(file: usize, part: Part, gpu: &mut Gpu, display: &mut Display, audio: &mut Audio, stop: &mut dyn FnMut() -> bool) -> Option<&'static str> {
    let Part { from, length, loud, .. } = part;
    let mode = display.mode();
    let interlaced = mode.timing().interlaced;
    let (width, height) = (display.fb.width, display.fb.height);
    let lines = if interlaced { height / 2 } else { height };
    if [width, lines] != SIZE {
        return Some("only at 720 x 288 or 720 x 576 interlaced");
    }
    if !gpu.take() {
        return Some("no graphics chip");
    }
    let start = heap::start(FIRST);
    let (data, room) = (&*memory(0, file), memory(FILE, heap::GUEST.end - start - FILE));
    let Some(mut film) = Film::new(data, start as u32, room, (start + FILE) as u32, SIZE) else { return Some("a damaged file") };
    mmu::clean_invalidate(start, heap::GUEST.end - start);
    display.fb.flush();
    #[cfg(feature = "film-test")]
    let map = part.map.then(|| {
        let mut map = crate::chip_map::Map::new();
        map.open(start, start..heap::GUEST.end, true);
        let screen = display.fb.address() & !4095..(display.fb.address() + display.fb.bytes()).next_multiple_of(4096);
        map.open(screen.start, screen, true);
        println!("SCENE map: on {}", map.enter());
        map
    });
    let (land, Some(light)) = (film.land(NEAR), film.light()) else { return Some("the file has no light") };
    let moon = film.moon();
    let Some(script) = Script::read(&data[film.data().scene.clone()]) else { return Some("the file has no scenes") };
    let usual = Mood { six_bits: mode.is_scart(), ..Moment::usual(land, light).mood };
    let (from, length) = (from as f32 / 100.0, length as f32 / 100.0);

    let before = audio.hush(None);
    if loud {
        audio.hush(Some(before));
    }
    audio.silence();
    let mut music = Music::new(&data[film.data().music.clone()], from);
    (music.us, music.frames) = (Spread::NONE, 0);
    _ = (audio.gaps(), audio.away());
    let missing = audio.missing();

    let mut sync = loop {
        if let Some(v) = display.vsync() {
            break v;
        }
        audio.poll();
        restart::watchdog();
    };
    let end = time::micros() + (length * 1e6) as u64 + 500_000;
    let first = sync.seq;
    let (mut cpu, mut chip, mut pictures, mut late, mut old, mut last) = (Spread::NONE, Spread::NONE, 0u64, 0u32, 0u32, sync.seq);
    let mut slow: Vec<(u32, u32)> = Vec::new();
    let mut waiting: VecDeque<(u32, usize)> = VecDeque::new();
    let mut drawing: Option<Drawing> = None;
    let (mut failed, mut stopped, mut asked) = (false, false, 0);
    // Time of the first and of the last picture, by the music and by the clock of the chip.
    let mut times: Option<[(f64, u64); 2]> = None;
    while time::micros() < end {
        restart::watchdog();
        music.poll(audio);
        audio.poll();
        if time::micros() >= asked {
            asked = time::micros() + 1000;
            if stop() {
                stopped = true;
                break;
            }
        }
        let mut now = false;
        if let Some(v) = display.vsync() {
            (sync, now) = (v, true);
        }
        // What is to be seen after the next vsync may be shown from now on.
        while waiting.front().is_some_and(|(seq, _)| seq.wrapping_sub(sync.seq) as i32 <= 0) {
            waiting.pop_front();
        }
        if let Some((_, page)) = waiting.pop_front_if(|(seq, _)| *seq == sync.seq.wrapping_add(1)) {
            display.present(page);
        } else if now && pictures > 0 && display.presented() == sync.page {
            // Too late for the next field: it gets the lines of this one, and not what the page had before.
            old += 1;
            if interlaced {
                let lower = usize::from(sync.lower_field);
                for y in 0..lines {
                    let (has, wants) = (y * 2 + lower, y * 2 + 1 - lower);
                    mmu::clean_invalidate(display.fb.page_address(sync.page) + has * display.fb.pitch, width * 4);
                    display.fb.copy_line_within(sync.page, has, wants);
                }
                display.fb.show_lines(sync.page, 0, height);
            }
        }
        match (gpu.poll(), &mut drawing) {
            (Progress::Failed, _) => {
                failed = true;
                break;
            }
            (Progress::Busy, _) => {}
            (Progress::Done, Some(d)) => {
                if d.at > 0 {
                    d.chip += gpu.took();
                }
                if let Some(task) = d.tasks.get(d.at) {
                    d.at += 1;
                    gpu.begin(Work { bin: task.commands.bin, render: task.commands.render, lists: task.lists, more: task.more, state: task.state });
                    continue;
                }
                chip.add(d.chip);
                pictures += 1;
                let mut seq = d.seq;
                while seq.wrapping_sub(sync.seq) as i32 <= 0 {
                    // Its lines fit every other field.
                    seq = seq.wrapping_add(1 + u32::from(interlaced));
                    late += u32::from(seq.wrapping_sub(sync.seq) as i32 > 0);
                }
                if d.chip > 16_000 && slow.len() < 2000 {
                    slow.push((d.seq.wrapping_sub(first), d.chip as u32));
                }
                last = seq;
                waiting.push_back((seq, d.page));
                drawing = None;
            }
            (Progress::Done, None) => {
                let taken: Vec<usize> = waiting.iter().map(|w| w.1).collect();
                let Some(page) = display.free_page_but(&taken) else { continue };
                let next = sync.seq.wrapping_add(1);
                let seq = if last.wrapping_sub(sync.seq) as i32 > 0 { last.wrapping_add(1) } else { next };
                let ahead = seq.wrapping_sub(sync.seq);
                let Some(seconds) = music.seconds(audio, sync.time_us + u64::from(ahead) * u64::from(sync.period_ns) / 1000) else { continue };
                let seen = (seconds, sync.time_us + u64::from(ahead) * u64::from(sync.period_ns) / 1000);
                times.get_or_insert([seen; 2])[1] = seen;
                let lower = interlaced && sync.lower_field ^ (ahead & 1 == 1);
                let begin = time::micros();
                let mut what = script.at(seconds as f32, &usual, &land, moon.as_ref());
                if interlaced {
                    what.camera.down = half_line(lower);
                }
                let (step, first_line) = if interlaced { (2, usize::from(lower)) } else { (1, 0) };
                display.fb.give_to_chip(page);
                let pitch = display.fb.pitch;
                let to = Surface::page((display.fb.page_address(page) + first_line * pitch) as u32, width, lines, pitch * step);
                let Some((tasks, written, _)) = film.write(&data[film.heights()], room, &what, to) else {
                    failed = true;
                    break;
                };
                for (from, len) in written {
                    mmu::clean(start + FILE + from, len);
                }
                cpu.add(time::micros() - begin);
                drawing = Some(Drawing { seq, page, tasks, at: 0, chip: 0 });
            }
        }
    }
    finish(gpu);
    #[cfg(feature = "film-test")]
    if map.is_some() {
        println!("SCENE map: {:?}", crate::chip_map::violation());
        crate::chip_map::leave();
    }
    audio.silence();
    audio.hush(Some(before));
    let fields = sync.seq.wrapping_sub(first);
    println!("SCENE play {mode}: {pictures} pictures in {fields} fields, {old} fields without a new one, {late} pictures late");
    println!("SCENE play: us least/middle/most: cpu {}/{}/{} chip {}/{}/{}", cpu.0, cpu.1 / pictures.max(1), cpu.2, chip.0, chip.1 / pictures.max(1), chip.2);
    println!("SCENE play: music {}/{}/{} us for each of {} frames of 24 ms; gaps {}, away {}, missing {}", music.us.0, music.us.1 / music.frames.max(1), music.us.2, music.frames, audio.gaps(), audio.away(), audio.missing().wrapping_sub(missing));
    if let Some([(a, at), (b, till)]) = times {
        println!("SCENE play: from {a:.3} to {b:.3} s of the music, {:.1} ms more than the clock", (b - a) * 1000.0 - (till - at) as f64 / 1000.0);
    }
    // One line for each second in which pictures took long.
    for second in slow.chunk_by(|a, b| a.0 / 50 == b.0 / 50) {
        let most = second.iter().map(|s| s.1).max().unwrap_or(0);
        println!("SCENE play: at {:.1} s {} pictures over 16 ms, up to {most} us", from + second[0].0 as f32 / 50.0, second.len());
    }
    Some(if failed { "the graphics chip gave up" } else if stopped { "stopped" } else { "played" })
}
