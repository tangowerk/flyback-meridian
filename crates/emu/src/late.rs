//! When a picture is begun: as long after the vsync as it can be and still be drawn before the next one. Whatever is pressed until then is in it, and
//! it waits for the TV set only as long as needed for safety. How long pictures take is learned from the last ones. If one comes too late all the
//! same, the next ones begin at the vsync again, and move away from it slowly: so slowly that the sound, whose samples come later with them, never
//! runs out.

/// Pictures are looked at in groups of this size. The longest one of the last groups counts, together some three minutes.
const GROUP: u32 = 1024;
const GROUPS: usize = 8;
/// The first pictures of a game, or in another mode, take longer than all that follow: they don't count any more after so many, some five seconds.
/// Until then the beginning has moved by 3 ms at most.
const FIRST: u32 = 256;
/// Left over at the end, in microseconds: what the next picture may take longer than all of them, or the main loop with something else. On a Pi one turn
/// in 30000 pictures took 2.7 ms.
const RESERVE: u32 = 2500;
/// So much more after each one that came too late, at most so much, and a part of it is taken back after so many good ones.
const MORE: u32 = 2000;
const MOST_MORE: u32 = 6000;
const LESS: u32 = 100;
const GOOD: u32 = 3000;
/// The part of a period that the beginning moves with each picture: 0.6 samples of the sound, whose reserve makes up for one.
const STEP: u32 = 1600;

#[derive(Clone, Debug, Default)]
pub struct Late {
    wait: u32,
    longest: [u32; GROUPS],
    group: usize,
    seen: u32,
    more: u32,
    good: u32,
    /// So many of the first ones are still to come.
    first: u32,
}

impl Late {
    /// Microseconds from a vsync to the beginning of the picture.
    pub fn wait(&self) -> u32 {
        self.wait
    }

    /// A picture was drawn `took` after it was to begin, a vsync comes every `period`. True: it was too late for the vsync that it was made for because
    /// it began so late, and the next ones begin at once.
    pub fn done(&mut self, took: u32, period: u32, is_late: bool) -> bool {
        if self.seen == GROUP {
            (self.group, self.seen) = ((self.group + 1) % GROUPS, 0);
            self.longest[self.group] = 0;
        }
        if self.first > 0 {
            self.first -= 1;
            if self.first == 0 {
                (self.longest, self.seen) = ([0; GROUPS], 0);
            }
        }
        self.seen += 1;
        self.longest[self.group] = self.longest[self.group].max(took);
        if is_late && self.wait > 0 {
            (self.wait, self.good, self.more) = (0, 0, (self.more + MORE).min(MOST_MORE));
            return true;
        }
        self.good += 1;
        if self.good == GOOD {
            (self.good, self.more) = (0, self.more.saturating_sub(LESS));
        }
        let needs = self.longest.iter().max().unwrap_or(&0) + RESERVE + self.more;
        self.wait = period.saturating_sub(needs).min(self.wait + period / STEP);
        false
    }

    /// The next pictures take longer than those before, or nobody knows: they begin at the vsync.
    pub fn begin_anew(&mut self) {
        (self.wait, self.first) = (0, FIRST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: u32 = 20_000;

    /// Shows pictures that take so long: how many were too late.
    fn show(late: &mut Late, took: impl Fn(u32) -> u32, pictures: u32) -> u32 {
        (0..pictures).filter(|i| {
            let before = late.wait();
            let took = took(*i);
            late.done(took, PERIOD, before + took > PERIOD);
            assert!(late.wait().saturating_sub(before) * 48 < 1000, "more than a sample at once");
            before + took > PERIOD
        }).count() as u32
    }

    /// Vsyncs from a button until the picture is on the TV set that a program shows two pictures after the one that sees it, on average.
    fn lag(late: &Late) -> f32 {
        let wait = late.wait();
        (0..PERIOD).map(|at| if at < wait { 3.0 } else { 4.0 }).sum::<f32>() / PERIOD as f32
    }

    #[test]
    fn a_button_is_seen_sooner() {
        // What a C64 takes on a Pi, with the drawing, and an Amiga: so many vsyncs. Before there was this they were four.
        for (took, vsyncs) in [(8500, 3.55), (4500, 3.35), (15_000, 3.88)] {
            let mut late = Late::default();
            assert_eq!(lag(&late), 4.0);
            assert_eq!(show(&mut late, |i| took - i * 37 % 1500, 1500), 0);
            assert!((lag(&late) - vsyncs).abs() < 0.01, "{took}: {}", lag(&late));
        }
    }

    #[test]
    fn one_that_takes_long_comes_too_late_once() {
        let mut late = Late::default();
        // Every seven seconds.
        let took = |i| if i % 350 == 349 { 13_000 } else { 7000 };
        assert_eq!(show(&mut late, took, 30_000), 0, "learned on the way");
        assert_eq!(late.wait(), PERIOD - 13_000 - RESERVE);
        // Never seen before.
        assert_eq!(show(&mut late, |i| if i == 10 { 19_000 } else { 7000 }, 3000), 1);
        // Forgotten after a while.
        assert_eq!(show(&mut late, |_| 7000, 70_000), 0);
        assert_eq!(late.wait(), PERIOD - 7000 - RESERVE);
        // Longer than a period: nothing can help, and it isn't its fault.
        late.begin_anew();
        assert!(!late.done(30_000, PERIOD, true));
        assert_eq!(late.wait(), 0);
    }

    #[test]
    fn the_first_ones_dont_count_for_long() {
        let mut late = Late::default();
        late.begin_anew();
        // A minute: as late as it can be, though the third one took 16 ms.
        assert_eq!(show(&mut late, |i| if i == 2 { 16_000 } else { 5000 }, 3000), 0);
        assert_eq!(late.wait(), PERIOD - 5000 - RESERVE);
        // Pictures ahead: they take longer from now on, and none is late.
        late.begin_anew();
        assert_eq!(show(&mut late, |_| 14_000, 3000), 0);
        assert_eq!(late.wait(), PERIOD - 14_000 - RESERVE);
    }

    #[test]
    fn who_is_often_too_late_gets_more_room() {
        // The longest ones come so rarely, every four minutes, that they are forgotten each time.
        let mut late = Late::default();
        let bad: u32 = (0..8).map(|_| show(&mut late, |i| if i == 11_999 { 10_000 } else { 7000 }, 12_000)).sum();
        assert!(bad <= 3, "{bad} of 8");
    }
}
