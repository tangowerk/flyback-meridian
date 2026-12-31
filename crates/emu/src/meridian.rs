//! "Meridian comes home", the film of `crates/scene` as an app: it is drawn on the graphics chip while one sees it, a field for every 50th of a second.
//!
//! All it needs is in the data behind its program (`DATA`), in pieces. When those for the first scenes are there it begins, and the others come while it
//! plays. For each picture three processors have work: one waits for the chip, one writes the lists for the next picture, and one unpacks and decodes music.

use alloc::{boxed::Box, collections::VecDeque, string::String, vec, vec::Vec};
use core::cell::RefCell;
use core::ops::Range;

use luneo_beam_scene::film::pieces::{HEAD, Pieces};
use luneo_beam_scene::film::{Film, Land, Moment, Mood, Moon, Script, Surface, Task};

use crate::crew::Chip;
use crate::inside::{Value, Values};
use crate::state::{self, Reader};
use crate::wish::DATA;
use crate::{Crew, Draw, Error, Field, Input, Inside, Keys, Machine, Pad, Progress, Told, Video, Wish};

const STATE: &[u8; 4] = b"MER1";
const WIDTH: usize = 720;
const LINES: usize = 288;
/// Fields a second.
const FIELDS: u32 = 50;
/// The last one: after the music.
const END: u32 = 8960;
const PAGE: usize = 4096;
/// Bytes of all of it when unpacked, at most.
const MOST: usize = 88 << 20;
/// Of the file, waiting to be unpacked.
const WAITING: usize = 1 << 20;
/// Metres the near materials reach.
const NEAR: f32 = 250.0;
/// Without the chip, and in words for a person.
/// Microseconds that a picture takes at least, nearly as long as the longest ones: the sound comes with it, and after a cut from a picture of 6 ms to one of 18 it
/// would come later than what is in reserve lasts.
const STEADY: u64 = 17_000;
const NO_CHIP: &str = "It needs the graphics chip of a Raspberry Pi 4";

/// Memory that begins with a whole page.
struct Pages {
    bytes: Vec<u8>,
    first: usize,
    len: usize,
}

impl Pages {
    fn new(len: usize) -> Self {
        let bytes = vec![0; len + PAGE];
        let first = bytes.as_ptr().align_offset(PAGE);
        Self { bytes, first, len }
    }

    fn all(&mut self) -> &mut [u8] {
        &mut self.bytes[self.first..self.first + self.len]
    }

    /// For the chip.
    fn address(&self) -> u32 {
        address(&self.bytes[self.first..])
    }
}

/// The chip sees the lowest 32 bits.
fn address<T>(memory: &[T]) -> u32 {
    memory.as_ptr() as usize as u32
}

fn share<T>(chip: &dyn Chip, memory: &[T]) {
    let from = memory.as_ptr() as usize;
    chip.share(from..from + size_of_val(memory));
}

/// The music, decoded a little ahead: 48000 samples a second, each frame of the file has the same size (192 kbit/s).
struct Music {
    decoder: Box<nanomp3_core::Decoder>,
    frame: usize,
    pcm: VecDeque<[i16; 2]>,
    /// Between two samples of the piece, of 65536.
    part: u32,
}

/// Bytes of a frame, and samples.
const FRAME: usize = 576;
const SAMPLES: usize = 1152;
/// The first sound of the file comes so many samples late: the encoder's and the decoder's filters.
const LATE: usize = 1105;
/// Frames before the first one that is heard: they take from the ones before them.
const WARM: usize = 8;
const RATE: u32 = 48_000;
/// Samples of the piece for a field.
const EACH: usize = (RATE / FIELDS) as usize;
/// Around the ones between which one lies.
const AROUND: usize = 3;

