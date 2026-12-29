//! The device's side: looks at every vsync whether something new is on the screen, and packs it in small pieces, as nothing else may wait
//! for it. It never holds a page: if one is gone before all of it was packed, that picture is dropped and counted. Sound is never dropped.

use crate::{End, Event, Field, LONGEST, MOST_PIXELS, Packer, Ring, Sample, Shape};
use alloc::{vec, vec::Vec};

/// Kept free for sound and all that isn't pictures: 40 seconds of it.
const RESERVE: usize = 8 << 20;
/// Longest piece of work in one turn, and if a picture would be late otherwise.
const TURN_US: u64 = 250;
const HURRY_US: u64 = 500;
/// The clock is asked after so many lines.
const LINES: usize = 4;
/// So much of a picture is an event at most, a bit more with the last lines.
const MOST: usize = 64 << 10;

/// What is on the screen, as long as `stands` says so.
pub trait Screen {
    fn shape(&self) -> Shape;
    /// From now on `line` and `stands` are about what the screen shows now.
    fn take(&mut self);
    /// Nobody draws there again yet.
    fn stands(&self) -> bool;
    /// Everything that is to be seen in this line, 0xRRGGBB.
    fn line(&mut self, y: usize, out: &mut [u32]);
}

/// A picture, or a field, begins.
#[derive(Clone, Copy, Debug)]
pub struct Vsync {
    pub seq: u32,
    pub time_us: u64,
    /// The sample that is heard now.
    pub at: u64,
    /// Interlaced: the odd lines.
    pub lower: bool,
    /// Another number whenever the screen shows something else.
    pub changes: u32,
}

/// What it cost since the last look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub shown: u32,
    pub packed: u32,
    pub dropped: u32,
    /// Microseconds of all pictures, and of the longest turn.
    pub took: u64,
    pub longest: u64,
    /// Of all pictures, and of the largest one.
    pub bytes: u64,
    pub largest: usize,
}

struct Job {
    vsync: Vsync,
    field: Field,
    /// The next line.
    y: usize,
    packer: Packer,
    bytes: usize,
}

pub struct Recorder<'a> {
    ring: Ring<'a>,
    /// What the PC has.
    before: &'a mut [u32],
    shape: Option<Shape>,
    changes: Option<u32>,
    /// Each field of what is shown now: whether it has still to come, and if so since when it was on the screen.
    fresh: [bool; 2],
    due: [Option<Vsync>; 2],
    job: Option<Job>,
    line: Vec<u32>,
    data: Vec<u8>,
    event: Vec<u8>,
    full: bool,
    all: End,
    cost: Cost,
}

impl<'a> Recorder<'a> {
    /// `before`: MOST_PIXELS.
    pub fn new(memory: &'a mut [u8], before: &'a mut [u32]) -> Self {
        assert!(before.len() >= MOST_PIXELS && memory.len() > 2 * RESERVE);
        Self {
            ring: Ring::new(memory), before, shape: None, changes: None, fresh: [false; 2], due: [None; 2], job: None, line: Vec::new(), data: Vec::new(), event: Vec::new(), full: false, all: End::default(),
            cost: Cost::default(),
        }
    }

