//! Tries the film (`luneo_beam_scene::film`), for kernels with test-keys: reads its data file from a card or a disk, in pieces between the other work, and then draws.
//! File and room lie in the guests' last four rooms, so only while no game is open; afterwards they are wiped.

use crate::audio::Audio;
use crate::card::{Shelf, User};
use crate::display::Display;
use crate::scene::{PICTURE, Spread, finish};
use crate::v3d::{Gpu, Progress, Work};
use crate::{heap, mmu, println, restart, time};
use alloc::{boxed::Box, collections::VecDeque, string::String, vec, vec::Vec};
use core::{sync::atomic::Ordering::Relaxed, task::Poll};
use luneo_beam_proto::Mode;
use luneo_beam_scene::film::{Film, Land, Moment, Mood, Script, Surface};
use luneo_beam_scene::{Camera, Place, v3};

const FIRST: usize = heap::GUESTS / 2;
/// The file may have so much of the memory, the rest is the room.
const FILE: usize = 88 << 20;
/// At a time from the card.
const PIECE: usize = 64 << 10;
const SIZE: [usize; 2] = [720, 288];
const LONGEST_US: u64 = 6_000_000;
const PAGE: usize = 4096;

#[derive(Default)]
pub struct Show {
    /// Path, bytes read, picture to draw, how many times, and when it began.
    loading: Option<(String, usize, usize, usize, u64)>,
    /// Percent: air, exposure, contrast, saturation, bloom. 0: as it is.
    look: [usize; 5],
    /// `weave|PATH|VIEW`: both fields of the same moment, each in its own lines of one picture with twice as many.
    weave: bool,
    /// `reel|PATH|VIEW|COUNT`: so many of them, 1/50 s from one to the next, behind each other in the rooms of the other guests, for a recording.
    reel: bool,
    /// Instead: from where on and how long it plays, in 1/100 s, and whether one hears it.
    playing: Option<(usize, usize, bool)>,
    /// The file lies there, so many bytes: `play` may begin.
    ready: Option<usize>,
    line: String,
}

fn memory(from: usize, len: usize) -> &'static mut [u8] {
    let start = heap::start(FIRST);
    assert!(from + len <= heap::GUEST.end - start);
    // SAFETY: RAM of guests that aren't there (`poll` has looked), and the callers let go of it before the next call for the same part.
    unsafe { core::slice::from_raw_parts_mut((start + from) as *mut u8, len) }
}

impl Show {
    /// VIEW from 1000 on: what the scene file shows at a hundredth of so many seconds.
    /// `film|PATH|VIEW|COUNT|AIR|EXPOSURE|CONTRAST|SATURATION|BLOOM`: loads the file and draws that view so many times, for `scene::part`. True if it was this.
    pub fn ask(&mut self, line: &str) -> bool {
        let Some((what @ ("film" | "play" | "weave" | "reel"), rest)) = line.split_once('|') else { return false };
        let plays = what == "play";
        self.weave = what == "weave" || what == "reel";
        self.reel = what == "reel";
        let mut parts = rest.split('|');
        let path = parts.next().unwrap_or("").into();
        let [view, count] = core::array::from_fn(|_| parts.next().and_then(|n| n.parse().ok()).unwrap_or(0));
        self.look = core::array::from_fn(|_| parts.next().and_then(|n| n.parse().ok()).unwrap_or(0));
        // `play|PATH|FROM|LENGTH|LOUD`, in 1/100 s.
        self.playing = plays.then_some((view, count, self.look[0] == 1));
        self.line = line.into();
        self.loading = Some((path, 0, view, count, time::micros()));
        true
    }

    /// Plays what `poll` has loaded, to its end or until `stop`, which is asked about once a millisecond and has the network and the keys meanwhile.
    pub fn play(&mut self, gpu: &mut Gpu, display: &mut Display, audio: &mut Audio, stop: &mut dyn FnMut() -> bool) {
        let (Some(file), Some(what)) = (self.ready.take(), self.playing) else { return };
        // In the mode it is made for, and then back.
        let before = display.mode();
        let change = |display: &mut Display, mode| {
            display.set_mode(mode);
            display.finish()
        };
        let fits = before == Mode::SCART_576I50 || change(display, Mode::SCART_576I50);
        let answer = if fits { play(file, what, gpu, display, audio, stop) } else { Some("no 576i50") };
        if before != display.mode() && !change(display, before) {
            println!("SCENE play: the mode before doesn't come back");
        }
        // SAFETY: nobody runs there, and all that was in it is over.
        (FIRST..heap::GUESTS).for_each(|n| unsafe { heap::wipe(n) });
        println!("SCENE {} = {}", self.line, answer.unwrap_or("not drawn"));
    }