impl Music {
    /// `field`: the first one that is heard.
    fn new(file: &[u8], field: u32) -> Self {
        let at = field as usize * EACH + LATE;
        let first = at / SAMPLES;
        let mut new = Self { decoder: Box::new(nanomp3_core::Decoder::new()), frame: first.saturating_sub(WARM), pcm: VecDeque::new(), part: 0 };
        while new.frame <= first {
            new.pcm.clear();
            new.decode(file);
        }
        new.pcm.drain(..at % SAMPLES);
        new
    }

    /// Of the file, for so many samples more: the decoder looks whether other frames follow.
    fn needs(&self) -> Range<usize> {
        self.frame * FRAME..(self.frame + 6) * FRAME
    }

    fn decode(&mut self, file: &[u8]) {
        let mut out = [0i16; SAMPLES * 2];
        let at = self.frame * FRAME;
        if let Some(bytes) = file.get(at..(at + 4 * FRAME).min(file.len())) {
            _ = self.decoder.decode(bytes, &mut out);
        }
        self.frame += 1;
        self.pcm.extend(out.as_chunks::<2>().0);
    }

    /// Enough for the next field.
    fn fill(&mut self, file: &[u8]) {
        while self.pcm.len() < EACH + SAMPLES {
            self.decode(file);
        }
    }

    /// A field's worth of it with `rate` samples a second, which is nearly its own: whoever listens is a little faster or slower.
    fn take(&mut self, rate: u32, sound: &mut Vec<[i16; 2]>) {
        let step = (u64::from(RATE) << 16).checked_div(u64::from(rate)).unwrap_or(0) as u32;
        let count = if step == 0 { 0 } else { ((EACH as u64) << 16).saturating_sub(u64::from(self.part)).div_ceil(u64::from(step)) };
        for i in 0..count {
            let place = u64::from(self.part) + i * u64::from(step);
            let (at, t) = ((place >> 16) as usize, (place & 0xFFFF) as f32 / 65536.0);
            let near: [[i16; 2]; AROUND + 1] = core::array::from_fn(|n| self.pcm.get(at + n).copied().unwrap_or_default());
            sound.push(core::array::from_fn(|side| {
                let [a, b, c, d] = near.map(|s| f32::from(s[side]));
                // Through four samples (Catmull and Rom).
                (b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))) as i16
            }));
        }
        self.part = if step == 0 { 0 } else { (u64::from(self.part) + count * u64::from(step) - ((EACH as u64) << 16)) as u32 };
        self.pcm.drain(..EACH.min(self.pcm.len()));
    }
}

/// The data on its way in.
struct Reading {
    /// Bytes of the file that have come, and those that nobody has unpacked yet.
    read: u64,
    waiting: Vec<u8>,
    pieces: Option<Pieces>,
    asked: bool,
}

/// What is there as soon as it can begin.
struct Scenes {
    film: Film,
    heights: Range<usize>,
    music: Range<usize>,
    script: Script,
    land: Land,
    mood: Mood,
    moon: Option<Moon>,
}

/// The lists for a field, and into which picture they draw.
struct Written {
    field: u32,
    page: u32,
    tasks: Vec<Task>,
}

/// Everything that a picture changes.
struct Work {
    reading: Reading,
    file: Pages,
    room: Pages,
    scenes: Option<Box<Scenes>>,
    music: Option<Music>,
    next: Option<Written>,
    /// The two pictures of the app, as it was given them: the next one goes into the one that isn't shown.
    pages: [u32; 2],
    /// When this picture has begun.
    begun: u64,
    trouble: Option<String>,
}

pub struct Meridian {
    work: RefCell<Work>,
    field: u32,
    progress: Progress,
    rate: u32,
    /// Everything was let go since the start: from then on it ends the film.
    armed: bool,
}

fn damaged() -> String {
    "Its data is damaged".into()
}

impl Reading {
    fn new() -> Self {
        Self { read: 0, waiting: Vec::new(), pieces: None, asked: false }
    }

