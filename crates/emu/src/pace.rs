//! The display sets the pace: when the next picture of a machine is due, and when it is begun. That is as late as possible: whatever is pressed until
//! then is in it, and it doesn't wait long for its vsync. The kernel asks in every turn of its main loop; time comes from outside, for the tests.

use crate::late::Late;

/// Displays this near to the machine's own rate set its pace, in 1/1000; others show some pictures twice or not at all.
const NEAR: u64 = 20;

/// What is known of the display now.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// Vsyncs so far.
    pub count: u32,
    pub period_ns: u64,
    /// Microseconds, now and at the last vsync.
    pub now: u64,
    pub vsync: u64,
}

#[derive(Default)]
pub struct Pace {
    /// The machine's period in ns, and the display's. Zero: to be compared anew.
    pub machine: u64,
    pub display: u64,
    /// Every vsync shows a new one.
    pub locked: bool,
    /// Time that has passed on the display and not in the machine.
    behind: u64,
    /// The next picture is wanted.
    pub due: bool,
    vsyncs: u32,
    late: Late,
    /// When it is to begin, in microseconds. Zero: at once.
    begins: u64,
    /// The same of the one in work, and the vsync before the one that it is for.
    began: u64,
    meant: u32,
    /// Core 1 has had something else to do since the last picture.
    other: bool,
    /// Because of that, or because the pictures are of another kind, it says nothing how long the one in work takes.
    is_odd: bool,
}

/// Time on the display since the last look, and how much of it the machine didn't get because its pictures weren't ready. In ns.
#[derive(Default)]
pub struct Passed {
    pub all: u64,
    pub lost: u64,
    /// The machine was at work for more than one vsync.
    pub is_late: bool,
}

/// Keeps the reserve of the sound: one sample more or less in a picture, which nobody hears.
#[derive(Default)]
pub struct Reserve {
    more: i32,
}

impl Reserve {
    /// `off`: so many samples are there above those wanted when the next ones come. How many to add. Once it has begun it goes on until all is right,
    /// or the reserve would stay small when pictures come later and later.
    pub fn more(&mut self, off: i32) -> i32 {
        const SLACK: i32 = 100;
        if off.abs() > SLACK {
            self.more = -off.signum();
        } else if off * self.more >= 0 {
            self.more = 0;
        }
        self.more
    }
}

/// How a picture came to the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    InTime,
    /// The vsync that it was made for was over.
    Missed,
    /// Because it was begun late: so many microseconds from its beginning, which was so long after the vsync. The next ones begin at once.
    TooLate(u32, u32),
}

impl Pace {
    /// Looks for vsyncs. The mode may have changed.
    pub fn follow(&mut self, clock: Clock, paused: bool) -> Passed {
        if self.display != clock.period_ns {
            self.display = clock.period_ns;
            self.locked = self.display.abs_diff(self.machine) * 1000 < self.machine * NEAR;
            self.behind = 0;
        }
        let passed = clock.count.wrapping_sub(self.vsyncs) as u64;
        if passed == 0 {
            return Passed::default();
        }
        self.vsyncs = clock.count;
        let all = passed * self.display;
        if self.locked {
            let is_late = self.due && !paused;
            self.is_due(clock);
            return Passed { all, lost: if is_late { all } else { 0 }, is_late };
        }
        // What can't be made up for soon is forgotten.
        let behind = self.behind + all;
        self.behind = behind.min(2 * self.machine);
        if self.behind >= self.machine && !self.due {
            self.behind -= self.machine;
            self.is_due(clock);
        }
        Passed { all, lost: behind.saturating_sub(2 * self.machine), is_late: false }
    }

    fn is_due(&mut self, clock: Clock) {
        (self.due, self.begins) = (true, clock.vsync + self.late.wait() as u64);
    }

    /// A picture is wanted at once, and nothing is known of the display: a game comes to the TV set, or the mode changes.
    pub fn start(&mut self, count: u32) {
        (self.vsyncs, self.due, self.display, self.begins) = (count, true, 0, 0);
        self.late.begin_anew();
    }

    /// The next pictures take longer than those before, or not so long.
    pub fn changes(&mut self) {
        self.late.begin_anew();
    }

    /// Whether the next picture is to begin within so many microseconds.
    pub fn begins_within(&self, us: u64, now: u64) -> bool {
        self.due && now + us >= self.begins
    }

    /// Core 1 gets the picture now. `is_even`: it is one like all others, for one vsync.
    pub fn begin(&mut self, is_even: bool) {
        self.is_odd = core::mem::take(&mut self.other) || !is_even || self.begins == 0;
        (self.due, self.meant, self.began) = (false, self.vsyncs, self.begins);
    }

    /// Core 1 gets something else to do.
    pub fn is_away(&mut self) {
        self.other = true;
    }

    /// The picture is drawn, and will be seen from the next vsync on.
    pub fn drawn(&mut self, clock: Clock) -> Drawn {
        let (is_missed, wait) = (clock.count != self.meant, self.late.wait());
        let took = clock.now.saturating_sub(self.began) as u32;
        if !self.is_odd && self.late.done(took, (clock.period_ns / 1000) as u32, is_missed) {
            return Drawn::TooLate(took, wait);
        }
        if is_missed { Drawn::Missed } else { Drawn::InTime }
    }

    /// Microseconds from the vsync to the beginning of a picture.
    pub fn wait(&self) -> u32 {
        self.late.wait()
    }

    /// Pictures of the machine in a second.
    pub fn hz(&self) -> u32 {
        ((1_000_000_000 + self.machine / 2) / self.machine.max(1)) as u32
    }

