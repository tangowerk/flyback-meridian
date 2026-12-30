//! The display sets the pace: when the next picture of a machine is due, and when it is begun. That is as late as possible: whatever is pressed until
//! then is in it, and it doesn't wait long for its vsync. The kernel asks in every turn of its main loop; time comes from outside, for the tests.

use crate::late::Late;

/// Displays this near to the machine's own rate set its pace, in 1/1000; others show some pictures twice or not at all: a machine that is faster than
/// the display makes two for a vsync now and then, and only the second one is shown.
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
    /// One more after it for the same vsync.
    more: bool,
    /// The one in work is followed by one for the same vsync.
    is_passed: bool,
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

    /// Whether a whole picture too much is there, and `len` samples are to come. At the start several pictures are made for one vsync. One sample less in
    /// each would take half a minute, and before that the output takes so many for a new stream and begins again: all that waits would be lost.
    pub fn is_too_much(off: i32, len: usize) -> bool {
        // Two for one vsync are normal if the display is slower than the machine.
        const MORE: i32 = 150;
        len >= JOINT && off > len as i32 + MORE
    }
}

/// Samples from one side of what is left out to the other, about a millisecond.
pub const JOINT: usize = 64;

/// What is played instead of `samples`, at least [`JOINT`], to be a picture shorter: from their beginning over to their end, without a jump on either side.
pub fn joint(samples: &[[i16; 2]]) -> [[i16; 2]; JOINT] {
    let end = &samples[samples.len() - JOINT..];
    core::array::from_fn(|i| {
        let (from, to) = (samples[i], end[i]);
        core::array::from_fn(|side| ((from[side] as i32 * (JOINT - 1 - i) as i32 + to[side] as i32 * i as i32) / (JOINT - 1) as i32) as i16)
    })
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
        let (behind, most) = (self.behind + all, self.machine + self.display.max(self.machine));
        self.behind = behind.min(most);
        if self.behind >= self.machine && !self.due {
            self.behind -= self.machine;
            self.is_due(clock);
            self.more = self.display > self.machine && self.behind >= self.machine;
            if self.more {
                // There has to be time for both.
                self.begins = clock.vsync;
            }
        }
        Passed { all, lost: behind.saturating_sub(most), is_late: false }
    }

    fn is_due(&mut self, clock: Clock) {
        (self.due, self.begins) = (true, clock.vsync + self.late.wait() as u64);
    }

    /// A picture is wanted at once, and nothing is known of the display: a game comes to the TV set, or the mode changes.
    pub fn start(&mut self, count: u32) {
        (self.vsyncs, self.due, self.display, self.begins) = (count, true, 0, 0);
        (self.more, self.is_passed) = (false, false);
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
        // Those of another kind take as long as there is time.
        self.is_passed = core::mem::take(&mut self.more) && is_even;
        if self.is_passed {
            self.behind = self.behind.saturating_sub(self.machine);
            (self.due, self.begins) = (true, 0);
        }
    }

    /// Whether the picture that was begun last isn't to be shown, because there comes another one at once for the same vsync. Never two in a row.
    pub fn is_passed(&self) -> bool {
        self.is_passed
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
        /// Pictures that nobody saw.
        repeated: usize,
        /// The longest time that one stood, in vsyncs.
        stands: u64,
        /// What the machine didn't get, in ns, and how fast it was.
        lost: u64,
        speed: f64,
    }

    /// A game for so many seconds as the kernel shows it, one turn of its main loop every 50 us. `machine`, `display`: periods in ns. `takes`: how long
    /// the n-th picture takes, `draws` to draw it, in us. What a button does is seen `own` pictures after the first one that knows of it.
    fn play(machine: u64, display: u64, takes: impl Fn(u32) -> u64, draws: u64, own: usize, seconds: u64) -> Seen {
        let mut pace = Pace { machine, ..Pace::default() };
        pace.start(0);
        // Of each picture: when it was begun, and the vsync from which on it is seen.
        let (mut given, mut drawn) = (Vec::new(), Vec::new());
        let (mut busy, mut fresh, mut drawing, mut missed): (Option<u64>, bool, Option<(u64, usize)>, usize) = (None, false, None, 0);
        let mut lost = 0;
        // The sound, as audio.rs has it: samples made and played, one more or less in a picture.
        let (mut made, mut heard, mut gaps, mut rest, mut reserve) = (0i64, 0i64, 0, 0, Reserve::default());
        let lead = 480 + if machine.abs_diff(display) * 50 < machine { 0 } else { 720 };
        for now in (0..seconds * 1_000_000).step_by(50) {
            let count = now * 1000 / display;
            let clock = Clock { count: count as u32, period_ns: display, now, vsync: (count * display).div_ceil(1000) };
            if busy.is_some_and(|end| now >= end) {
                busy = None;
                fresh |= !pace.is_passed();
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
            lost += pace.follow(clock, false).lost;
            if pace.begins_within(0, now) && busy.is_none() {
                pace.begin(true);
                busy = Some(now + takes(given.len() as u32));
                given.push(now);
            }
            // A page that has been begun is drawn to its end, whatever comes meanwhile.
            if let Some((_, n)) = drawing.take_if(|(end, _)| now >= *end) {
                missed += (pace.drawn(clock) != Drawn::InTime) as usize;
                drawn.push((n, count + 1));
            }
            if drawing.is_none() && core::mem::take(&mut fresh) {
                drawing = Some((now + draws, given.len() - 1 - busy.is_some() as usize));
            }
        }
        // Those that never got to the display were followed by one that did.
        let shown: Vec<u64> = (0..=drawn.last().unwrap().0).map(|n| drawn[drawn.partition_point(|d| d.0 < n)].1).collect();
        // Buttons at any time of the second half, each seen with the first picture that is begun after it.
        let mut waits = Vec::new();
        for at in (seconds * 500_000..seconds * 1_000_000 - 500_000).step_by(1313) {
            let n = given.partition_point(|g| *g < at) + own;
            waits.push((shown[n] - at * 1000 / display, (shown[n] * display / 1000 - at) as f64 / 1000.0));
        }
        let mean = |of: &dyn Fn(&(u64, f64)) -> f64| waits.iter().map(of).sum::<f64>() / waits.len() as f64;
        let repeated = shown.windows(2).filter(|w| w[1] == w[0]).count();
        // From the fifth second on: vsyncs in a row with the same picture.
        let stands = drawn.windows(2).filter(|w| w[0].1 * display > 5_000_000_000).map(|w| w[1].1 - w[0].1).max().unwrap_or(0);
        Seen { vsyncs: mean(&|w| w.0 as f64), ms: mean(&|w| w.1), missed, gaps, repeated, stands, lost, speed: given.len() as f64 * machine as f64 / (seconds * 1_000_000_000) as f64 }
    }

    const PAL: u64 = 19_950_000;
    const NTSC: u64 = 16_640_000;

    /// How long a button takes. Before pictures were begun late it was 4.0 vsyncs and 70 ms for the first two, and 3.0 and 41 for the NES. Whoever makes
    /// it more has to say why.
    #[test]
    fn a_picture_too_much_is_left_out() {
        // Lead 480: two for one vsync are played, a third one isn't, for both rates and before the output begins anew, 2048 above the lead.
        for len in [801, 960] {
            assert!(!Reserve::is_too_much(len, len as usize));
            assert!(Reserve::is_too_much(2048 - (len / 128) * 128, len as usize), "{len}");
        }
        assert!(!Reserve::is_too_much(1000, 0));
        let samples: Vec<_> = (0..801).map(|i| [i * 10, -i]).collect();
        let joint = joint(&samples);
        assert_eq!((joint[0], joint[JOINT - 1]), (samples[0], samples[800]));
        assert!(joint.windows(2).all(|two| two[0][0].abs_diff(two[1][0]) < 200));
    }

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

    /// Every machine keeps its own speed on every display, and its sound has no gaps.
    #[test]
    fn as_fast_as_it_was() {
        // The C64 and the Amiga, those of 60 Hz, the Neo Geo, the PC's screens.
        for machine in [19_950_000, 20_032_000, 16_639_263, 16_715_000, 16_896_000, 14_268_000, 13_333_333, 16_683_000, 17_800_000] {
            for display in [20_000_000, 19_950_000, 20_032_000, 16_666_667, 16_639_263, 16_683_000, 16_896_000, 17_800_000] {
                for takes in [1000, 5000] {
                    let what = alloc::format!("{machine} at {display}, {takes} us");
                    let seen = play(machine, display, |n| takes + (n as u64 * 7919 % 97) * 10, 1000, 1, 60);
                    assert_eq!((seen.missed, seen.gaps, seen.lost), (0, 0, 0), "{what}");
                    // A display near to it sets the pace.
                    let near = machine.abs_diff(display) * 1000 < machine * NEAR;
                    let speed = if near { machine as f64 / display as f64 } else { 1.0 };
                    assert!((seen.speed - speed).abs() < 0.001, "{what}: {}", seen.speed);
                    // One that is slower shows some twice, one that is faster has one for every vsync.
                    assert!(seen.stands <= if near || machine < display { 1 } else { 2 }, "{what}: {} vsyncs", seen.stands);
                    assert!(near || machine < display || seen.repeated == 0, "{what}: {} not seen", seen.repeated);
                }
            }
        }
    }

    /// However late they are: some are seen, all the time.
    #[test]
    fn who_is_too_slow_shows_fewer_never_none() {
        for (machine, display) in [(PAL, 20_000_000), (NTSC, 20_000_000), (PAL, 16_666_667), (NTSC, NTSC), (14_268_000, 20_000_000)] {
            for (takes, draws) in [(12_000, 9000), (18_000, 15_000), (25_000, 3000), (40_000, 1000), (40_000, 35_000), (4000, 60_000)] {
                let seen = play(machine, display, |_| takes, draws, 0, 30);
                // Two pictures and two pages, the vsync that each is begun at, and that from which on it is seen.
                let most = (2 * (takes + draws) * 1000).div_ceil(display) + 3;
                assert!(seen.stands <= most, "{machine} at {display}, {takes} and {draws} us: {} vsyncs", seen.stands);
            }
        }
    }

    #[test]
    fn too_slow_for_every_vsync() {
        let seen = play(PAL, PAL, |_| 24_000, 1000, 2, 30);
        assert!(seen.missed > 0 && seen.ms < 125.0, "{} {:.1}", seen.missed, seen.ms);
    }
}
