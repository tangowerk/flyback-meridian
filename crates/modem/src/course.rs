//! The course of a call as somebody beside the modem hears it, after the recommendations of the ITU: tones of the exchange (E.180, E.182), touch tones (Q.23), the
//! answer tone (V.25, V.8), and how two modems come to terms (V.21, V.22, V.22 bis, V.32 bis, V.34). The order and the signals are theirs; most parts are
//! shorter than there, for nobody has to wait for an echo here.

use crate::keep::{Keep, Keeper};

/// Microseconds.
const MS: u64 = 1000;
const CLICK: u64 = 60 * MS;
const DIAL_TONE: u64 = 600 * MS;
/// A touch tone and the pause after it.
const TOUCH: u64 = 90 * MS;
const BETWEEN: u64 = 60 * MS;
/// A dial turns back with ten pulses in a second; before the next digit it has to be wound up.
const PULSE: u64 = 100 * MS;
const WIND: u64 = 350 * MS;
/// After the last digit, until somebody's telephone rings.
const SWITCH: u64 = 400 * MS;
/// It rings for a second in five.
const RING: u64 = 1000 * MS;
const RINGS: u64 = 5000 * MS;
/// So much of it is always heard.
const LEAST_RING: u64 = RING + 150 * MS;
const BUSY: u64 = 480 * MS;
const BUSY_ALL: u64 = 8 * BUSY - BUSY;
/// Three tones: this number doesn't exist.
const STEP: u64 = 330 * MS;
const WRONG_PAUSE: u64 = 1000 * MS;
const WRONG_ALL: u64 = 6 * STEP + WRONG_PAUSE;
/// Of a tone that says no a modem hears so much before it believes it.
const HEARS: u64 = 1200 * MS;
/// Digits that are dialled; more of them would only take longer.
const DIGITS: usize = 11;
const DIGITS_PULSED: usize = 6;

/// What came of a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Met {
    /// The other side is there.
    Up,
    Busy,
    Nobody,
    /// There is no such number.
    Wrong,
    /// The call wasn't made at all.
    Not,
}

/// How symbols follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Points {
    /// Each one so many quarters of a turn on: 0 is the carrier alone, 2 its two neighbours without it.
    Turn(u8),
    /// Forth and back by a quarter: how a new part of the training begins.
    Swap,
    /// Scrambled data, with so many points: 4, 16 or many.
    Four,
    Sixteen,
    Many,
}

/// What one side sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Signal {
    #[default]
    Silence,
    Tone(u16),
    Two(u16, u16),
    /// Its phase turns over every so many milliseconds; true: 15 times a second it swells, which says V.8.
    Turned(u16, u16, bool),
    /// Two frequencies for 0 and 1 at 300 baud; false: only the 1.
    Shifted(u16, u16, bool),
    /// Carrier, symbols per second.
    Phases(u16, u16, Points),
    /// Many tones at once, 150 Hz apart, by which the line is measured; true: louder.
    Probe(bool),
    /// So many pulses of a dial.
    Pulses(u8),
    Click,
}

/// What is to be heard from `from` until `until`, in microseconds since the beginning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// Of this modem, and of the exchange or the modem there.
    pub near: Signal,
    pub far: Signal,
    pub from: u64,
    pub until: u64,
}

/// How two modems of a speed come to terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standard {
    V21,
    V22,
    V22bis,
    V32bis,
    V34,
}

impl Standard {
    pub fn of(speed: u32) -> Self {
        match speed {
            0..=600 => Self::V21,
            601..=1200 => Self::V22,
            1201..=2400 => Self::V22bis,
            2401..=14_400 => Self::V32bis,
            _ => Self::V34,
        }
    }

    fn parts(self) -> &'static [(u16, Signal, Signal)] {
        match self {
            Self::V21 => &V21,
            Self::V22 => &V22,
            Self::V22bis => &V22BIS,
            Self::V32bis => &V32BIS,
            Self::V34 => &V34,
        }
    }

    /// Microseconds.
    pub fn long(self) -> u64 {
        self.parts().iter().map(|p| p.0 as u64 * MS).sum()
    }

    /// Of both sides once they are through, for whoever leaves the speaker on.
    fn data(self) -> [Signal; 2] {
        self.parts().last().map_or([QUIET; 2], |p| [p.1, p.2])
    }
}

