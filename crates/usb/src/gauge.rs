//! What the controllers send, for the page that shows it live: whether a button is lost or counts twice, and how evenly the reports come.

use crate::{Buttons, DEAD_ZONE, PLAYERS, Pad};
use alloc::string::String;

/// How a controller is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    Usb,
    /// It says itself that there is no cable to it.
    Receiver,
    Bluetooth,
}

/// So long are the pieces of time in which reports are counted, and so many are kept: 5 s.
const PIECE_US: u64 = 250_000;
const PIECES: usize = 20;
const SECOND: u64 = 1_000_000;
/// Many send only when something changes: whoever is silent for longer than this was let alone.
const SILENT_US: u64 = SECOND;
/// Held for so long, B leaves the page, and so does what opens the menu elsewhere.
const LEAVE_US: u64 = SECOND;
/// Squares of ways of a stick from one report to the next: more than a hand that rests, and more than the first one after a rest.
const STEP: i64 = 600 * 600;
const JUMP: i64 = 10_000 * 10_000;

#[derive(Clone, Copy, Debug, Default)]
struct Piece {
    number: u64,
    reports: u32,
    /// The longest times between two of them: while a stick was on its way, and while nobody may have done anything.
    gap: u32,
    quiet: u32,
}

/// One controller, since the page was opened.
#[derive(Clone, Debug, Default)]
pub struct Gauge {
    pub pad: Pad,
    /// The left stick as a cross: what games get.
    pub stick: Buttons,
    /// How often each button went down, by its bit.
    pub presses: [u16; Buttons::COUNT],
    last: Option<u64>,
    /// The square of the way that a stick went with the last report, and in which time, in 100 us.
    step: (i64, i64),
    pieces: [Piece; PIECES],
    leaves: Option<u64>,
}

/// The square of the longer way that one of the sticks went between these two.
fn way(before: &Pad, after: &Pad) -> i64 {
    [(before.left, after.left), (before.right, after.right)].into_iter().map(|(a, b)| (a.x as i64 - b.x as i64).pow(2) + (a.y as i64 - b.y as i64).pow(2)).max().unwrap_or(0)
}

/// No hand holds a stick still that is halfway: there is something to tell all the while. At rest or at its edge it may.
fn is_halfway(pad: &Pad) -> bool {
    const HALFWAY: core::ops::Range<i64> = (DEAD_ZONE as i64).pow(2)..28_000i64.pow(2);
    [pad.left, pad.right].into_iter().any(|s| HALFWAY.contains(&((s.x as i64).pow(2) + (s.y as i64).pow(2))))
}

fn leaves(held: Buttons) -> bool {
    [Buttons::B, Buttons::GUIDE, Buttons::START | Buttons::BACK].into_iter().any(|b| held.has(b))
}

impl Gauge {
    fn report(&mut self, pad: Pad, now: u64) {
        let new = pad.buttons.0 & !self.pad.buttons.0;
        for (bit, count) in self.presses.iter_mut().enumerate() {
            *count = count.saturating_add((new >> bit & 1) as u16);
        }
        // What was held when the page came has opened it.
        self.leaves = self.leaves.or((!leaves(self.pad.buttons)).then_some(now)).filter(|_| leaves(pad.buttons));
        self.stick = pad.left.directions(self.stick);
        let before = core::mem::replace(&mut self.pad, pad);
        let way = way(&before, &pad);
        let number = now / PIECE_US;
        let piece = &mut self.pieces[number as usize % PIECES];
        if piece.number != number {
            *piece = Piece { number, ..Piece::default() };
        }
        piece.reports += 1;
        if let Some(gap) = self.last.map(|last| now.saturating_sub(last)).filter(|gap| *gap < SILENT_US) {
            // It went on as fast as before, or half as fast, or it came out far away: then it wasn't still in between. Whoever flicks a stick to its edge and
            // holds it there comes back later, but not farther away.
            let (before_way, before_gap) = core::mem::replace(&mut self.step, (way, (gap / 100) as i64));
            let went_on = before_way > STEP && way > STEP && 4 * way * before_gap.pow(2) >= before_way * self.step.1.pow(2);
            let is_busy = is_halfway(&before) || went_on || way > JUMP;
            let longest = if is_busy { &mut piece.gap } else { &mut piece.quiet };
            *longest = (*longest).max(gap as u32);
        }
        self.last = Some(now);
    }