    pub fn poll(&mut self, games: bool, shelf: &mut Shelf, gpu: &mut Gpu) {
        let Some((path, done, view, count, began)) = &mut self.loading else { return };
        let answer = if games || heap::guests() < heap::GUESTS {
            "a game is open, or there is too little memory"
        } else {
            let mut piece = vec![0; PIECE];
            let from = *done;
            match shelf.at(User::Test, path, |t, p| t.read(p, from as u64, &mut piece)) {
                Poll::Pending => return,
                Poll::Ready(Err(why)) => {
                    println!("SCENE film: {why:?}");
                    "no such file"
                }
                Poll::Ready(Ok(got)) if from + got <= FILE => {
                    memory(from, got).copy_from_slice(&piece[..got]);
                    *done += got;
                    if got > 0 {
                        return;
                    }
                    let us = time::micros() - *began;
                    println!("SCENE film: {} KB in {} ms", *done >> 10, us / 1000);
                    match self.playing {
                        Some(_) => {
                            self.ready = Some(*done);
                            self.loading = None;
                            return;
                        }
                        None => draw(*done, *view, *count, self.look, (self.weave, self.reel), gpu),
                    }
                    .unwrap_or("not drawn")
                }
                Poll::Ready(Ok(_)) => "the file is too large",
            }
        };
        if *done > 0 {
            // SAFETY: nobody runs there, and all that was in it is over.
            (FIRST..heap::GUESTS).for_each(|n| unsafe { heap::wipe(n) });
        }
        println!("SCENE {} = {answer}", self.line);
        self.loading = None;
    }
}

/// Places to try it from: eye, what it looks at, the ship.
const VIEWS: [[f32; 9]; 4] = [
    [2600.0, 330.0, 4300.0, -900.0, 260.0, 0.0, 2535.0, 335.0, 4240.0],
    [3000.0, 420.0, 2500.0, -2000.0, 100.0, -1500.0, 2900.0, 415.0, 2440.0],
    [1200.0, 120.0, 3800.0, -1500.0, 200.0, 500.0, 1130.0, 122.0, 3760.0],
    // Back towards the sun.
    [-500.0, 260.0, 1000.0, -4000.0, 700.0, -1400.0, -590.0, 270.0, 950.0],
];

/// Metres the near materials reach.
const NEAR: f32 = 250.0;
/// Views from here on are times.
const TIMES: usize = 1000;

type Light = (luneo_beam_scene::V3, [f32; 3], [f32; 3]);

fn moment(land: Land, (to_sun, sun, sky): Light, view: usize, seconds: f32, look: [usize; 5]) -> Moment {
    let [ex, ey, ez, tx, ty, tz, sx, sy, sz] = VIEWS[view % VIEWS.len()];
    let (eye, to) = (v3(ex, ey, ez), v3(tx, ty, tz));
    let or = |i: usize, usual: f32| if look[i] == 0 { usual } else { look[i] as f32 / 100.0 };
    let mood = Mood {
        to_sun, sun, night: 0.0, sky, air: or(0, 0.5), zenith: [0.07, 0.15, 0.36], cloud: 0.9,
        sea: [0.006, 0.022, 0.03], calm: 5.0, glow: [4.0, 10.0, 1000.0, 0.0], windows: 0.0, lamps: 0.0, stars: 0.0, grade: [or(1, 0.48), or(2, 0.45), or(3, 1.12), or(4, 0.18)], tint: [1.0; 3], streaks: 0.12,
        shadows: [0.0, 0.004, 0.012], shown: 1.0, veil: [0.0; 3], six_bits: false,
    };
    let ship = Place::along(v3(sx, sy, sz), to - eye, 0.12);
    Moment { camera: Camera::looking(eye, to, 0.75, 0.5), seconds, mood, land, ship: Some(ship), legs: 0.0, dust: None, fire: 0.0, rush: 0.0 }
}

/// A line of a field lies a quarter of the distance between two of them above or below the middle of its pixels: how far the picture is moved for it, of its height.
fn half_line(lower: bool) -> f32 {
    let lines = if lower { -0.25 } else { 0.25 };
    lines / SIZE[1] as f32
}

