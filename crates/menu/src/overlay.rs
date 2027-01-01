//! What there is to know about the picture, in a small box over it that stays while the program goes on: the signal, where the picture is, how whoever
//! draws it keeps pace, and how the chip is. The kernel counts as long as somebody looks, and `Meter` makes rates of that.

use crate::geometry::percent;
use crate::settings::Settings;
use crate::view::{ACCENT, DARK, LETTER, LIGHT, View, WHITE};
use alloc::{format, string::{String, ToString}};
use flyback_proto::Mode;

/// From one look at the counters to the next, in microseconds.
const LOOK_US: u64 = 500_000;
/// Looks that a rate is made of: a second.
const SHORT: usize = 2;
/// Those that are kept, for what happens only now and then: ten seconds.
const LONG: usize = 20;
/// Letters in a line. The box is never wider or narrower.
const LETTERS: i32 = 22;
/// From line to line, and if there are many.
const ROW: i32 = 10;
const TIGHT: i32 = 9;
const MANY: usize = 12;

/// So many so far, and when the last one came, in microseconds. A rate from the last one to the last one is exact, while the number in a second would
/// be one more or less all the time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub count: u32,
    pub last: u64,
}

impl Tally {
    pub fn add(&mut self, count: u32, now: u64) {
        if count > 0 {
            (self.count, self.last) = (self.count.wrapping_add(count), now);
        }
    }
}

/// Of the pixels of a picture. Two pictures that differ in one pixel never have the same, others hardly ever.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum([u32; 4]);

impl Sum {
    /// The next lines of it, always cut at the same places.
    pub fn add(&mut self, pixels: &[u32]) {
        // One step can't lose a difference: the factor is odd.
        let step = |sum: u32, pixel: u32| (sum ^ pixel).wrapping_mul(0x9E37_79B1).rotate_left(15);
        let [mut a, mut b, mut c, mut d] = self.0;
        let (fours, rest) = pixels.as_chunks::<4>();
        for &[p, q, r, s] in fours {
            (a, b, c, d) = (step(a, p), step(b, q), step(c, r), step(d, s));
        }
        for &p in rest {
            a = step(a, p);
        }
        self.0 = [a, b, c, d];
    }
}

/// All of it goes on counting, whoever is in front, but for `longest`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub vsyncs: Tally,
    /// Pictures that the machine has made, or that came from the network.
    pub made: Tally,
    /// Those on the screen that weren't the same as the one before.
    pub fresh: Tally,
    /// Microseconds of work for all of them, and for the longest one since the last look.
    pub took: u64,
    pub longest: u32,
    /// Pictures that weren't there at their vsync, or for which there was no room.
    pub late: u32,
    /// Holes in the sound; of a PC's pictures vsyncs without a new one.
    pub gaps: u32,
}

/// Who draws the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Who {
    /// Flyback itself, which only draws when something changes.
    #[default]
    Flyback,
    /// This program, which has to make so many pictures in 1000 seconds.
    Program { id: u32, wanted: u32 },
    /// It stands still.
    Still,
    /// A PC in the network.
    Sender,
}

/// How the chip is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub celsius: u32,
    pub mhz: u32,
    /// Why it is slower than it could be, if it is right now.
    pub limit: Option<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub struct Meter {
    who: Who,
    /// Number of the signal: with another one all begins anew.
    signal: u32,
    /// The oldest first.
    counts: [Count; LONG + 1],
    len: usize,
    next: u64,
    /// Another one with each look.
    pub number: u32,
    /// Of a line of the picture, in nanoseconds.
    pub line_ns: u64,
    pub chip: Option<Chip>,
}

/// In 1000 seconds. `None`: nobody can say yet.
fn rate(from: Tally, to: Tally, seconds: (u64, u64)) -> Option<u32> {
    let all = seconds.1.checked_sub(seconds.0).filter(|t| *t > 0)?;
    // After a pause the last one is long ago, and one a second needn't be on the second.
    let exact = to.last.checked_sub(from.last).filter(|t| from.last > 0 && t.abs_diff(all) < all / 4);
    Some((to.count.wrapping_sub(from.count) as u64 * 1_000_000_000).checked_div(exact.unwrap_or(all))?.min(u32::MAX as u64) as u32)
}

impl Meter {
    /// Whether it is time to look at the counters.
    pub fn is_due(&self, who: Who, signal: u32, now: u64) -> bool {
        self.len == 0 || now >= self.next || (who, signal) != (self.who, self.signal)
    }