const QUIET: Signal = Signal::Silence;
/// The caller's channel is the low one.
const LOW_ONES: Signal = Signal::Shifted(1180, 980, false);
const LOW_DATA: Signal = Signal::Shifted(1180, 980, true);
const HIGH_ONES: Signal = Signal::Shifted(1850, 1650, false);
const HIGH_DATA: Signal = Signal::Shifted(1850, 1650, true);
const ANSWER: Signal = Signal::Tone(2100);

const fn low(points: Points) -> Signal {
    Signal::Phases(1200, 600, points)
}
const fn high(points: Points) -> Signal {
    Signal::Phases(2400, 600, points)
}
/// Both ways in the same band: the modems tell their own echo from the other side.
const fn whole(points: Points) -> Signal {
    Signal::Phases(1800, 2400, points)
}
const fn wide(points: Points) -> Signal {
    Signal::Phases(1829, 3200, points)
}

use Points::*;

/// Milliseconds, the caller, the other side.
static V21: [(u16, Signal, Signal); 6] =
    [(250, QUIET, QUIET), (1500, QUIET, ANSWER), (75, QUIET, QUIET), (650, QUIET, HIGH_ONES), (550, LOW_ONES, HIGH_ONES), (450, LOW_DATA, HIGH_DATA)];
/// Unscrambled ones of the other side, which are two tones, then both scrambled.
static V22: [(u16, Signal, Signal); 6] =
    [(250, QUIET, QUIET), (1300, QUIET, ANSWER), (75, QUIET, QUIET), (456, QUIET, high(Turn(3))), (270, low(Four), high(Turn(3))), (765, low(Four), high(Four))];
/// The same with a short sign of both that they can do more: 100 ms of a pattern.
static V22BIS: [(u16, Signal, Signal); 8] = [
    (250, QUIET, QUIET), (1300, QUIET, ANSWER), (75, QUIET, QUIET), (456, QUIET, high(Turn(3))), (100, low(Swap), high(Turn(3))), (100, low(Four), high(Swap)), (600, low(Four), high(Four)),
    (450, low(Sixteen), high(Sixteen)),
];
/// 1800 Hz against 600 and 3000, whose changes tell how far away the other one is; then each trains alone while the other is silent.
static V32BIS: [(u16, Signal, Signal); 15] = [
    (250, QUIET, QUIET), (1800, QUIET, Signal::Turned(2100, 450, false)), (75, QUIET, QUIET), (260, QUIET, whole(Turn(2))), (230, whole(Turn(0)), whole(Turn(2))),
    (110, whole(Turn(0)), Signal::Phases(1800, 2399, Turn(2))), (90, Signal::Turned(1800, 45, false), whole(Turn(2))), (40, QUIET, QUIET), (107, QUIET, whole(Swap)), (560, QUIET, whole(Four)), (60, whole(Four), QUIET),
    (107, whole(Swap), QUIET), (560, whole(Four), QUIET), (180, QUIET, whole(Four)), (600, whole(Many), whole(Many)),
];
/// First they talk at 300 baud about what they can (V.8), then the line is measured in both directions, then they train.
static V34: [(u16, Signal, Signal); 25] = [
    (250, QUIET, QUIET), (1150, QUIET, Signal::Turned(2100, 450, true)), (330, LOW_DATA, Signal::Turned(2100, 450, true)), (300, LOW_DATA, HIGH_DATA), (90, LOW_DATA, QUIET), (75, QUIET, QUIET),
    (85, low(Four), high(Four)), (60, Signal::Tone(1200), Signal::Tone(2400)), (70, Signal::Tone(1200), Signal::Turned(2400, 40, false)), (60, Signal::Turned(1200, 40, false), QUIET),
    (160, QUIET, Signal::Probe(true)), (240, QUIET, Signal::Probe(false)), (60, Signal::Tone(1200), Signal::Tone(2400)), (50, QUIET, Signal::Turned(2400, 40, false)),
    (160, Signal::Probe(true), QUIET), (240, Signal::Probe(false), QUIET), (90, low(Four), high(Four)), (70, QUIET, QUIET),
    (80, QUIET, wide(Swap)), (420, QUIET, wide(Four)), (80, wide(Swap), QUIET), (420, wide(Four), QUIET), (60, wide(Swap), wide(Four)), (250, wide(Sixteen), wide(Sixteen)), (600, wide(Many), wide(Many)),
];

