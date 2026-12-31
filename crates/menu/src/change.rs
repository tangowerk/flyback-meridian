//! Tells the mode of the picture when it has changed, for whatever reason: when, for how long, and in which words.

use crate::view::Text;
use core::fmt::Write;
use luneo_beam_proto::Mode;

/// A tube needs a moment for a new signal, and swallows what is there meanwhile.
const SETTLE_US: u64 = 1_000_000;
pub(crate) const SHOW_US: u64 = 3_000_000;
/// A program that changes by itself more than twice, each time within this, has to come to rest for as long: nothing flickers over one that changes
/// on and on. Whoever goes from program to program isn't slowed down.
const CALM_US: u64 = SETTLE_US + SHOW_US;

#[derive(Default)]
pub struct Change {
    /// The mode that stood last. The first one is the start's, and nobody is told.
    stood: Option<Mode>,
    /// When the last change was, and how many followed each other fast.
    at: Option<u64>,
    fast: u8,
    /// Which program has the screen, and which one had it last: the shell in between is none.
    front: Option<u32>,
    last: Option<u32>,
    /// From when on it is to be told.
    due: Option<u64>,
    /// What is on the screen, and until when.
    shown: Option<(Mode, u64)>,
}

impl Change {
    /// Call in every turn. `stands`: the signal is there. `hidden`: something more important has the screen: what is there goes for good, and what
    /// comes waits. `front`: the program that has the screen. After another one its mode is told in any case. True: there is something else to be seen now.
    pub fn poll(&mut self, mode: Mode, front: Option<u32>, stands: bool, hidden: bool, is_on: bool, now: u64) -> bool {
        let before = self.shown;
        if core::mem::replace(&mut self.front, front) != front {
            (self.at, self.fast) = (None, 0);
            let other = front.is_some_and(|id| self.last.replace(id).is_some_and(|last| last != id));
            if other {
                (self.due, self.shown) = (Some(now + SETTLE_US), None);
            }
        }
        if stands {
            let last = self.stood.replace(mode);
            if last.is_some_and(|last| !is_same(last, mode)) {
                let again = self.at.replace(now).is_some_and(|at| now < at + CALM_US);
                self.fast = if again { self.fast.saturating_add(1) } else { 0 };
                (self.due, self.shown) = (Some(now + if self.fast > 1 { CALM_US } else { SETTLE_US }), None);
            }
        }
        self.shown.take_if(|(_, until)| !stands || hidden || now >= *until);
        if !is_on {
            (self.due, self.shown) = (None, None);
        }
        if stands && !hidden && self.due.take_if(|due| now >= *due).is_some() {
            self.shown = Some((mode, now + SHOW_US));
        }
        self.shown != before
    }

    pub fn shown(&self) -> Option<Mode> {
        self.shown.map(|(mode, _)| mode)
    }
}

/// Another place of the picture isn't another mode.
fn is_same(a: Mode, b: Mode) -> bool {
    a == b || matches!((a, b), (Mode::Scart(a), Mode::Scart(b)) if a.same_raster(&b))
}

/// `59.9`, but `50` without a digit that says nothing.
fn tenths(t: &mut Text<28>, n: u64, unit: &str) {
    // Never fails: what doesn't fit is cut off.
    let _ = match n % 10 {
        0 => write!(t, "{} {unit}", n / 10),
        digit => write!(t, "{}.{digit} {unit}", n / 10),
    };
}