    /// Looks at the head, as soon as it is there: how large everything is.
    fn begin(&mut self) -> Result<Option<usize>, String> {
        let Some(head) = self.waiting.get(..HEAD) else { return Ok(None) };
        let table = Pieces::table(head).ok_or_else(damaged)?;
        if self.waiting.len() < table {
            return Ok(None);
        }
        let pieces = Pieces::read(&self.waiting, MOST).ok_or_else(damaged)?;
        self.waiting.drain(..table);
        let size = pieces.size;
        self.pieces = Some(pieces);
        Ok(Some(size))
    }

    /// The next piece: how many bytes it has here, if all of them have come.
    fn next(&self) -> Option<usize> {
        self.pieces.as_ref()?.next().map(|(_, packed)| packed).filter(|n| *n <= self.waiting.len())
    }

    fn is_whole(&self) -> bool {
        self.pieces.as_ref().is_some_and(Pieces::is_whole)
    }

    fn has(&self, part: Range<usize>) -> bool {
        self.pieces.as_ref().is_some_and(|p| p.has(&part))
    }

    /// Unpacks one more, if there is one. `before` and `after` are the file but for `gap`, where none may go. `chip` has to see it.
    fn unpack(&mut self, before: &mut [u8], gap: &Range<usize>, after: &mut [u8], chip: Option<&dyn Chip>) -> Result<bool, String> {
        let (Some(packed), Some(pieces)) = (self.next(), &mut self.pieces) else { return Ok(false) };
        let place = pieces.place().unwrap_or_default();
        let to = if place.end <= gap.start { before.get_mut(place) } else { place.start.checked_sub(gap.end).and_then(|at| after.get_mut(at..at + place.len())) };
        let to = to.ok_or_else(damaged)?;
        pieces.take(&self.waiting[..packed], to).ok_or_else(damaged)?;
        if let Some(chip) = chip {
            share(chip, to);
        }
        self.waiting.drain(..packed);
        Ok(true)
    }
}

impl Scenes {
    fn new(file: &mut Pages, room: &mut Pages) -> Option<Self> {
        let (file_at, room_at) = (file.address(), room.address());
        let file = &*file.all();
        let film = Film::new(file, file_at, room.all(), room_at, [WIDTH, LINES])?;
        let data = film.data();
        let (scene, music) = (data.scene.clone(), data.music.clone());
        let land = film.land(NEAR);
        Some(Self { heights: film.heights(), music, script: Script::read(&file[scene])?, land, mood: Moment::usual(land, film.light()?).mood, moon: film.moon(), film })
    }

    /// Whether the upper lines are drawn in this field, or the lower ones.
    fn is_lower(field: u32) -> bool {
        field % 2 == 1
    }

    fn moment(&self, field: u32) -> Moment {
        let mut moment = self.script.at(field as f32 / FIELDS as f32, &self.mood, &self.land, self.moon.as_ref());
        // A line of a field lies a quarter of the distance between two of them above or below the middle of its pixels.
        moment.camera.down = if Self::is_lower(field) { -0.25 } else { 0.25 } / LINES as f32;
        moment
    }

    /// In space it only needs what comes first.
    fn needs_all(&self, field: u32) -> bool {
        self.moment(field).land.planet[3] <= 0.0
    }

    fn write(&mut self, field: u32, heights: &[u8], room: &mut [u8], page: u32, chip: &dyn Chip) -> Option<Written> {
        let moment = self.moment(field);
        let (tasks, written, _) = self.film.write(heights, room, &moment, Surface::page(page, WIDTH, LINES, WIDTH * 4))?;
        written.into_iter().filter_map(|(from, len)| room.get(from..from + len)).for_each(|part| share(chip, part));
        Some(Written { field, page, tasks })
    }
}

fn draw(chip: &dyn Chip, tasks: &[Task]) {
    let jobs: Vec<_> = tasks.iter().map(|t| Draw { bin: t.commands.bin, render: t.commands.render, lists: t.lists, more: t.more, state: t.state }).collect();
    chip.draw(&jobs);
}

/// The file without `gap`, and that.
fn split<'a>(file: &'a mut [u8], gap: &Range<usize>) -> (&'a mut [u8], &'a [u8], &'a mut [u8]) {
    let (before, rest) = file.split_at_mut(gap.start);
    let (part, after) = rest.split_at_mut(gap.len());
    (before, part, after)
}