    /// The pieces that are no older than `most`.
    fn since(&self, now: u64, most: u64) -> impl Iterator<Item = &Piece> {
        let number = now / PIECE_US;
        self.pieces.iter().filter(move |p| p.reports > 0 && p.number <= number && p.number + most > number)
    }

    /// Reports in the last second.
    pub fn rate(&self, now: u64) -> u32 {
        // Those before the piece that isn't over yet.
        let whole = now / PIECE_US * PIECE_US;
        self.since(whole.saturating_sub(1), SECOND / PIECE_US).map(|p| p.reports).sum()
    }

    /// The longest time between two of them in the last 5 s, in microseconds, while a stick was moving: then something was missing.
    pub fn gap(&self, now: u64) -> Option<u32> {
        self.since(now, PIECES as u64).map(|p| p.gap).max().filter(|gap| *gap > 0)
    }

    /// The same while there may have been nothing to tell.
    pub fn quiet(&self, now: u64) -> Option<u32> {
        self.since(now, PIECES as u64).map(|p| p.quiet).max().filter(|gap| *gap > 0)
    }

    /// How long it has said nothing, if that is long.
    pub fn silence(&self, now: u64) -> Option<u64> {
        self.last.map(|last| now.saturating_sub(last)).filter(|silence| *silence >= SILENT_US)
    }

    /// How much of the time is over after which a held button leaves the page, of 100.
    pub fn leaving(&self, now: u64) -> Option<u32> {
        self.leaves.map(|since| (now.saturating_sub(since) * 100 / LEAVE_US).min(100) as u32)
    }
}

/// A controller in its place.
#[derive(Clone, Debug, Default)]
pub struct Seat {
    /// What it calls itself; empty: nothing.
    pub name: String,
    pub link: Link,
    /// Vendor and product.
    pub id: (u16, u16),
    pub gauge: Gauge,
    /// Since when it isn't there any more.
    gone: Option<u64>,
    /// How often it was gone and came back while somebody looked, for how long the last time, and when it was back.
    pub returns: u16,
    pub away: u64,
    pub back: u64,
}

impl Seat {
    /// How long it has been gone.
    pub fn gone(&self, now: u64) -> Option<u64> {
        self.gone.map(|since| now.saturating_sub(since))
    }
}

/// The places of all players. Nothing is counted as long as nobody looks.
#[derive(Clone, Debug, Default)]
pub struct Seats {
    seats: [Option<Seat>; PLAYERS],
    looked_at: bool,
}

impl Seats {
    pub const NONE: Self = Self { seats: [const { None }; PLAYERS], looked_at: false };

    pub fn plug(&mut self, player: usize, id: (u16, u16), now: u64) {
        match self.seats.get_mut(player) {
            // What was counted stays.
            Some(Some(seat)) if seat.id == id && let Some(since) = seat.gone => {
                seat.gone = None;
                (seat.returns, seat.away, seat.back) = (seat.returns.saturating_add(1), now.saturating_sub(since), now);
            }
            Some(seat) => *seat = Some(Seat { id, ..Seat::default() }),
            None => {}
        }
    }

    pub fn unplug(&mut self, player: usize, now: u64) {
        let Some(place) = self.seats.get_mut(player) else { return };
        if let Some(seat) = place.as_mut().filter(|_| self.looked_at) {
            seat.gone = Some(now);
            (seat.gauge.pad, seat.gauge.stick, seat.gauge.last, seat.gauge.leaves, seat.gauge.step) = Default::default();
        } else {
            *place = None;
        }
    }

    pub fn name(&mut self, player: usize, link: Link, name: &str) {
        if let Some(Some(seat)) = self.seats.get_mut(player) {
            (seat.link, seat.name) = (link, name.into());
        }
    }

    /// Somebody looks at them, or nobody any more. Everything is counted from the beginning then; `held`: what each does now.
    pub fn look(&mut self, yes: bool, held: impl Fn(usize) -> Pad) {
        if yes == self.looked_at {
            return;
        }
        for (player, place) in self.seats.iter_mut().enumerate() {
            // Whoever is gone was only there for those who looked.
            _ = place.take_if(|s| s.gone.is_some());
            if let Some(seat) = place {
                (seat.gauge, seat.returns) = (Gauge { pad: held(player), ..Gauge::default() }, 0);
            }
        }
        self.looked_at = yes;
    }