/// One call, from picking up the receiver on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Course {
    digits: [u8; DIGITS],
    count: u8,
    pulse: bool,
    speed: u32,
    /// What came of it, and when that was known.
    met: Option<(Met, u64)>,
    /// Somebody doesn't want to hear more from then on.
    cut: Option<u64>,
}

impl Default for Course {
    fn default() -> Self {
        Self::new("", false, 0)
    }
}

/// The key of a telephone with this letter. `None`: it has none.
pub fn key(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ ('0'..='9' | '*' | '#') => c as u8,
        'a'..='c' => b'2',
        'd'..='f' => b'3',
        'g'..='i' => b'4',
        'j'..='l' => b'5',
        'm'..='o' => b'6',
        'p'..='s' => b'7',
        't'..='v' => b'8',
        'w'..='z' => b'9',
        _ => return None,
    })
}

impl Course {
    /// `number` may be a name or an address: then the keys with its letters are pressed.
    pub fn new(number: &str, pulse: bool, speed: u32) -> Self {
        let most = if pulse { DIGITS_PULSED } else { DIGITS };
        let (mut digits, mut count) = ([0; DIGITS], 0);
        for k in number.chars().filter_map(key).filter(|k| !pulse || k.is_ascii_digit()).take(most) {
            digits[count] = k;
            count += 1;
        }
        Self { digits, count: count as u8, pulse, speed, met: None, cut: None }
    }

    /// What came of the call, at this time of the course. Only the first word counts.
    pub fn tell(&mut self, met: Met, at: u64) {
        self.met.get_or_insert((met, at));
    }

    pub fn is_told(&self) -> bool {
        self.met.is_some()
    }

    /// Nothing more is to be heard.
    pub fn cut(&mut self, at: u64) {
        self.cut.get_or_insert(at);
    }

    fn digits(&self) -> &[u8] {
        &self.digits[..(self.count as usize).min(DIGITS)]
    }

    fn pulses(digit: u8) -> u64 {
        if digit == b'0' { 10 } else { digit.wrapping_sub(b'0').clamp(1, 9) as u64 }
    }

    fn long(&self, digit: u8) -> u64 {
        if self.pulse { Self::pulses(digit) * PULSE + WIND } else { TOUCH + BETWEEN }
    }

    /// When the last digit is dialled and the exchange has understood.
    fn dialled(&self) -> u64 {
        CLICK + DIAL_TONE + self.digits().iter().map(|d| self.long(*d)).sum::<u64>() + SWITCH
    }

    /// When what came of it begins to be heard.
    fn turns(&self) -> Option<(Met, u64)> {
        let (met, at) = self.met?;
        let least = self.dialled() + if met == Met::Up { LEAST_RING } else { 0 };
        Some((met, at.max(least)))
    }

    /// When the modem knows what came of it, or a person has heard it: the two sides are through, or a tone says no. `None`: nobody knows yet.
    pub fn is_known_at(&self) -> Option<u64> {
        let known = self.turns().map(|(met, from)| match met {
            Met::Up => from + Standard::of(self.speed).long(),
            Met::Not => from,
            _ => from + HEARS,
        });
        match (known, self.cut) {
            // Cut short it still depends on the other side.
            (Some(known), Some(cut)) => Some(known.min(cut.max(self.met?.1))),
            _ => known,
        }
    }

    /// When the last of it was heard. `None`: nobody knows yet.
    pub fn ends_at(&self) -> Option<u64> {
        let ends = self.turns().map(|(met, from)| match met {
            Met::Up => from + Standard::of(self.speed).long(),
            Met::Not => from,
            Met::Wrong => from + WRONG_ALL,
            Met::Busy | Met::Nobody => from + BUSY_ALL,
        });
        ends.into_iter().chain(self.cut).min()
    }

    /// What is heard at this time. Told something new in between, ask again.
    pub fn at(&self, now: u64) -> Heard {
        let silent = |from, until| Heard { from, until, ..Heard::default() };
        if let Some(cut) = self.cut.filter(|c| now >= *c) {
            return silent(cut, u64::MAX);
        }
        let mut heard = self.whole(now);
        heard.until = heard.until.min(self.cut.unwrap_or(u64::MAX));
        heard
    }