impl Work {
    fn new() -> Self {
        Self { reading: Reading::new(), file: Pages::new(0), room: Pages::new(0), scenes: None, music: None, next: None, pages: [0; 2], begun: 0, trouble: None }
    }

    /// Until it can begin. True: it can.
    fn prepare(&mut self, crew: &dyn Crew) -> Result<bool, String> {
        if self.scenes.is_some() {
            return Ok(true);
        }
        if self.reading.pieces.is_none() && let Some(size) = self.reading.begin()? {
            self.file = Pages::new(size);
            self.room = Pages::new(Film::needs(WIDTH, LINES).ok_or_else(damaged)?);
        }
        self.reading.unpack(self.file.all(), &(MOST..MOST), &mut [], None)?;
        if !self.reading.pieces.as_ref().is_some_and(Pieces::can_begin) {
            return Ok(false);
        }
        let scenes = Scenes::new(&mut self.file, &mut self.room).ok_or_else(damaged)?;
        if !self.reading.has(scenes.heights.clone()) || scenes.music.is_empty() {
            return Err(damaged());
        }
        let chip = crew.chip().ok_or(NO_CHIP)?;
        [&mut self.file, &mut self.room].into_iter().for_each(|m| share(chip, m.all()));
        self.scenes = Some(Box::new(scenes));
        Ok(true)
    }

    /// Whether all that this field needs is there, picture and sound.
    fn has(&mut self, field: u32) -> bool {
        let Some(scenes) = &self.scenes else { return false };
        if scenes.needs_all(field) && !self.reading.is_whole() {
            return false;
        }
        let music = &scenes.music;
        let needs = self.music.as_ref().map_or_else(|| {
            let first = (field as usize * EACH + LATE) / SAMPLES;
            first.saturating_sub(WARM) * FRAME..(first + 6) * FRAME
        }, Music::needs);
        let part = (music.start + needs.start).min(music.end)..(music.start + needs.end).min(music.end);
        part.is_empty() || self.reading.has(part)
    }

    fn sound(&mut self, field: u32, rate: u32, sound: &mut Vec<[i16; 2]>) {
        let Some(scenes) = &self.scenes else { return };
        let file = &self.file.all()[scenes.music.clone()];
        let music = self.music.get_or_insert_with(|| Music::new(file, field));
        music.fill(file);
        music.take(rate, sound);
    }

    /// Draws `field` into `out`, and gets ready for the one after it.
    fn picture(&mut self, field: u32, out: &mut [u32], crew: &dyn Crew) -> Result<(), String> {
        let (Some(scenes), Some(chip)) = (&mut self.scenes, crew.chip()) else {
            out.fill(0);
            return Ok(());
        };
        // Its bytes, without a word about how they lie: only where, and for the chip.
        let page = address(out);
        if self.pages[0] != page {
            self.pages = [page, self.pages[0]];
        }
        let later = self.pages[1];
        let (heights, music) = (scenes.heights.clone(), scenes.music.clone());
        let now = match self.next.take().filter(|n| n.field == field && n.page == page) {
            Some(now) => now,
            None => scenes.write(field, &self.file.all()[heights.clone()], self.room.all(), page, chip).ok_or_else(damaged)?,
        };
        let is_next = later != 0 && field + 1 < END && (self.reading.is_whole() || !scenes.needs_all(field + 1));
        let (before, heights_there, after) = split(self.file.all(), &heights);
        let (mut next, mut unpacked) = (None, Ok(false));
        let (reading, room, player) = (&mut self.reading, &mut self.room, &mut self.music);
        crew.work(&mut [
            &mut || {
                // What the CPU has of the picture before would go over this one later, and what it has read is old then.
                share(chip, out);
                draw(chip, &now.tasks);
                share(chip, out);
            },
            &mut || next = is_next.then(|| scenes.write(field + 1, heights_there, room.all(), later, chip)),
            &mut || {
                unpacked = reading.unpack(before, &heights, after, Some(chip));
                // The music lies on one side of the heights.
                let file = if music.end <= heights.start { before.get(music.clone()) } else { music.start.checked_sub(heights.end).and_then(|at| after.get(at..at + music.len())) };
                if let (Some(player), Some(file)) = (player.as_mut(), file) {
                    let needs = player.needs();
                    let part = (music.start + needs.start).min(music.end)..(music.start + needs.end).min(music.end);
                    if part.is_empty() || reading.has(part) {
                        player.fill(file);
                    }
                }
            },
        ]);
        while chip.micros() < self.begun + STEADY {
            core::hint::spin_loop();
        }
        self.next = next.map(|n| n.ok_or_else(damaged)).transpose()?;
        unpacked.map(|_| ())
    }
}