fn draw(file: usize, view: usize, count: usize, look: [usize; 5], (weave, reel): (bool, bool), gpu: &mut Gpu) -> Option<&'static str> {
    if !gpu.take() {
        return Some("no graphics chip");
    }
    let start = heap::start(FIRST);
    let (data, room) = (&*memory(0, file), memory(FILE, heap::GUEST.end - start - FILE));
    let begin = time::micros();
    let Some(mut film) = Film::new(data, start as u32, room, (start + FILE) as u32, SIZE) else { return Some("a damaged file") };
    mmu::clean_invalidate(start, heap::GUEST.end - start);
    println!("SCENE film: made in {} ms", (time::micros() - begin) / 1000);
    let (count, fields) = if reel { (count.max(1) * 2, 2) } else if weave { (2, 2) } else { (count.max(1), 1) };
    let bytes = SIZE[0] * SIZE[1] * 4 * fields;
    let all = if reel { bytes * (count / 2) } else { bytes };
    if reel {
        // Those rooms are empty: no game is open.
        if all > start - heap::GUEST.start {
            return Some("too many pictures");
        }
        mmu::clean_invalidate(heap::GUEST.start, all);
        PICTURE[0].store(heap::GUEST.start, Relaxed);
    } else if PICTURE[0].load(Relaxed) < PAGE || heap::GUEST.contains(&PICTURE[0].load(Relaxed)) {
        let pixels: &'static mut [u32] = Vec::leak(vec![0; crate::scene::LARGEST / 4 + 1024]);
        PICTURE[0].store((pixels.as_ptr() as usize).next_multiple_of(4096), Relaxed);
    }
    PICTURE[1].store(all, Relaxed);
    let page = |field: usize| Surface::page((PICTURE[0].load(Relaxed) + field / fields * bytes + field % fields * SIZE[0] * 4) as u32, SIZE[0], SIZE[1], SIZE[0] * 4 * fields);
    let land = film.land(NEAR);
    let Some(light) = film.light() else { return Some("the file has no light") };
    let moon = film.moon();
    let script = Script::read(&data[film.data().scene.clone()]).filter(|_| view >= TIMES || reel);
    let (mut cpu, mut all, mut done, begin) = (Spread::NONE, Spread::NONE, 0u64, time::micros());
    let mut each: Vec<[u64; 2]> = Vec::new();
    while done < count as u64 && time::micros() < begin + LONGEST_US {
        let now = time::micros();
        let (passed, field) = if weave { ((done / 2) as f32 * 0.02, done as usize) } else { (done as f32 * 0.02, 0) };
        let usual = moment(land, light, view, passed, look);
        let mut what = script.as_ref().map_or(usual, |s| s.at(view as f32 / 100.0 + passed, &usual.mood, &land, moon.as_ref()));
        if weave {
            what.camera.down = half_line(field % 2 == 1);
        }
        let page = page(field);
        let (tasks, written, counts) = film.write(data, room, &what, page)?;
        // Nothing of the old picture may go from the cache over the new one, and nothing of the old one may be read from there.
        let whole = (PICTURE[0].load(Relaxed) + field / fields * bytes, bytes);
        mmu::clean_invalidate(whole.0, whole.1);
        for (from, len) in written {
            mmu::clean(start + FILE + from, len);
        }
        cpu.add(time::micros() - now);
        each.resize(tasks.len(), [0; 2]);
        let mut us = 0;
        for (task, sum) in tasks.iter().zip(&mut each) {
            gpu.begin(Work { bin: task.commands.bin, render: task.commands.render, lists: task.lists, more: task.more, state: task.state });
            if !finish(gpu) {
                return Some("the graphics chip gave up");
            }
            let binned = gpu.binned().0;
            *sum = [sum[0] + binned, sum[1] + gpu.took() - binned];
            us += gpu.took();
        }
        mmu::clean_invalidate(whole.0, whole.1);
        all.add(us);
        if done == 0 {
            println!("SCENE film: {counts:?}, {} KB written, first picture {} us of the CPU", written[0].1 >> 10, cpu.0);
        }
        done += 1;
        restart::watchdog();
    }
    for (i, [bin, render]) in each.iter().enumerate() {
        println!("SCENE film pass {i}: bin {} render {}", bin / done, render / done);
    }
    println!("SCENE film: {done} pictures, us least/middle/most: cpu {}/{}/{} chip {}/{}/{}", cpu.0, cpu.1 / done, cpu.2, all.0, all.1 / done, all.2);
    Some("done")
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
    tasks: Vec<luneo_beam_scene::film::Task>,
    at: usize,
    chip: u64,
}

/// Plays a part of the film to its music: each field is drawn for the moment in which it is seen. Nothing else runs meanwhile.
fn play(file: usize, (from, length, loud): (usize, usize, bool), gpu: &mut Gpu, display: &mut Display, audio: &mut Audio, stop: &mut dyn FnMut() -> bool) -> Option<&'static str> {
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
    let (land, Some(light)) = (film.land(NEAR), film.light()) else { return Some("the file has no light") };
    let moon = film.moon();
    let Some(script) = Script::read(&data[film.data().scene.clone()]) else { return Some("the file has no scenes") };
    let usual = Mood { six_bits: mode.is_scart(), ..moment(land, light, 0, 0.0, [0; 5]).mood };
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
                let pitch = display.fb.pitch;
                let to = Surface::page((display.fb.page_address(page) + first_line * pitch) as u32, width, lines, pitch * step);
                let Some((tasks, written, _)) = film.write(data, room, &what, to) else {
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