    fn whole(&self, now: u64) -> Heard {
        let far = |far, from, until| Heard { near: QUIET, far, from, until };
        let near = |near, from, until| Heard { near, far: QUIET, from, until };
        if now < CLICK {
            return near(Signal::Click, 0, CLICK);
        }
        let mut at = CLICK + DIAL_TONE;
        if now < at {
            return far(Signal::Tone(425), CLICK, at);
        }
        for d in self.digits() {
            let (sounds, whole) = (if self.pulse { Self::pulses(*d) * PULSE } else { TOUCH }, self.long(*d));
            if now < at + sounds {
                return near(if self.pulse { Signal::Pulses(Self::pulses(*d) as u8) } else { touch(*d) }, at, at + sounds);
            }
            if now < at + whole {
                return near(QUIET, at + sounds, at + whole);
            }
            at += whole;
        }
        if now < at + SWITCH {
            return near(QUIET, at, at + SWITCH);
        }
        at += SWITCH;
        let turns = self.turns();
        match turns {
            Some((met, from)) if now >= from => Self::after(met, from, now, self.speed),
            _ => {
                // It rings there.
                let ring = at + (now - at) / RINGS * RINGS;
                let until = turns.map_or(u64::MAX, |t| t.1);
                if now < ring + RING { far(Signal::Tone(425), ring, until.min(ring + RING)) } else { far(QUIET, ring + RING, until.min(ring + RINGS)) }
            }
        }
    }

    fn after(met: Met, from: u64, now: u64, speed: u32) -> Heard {
        let since = now - from;
        let far = |signal, a: u64, b: u64| Heard { near: QUIET, far: signal, from: from + a, until: from + b };
        match met {
            Met::Busy | Met::Nobody if since < BUSY_ALL => {
                let n = since / BUSY;
                far(if n.is_multiple_of(2) { Signal::Tone(425) } else { QUIET }, n * BUSY, (n + 1) * BUSY)
            }
            Met::Wrong if since < WRONG_ALL => {
                let again = 3 * STEP + WRONG_PAUSE;
                let (row, at) = (since / again * again, since % again);
                match [950, 1400, 1800].get((at / STEP) as usize) {
                    Some(hz) => far(Signal::Tone(*hz), row + at / STEP * STEP, row + (at / STEP + 1) * STEP),
                    None => far(QUIET, row + 3 * STEP, row + again),
                }
            }
            Met::Up => {
                let mut at = 0;
                for (ms, near, there) in Standard::of(speed).parts() {
                    let long = *ms as u64 * MS;
                    if since < at + long {
                        return Heard { near: *near, far: *there, from: from + at, until: from + at + long };
                    }
                    at += long;
                }
                far(QUIET, at, u64::MAX - from)
            }
            _ => far(QUIET, 0, u64::MAX - from),
        }
    }

    /// Of a line that is up, for whoever wants to hear that as well.
    pub fn data(speed: u32) -> Heard {
        let [near, far] = Standard::of(speed).data();
        Heard { near, far, from: 0, until: u64::MAX }
    }
}

fn touch(key: u8) -> Signal {
    let (row, column) = match key {
        b'1'..=b'9' => ((key - b'1') / 3, (key - b'1') % 3),
        b'*' => (3, 0),
        b'#' => (3, 2),
        _ => (3, 1),
    };
    Signal::Two([697, 770, 852, 941][row as usize], [1209, 1336, 1477][column as usize])
}

