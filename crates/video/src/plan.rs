//! What a recording consists of, and which picture of the video shows which of its pictures.

use luneo_beam_record::{End, Event, RATE, Shape, Shown, Sum};

/// So long a mode had the screen, in samples.
pub struct Stretch {
    pub shape: Shape,
    pub from: u64,
    pub to: u64,
}

/// All that has to be known before the first picture of the video.
#[derive(Default)]
pub struct Plan {
    pub stretches: Vec<Stretch>,
    /// The first and the last moment, in samples.
    span: Option<(u64, u64)>,
    /// Pictures that are there, and those the device had to give up while it sent them.
    pub pictures: u32,
    pub partial: u32,
    /// Sound: what came, holes in it, and all that is missing there.
    pub samples: u64,
    pub holes: u32,
    pub missing: u64,
    pub sum: Sum,
    next: Option<u64>,
    /// The device's clock and its sound, at the first picture and the last one.
    clocks: Option<[(u64, u64); 2]>,
    pub end: Option<End>,
}

impl Plan {
    fn reach(&mut self, from: u64, to: u64) {
        let (first, last) = self.span.unwrap_or((from, to));
        self.span = Some((first.min(from), last.max(to)));
        if let Some(stretch) = self.stretches.last_mut() {
            stretch.to = stretch.to.max(to);
        }
    }

    fn sound(&mut self, at: u64, count: u64) {
        self.reach(at, at + count);
        let gap = self.next.map_or(0, |next| at.saturating_sub(next));
        self.holes += (gap > 0) as u32;
        self.missing += gap;
        self.next = Some(at + count);
        self.samples += count;
    }

    pub fn add(&mut self, event: &Event) {
        match event {
            Event::Mode { at, shape } => {
                self.reach(*at, *at);
                self.stretches.push(Stretch { shape: *shape, from: *at, to: *at });
            }
            Event::Picture { at, time_us, .. } => {
                self.reach(*at, *at);
                let now = (*at, *time_us);
                self.clocks = Some([self.clocks.map_or(now, |c| c[0]), now]);
            }
            Event::Done(whole) => *(if *whole { &mut self.pictures } else { &mut self.partial }) += 1,
            Event::Sound { at, data } => {
                samples(data).for_each(|s| self.sum.add(s));
                self.sound(*at, data.len() as u64 / 4);
            }
            Event::Silence { at, count } => {
                (0..*count).for_each(|_| self.sum.add([0; 2]));
                self.sound(*at, *count as u64);
            }
            Event::End(end) => self.end = Some(*end),
            Event::Lines { .. } => {}
        }
    }

    pub fn start(&self) -> u64 {
        self.span.map_or(0, |s| s.0)
    }

    pub fn stop(&self) -> u64 {
        self.span.map_or(0, |s| s.1)
    }

    pub fn seconds(&self) -> f64 {
        (self.stop() - self.start()) as f64 / RATE as f64
    }

    /// 50 or 60, whichever is nearer to what was shown for longer.
    pub fn fps(&self) -> u32 {
        let (mut slow, mut quick) = (0, 0);
        for s in &self.stretches {
            *(if s.shape.period_ns > 18_200_000 { &mut slow } else { &mut quick }) += s.to - s.from;
        }
        if slow >= quick { 50 } else { 60 }
    }

    /// So many microseconds the device's clock was ahead of its sound at the end, and in how many seconds.
    pub fn drift(&self) -> Option<(i64, f64)> {
        let [a, b] = self.clocks?;
        let (sound, clock) = ((b.0 - a.0) as f64 * 1e6 / RATE as f64, b.1.wrapping_sub(a.1) as f64);
        (sound > 1e6).then_some(((clock - sound) as i64, sound / 1e6))
    }
}

pub fn samples(data: &[u8]) -> impl Iterator<Item = [i16; 2]> {
    data.as_chunks::<4>().0.iter().map(|[a, b, c, d]| [i16::from_le_bytes([*a, *b]), i16::from_le_bytes([*c, *d])])
}

/// Finds the place in the video for each picture. One after the other as long as both have the same rate or nearly: only when they are most of
/// a picture apart one is left out or stays twice as long, not whenever a time lies between two places.
pub struct Places {
    start: u64,
    fps: f64,
    /// Of the last picture: its number and its place.
    last: Option<(u32, i64)>,
    locks: bool,
}

const APART: f64 = 0.75;

impl Places {
    pub fn new(start: u64, fps: u32) -> Self {
        Self { start, fps: fps as f64, last: None, locks: false }
    }

    pub fn mode(&mut self, period_ns: u32) {
        let rate = 1e9 / period_ns.max(1) as f64;
        (self.last, self.locks) = (None, (rate / self.fps - 1.0).abs() < 0.02);
    }

    fn exact(&self, at: u64) -> f64 {
        at.saturating_sub(self.start) as f64 * self.fps / RATE as f64
    }

    pub fn nearest(&self, at: u64) -> u64 {
        self.exact(at).round() as u64
    }

    pub fn of(&mut self, shown: &Shown) -> u64 {
        let exact = self.exact(shown.at);
        let next = self.last.filter(|_| self.locks).map(|(seq, place)| place + shown.seq.wrapping_sub(seq) as i64);
        let place = next.filter(|p| (*p as f64 - exact).abs() <= APART).unwrap_or(exact.round() as i64);
        self.last = Some((shown.seq, place));
        place.max(0) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luneo_beam_record::Field;

    /// Places of pictures with this rate whose times waver a little.
    fn places(rate: f64, fps: u32, count: u32) -> Vec<u64> {
        let mut places = Places::new(1000, fps);
        places.mode((1e9 / rate) as u32);
        (0..count).map(|seq| {
            let at = 1000.0 + (seq as f64 + 0.5) * 48_000.0 / rate + [0.0, 9.0, -9.0][seq as usize % 3];
            places.of(&Shown { at: at as u64, time_us: 0, seq, field: Field::All })
        }).collect()
    }

    #[test]
    fn equal_rates_go_side_by_side() {
        // Half way between two places all the time: the worst case.
        for (rate, fps, breaks) in [(50.0, 50, 0), (50.12, 50, 9), (59.94, 60, 4), (49.9, 50, 7)] {
            let all = places(rate, fps, 3000);
            let odd = all.windows(2).filter(|w| w[1] != w[0] + 1).count();
            assert!(odd <= breaks, "{rate} in {fps}: {odd}");
            let (last, exact) = (all[2999] as f64, 2999.5 / rate * fps as f64);
            assert!((last - exact).abs() < 1.3, "{rate} in {fps}: {last} for {exact}");
        }
        let all = places(60.0, 50, 600);
        assert!(all.windows(2).all(|w| w[1] - w[0] <= 1) && all[599].abs_diff(500) <= 1);
    }

    #[test]
    fn counts_what_is_missing() {
        let shape = |period_ns| Shape { width: 4, height: 2, period_ns, ..Shape::default() };
        let mut plan = Plan::default();
        plan.add(&Event::Mode { at: 100, shape: shape(16_666_667) });
        plan.add(&Event::Sound { at: 100, data: &[1; 400] });
        plan.add(&Event::Mode { at: 200, shape: shape(20_000_000) });
        plan.add(&Event::Silence { at: 250, count: 1000 });
        plan.add(&Event::Sound { at: 1250, data: &[0; 40] });
        assert_eq!((plan.start(), plan.stop(), plan.samples, plan.holes, plan.missing, plan.fps()), (100, 1260, 1110, 1, 50, 50));
    }
}