    pub fn look(&mut self, who: Who, signal: u32, now: u64, count: Count) {
        if (who, signal) != (self.who, self.signal) {
            (self.who, self.signal, self.len) = (who, signal, 0);
        }
        if self.len == self.counts.len() {
            self.counts.rotate_left(1);
            self.len -= 1;
        }
        self.counts[self.len] = count;
        self.len += 1;
        (self.next, self.number) = (now + LOOK_US, self.number.wrapping_add(1));
    }

    /// The first and the last look of so many.
    fn ends(&self, looks: usize) -> Option<(&Count, &Count)> {
        let last = self.len.checked_sub(1).filter(|l| *l > 0)?;
        Some((&self.counts[last.saturating_sub(looks)], &self.counts[last]))
    }

    fn rate(&self, of: impl Fn(&Count) -> Tally) -> Option<u32> {
        let (from, to) = self.ends(SHORT)?;
        rate(of(from), of(to), (from.vsyncs.last, to.vsyncs.last))
    }

    /// Vsyncs in 1000 seconds, measured.
    pub fn vsyncs(&self) -> Option<u32> {
        self.rate(|c| c.vsyncs)
    }

    /// Pictures that the machine makes in 1000 seconds, or that come. In a second it is one more or less by chance: as long as there aren't more missing,
    /// not even of ten seconds, it is as fast as it should be.
    pub fn made(&self) -> Option<u32> {
        let made = self.rate(|c| c.made)?;
        let Who::Program { wanted, .. } = self.who else { return Some(made) };
        let is_even = [SHORT, LONG].into_iter().all(|looks| {
            self.ends(looks).is_some_and(|(from, to)| {
                let time = to.vsyncs.last.saturating_sub(from.vsyncs.last);
                (to.made.count.wrapping_sub(from.made.count) as u64 * 1_000_000_000).abs_diff(wanted as u64 * time) < 2_000_000_000
            })
        });
        Some(if is_even { wanted } else { made })
    }

    pub fn fresh(&self) -> Option<u32> {
        self.rate(|c| c.fresh)
    }

    /// How much of the time the machine was at work in the last second, and how much of the time for one picture the longest one took: in percent.
    pub fn load(&self) -> Option<(u32, u32)> {
        let (Who::Program { wanted, .. }, (from, to)) = (self.who, self.ends(SHORT)?) else { return None };
        let time = to.vsyncs.last.saturating_sub(from.vsyncs.last).max(1);
        // The first look is of the time before it.
        let longest = self.counts[1..self.len].iter().map(|c| c.longest).max().unwrap_or(0);
        Some(((to.took.saturating_sub(from.took) * 100 / time) as u32, (longest as u64 * wanted as u64 / 10_000_000) as u32))
    }

    /// Late ones and gaps in the last ten seconds.
    pub fn trouble(&self) -> (u32, u32) {
        self.ends(LONG).map_or((0, 0), |(from, to)| (to.late.wrapping_sub(from.late), to.gaps.wrapping_sub(from.gaps)))
    }
}

/// `49.9`
fn tenths(rate: Option<u32>) -> String {
    rate.map_or("-".into(), |r| format!("{}.{}", (r + 50) / 1000, (r + 50) % 1000 / 100))
}

/// `35`
fn whole(rate: Option<u32>) -> String {
    rate.map_or("-".into(), |r| ((r + 500) / 1000).to_string())
}

/// `50.00 Hz`
fn hertz(rate: Option<u32>) -> String {
    rate.map_or("-".into(), |r| format!("{}.{:02} Hz", (r + 5) / 1000, (r + 5) % 1000 / 10))
}

/// PAL and NTSC as `mode_words` has them; signals of arcade boards are neither.
fn size(mode: Mode) -> String {
    let words = crate::change::words(mode);
    let standard = ["PAL", "NTSC"].into_iter().find(|s| words[1].as_str().ends_with(s)).unwrap_or("");
    format!("{}x{}{} {standard}", mode.width(), mode.height(), if mode.timing().interlaced { 'i' } else { 'p' })
}