impl Keep for Course {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { digits, count, pulse, speed, met, cut } = self;
        digits.keep(k);
        count.keep(k);
        k.refuse_if(*count as usize > DIGITS);
        pulse.keep(k);
        speed.keep(k);
        let mut is = met.is_some();
        is.keep(k);
        let (which, mut at) = met.unwrap_or((Met::Not, 0));
        const ALL: [Met; 5] = [Met::Up, Met::Busy, Met::Nobody, Met::Wrong, Met::Not];
        let mut n = ALL.iter().position(|m| *m == which).unwrap_or(0) as u8;
        n.keep(k);
        at.keep(k);
        k.refuse_if(n as usize >= ALL.len() || at > 1 << 50 || cut.is_some_and(|c| c > 1 << 50));
        *met = is.then(|| (ALL[(n as usize).min(4)], at.min(1 << 50)));
        cut.keep(k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    /// All parts in their order; each has to begin where the one before ended.
    fn parts(c: &Course) -> Vec<Heard> {
        let (mut all, mut now) = (vec![], 0);
        while c.ends_at().is_none_or(|end| now < end) && now < 60_000_000 {
            let h = c.at(now);
            assert!(h.from == now && h.until > now, "{h:?} at {now}");
            now = h.until;
            all.push(h);
        }
        all
    }

    #[test]
    fn a_number_is_dialled_and_the_two_come_to_terms() {
        for (speed, least, most) in [(300, 5, 8), (1200, 5, 8), (2400, 5, 8), (14_400, 6, 9), (33_600, 6, 9)] {
            let mut c = Course::new("555-0199", false, speed);
            c.tell(Met::Up, 50_000);
            let end = c.ends_at().unwrap();
            assert!((least * 1_000_000..most * 1_000_000).contains(&end), "{speed}: {end}");
            assert_eq!(c.is_known_at(), Some(end));
            let all = parts(&c);
            let touches: Vec<Signal> = all.iter().map(|h| h.near).filter(|s| matches!(s, Signal::Two(..))).collect();
            assert_eq!(touches.len(), 7);
            assert_eq!((touches[0], touches[3], touches[6]), (Signal::Two(770, 1336), Signal::Two(941, 1336), Signal::Two(852, 1477)));
            // It rang once, and the answer tone came.
            assert_eq!(all.iter().filter(|h| h.far == Signal::Tone(425)).count(), 2);
            assert!(all.iter().any(|h| matches!(h.far, Signal::Tone(2100) | Signal::Turned(2100, ..))));
        }
    }

    #[test]
    fn it_rings_until_somebody_knows_more() {
        let mut c = Course::new("bbs", false, 2400);
        assert_eq!((c.ends_at(), c.is_known_at()), (None, None));
        let rings = parts(&c).iter().filter(|h| h.far == Signal::Tone(425)).count();
        assert!((11..14).contains(&rings), "{rings}");
        // In the middle of a ring.
        let at = c.dialled() + RINGS + 300_000;
        c.tell(Met::Up, at);
        assert_eq!(c.at(at - 1).until, at);
        c.tell(Met::Busy, at + 1);
        assert_eq!(c.ends_at(), Some(at + Standard::V22bis.long()));
    }

    #[test]
    fn tones_that_say_no() {
        let mut c = Course::new("nobody.example", false, 2400);
        c.tell(Met::Wrong, 1);
        let far: Vec<Signal> = parts(&c).iter().map(|h| h.far).filter(|s| *s != QUIET).collect();
        assert_eq!(far[1..], [950, 1400, 1800, 950, 1400, 1800].map(Signal::Tone));
        assert!(c.is_known_at() < c.ends_at());
        for met in [Met::Busy, Met::Nobody] {
            let mut c = Course::new("1", false, 2400);
            c.tell(met, 1);
            assert_eq!(parts(&c).iter().filter(|h| h.far == Signal::Tone(425)).count(), 5);
        }
        let mut c = Course::new("1", false, 2400);
        c.tell(Met::Not, 1);
        assert_eq!((c.ends_at(), c.at(c.dialled()).until), (Some(c.dialled()), u64::MAX));
    }

    #[test]
    fn pulses_and_keys() {
        let mut c = Course::new("2010", true, 300);
        c.tell(Met::Up, 0);
        let pulses: Vec<Signal> = parts(&c).iter().map(|h| h.near).filter(|s| matches!(s, Signal::Pulses(_))).collect();
        assert_eq!(pulses, [2, 10, 1, 10].map(Signal::Pulses));
        assert_eq!(Course::new("BBS-Example.org", false, 0).digits(), b"22739267536");
        assert_eq!(Course::new("(0)#*", false, 0).digits(), b"0#*");
    }

    #[test]
    fn cut_short() {
        let mut c = Course::new("5550199", false, 33_600);
        c.cut(700_000);
        assert_eq!((c.at(700_000), c.is_known_at()), (Heard { from: 700_000, until: u64::MAX, ..Heard::default() }, None));
        // Still nobody is there; then somebody is, and nothing is waited for.
        c.tell(Met::Up, 900_000);
        assert_eq!((c.is_known_at(), c.ends_at(), c.at(600_000).until), (Some(900_000), Some(700_000), 660_000));
    }
}