/// Anything that a person presses. Not Ctrl, Shift, Alt and their like by themselves: they begin Alt+Tab, which only leaves the film for a while.
fn is_held(input: &Input) -> bool {
    let mouse = &input.mouse;
    let mut keys = input.keys;
    (0xE0..=0xE7).for_each(|k| keys.set(k, false));
    keys != Keys::default() || input.pads.iter().any(|p| *p != Pad::default()) || mouse.left || mouse.right || mouse.middle
}

impl Meridian {
    pub fn load() -> Self {
        Self { work: RefCell::new(Work::new()), field: 0, progress: Progress::Starting, rate: 0, armed: false }
    }

    fn fail(&mut self, why: String) {
        self.progress = Progress::Failed(why);
    }
}

impl Machine for Meridian {
    fn video(&self) -> Video {
        Video { width: WIDTH, height: LINES, clock: FIELDS, ticks: 1 }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.run_frame_with(input, sound, &crate::Alone);
    }

    fn run_frame_with(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        if is_held(input) && self.armed {
            self.progress = Progress::Over;
        }
        self.armed |= !is_held(input);
        if !matches!(self.progress, Progress::Starting | Progress::Running) {
            return;
        }
        let work = self.work.get_mut();
        work.begun = crew.chip().map_or(0, Chip::micros);
        if let Some(why) = work.trouble.take() {
            return self.fail(why);
        }
        match work.prepare(crew) {
            Err(why) => return self.fail(why),
            Ok(false) => return,
            Ok(true) => {}
        }
        // Late, which only a slow card can make it: the picture stands still, and it is silent.
        if !work.has(self.field + 1) {
            sound.extend(core::iter::repeat_n([0; 2], (self.rate / FIELDS) as usize));
            return;
        }
        self.progress = Progress::Running;
        self.field += 1;
        work.sound(self.field, self.rate, sound);
        if self.field >= END {
            self.progress = Progress::Over;
        }
    }

    fn line(&self, _: usize, out: &mut [u32]) {
        // Only the chip has it.
        out[..WIDTH].fill(0);
    }

    fn whole(&self, out: &mut [u32], crew: &dyn Crew) {
        let work = &mut *self.work.borrow_mut();
        if self.field == 0 || work.scenes.is_none() || crew.chip().is_none() {
            out.fill(0);
        } else if let Err(why) = work.picture(self.field, out, crew) {
            work.trouble = Some(why);
        }
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    fn progress(&self) -> &Progress {
        &self.progress
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, 0);
        // Whoever has seen enough of it sees it from the beginning the next time.
        let field = if self.progress == Progress::Over { 0 } else { self.field };
        out.extend(field.to_le_bytes());
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let field = Reader(state::open(state, STATE, 0)?).number()?;
        if field >= END {
            return Err(Error::State);
        }
        self.jump(field);
        Ok(())
    }

    /// The data doesn't fit twice.
    fn mark(&mut self, _: &mut Vec<u8>) -> bool {
        false
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn screen(&self) -> Option<&'static str> {
        Some("576i50")
    }