    /// As many samples per picture as the output, with `rate` in a second, plays in its time.
    pub fn rate(&self, rate: u32) -> u32 {
        if self.locked { ((rate as u64 * self.display + self.machine / 2) / self.machine) as u32 } else { rate }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const RATE: u64 = 48_000;

    struct Seen {
        /// From a button to the picture that shows it, on average.
        vsyncs: f64,
        ms: f64,
        missed: usize,
        gaps: usize,
        repeated: usize,
    }

    /// A game for so many seconds as the kernel shows it, one turn of its main loop every 50 us. `machine`, `display`: periods in ns. `takes`: how long
    /// the n-th picture takes, `draws` to draw it, in us. What a button does is seen `own` pictures after the first one that knows of it.
    fn play(machine: u64, display: u64, takes: impl Fn(u32) -> u64, draws: u64, own: usize, seconds: u64) -> Seen {
        let mut pace = Pace { machine, ..Pace::default() };
        pace.start(0);
        // Of each picture: when it was begun, and the vsync from which on it is seen.
        let (mut given, mut shown) = (Vec::new(), Vec::new());
        let (mut busy, mut drawing, mut missed): (Option<u64>, Option<u64>, usize) = (None, None, 0);
        // The sound, as audio.rs has it: samples made and played, one more or less in a picture.
        let (mut made, mut heard, mut gaps, mut rest, mut reserve) = (0i64, 0i64, 0, 0, Reserve::default());
        let lead = 480 + if machine.abs_diff(display) * 50 < machine { 0 } else { 720 };
        for now in (0..seconds * 1_000_000).step_by(50) {
            let count = now * 1000 / display;
            let clock = Clock { count: count as u32, period_ns: display, now, vsync: (count * display).div_ceil(1000) };
            if busy.is_some_and(|end| now >= end) {
                (busy, drawing) = (None, Some(now + draws));
                let played = (now * RATE / 1_000_000) as i64;
                if given.len() == 1 || made - (played - heard) < 0 {
                    gaps += (given.len() > 1) as usize;
                    (made, heard) = (lead, played);
                }
                let off = made - (played - heard) - lead;
                rest += pace.rate(RATE as u32) as u64 * machine;
                made += (rest / 1_000_000_000) as i64 + reserve.more(off as i32) as i64;
                rest %= 1_000_000_000;
            }
            if drawing.is_some_and(|end| now >= end) {
                drawing = None;
                missed += (pace.drawn(clock) != Drawn::InTime) as usize;
                shown.push(count + 1);
            }
            pace.follow(clock, false);
            if pace.begins_within(0, now) && busy.is_none() {
                pace.begin(true);
                busy = Some(now + takes(given.len() as u32));
                given.push(now);
            }
        }
        // Buttons at any time of the second half, each seen with the first picture that is begun after it.
        let mut waits = Vec::new();
        for at in (seconds * 500_000..seconds * 1_000_000 - 500_000).step_by(1313) {
            let n = given.partition_point(|g| *g < at) + own;
            waits.push((shown[n] - at * 1000 / display, (shown[n] * display / 1000 - at) as f64 / 1000.0));
        }
        let mean = |of: &dyn Fn(&(u64, f64)) -> f64| waits.iter().map(of).sum::<f64>() / waits.len() as f64;
        let repeated = shown.windows(2).filter(|w| w[1] == w[0]).count();
        Seen { vsyncs: mean(&|w| w.0 as f64), ms: mean(&|w| w.1), missed, gaps, repeated }
    }

    const PAL: u64 = 19_950_000;
    const NTSC: u64 = 16_640_000;

    /// How long a button takes. Before pictures were begun late it was 4.0 vsyncs and 70 ms for the first two, and 3.0 and 41 for the NES. Whoever makes
    /// it more has to say why.
    #[test]
    fn a_button_is_seen_soon() {
        // As on a Pi 4: name, periods, a picture and up to so much more now and then, drawing, the program's own pictures, vsyncs, ms.
        for (name, machine, display, takes, more, draws, own, vsyncs, ms) in [
            ("C64", PAL, PAL, 6500, 1500, 1000, 2, 3.6, 62.0),
            ("Amiga", PAL, PAL, 3500, 1500, 1000, 2, 3.45, 59.0),
            ("NES", NTSC, NTSC, 3500, 1000, 1000, 1, 2.5, 33.5),
            ("C64, one ahead", PAL, PAL, 13_000, 1500, 1000, 1, 2.95, 48.5),
            ("C64 at 60 Hz", PAL, 16_666_667, 6500, 1500, 1000, 2, 4.45, 66.5),
        ] {
            let seen = play(machine, display, |n| takes + (n as u64 * 7919 % 97) * more / 96, draws, own, 120);
            assert!(seen.vsyncs <= vsyncs && seen.ms <= ms, "{name}: {:.2} vsyncs, {:.1} ms", seen.vsyncs, seen.ms);
            assert_eq!((seen.missed, seen.gaps, seen.repeated), (0, 0, 0), "{name}");
        }
    }

    #[test]
    fn a_long_one_costs_one_vsync_and_no_sound() {
        // A minute after the start 6 ms more than all before.
        let seen = play(PAL, PAL, |n| if n == 3000 { 13_500 } else { 7000 }, 1000, 2, 120);
        assert_eq!((seen.missed, seen.gaps), (1, 0));
        // Every seventh second: known from the first one on.
        let seen = play(PAL, PAL, |n| if n % 350 == 349 { 13_000 } else { 7000 }, 1000, 2, 300);
        assert_eq!((seen.missed, seen.gaps), (0, 0));
    }

    #[test]
    fn too_slow_for_every_vsync() {
        let seen = play(PAL, PAL, |_| 24_000, 1000, 2, 30);
        assert!(seen.missed > 0 && seen.ms < 125.0, "{} {:.1}", seen.missed, seen.ms);
    }
}
