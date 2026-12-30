//! How long a field takes, measured by somebody who doesn't look all the time.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The last field ended at this time.
    Right { at: u64 },
    Wrong,
    /// Look again at once.
    Stay,
    /// Look again in the next turn.
    Later,
}

/// Begins to look all the time so long before a field should end: a turn of the main loop is shorter.
const LEAD_US: u64 = 700;
/// Never looks for longer than that in one turn, if it can be helped.
const MOST_US: u64 = 1500;
const NONE_US: u64 = 60_000;
/// After so many fields that nobody saw well enough it looks until it knows.
const PATIENT: u32 = 8;

/// All in microseconds.
#[derive(Clone, Copy, Debug)]
pub struct Measure {
    /// What a field may take.
    least: u64,
    most: u64,
    began: u64,
    /// When the last look began: a field that ended before was seen then.
    looked: u64,
    /// Between these the last field ended.
    last: Option<(u64, u64)>,
    fields: u32,
}

impl Measure {
    pub fn new(period_ns: u64, now: u64) -> Self {
        let period = period_ns / 1000;
        Self { least: period - period / 200, most: period + period / 200, began: now, looked: now, last: None, fields: 0 }
    }

    /// `seen`: whether a field has ended since the last look, by a look that took from `from` to `now`.
    pub fn look(&mut self, from: u64, seen: bool, now: u64) -> Verdict {
        let looked = core::mem::replace(&mut self.looked, from);
        let Some((early, late)) = self.last else {
            if seen {
                self.last = Some((looked, now));
            } else if now > self.began + NONE_US {
                return Verdict::Wrong;
            }
            return Verdict::Later;
        };
        if !seen {
            if from > late + NONE_US.max(self.most) {
                return Verdict::Wrong;
            }
            // In which it ends if it is right.
            let (begin, end) = (early + self.least, late + self.most);
            let begin = begin.saturating_sub(LEAD_US).max(end.saturating_sub(MOST_US));
            return if self.fields >= PATIENT || (begin..end).contains(&now) { Verdict::Stay } else { Verdict::Later };
        }
        self.last = Some((looked, now));
        self.fields += 1;
        // The first field may be shorter.
        if self.fields == 1 {
            return Verdict::Later;
        }
        let (shortest, longest) = (looked.saturating_sub(late), now - early);
        if longest < self.least || shortest > self.most {
            Verdict::Wrong
        } else if shortest >= self.least && longest <= self.most {
            Verdict::Right { at: now }
        } else if self.fields >= PATIENT {
            Verdict::Stay
        } else {
            Verdict::Later
        }
    }
}