    fn field(&self) -> Option<Field> {
        Some(if Scenes::is_lower(self.field) { Field::Lower } else { Field::Upper })
    }

    fn wants(&mut self) -> Option<Wish> {
        let reading = &mut self.work.get_mut().reading;
        if reading.asked || reading.pieces.as_ref().is_some_and(|p| reading.read >= p.end() as u64) || reading.waiting.len() >= WAITING || matches!(self.progress, Progress::Failed(_) | Progress::Over) {
            return None;
        }
        reading.asked = true;
        Some(Wish::Read { file: DATA.into(), from: reading.read, len: crate::MOST })
    }

    fn told(&mut self, answer: &Told) {
        let reading = &mut self.work.get_mut().reading;
        reading.asked = false;
        match answer {
            Told::Read(bytes) if !bytes.is_empty() => {
                reading.read += bytes.len() as u64;
                reading.waiting.extend(bytes);
            }
            Told::Read(_) => self.fail(damaged()),
            Told::Failed(why) => self.fail(why.clone()),
            _ => {}
        }
    }

    /// Reads its data anew.
    fn copy(&self) -> Box<dyn Machine> {
        let mut new = Self::load();
        new.field = self.field;
        Box::new(new)
    }
}

impl Meridian {
    fn jump(&mut self, field: u32) {
        let work = self.work.get_mut();
        (work.music, work.next, work.reading.asked) = (None, None, false);
        self.field = field;
        self.progress = if work.scenes.is_some() { Progress::Running } else { Progress::Starting };
    }
}

impl Values for Meridian {
    type Chips = Meridian;
    const FOLDERS: &'static [(&'static str, &'static [Value<Meridian>])] = &[("film", &[Value::new("second", (END / FIELDS) as u16, |m| m.field / FIELDS, |m, v| m.jump((v as u32 * FIELDS).min(END - 1)))])];

    fn chips(&self) -> &Meridian {
        self
    }

    fn chips_mut(&mut self) -> &mut Meridian {
        self
    }

    fn look(&mut self, _: usize, out: &mut [u8]) {
        out.fill(0);
    }

    fn poke(&mut self, _: usize, _: u8) {}
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::Job;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// It counts, and believes that all addresses are right.
    #[derive(Default)]
    struct Fake {
        draws: AtomicUsize,
        lists: AtomicUsize,
        clock: AtomicUsize,
    }

    impl Chip for Fake {
        fn draw(&self, jobs: &[Draw]) {
            assert!((1..=crate::DRAWS).contains(&jobs.len()) && jobs.iter().all(|j| j.render[1] > j.render[0] && j.lists[1] > 0));
            self.draws.fetch_add(1, Ordering::Relaxed);
            self.lists.fetch_add(jobs.len(), Ordering::Relaxed);
        }

        fn share(&self, _: Range<usize>) {}

        fn micros(&self) -> u64 {
            self.clock.fetch_add(1000, Ordering::Relaxed) as u64
        }
    }

    impl Crew for Fake {
        fn hands(&self) -> usize {
            1
        }

        fn work(&self, jobs: &mut [Job]) {
            jobs.iter_mut().for_each(|j| j());
        }

        fn chip(&self) -> Option<&dyn Chip> {
            Some(self)
        }
    }

    fn sine(len: usize) -> VecDeque<[i16; 2]> {
        (0..len).map(|i| [(libm::sinf(i as f32 * 0.13) * 20_000.0) as i16; 2]).collect()
    }

    /// Whoever listens may be a little faster or slower: then there are more samples or fewer, and it sounds the same.
    #[test]
    fn alt_alone_is_no_key() {
        let held = |keys: &[u8]| {
            let mut input = Input::default();
            keys.iter().for_each(|k| input.keys.set(*k, true));
            is_held(&input)
        };
        assert!(!held(&[]) && !held(&[0xE2]) && !held(&[0xE0, 0xE1, 0xE7]));
        assert!(held(&[0x2C]) && held(&[0xE2, 0x04]) && held(&[0xDF]) && held(&[0xE8]));
    }