/// The box, on the right below the bar of the shell.
pub(crate) fn view(v: &mut View, mode: Mode, settings: &Settings, meter: &Meter) {
    // Up and down come first: there is room for all of them in 240 lines, and for a note below.
    let mut rows: [(&str, String, u32); 20] = core::array::from_fn(|_| ("", String::new(), WHITE));
    let mut count = 0;
    let mut say = |name: &'static str, value: String, colour| {
        if let Some(row) = rows.get_mut(count) {
            *row = (name, value, colour);
            count += 1;
        }
    };
    say("Lines", format!("{}.{:03} kHz", 1_000_000_000 / meter.line_ns.max(1) / 1000, 1_000_000_000 / meter.line_ns.max(1) % 1000), WHITE);
    if mode.is_scart() {
        let at = settings.place(mode);
        say("Place", format!("{:+} {:+}", at.x, at.y), WHITE);
        if (at.wide, at.high) != (0, 0) {
            say("Size", format!("{} {}", percent(at.wide.into()).trim_end_matches('%'), percent(at.high.into())), WHITE);
        }
        // Nothing else but a PC's picture has it.
        let s = settings.shape(mode).filter(|_| meter.who == Who::Sender).unwrap_or_default();
        if (s.left, s.right, s.top, s.bottom) != (0, 0, 0, 0) {
            say("Black", format!("{} {} {} {}", s.left, s.right, s.top, s.bottom), WHITE);
        }
        for (name, by) in [("Pincushion", s.pincushion), ("Trapezoid", s.trapezoid), ("Slant", s.slant), ("Bow", s.bow)] {
            if by != 0 {
                say(name, format!("{by:+}"), WHITE);
            }
        }
    } else {
        say("Effect", settings.look().effect.name().to_string(), WHITE);
    }
    let number = |n: u32| (n.to_string(), if n > 0 { ACCENT } else { WHITE });
    let (late, gaps) = meter.trouble();
    let ((late, late_colour), (gaps, gaps_colour)) = (number(late), number(gaps));
    match meter.who {
        Who::Flyback => (),
        Who::Still => say("Speed", "stands still".into(), WHITE),
        Who::Program { wanted, .. } => {
            say("Speed", format!("{} of {}", tenths(meter.made()), tenths(Some(wanted))), WHITE);
            say("fps", whole(meter.fresh()), WHITE);
            say("Load", meter.load().map_or("-".into(), |(load, top)| format!("{}% top {}%", load.min(999), top.min(999))), WHITE);
            say("Late, 10 s", late, late_colour);
            say("Gaps, 10 s", gaps, gaps_colour);
        }
        Who::Sender => {
            say("fps", whole(meter.made()), WHITE);
            say("Skipped, 10 s", late, late_colour);
            // A picture that stands still is sent only once.
            say("Repeated, 10 s", gaps, WHITE);
        }
    }
    if let Some(chip) = &meter.chip {
        say("Chip", format!("{} C {} MHz", chip.celsius, chip.mhz), WHITE);
        if let Some(limit) = chip.limit {
            say("", limit.to_string(), ACCENT);
        }
    }

    let ((w, h), width, down) = (v.size(), LETTERS * LETTER + 12, if count > MANY { TIGHT } else { ROW });
    let (x, y) = (w - w / 13 - width, h / 9);
    let (left, right) = (x + 6, x + width - 6);
    v.fill(x, y, width, 8 + (2 + count as i32) * down, DARK);
    v.text(left, y + 4, ACCENT, format_args!("{}", settings.name(mode).unwrap_or("game")));
    v.text_right(right, y + 4, ACCENT, format_args!("{}", if mode.is_scart() { "SCART" } else { "HDMI" }));
    v.text(left, y + 4 + down, WHITE, format_args!("{}", size(mode)));
    v.text_right(right, y + 4 + down, WHITE, format_args!("{}", hertz(meter.vsyncs())));
    for (i, (name, value, colour)) in rows[..count].iter().enumerate() {
        let y = y + 4 + (2 + i as i32) * down;
        v.text(left, y, LIGHT, format_args!("{name}"));
        v.text_right(right, y, *colour, format_args!("{value}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000;
    const PAL: u32 = 50_080;

    /// Looks as the kernel does while a program runs for so many seconds. `took`: of its n-th picture. Every `every`-th picture is another one.
    fn play(vsync: u64, seconds: u64, took: impl Fn(u64) -> u32, every: u64) -> Meter {
        let (mut meter, mut count) = (Meter { line_ns: 64_000, ..Meter::default() }, Count::default());
        let who = Who::Program { id: 1, wanted: (S * 1000 / vsync) as u32 };
        let mut n = 0;
        for now in (S..S + seconds * S).step_by(250) {
            while S + (n + 1) * vsync <= now {
                n += 1;
                let (at, took) = (S + n * vsync, took(n));
                count.vsyncs.add(1, at);
                count.made.add(1, at + took as u64);
                count.fresh.add(n.is_multiple_of(every) as u32, at + took as u64 + 900);
                (count.took, count.longest) = (count.took + took as u64, count.longest.max(took));
                count.late += (took as u64 > vsync) as u32;
            }
            if meter.is_due(who, 1, now) {
                meter.look(who, 1, now, count);
                count.longest = 0;
            }
        }
        meter
    }

    #[test]
    fn rates_are_exact() {
        // 50.08 Hz: neither 50 nor 51 pictures in a second.
        let m = play(19_968, 5, |_| 6000, 1);
        assert_eq!((m.vsyncs(), m.made(), m.fresh()), (Some(PAL), Some(PAL), Some(PAL)));
        assert_eq!((m.load(), m.trouble()), (Some((30, 30)), (0, 0)));
        // A program that draws every second picture, and one of three.
        assert_eq!(play(19_968, 5, |_| 6000, 2).fresh(), Some(PAL / 2));
        assert_eq!(tenths(play(16_667, 5, |_| 6000, 3).fresh()), "20.0");
        // Others than the display's vsyncs, by chance one more or less in a second: 50.08 at 60.
        for ticks in 0..30 {
            let mut m = Meter::default();
            for i in 0..=20 {
                let now = S + i * S / 2 + ticks * 1000;
                let count = (now * PAL as u64 / 1_000_000_000) as u32;
                let vsyncs = Tally { count: i as u32 * 30, last: now };
                m.look(Who::Program { id: 1, wanted: PAL }, 1, now, Count { vsyncs, made: Tally { count, last: now - now % 16_667 }, ..Count::default() });
            }
            assert_eq!(m.made(), Some(PAL));
        }
        // At the start nobody can say.
        assert_eq!(play(19_968, 0, |_| 0, 1).made(), None);
    }

    #[test]
    fn a_machine_that_is_too_slow() {
        // Every tenth picture is missing.
        let (mut m, mut count) = (Meter::default(), Count::default());
        for i in 0..=20u64 {
            let now = S + i * S / 2;
            count.vsyncs.add(25, now);
            count.made.add(if i % 2 == 0 { 22 } else { 23 }, now);
            m.look(Who::Program { id: 1, wanted: 50_000 }, 1, now, count);
        }
        assert_eq!(m.made(), Some(45_000));
    }

    #[test]
    fn one_pixel_makes_another_picture() {
        let sum = |pixels: &[u32]| {
            let mut sum = Sum::default();
            pixels.chunks(33).for_each(|line| sum.add(line));
            sum
        };
        let mut picture: [u32; 330] = core::array::from_fn(|i| i as u32 * 77);
        let before = sum(&picture);
        for i in 0..picture.len() {
            for bit in [1, 1 << 31, 0x80_0000] {
                picture[i] ^= bit;
                assert_ne!(sum(&picture), before);
                picture[i] ^= bit;
            }
        }
        assert_eq!(sum(&picture), before);
    }

    #[test]
    fn trouble_is_remembered_for_ten_seconds() {
        let long = |n: u64| if n == 60 { 25_000 } else { 5000 };
        let m = play(20_000, 5, long, 1);
        assert_eq!((m.load(), m.trouble()), (Some((25, 125)), (1, 0)));
        let m = play(20_000, 14, long, 1);
        assert_eq!((m.load(), m.trouble()), (Some((25, 25)), (0, 0)));
    }

    #[test]
    fn what_ends_or_stands_still() {
        let mut m = play(20_000, 3, |_| 5000, 1);
        let who = m.who;
        let mut count = m.counts[m.len - 1];
        // Nothing comes any more, while the display goes on.
        for i in 1..5 {
            count.vsyncs.add(25, 4 * S + i * S / 2);
            m.look(who, 1, 4 * S + i * S / 2, count);
        }
        assert_eq!((m.made(), m.fresh(), m.vsyncs()), (Some(0), Some(0), Some(50_000)));
        // Then one alone.
        count.vsyncs.add(25, 13 * S / 2);
        count.fresh.add(1, 13 * S / 2 - 9000);
        m.look(who, 1, 13 * S / 2, count);
        assert_eq!(m.fresh(), Some(1000));
        // Another program, or another signal: nothing is known of it yet.
        for (who, signal) in [(Who::Program { id: 2, wanted: PAL }, 1), (who, 2)] {
            let mut m = m.clone();
            assert!(!m.is_due(m.who, 1, 13 * S / 2 + 1) && m.is_due(who, signal, 13 * S / 2 + 1));
            m.look(who, signal, 13 * S / 2 + 1, count);
            assert_eq!((m.made(), m.load(), m.trouble()), (None, None, (0, 0)));
        }
    }
}