    pub fn ring(&mut self) -> &mut Ring<'a> {
        &mut self.ring
    }

    /// Not even the sound found room: it is over.
    pub fn is_full(&self) -> bool {
        self.full
    }

    pub fn take_cost(&mut self) -> Cost {
        core::mem::take(&mut self.cost)
    }

    fn say(&mut self, event: Event) {
        self.event.clear();
        event.write(&mut self.event);
        self.full |= !self.ring.push(&self.event);
    }

    fn has_room(&self) -> bool {
        self.ring.room() > RESERVE + LONGEST
    }

    fn drop_one(&mut self) {
        self.all.dropped += 1;
        self.cost.dropped += 1;
    }

    fn end_job(&mut self, whole: bool) {
        let Some(job) = self.job.take() else { return };
        self.say(Event::Done(whole));
        if whole {
            self.cost.packed += 1;
            self.cost.bytes += job.bytes as u64;
            self.cost.largest = self.cost.largest.max(job.bytes);
        } else {
            self.drop_one();
        }
    }

    /// Right after each vsync, before anybody can draw.
    pub fn vsync(&mut self, v: Vsync, screen: &dyn Screen) {
        let shape = screen.shape();
        if self.shape != Some(shape) {
            self.end_job(false);
            self.say(Event::Mode { at: v.at, shape });
            self.before[..shape.width as usize * shape.height as usize].fill(0);
            self.line = vec![0; shape.width.into()];
            (self.shape, self.changes) = (Some(shape), None);
        }
        if self.changes != Some(v.changes) {
            self.changes = Some(v.changes);
            for i in 0..2 {
                if self.due[i].take().is_some() {
                    self.drop_one();
                }
            }
            self.fresh = [true, shape.interlaced];
        }
        let i = (shape.interlaced && v.lower) as usize;
        if core::mem::take(&mut self.fresh[i]) {
            self.due[i] = Some(v);
            self.all.shown += 1;
            self.cost.shown += 1;
        }
    }

    fn begin(&mut self, screen: &mut dyn Screen) {
        let earlier = |a: &Option<Vsync>, b: &Option<Vsync>| b.is_none_or(|b| a.is_some_and(|a| b.seq.wrapping_sub(a.seq) as i32 >= 0));
        let i = if earlier(&self.due[0], &self.due[1]) { 0 } else { 1 };
        let (true, Some(shape), Some(vsync)) = (self.has_room(), self.shape, self.due[i]) else { return };
        self.due[i] = None;
        if screen.shape() != shape {
            // It waited until its mode was gone. The next vsync tells of the new one.
            return self.drop_one();
        }
        let field = match (shape.interlaced, i) {
            (false, _) => Field::All,
            (true, 0) => Field::Upper,
            (true, _) => Field::Lower,
        };
        screen.take();
        self.say(Event::Picture { at: vsync.at, time_us: vsync.time_us, seq: vsync.seq, field });
        self.job = Some(Job { vsync, field, y: field.lines().0, packer: Packer::default(), bytes: 0 });
    }

    /// Once in every turn of the main loop, after `vsync`: packs some lines.
    pub fn turn(&mut self, screen: &mut dyn Screen, clock: &dyn Fn() -> u64) {
        let start = clock();
        if self.job.is_none() {
            self.begin(screen);
        }
        if self.job.is_some() && (!screen.stands() || !self.has_room()) {
            // Before any more of it is packed: the PC has to get all that `before` knows.
            self.end_job(false);
        }
        let (Some(shape), Some(job)) = (self.shape, &mut self.job) else { return };
        let (width, height, step) = (shape.width as usize, shape.height as usize, job.field.lines().1);
        // Not in its first quarter: there it always looks like that.
        let (passed, period) = (start.saturating_sub(job.vsync.time_us) * 1000, shape.period_ns as u64);
        let is_late = passed * 4 > period && passed * height as u64 > job.y as u64 * period;
        let end = start + if is_late { HURRY_US } else { TURN_US };
        let mut lines = 0;
        self.data.clear();
        while job.y < height && self.data.len() < MOST {
            screen.line(job.y, &mut self.line);
            job.packer.line(&self.line, &mut self.before[job.y * width..][..width], &mut self.data);
            job.y += step;
            lines += 1;
            if lines % LINES == 0 && clock() >= end {
                break;
            }
        }
        job.packer.flush(&mut self.data);
        job.bytes += self.data.len();
        let is_done = job.y >= height;
        self.event.clear();
        Event::Lines { lines: lines as u16, data: &self.data }.write(&mut self.event);
        self.full |= !self.ring.push(&self.event);
        if is_done {
            self.end_job(true);
        }
        let took = clock() - start;
        self.cost.took += took;
        self.cost.longest = self.cost.longest.max(took);
    }

    /// Whatever goes to the jack, `at` the number of the first one.
    pub fn sound(&mut self, at: u64, samples: &[Sample]) {
        if samples.is_empty() {
            return;
        }
        if samples.iter().all(|s| *s == [0, 0]) {
            return self.say(Event::Silence { at, count: samples.len() as u32 });
        }
        self.data.clear();
        for [left, right] in samples {
            let ([a, b], [c, d]) = (left.to_le_bytes(), right.to_le_bytes());
            self.data.extend([a, b, c, d]);
        }
        self.event.clear();
        Event::Sound { at, data: &self.data }.write(&mut self.event);
        self.full |= !self.ring.push(&self.event);
    }

    /// Nothing comes after this. `samples` and `sum` by whoever made the sound.
    pub fn end(&mut self, samples: u64, sum: u64) -> End {
        self.end_job(false);
        for i in 0..2 {
            if self.due[i].take().is_some() {
                self.drop_one();
            }
        }
        (self.all.samples, self.all.sum) = (samples, sum);
        self.say(Event::End(self.all));
        self.all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Player, Shown, Sum, take};
    use core::cell::Cell;

    /// Pages that are drawn on again as soon as they are off the screen.
    struct Tv {
        shape: Shape,
        /// What is shown: a number that every pixel depends on.
        shown: u32,
        taken: u32,
        gone: bool,
        now: Cell<u64>,
        line_us: u64,
    }

    fn pixel(picture: u32, x: usize, y: usize) -> u32 {
        // Some of it moves.
        if x / 32 == picture as usize % 8 { (picture * 77 + (x * y) as u32) & 0xFF_FFFF } else { (y / 9) as u32 * 0x01_0305 }
    }

    impl Screen for Tv {
        fn shape(&self) -> Shape {
            self.shape
        }

        fn take(&mut self) {
            (self.taken, self.gone) = (self.shown, false);
        }

        fn stands(&self) -> bool {
            !self.gone
        }

        fn line(&mut self, y: usize, out: &mut [u32]) {
            assert!(!self.gone, "looks at a page that somebody draws on");
            self.now.set(self.now.get() + self.line_us);
            assert_eq!(out.len(), self.shape.width as usize, "the line of another mode");
            out.iter_mut().enumerate().for_each(|(x, p)| *p = pixel(self.taken, x, y) | 0xAB00_0000);
        }
    }

    fn shape(width: u16, height: u16, interlaced: bool) -> Shape {
        Shape { width, height, interlaced, period_ns: 20_000_000, wide: 10_000, high: 10_000 }
    }

    /// Everything in the ring: the pictures as they were seen, sound with silence, and the end.
    #[expect(clippy::type_complexity, reason = "three things, for these tests only")]
    fn play(ring: &mut Ring) -> (Vec<(Shown, Vec<u32>)>, Vec<(u64, Sample)>, Option<End>) {
        let mut data = Vec::new();
        while !ring.is_empty() {
            let part = ring.front(9999).to_vec();
            data.extend(&part);
            ring.drop_front(part.len());
        }
        let (mut player, mut pictures, mut sound, mut end) = (Player::default(), Vec::new(), Vec::new(), None);
        let mut rest = &data[..];
        while let Some((event, n)) = take(rest).unwrap() {
            assert_eq!(end, None, "something after the end");
            if let Some(shown) = player.play(&event).unwrap() {
                pictures.push((shown, player.pixels().to_vec()));
            }
            match event {
                Event::Sound { at, data } => sound.extend(data.as_chunks::<4>().0.iter().zip(at..).map(|([a, b, c, d], at)| (at, [i16::from_le_bytes([*a, *b]), i16::from_le_bytes([*c, *d])]))),
                Event::Silence { at, count } => sound.extend((at..at + count as u64).map(|at| (at, [0, 0]))),
                Event::End(e) => end = Some(e),
                _ => {}
            }
            rest = &rest[n..];
        }
        assert!(rest.is_empty());
        (pictures, sound, end)
    }

    struct Run {
        pictures: Vec<(Shown, Vec<u32>)>,
        end: End,
        cost: Cost,
    }

    /// `next`: what vsync n shows. `turns`: of the main loop between two vsyncs.
    fn run(shape: Shape, vsyncs: u32, line_us: u64, turns: u32, next: impl Fn(u32) -> u32) -> Run {
        let (mut memory, mut before) = (vec![0; 64 << 20], vec![0; MOST_PIXELS]);
        let mut recorder = Recorder::new(&mut memory, &mut before);
        let mut tv = Tv { shape, shown: 0, taken: 0, gone: false, now: Cell::new(0), line_us };
        for n in 0..vsyncs {
            tv.now.set(tv.now.get().max(n as u64 * 20_000));
            let shown = next(n);
            if shown != tv.shown {
                (tv.shown, tv.gone) = (shown, true);
            }
            recorder.vsync(Vsync { seq: n, time_us: tv.now.get(), at: n as u64 * 960, lower: n % 2 == 1, changes: shown }, &tv);
            for _ in 0..turns {
                // `line` and the clock both need it.
                let clock = tv.now.clone();
                let step = Cell::new(0);
                recorder.turn(&mut tv, &|| {
                    step.set(step.get() + 100);
                    clock.get() + step.get()
                });
            }
        }
        let cost = recorder.take_cost();
        let end = recorder.end(5, 6);
        let (pictures, _, last) = play(recorder.ring());
        assert_eq!(last, Some(end));
        assert_eq!((end.shown - end.dropped, end.samples, end.sum), (pictures.len() as u32, 5, 6));
        Run { pictures, end, cost }
    }

    fn whole(picture: u32, shape: Shape) -> Vec<u32> {
        (0..shape.height as usize).flat_map(|y| (0..shape.width as usize).map(move |x| pixel(picture, x, y))).collect()
    }

    #[test]
    fn every_picture_comes_once_and_as_it_was() {
        for shape in [shape(720, 480, false), shape(256, 240, false), shape(403, 284, false)] {
            // Some stand still for a while.
            let run = run(shape, 40, 0, 200, |n| n / 3 + n / 7);
            let seen: Vec<_> = (0..40).filter(|n| *n == 0 || n / 3 + n / 7 != (n - 1) / 3 + (n - 1) / 7).collect();
            assert_eq!((run.end.dropped, run.pictures.len()), (0, seen.len()));
            assert_eq!((run.cost.packed, run.cost.shown), (seen.len() as u32, seen.len() as u32));
            for ((shown, pixels), n) in run.pictures.iter().zip(seen) {
                assert_eq!((shown.seq, shown.at, shown.time_us, shown.field), (n, n as u64 * 960, n as u64 * 20_000, Field::All));
                assert!(*pixels == whole(n / 3 + n / 7, shape));
            }
        }
    }

    #[test]
    fn interlaced_ones_come_field_by_field() {
        let shape = shape(720, 576, true);
        // A new one for each field, then one that stands.
        let run = run(shape, 20, 0, 200, |n| n.min(10));
        assert_eq!((run.end.shown, run.end.dropped), (12, 0));
        for (n, (shown, pixels)) in run.pictures.iter().enumerate() {
            let field = if n % 2 == 1 { Field::Lower } else { Field::Upper };
            assert_eq!((shown.seq, shown.field), (n as u32, field));
            let (first, step) = field.lines();
            let want = whole((n as u32).min(10), shape);
            assert!((first..576).step_by(step).all(|y| pixels[y * 720..][..720] == want[y * 720..][..720]));
        }
        assert!(run.pictures.last().unwrap().1 == whole(10, shape), "both fields of a picture that stands make the whole");
    }

    #[test]
    fn what_is_gone_too_early_is_dropped_and_harms_nothing() {
        let shape = shape(720, 576, false);
        // So few turns that only those that stand for longer get done.
        let run = run(shape, 120, 60, 9, |n| if n % 40 < 30 { n } else { n / 40 * 40 + 30 });
        assert!(run.end.dropped > 50 && run.pictures.len() >= 3, "{:?}", run.end);
        for (shown, pixels) in &run.pictures {
            let n = if shown.seq % 40 < 30 { shown.seq } else { shown.seq / 40 * 40 + 30 };
            assert!(*pixels == whole(n, shape), "{}", shown.seq);
        }
    }

    #[test]
    fn sound_goes_on_when_there_is_no_room_for_pictures() {
        let (mut memory, mut before) = (vec![0; 17 << 20], vec![0; MOST_PIXELS]);
        let mut recorder = Recorder::new(&mut memory, &mut before);
        let shape = shape(1280, 720, false);
        let mut noise = 1u32;
        let mut tv = Tv { shape, shown: 0, taken: 0, gone: false, now: Cell::new(0), line_us: 0 };
        let (mut sum, mut at, mut wanted) = (Sum::default(), 1000, Vec::new());
        for n in 0..1500 {
            (tv.shown, tv.gone) = (n, true);
            recorder.vsync(Vsync { seq: n, time_us: 0, at, lower: false, changes: n }, &tv);
            for _ in 0..60 {
                recorder.turn(&mut tv, &|| 0);
            }
            let samples: Vec<Sample> = (0..960).map(|_| {
                noise = noise.wrapping_mul(0x9E37_79B1).rotate_left(7) ^ 0x55;
                if n % 5 == 0 { [0, 0] } else { [noise as i16, (noise >> 16) as i16] }
            }).collect();
            samples.iter().for_each(|s| sum.add(*s));
            recorder.sound(at, &samples);
            wanted.extend((at..).zip(samples));
            // A hole, as after a change of the mode.
            at += 960 + if n == 100 { 5000 } else { 0 };
            if recorder.has_room() {
                assert!(recorder.all.dropped == 0);
            }
        }
        assert!(!recorder.is_full());
        let end = recorder.end(wanted.len() as u64, sum.0);
        assert!(end.dropped > 100);
        let (pictures, sound, last) = play(recorder.ring());
        assert_eq!(last, Some(end));
        assert_eq!(pictures.len() as u32, end.shown - end.dropped);
        assert!(sound == wanted);
        let mut got = Sum::default();
        sound.iter().for_each(|(_, s)| got.add(*s));
        assert_eq!(got.0, end.sum);
        // Until even that is too much.
        while !recorder.is_full() {
            recorder.sound(0, &[[1, 1]; 960]);
        }
    }

    #[test]
    fn a_new_mode_begins_black() {
        let (mut memory, mut before) = (vec![0; 64 << 20], vec![0; MOST_PIXELS]);
        let mut recorder = Recorder::new(&mut memory, &mut before);
        let mut tv = Tv { shape: shape(720, 576, true), shown: 1, taken: 0, gone: false, now: Cell::new(0), line_us: 0 };
        for (n, new) in [shape(720, 576, true), shape(256, 240, false), shape(720, 480, false), shape(720, 576, true)].into_iter().enumerate() {
            let n = n as u32 * 2;
            // In the middle of a picture.
            tv.gone = true;
            tv.shape = new;
            for n in [n, n + 1] {
                recorder.vsync(Vsync { seq: n, time_us: 0, at: 0, lower: n % 2 == 1, changes: 1 }, &tv);
                recorder.turn(&mut tv, &|| 0);
            }
            for _ in 0..n % 4 * 100 {
                recorder.turn(&mut tv, &|| 0);
            }
        }
        for _ in 0..100 {
            recorder.turn(&mut tv, &|| 0);
        }
        let end = recorder.end(0, 0);
        let (pictures, ..) = play(recorder.ring());
        assert_eq!(pictures.len() as u32, end.shown - end.dropped);
        assert!(pictures.last().unwrap().1 == whole(1, tv.shape));
    }

    /// The main loop turns many times between two vsyncs: a new mode is there before the first vsync of it.
    #[test]
    fn a_picture_that_waits_ends_with_its_mode() {
        let (mut memory, mut before) = (vec![0; 64 << 20], vec![0; MOST_PIXELS]);
        let mut recorder = Recorder::new(&mut memory, &mut before);
        let mut tv = Tv { shape: shape(720, 480, false), shown: 1, taken: 0, gone: false, now: Cell::new(0), line_us: 0 };
        let clock = || 0;
        let vsync = |seq: u32| Vsync { seq, time_us: 0, at: seq as u64, lower: false, changes: seq };
        recorder.vsync(vsync(1), &tv);
        (tv.shape, tv.shown) = (shape(256, 240, false), 2);
        for _ in 0..3 {
            recorder.turn(&mut tv, &clock);
        }
        recorder.vsync(vsync(2), &tv);
        for _ in 0..200 {
            recorder.turn(&mut tv, &clock);
        }
        let end = recorder.end(0, 0);
        assert_eq!((end.shown, end.dropped), (2, 1));
        let (pictures, _, _) = play(recorder.ring());
        assert_eq!(pictures.len(), 1);
        assert!(pictures[0].1 == whole(2, tv.shape));
    }
}