    #[test]
    fn music_at_other_rates() {
        for rate in [47_900u32, 48_000, 48_120] {
            let mut music = Music { decoder: Box::new(nanomp3_core::Decoder::new()), frame: 0, pcm: sine(EACH * 60), part: 0 };
            // As `take` counts: in parts of 65536.
            let step = ((u64::from(RATE) << 16) / u64::from(rate)) as f32 / 65536.0;
            let mut out = Vec::new();
            (0..50).for_each(|_| music.take(rate, &mut out));
            assert!(out.len().abs_diff(rate as usize) <= 1, "{} at {rate}", out.len());
            for (i, s) in out.iter().enumerate().skip(1) {
                let right = libm::sinf((i as f32 * step + 1.0) * 0.13) * 20_000.0;
                assert!((f32::from(s[0]) - right).abs() < 30.0, "{i} at {rate}: {} and not {right}", s[0]);
            }
        }
    }

    /// Without the chip it says so, and with damaged data, and nothing worse happens.
    #[test]
    fn what_can_go_wrong() {
        let mut film = Meridian::load();
        assert_eq!(film.wants(), Some(Wish::Read { file: DATA.into(), from: 0, len: crate::MOST }));
        assert_eq!(film.wants(), None);
        film.told(&Told::Read(vec![7; 5000]));
        film.run_frame(&Input::default(), &mut Vec::new());
        assert_eq!(*film.progress(), Progress::Failed(damaged()));
        let mut out = vec![1; WIDTH * LINES];
        film.whole(&mut out, &crate::Alone);
        assert!(out.iter().all(|p| *p == 0));
    }

    /// With the real data, if it has been made here (tools/scene/film/app.py): the whole film, from the first to the last picture.
    #[test]
    #[ignore = "needs its data (tools/scene/film/app.py), and --release"]
    fn from_beginning_to_end() {
        let Ok(data) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/scene/film.pieces")) else { return };
        let (mut film, chip) = (Meridian::load(), Fake::default());
        film.set_sound_rate(RATE);
        let mut pages = [vec![0u32; WIDTH * LINES + 16], vec![0u32; WIDTH * LINES + 16]];
        let (mut sound, mut turns, mut begun, mut stood) = (Vec::new(), 0, None, 0);
        let mut loud = 0;
        while !matches!(film.progress(), Progress::Over | Progress::Failed(_)) {
            let before = film.field;
            sound.clear();
            film.run_frame_with(&Input::default(), &mut sound, &chip);
            if *film.progress() == Progress::Running {
                begun.get_or_insert(turns);
                stood += u32::from(film.field == before);
                assert_eq!(sound.len(), EACH);
                loud = loud.max(sound.iter().map(|s| s[0].unsigned_abs()).max().unwrap_or(0));
            }
            film.whole(&mut pages[turns % 2][..WIDTH * LINES], &chip);
            if let Some(Wish::Read { from, len, .. }) = film.wants() {
                let from = (from as usize).min(data.len());
                film.told(&Told::Read(data[from..(from + len).min(data.len())].to_vec()));
            }
            turns += 1;
            assert!(turns < 12_000);
        }
        assert_eq!((film.progress(), film.field, stood), (&Progress::Over, END, 0));
        assert!(begun.is_some_and(|n| n < 200) && loud > 10_000, "{begun:?} {loud}");
        // The last one isn't drawn when it is over.
        assert!(chip.draws.load(Ordering::Relaxed) as u32 >= END - 1);
        // Any key ends it, but not the one that started it.
        let mut film = film.copy();
        let held = Input { pads: [Pad::FIRE, Pad::default()], ..Input::default() };
        for (input, over) in [(held, false), (Input::default(), false), (held, true)] {
            film.run_frame_with(&input, &mut Vec::new(), &chip);
            assert_eq!(*film.progress() == Progress::Over, over);
        }
        assert_eq!(film.save_state(), Meridian::load().save_state());
    }
}