    pub fn is_looked_at(&self) -> bool {
        self.looked_at
    }

    pub fn report(&mut self, player: usize, pad: Pad, now: u64) {
        if let Some(Some(seat)) = self.seats.get_mut(player).filter(|_| self.looked_at) {
            seat.gauge.report(pad, now);
        }
    }

    pub fn all(&self) -> &[Option<Seat>; PLAYERS] {
        &self.seats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Stick;

    const MS: u64 = 1000;

    fn seats() -> Seats {
        let mut s = Seats::NONE;
        s.plug(0, (1, 2), 0);
        s.name(0, Link::Bluetooth, "Pad");
        s.look(true, |_| Pad::default());
        s
    }

    fn gauge(s: &Seats) -> &Gauge {
        &s.all()[0].as_ref().unwrap().gauge
    }

    fn holding(buttons: Buttons) -> Pad {
        Pad { buttons, ..Pad::default() }
    }

    #[test]
    fn counts_what_goes_down() {
        let mut s = seats();
        for (i, held) in [Buttons::A, Buttons::A, Buttons::NONE, Buttons::A | Buttons::SHARE, Buttons::SHARE].into_iter().enumerate() {
            s.report(0, holding(held), i as u64);
        }
        let g = gauge(&s);
        assert_eq!((g.presses[4], g.presses[17], g.presses.iter().sum::<u16>()), (2, 1, 3));
        assert_eq!(g.pad.buttons, Buttons::SHARE);
        // Nobody looks: nothing is counted. Then from the beginning, and what is held isn't a press.
        s.look(false, |_| Pad::default());
        assert_eq!(gauge(&s).presses.iter().sum::<u16>(), 0);
        s.report(0, holding(Buttons::A), 9);
        s.look(true, |_| holding(Buttons::A));
        s.report(0, holding(Buttons::A), 10);
        assert_eq!((gauge(&s).presses.iter().sum::<u16>(), gauge(&s).pad.buttons), (0, Buttons::A));
        assert_eq!(s.all()[0].as_ref().unwrap().name, "Pad");
        s.look(false, |_| Pad::default());
        s.unplug(0, 11);
        s.look(true, |_| Pad::default());
        s.report(0, holding(Buttons::B), 11);
        s.report(7, holding(Buttons::B), 11);
        assert!(s.all()[0].is_none());
    }

    #[test]
    fn whoever_comes_back_goes_on() {
        let mut s = seats();
        s.report(0, holding(Buttons::A), 0);
        s.unplug(0, SECOND);
        let seat = |s: &Seats| s.all()[0].clone().unwrap();
        assert_eq!((seat(&s).gone(4 * SECOND), seat(&s).gauge.pad.buttons), (Some(3 * SECOND), Buttons::NONE));
        s.plug(0, (1, 2), 5 * SECOND);
        s.report(0, holding(Buttons::A), 5 * SECOND);
        let now = seat(&s);
        assert_eq!((now.gone(6 * SECOND), now.returns, now.away, now.back, now.gauge.presses[4], now.name.as_str()), (None, 1, 4 * SECOND, 5 * SECOND, 2, "Pad"));
        assert_eq!((now.gauge.gap(6 * SECOND), now.gauge.quiet(6 * SECOND)), (None, None));
        // Another one begins anew, and who is gone isn't there the next time.
        s.unplug(0, 7 * SECOND);
        s.plug(0, (1, 3), 8 * SECOND);
        assert_eq!((seat(&s).returns, seat(&s).gauge.presses[4]), (0, 0));
        s.unplug(0, 9 * SECOND);
        s.look(false, |_| Pad::default());
        s.look(true, |_| Pad::default());
        assert!(s.all()[0].is_none());
    }

    #[test]
    fn a_calm_hand_is_no_bad_radio() {
        let at = |x, y| Pad { left: Stick { x, y }, ..Pad::default() };
        // At rest, held against the edge, let go slowly; halfway, and out somewhere else.
        for (before, after, moved) in [((0, 0), (900, 0), false), ((32_767, 0), (31_000, 2000), false), ((20_000, 0), (20_040, 0), true), ((32_767, 0), (0, 32_767), true), ((0, 0), (12_000, 0), true)] {
            let mut s = seats();
            s.report(0, at(before.0, before.1), SECOND);
            s.report(0, at(after.0, after.1), SECOND + 200 * MS);
            let g = gauge(&s);
            let (gap, quiet) = (g.gap(2 * SECOND), g.quiet(2 * SECOND));
            assert_eq!((gap, quiet), if moved { (Some(200_000), None) } else { (None, Some(200_000)) }, "{before:?} {after:?}");
        }
    }

    /// In circles along the edge, where it could rest, too.
    #[test]
    fn around_the_edge_it_moves() {
        let mut s = seats();
        let at = |i: i64| Pad { left: Stick { x: (32_000 - i * 1500) as i16, y: 30_000 }, ..Pad::default() };
        (0..10).for_each(|i| s.report(0, at(i), SECOND + i as u64 * 10 * MS));
        assert_eq!(gauge(&s).gap(2 * SECOND), Some(10_000));
        // One is missing.
        s.report(0, at(11), SECOND + 110 * MS);
        assert_eq!(gauge(&s).gap(2 * SECOND), Some(20_000));
        // It slows down, rests, and begins slowly: nothing was missing.
        for (x, t) in [(15_400, 120), (15_200, 130), (15_100, 430), (14_000, 440)] {
            s.report(0, Pad { left: Stick { x, y: 30_000 }, ..Pad::default() }, SECOND + t * MS);
        }
        assert_eq!((gauge(&s).gap(2 * SECOND), gauge(&s).quiet(2 * SECOND)), (Some(20_000), Some(300_000)));
    }

    #[test]
    fn a_hole_in_the_radio_shows() {
        let mut s = seats();
        let start = 100 * SECOND;
        // Every 8 ms, but 60 ms are missing once.
        for t in (0..3000).step_by(8).filter(|t| !(1500..1560).contains(t)) {
            s.report(0, Pad { right: Stick { x: 0, y: 15_000 }, ..Pad::default() }, start + t * MS);
        }
        let g = gauge(&s);
        assert!((123..=126).contains(&g.rate(start + 3000 * MS)), "{}", g.rate(start + 3000 * MS));
        assert!((60_000..=72_000).contains(&g.gap(start + 3000 * MS).unwrap()));
        assert_eq!(g.silence(start + 3500 * MS), None);
        // Later only what came since counts, and it was let alone.
        assert_eq!(g.gap(start + 6900 * MS), Some(8000));
        let later = start + 20 * SECOND;
        assert_eq!((g.rate(later), g.gap(later), g.silence(later).unwrap() / SECOND), (0, None, 17));
        s.report(0, Pad::default(), later);
        assert_eq!((gauge(&s).gap(later), gauge(&s).silence(later)), (None, None));
    }

    #[test]
    fn b_leaves_when_it_is_held() {
        let mut s = seats();
        for (held, stays) in [(Buttons::B, false), (Buttons::GUIDE | Buttons::A, false), (Buttons::START | Buttons::BACK, false), (Buttons::START, true), (Buttons::A, true)] {
            s.report(0, holding(Buttons::NONE), 0);
            s.report(0, holding(held), 10);
            // Nothing more comes from one that only tells of changes.
            assert_eq!(gauge(&s).leaving(10 + LEAVE_US / 2), (!stays).then_some(50));
            assert_eq!(gauge(&s).leaving(10 + 3 * LEAVE_US), (!stays).then_some(100));
        }
        // The B that was held when the page came.
        s.look(false, |_| Pad::default());
        s.look(true, |_| holding(Buttons::B));
        s.report(0, holding(Buttons::B), 20);
        assert_eq!(gauge(&s).leaving(SECOND * 9), None);
        s.report(0, holding(Buttons::NONE), 30);
        s.report(0, holding(Buttons::B), 40);
        assert_eq!(gauge(&s).leaving(40), Some(0));
    }

    #[test]
    fn a_stick_is_what_games_make_of_it() {
        let mut s = seats();
        for (x, want) in [(9000, Buttons::NONE), (15_000, Buttons::RIGHT), (11_000, Buttons::RIGHT), (9000, Buttons::NONE)] {
            s.report(0, Pad { left: Stick { x, y: 0 }, ..Pad::default() }, 0);
            assert_eq!(gauge(&s).stick, want, "{x}");
        }
    }
}