/// Two lines about a mode. How long a line of the picture is, and which of the two standards that is, say something about a CRT only.
pub fn words(mode: Mode) -> [Text<28>; 2] {
    let (t, mut size, mut signal) = (mode.timing(), Text::new(), Text::new());
    let _ = write!(size, "{} x {} {}", mode.width(), mode.height(), if t.interlaced { "interlaced" } else { "progressive" });
    let round = |n: u64, by: u64| (n + by / 2) / by;
    let rate = round(10_000_000_000, mode.period_ns());
    if !mode.is_scart() {
        let _ = write!(signal, "HDMI  ");
        tenths(&mut signal, rate, "Hz");
        return [size, signal];
    }
    tenths(&mut signal, rate, "Hz");
    let _ = write!(signal, "  ");
    tenths(&mut signal, round(t.clock_khz as u64 * 10, t.h[3] as u64), "kHz");
    // Arcade boards are neither.
    let _ = match (rate, t.v[3]) {
        (490..=510, 305..=320) => write!(signal, "  PAL"),
        (590..=610, 258..=266) => write!(signal, "  NTSC"),
        _ => Ok(()),
    };
    [size, signal]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Settings, laced};

    fn said(mode: Mode) -> String {
        words(mode).map(|t| std::str::from_utf8(t.bytes()).unwrap().to_string()).join(" | ")
    }

    #[test]
    fn every_mode_in_words() {
        let want = [
            ("480p60", "720 x 480 progressive | HDMI  60 Hz"),
            ("576p50", "720 x 576 progressive | HDMI  50 Hz"),
            ("720p50", "1280 x 720 progressive | HDMI  50 Hz"),
            ("720p60", "1280 x 720 progressive | HDMI  60 Hz"),
            ("240p60", "720 x 240 progressive | 60.1 Hz  15.7 kHz  NTSC"),
            ("288p50", "720 x 288 progressive | 50.1 Hz  15.6 kHz  PAL"),
            ("480i60", "720 x 480 interlaced | 59.9 Hz  15.7 kHz  NTSC"),
            ("576i50", "720 x 576 interlaced | 50 Hz  15.6 kHz  PAL"),
            ("240p60-256", "256 x 240 progressive | 60.1 Hz  15.7 kHz  NTSC"),
            ("288p50-256", "256 x 288 progressive | 50 Hz  15.6 kHz  PAL"),
            ("240p60-320", "320 x 240 progressive | 59.9 Hz  15.7 kHz  NTSC"),
            ("288p50-320", "320 x 288 progressive | 50.1 Hz  15.6 kHz  PAL"),
            ("240p60-384", "384 x 240 progressive | 60.1 Hz  15.7 kHz  NTSC"),
        ];
        assert_eq!(want.map(|w| w.0), Mode::PRESETS.map(|p| p.0));
        for (name, words) in want {
            assert_eq!(said(Mode::from_name(name).unwrap()), words, "{name}");
        }
        for (board, words) in [("384x256@55", "384 x 256 progressive | 55 Hz  15.8 kHz"), ("320x240@57.55", "320 x 240 progressive | 57.6 Hz  15.8 kHz")] {
            assert_eq!(said(Mode::from_name(board).unwrap()), words);
        }
        // Those of the machines, also with two fields. Nothing is cut off, and it fits into the narrowest picture.
        for (name, mode) in Settings::default().made() {
            for mode in [Some(mode), laced(mode)].into_iter().flatten() {
                let said = said(mode);
                assert!(said.ends_with(if mode.period_ns() > 18_000_000 { "PAL" } else { "NTSC" }), "{name}: {said}");
                assert!(words(mode).iter().all(|t| t.bytes().len() < 26), "{name}: {said}");
            }
        }
    }

    const S: u64 = 1_000_000;

    /// What is told, and when: `changes` are times and modes, looked at every 10 ms until `end`.
    fn watch(changes: &[(u64, &str)], hidden: impl Fn(u64) -> bool, end: u64) -> Vec<(u64, u64, String)> {
        let (mut change, mut told, mut since) = (Change::default(), Vec::new(), None);
        for now in (0..end).step_by(10_000) {
            let (at, name) = changes.iter().rev().find(|c| c.0 <= now).unwrap();
            // The signal is away for a while.
            let stands = *at == 0 || now >= at + 60_000;
            let before = change.shown();
            let differs = change.poll(Mode::from_name(name).unwrap(), None, stands, hidden(now), true, now);
            assert_eq!(differs, before != change.shown());
            if differs {
                if let Some((from, mode)) = since.take() {
                    told.push((from / 10_000, now / 10_000, said(mode)[..9].to_string()));
                }
                since = change.shown().map(|mode| (now, mode));
            }
        }
        assert!(since.is_none());
        told
    }

    #[test]
    fn it_is_told_once_the_picture_stands() {
        let no = |_| false;
        // Not the start, nor the same one again, wherever the picture is.
        assert_eq!(watch(&[(0, "576i50")], no, 9 * S), []);
        assert_eq!(watch(&[(0, "576i50"), (2 * S, "576i50")], no, 9 * S), []);
        let Mode::Scart(s) = Mode::from_name("576i50").unwrap() else { panic!() };
        assert!(is_same(Mode::Scart(s), Mode::Scart(s.shifted(3, 1).unwrap())));
        let one = watch(&[(0, "576i50"), (2 * S, "288p50-320")], no, 9 * S);
        assert_eq!(one, [(306, 606, "320 x 288".into())]);
        // Slowly there and back: each its whole time.
        let two = watch(&[(0, "576i50"), (2 * S, "288p50-320"), (7 * S, "576i50")], no, 15 * S);
        assert_eq!(two, [(306, 606, "320 x 288".into()), (806, 1106, "720 x 576".into())]);
    }

    #[test]
    fn whoever_changes_fast_gets_one() {
        for ms in [100, 300, 900, 1100, 2000, 3000, 3900] {
            let changes: Vec<_> = (0..12).map(|i| (i * ms * 1000 + if i > 0 { S } else { 0 }, ["576i50", "240p60-384"][i as usize % 2])).collect();
            let told = watch(&changes, |_| false, 80 * S);
            // The first two may be cut off by the next change: nobody knows yet.
            let whole: Vec<_> = told.iter().filter(|t| t.1 - t.0 == 300).collect();
            assert!(whole.len() == 1 && whole[0].2 == "384 x 240" && told.len() <= 3, "{ms}: {told:?}");
            assert_eq!(whole[0].0, (changes[11].0 + 60_000 + CALM_US) / 10_000, "{ms}");
        }
    }

    /// Every program's mode is told a second after it came, however fast one goes on to the next.
    #[test]
    fn from_program_to_program() {
        for ms in [1500, 2000, 3000, 5000] {
            for shell in [false, true] {
                let (mut c, mut told) = (Change::default(), Vec::new());
                for now in (0..40 * S).step_by(10_000) {
                    let (n, since) = (now / (ms * 1000), now % (ms * 1000));
                    // Two of the four have the same mode. The signal is away for a moment, and the shell may be there for one.
                    let mode = Mode::from_name(["576i50", "576i50", "480i60", "240p60-384"][n as usize % 4]).unwrap();
                    let front = (!shell || since > 30_000).then_some(n as u32 % 4 + 1);
                    if c.poll(mode, front, since > 80_000, false, true, now) && c.shown().is_some() {
                        assert!(is_same(c.shown().unwrap(), mode));
                        told.push((n, since / 1000));
                    }
                }
                assert!(told.iter().map(|t| t.0).eq(1..40_000 / ms + (40_000 % ms > 1100) as u64), "{ms} {shell}: {told:?}");
                assert!(told.iter().all(|t| (1000..=1100).contains(&t.1)), "{ms} {shell}: {told:?}");
            }
        }
        // To the shell and back to the same one, all in one mode: nothing new.
        let (mut c, mode) = (Change::default(), Mode::from_name("576i50").unwrap());
        assert!((0..30).all(|i| !c.poll(mode, (i / 5 % 2 == 0).then_some(1), true, false, true, i * S / 2)));
    }

    #[test]
    fn it_makes_way() {
        let changes = [(0, "576i50"), (2 * S, "288p50-320")];
        // The menu opens over it: it doesn't come back.
        assert_eq!(watch(&changes, |now| (4 * S..5 * S).contains(&now), 12 * S), [(306, 400, "320 x 288".into())]);
        // It was open already, for a mode on trial: as soon as it is closed, also if the one before is back.
        assert_eq!(watch(&changes, |now| now < 5 * S, 12 * S), [(500, 800, "320 x 288".into())]);
        assert_eq!(watch(&[(0, "576i50"), (2 * S, "240p60"), (17 * S, "576i50")], |now| (S..20 * S).contains(&now), 30 * S), [(2000, 2300, "720 x 576".into())]);
        // Switched off, and what was before then isn't told later.
        let mut c = Change::default();
        let [a, b] = ["576i50", "240p60"].map(|n| Mode::from_name(n).unwrap());
        assert!(!c.poll(a, None, true, false, false, 0) && !c.poll(b, None, true, false, false, S) && !c.poll(b, None, true, false, true, 9 * S));
        assert!(!c.poll(a, None, true, false, true, 10 * S) && c.poll(a, None, true, false, true, 11 * S) && c.poll(a, None, true, false, false, 12 * S));
        assert_eq!(c.shown(), None);
    }
}
