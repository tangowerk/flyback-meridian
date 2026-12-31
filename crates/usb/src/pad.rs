//! Game controllers, whatever their make: what is held, and what of it moves the menu.

use crate::{Key, PadKey};
use core::ops::{BitAnd, BitOr, BitOrAssign};

/// A set of buttons, named by their place on an Xbox controller: A is the lowest of the four.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons(pub u32);

impl Buttons {
    pub const NONE: Self = Self(0);
    pub const UP: Self = Self(1);
    pub const DOWN: Self = Self(1 << 1);
    pub const LEFT: Self = Self(1 << 2);
    pub const RIGHT: Self = Self(1 << 3);
    pub const A: Self = Self(1 << 4);
    pub const B: Self = Self(1 << 5);
    pub const X: Self = Self(1 << 6);
    pub const Y: Self = Self(1 << 7);
    pub const LEFT_SHOULDER: Self = Self(1 << 8);
    pub const RIGHT_SHOULDER: Self = Self(1 << 9);
    /// The triggers, pulled far enough to count.
    pub const LEFT_TRIGGER: Self = Self(1 << 10);
    pub const RIGHT_TRIGGER: Self = Self(1 << 11);
    /// Also select, view, share, minus.
    pub const BACK: Self = Self(1 << 12);
    pub const START: Self = Self(1 << 13);
    pub const GUIDE: Self = Self(1 << 14);
    /// The sticks, pressed down.
    pub const LEFT_STICK: Self = Self(1 << 15);
    pub const RIGHT_STICK: Self = Self(1 << 16);
    /// Also capture. Games have no use for it.
    pub const SHARE: Self = Self(1 << 17);
    pub const COUNT: usize = 18;

    /// All of `others`.
    pub fn has(self, others: Self) -> bool {
        self & others == others
    }

    /// `self` if `yes`, or none.
    pub(crate) fn when(self, yes: bool) -> Self {
        if yes { self } else { Self::NONE }
    }

    /// Those whose bit of `value` is set, bit 0 first.
    pub(crate) fn pick<const N: usize>(value: u8, buttons: [Self; N]) -> Self {
        buttons.into_iter().enumerate().fold(Self::NONE, |all, (bit, b)| all | b.when(value >> bit & 1 != 0))
    }
}

impl BitOr for Buttons {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Buttons {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl BitAnd for Buttons {
    type Output = Self;
    fn bitand(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

/// How far a stick must be tilted to be a direction, and how far back until it is none again. Of 32768.
pub const TILTED: u32 = 14_000;
const UPRIGHT: u32 = 10_000;
/// In the menu a touch by accident does more harm.
const MENU_TILTED: u32 = 20_000;
const MENU_UPRIGHT: u32 = 14_000;
/// Worn sticks rest this far from their middle.
pub const DEAD_ZONE: u32 = 8000;
const FULL: u32 = 32_767;

/// Right and down are positive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stick {
    pub x: i16,
    pub y: i16,
}

impl Stick {
    /// Distance from the middle; more than 32768 in the corners of some.
    fn tilt(self) -> u32 {
        let (x, y) = (self.x.unsigned_abs() as u32, self.y.unsigned_abs() as u32);
        (x * x + y * y).isqrt()
    }

    /// For whoever needs the way and not only the direction: still in the middle, and from the edge of the dead zone on
    /// everything from nothing to all.
    pub fn without_dead_zone(self) -> Self {
        let tilt = self.tilt();
        if tilt <= DEAD_ZONE {
            return Self::default();
        }
        let new = (tilt.min(FULL) - DEAD_ZONE) * FULL / (FULL - DEAD_ZONE);
        let scale = |v: i16| (v as i64 * new as i64 / tilt as i64) as i16;
        Self { x: scale(self.x), y: scale(self.y) }
    }

    /// As a digital stick with eight directions. `before`: what it was last time; a stick near a limit doesn't tremble then.
    pub fn directions(self, before: Buttons) -> Buttons {
        let arrows = before & (Buttons::UP | Buttons::DOWN | Buttons::LEFT | Buttons::RIGHT);
        if self.tilt() < if arrows == Buttons::NONE { TILTED } else { UPRIGHT } {
            return Buttons::NONE;
        }
        let (x, y) = (self.x.unsigned_abs() as u32, self.y.unsigned_abs() as u32);
        // Each direction has 45 degrees, 5 more on both sides while it is held: tan(22.5 -+ 2.5) of 256.
        let limit = |held: Buttons| if (arrows & held) == Buttons::NONE { 118 } else { 93 };
        let mut now = Buttons::NONE;
        if x * 256 > y * limit(Buttons::LEFT | Buttons::RIGHT) {
            now |= if self.x < 0 { Buttons::LEFT } else { Buttons::RIGHT };
        }
        if y * 256 > x * limit(Buttons::UP | Buttons::DOWN) {
            now |= if self.y < 0 { Buttons::UP } else { Buttons::DOWN };
        }
        now
    }

    /// One direction at most, for a menu.
    fn arrow(self, before: Buttons) -> Buttons {
        if self.tilt() < if before == Buttons::NONE { MENU_TILTED } else { MENU_UPRIGHT } {
            return Buttons::NONE;
        }
        let (mut x, mut y) = (self.x.unsigned_abs() as u32 * 4, self.y.unsigned_abs() as u32 * 4);
        match before {
            Buttons::LEFT | Buttons::RIGHT => x += x / 4,
            Buttons::UP | Buttons::DOWN => y += y / 4,
            _ => {}
        }
        match (x > y, self.x < 0, self.y < 0) {
            (true, true, _) => Buttons::LEFT,
            (true, false, _) => Buttons::RIGHT,
            (false, _, true) => Buttons::UP,
            (false, _, false) => Buttons::DOWN,
        }
    }
}

/// What a controller is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub buttons: Buttons,
    pub left: Stick,
    pub right: Stick,
    /// Left and right, 255 is pulled all the way.
    pub triggers: [u8; 2],
    /// Held, but nobody knows what they are: bit 0 is the first button in the controller's own order.
    pub unknown: u32,
}

/// From here on a trigger is a button.
pub const PULLED: u8 = 64;

impl Pad {
    pub fn new(buttons: Buttons, left: Stick, right: Stick, triggers: [u8; 2]) -> Self {
        let pulled = Buttons::LEFT_TRIGGER.when(triggers[0] >= PULLED) | Buttons::RIGHT_TRIGGER.when(triggers[1] >= PULLED);
        Self { buttons: buttons | pulled, left, right, triggers, unknown: 0 }
    }

    /// What it means in the menu. `stick`: the stick's direction, see `Stick::arrow`.
    fn menu_keys(&self, stick: Buttons) -> u16 {
        let held = self.buttons | stick;
        PadKey::ALL.into_iter().filter(|&key| match key {
            PadKey::Up => held.has(Buttons::UP),
            PadKey::Down => held.has(Buttons::DOWN),
            PadKey::Left => held.has(Buttons::LEFT),
            PadKey::Right => held.has(Buttons::RIGHT),
            PadKey::Ok => held.has(Buttons::A),
            PadKey::Back => held.has(Buttons::B),
            PadKey::Main => held.has(Buttons::GUIDE) || held.has(Buttons::START | Buttons::BACK),
            PadKey::Next => held.has(Buttons::BACK | Buttons::RIGHT_SHOULDER),
            PadKey::PageUp => held.has(Buttons::LEFT_SHOULDER) && !held.has(Buttons::BACK),
            PadKey::PageDown => held.has(Buttons::RIGHT_SHOULDER) && !held.has(Buttons::BACK),
            PadKey::Mark => held.has(Buttons::X),
            PadKey::More => held.has(Buttons::Y),
        })
        .fold(0, |keys, key| keys | 1 << key as u8)
    }
}

/// A look at one controller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The sticks and triggers now; the buttons held now or for a moment since the last look.
    pub pad: Pad,
    /// Buttons that went down since the last look, also if they are up again.
    pub pressed: Buttons,
}

#[derive(Clone, Copy, Default)]
struct Player {
    pad: Pad,
    pressed: Buttons,
    stick: Buttons,
    menu: u16,
}

/// How many can play at once.
pub const PLAYERS: usize = 2;

/// By what a controller is known again: many don't have a number of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Who {
    /// Vendor and product
    pub id: (u16, u16),
    /// Any number for the socket.
    pub socket: u32,
    /// Of several in one device.
    pub number: u8,
}

/// Who pulls both out for longer than this, and then plays alone, wants to be the first player.
const KEPT_US: u64 = 60_000_000;

/// The controllers plugged in, each at its place until it is pulled out, and for a while longer.
#[derive(Clone, Copy, Default)]
pub struct Players {
    here: [Option<Player>; PLAYERS],
    /// Who is or was there; and when it was pulled out.
    who: [Option<(Who, u64)>; PLAYERS],
}

impl Players {
    pub const NONE: Self = Self { here: [None; PLAYERS], who: [None; PLAYERS] };

    /// A place for a new controller: its number from 0. The one that it had, or the first that is free. None if all are taken.
    pub fn plug(&mut self, who: Who, now: u64) -> Option<usize> {
        let free = |at: &usize| self.here[*at].is_none();
        let kept = |at: usize| self.who[at].filter(|(_, since)| now.saturating_sub(*since) < KEPT_US).map(|(who, _)| who);
        let same = (0..PLAYERS).filter(free).find(|&at| kept(at) == Some(who));
        // In another socket. One that is still to come back to its own may want this place, but nobody knows that.
        let alike = (0..PLAYERS).filter(free).find(|&at| kept(at).is_some_and(|k| (k.id, k.number) == (who.id, who.number)));
        let at = same.or(alike).or_else(|| (0..PLAYERS).find(free))?;
        (self.here[at], self.who[at]) = (Some(Player::default()), Some((who, now)));
        Some(at)
    }

    /// Takes in a new state. Calls `change` for what it means in the menu.
    pub fn update(&mut self, player: usize, pad: Pad, change: impl FnMut(Key, bool)) {
        let Some(Some(p)) = self.here.get_mut(player) else { return };
        p.pressed |= Buttons(pad.buttons.0 & !p.pad.buttons.0);
        p.pad = pad;
        p.stick = pad.left.arrow(p.stick);
        let old = core::mem::replace(&mut p.menu, pad.menu_keys(p.stick));
        changes(old, p.menu, change);
    }

    /// What is held on a controller, but for its sticks.
    pub fn held(&self, player: usize) -> Buttons {
        self.here.get(player).copied().flatten().map_or(Buttons::NONE, |p| p.pad.buttons)
    }

    /// Lets go of everything and frees the place.
    pub fn unplug(&mut self, player: usize, now: u64, change: impl FnMut(Key, bool)) {
        if let Some(p) = self.here.get_mut(player).and_then(Option::take) {
            if let Some((_, since)) = &mut self.who[player] {
                *since = now;
            }
            changes(p.menu, 0, change);
        }
    }

    /// What a controller did since the last look; None: there is none.
    pub fn look(&mut self, player: usize) -> Option<Look> {
        let p = self.here.get_mut(player)?.as_mut()?;
        let pressed = core::mem::take(&mut p.pressed);
        Some(Look { pad: Pad { buttons: p.pad.buttons | pressed, ..p.pad }, pressed })
    }
}

/// First what is let go: a menu that repeats the last key must not lose it by that.
fn changes(old: u16, new: u16, mut change: impl FnMut(Key, bool)) {
    for (keys, down) in [(old & !new, false), (new & !old, true)] {
        for key in PadKey::ALL.into_iter().filter(|&k| keys >> k as u8 & 1 != 0) {
            change(Key::Pad(key), down);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tilted(x: i16, y: i16) -> Pad {
        Pad { left: Stick { x, y }, ..Pad::default() }
    }

    fn holding(buttons: Buttons) -> Pad {
        Pad { buttons, ..Pad::default() }
    }

    fn feed(players: &mut Players, pad: Pad) -> Vec<(PadKey, bool)> {
        let mut out = Vec::new();
        players.update(0, pad, |key, down| match key {
            Key::Pad(key) => out.push((key, down)),
            key => panic!("{key}"),
        });
        out
    }

    #[test]
    fn a_stick_has_a_dead_zone_and_reaches_the_end() {
        for (x, y) in [(0, 0), (5000, -5000), (-8000, 0)] {
            assert_eq!(Stick { x, y }.without_dead_zone(), Stick::default());
        }
        assert!(Stick { x: 8300, y: 0 }.without_dead_zone().x < 500);
        assert_eq!(Stick { x: 32767, y: 0 }.without_dead_zone(), Stick { x: 32767, y: 0 });
        assert!(Stick { x: 0, y: -32768 }.without_dead_zone().y <= -32766);
        let corner = Stick { x: -32768, y: -32768 }.without_dead_zone();
        assert!(corner.x == corner.y && corner.x < -23_000);
    }

    #[test]
    fn eight_directions() {
        let (up, down, left, right) = (Buttons::UP, Buttons::DOWN, Buttons::LEFT, Buttons::RIGHT);
        for (x, y, wanted) in [
            (0, -30000, up), (0, 30000, down), (-32768, 0, left), (32767, 0, right), (-32768, -32768, up | left),
            (20000, 20000, down | right), (30000, 5000, right), (5000, -30000, up), (9000, 9000, Buttons::NONE),
        ] {
            assert_eq!(Stick { x, y }.directions(Buttons::NONE), wanted, "{x} {y}");
        }
    }

    #[test]
    fn a_direction_near_its_limit_stays() {
        let (x, y) = (12_000, 0);
        assert_eq!(Stick { x, y }.directions(Buttons::NONE), Buttons::NONE);
        assert_eq!(Stick { x, y }.directions(Buttons::RIGHT), Buttons::RIGHT);
        // 22.5 degrees
        let edge = Stick { x: 27716, y: 11480 };
        assert_eq!(edge.directions(Buttons::RIGHT), Buttons::RIGHT);
        assert_eq!(edge.directions(Buttons::RIGHT | Buttons::DOWN), Buttons::RIGHT | Buttons::DOWN);
        // Buttons in `before` are no directions.
        assert_eq!(Stick { x, y }.directions(Buttons::A), Buttons::NONE);
    }

    #[test]
    fn moves_the_menu() {
        let mut p = Players::default();
        assert_eq!(p.plug(Who::default(), 0), Some(0));
        assert_eq!(feed(&mut p, holding(Buttons::UP)), [(PadKey::Up, true)]);
        assert_eq!(feed(&mut p, holding(Buttons::UP)), []);
        assert_eq!(feed(&mut p, holding(Buttons::LEFT)), [(PadKey::Up, false), (PadKey::Left, true)]);
        assert_eq!(feed(&mut p, tilted(-32768, 100)), []); // from the cross to the stick
        assert_eq!(feed(&mut p, tilted(-22_000, 24_000)), []); // still more left than down
        assert_eq!(feed(&mut p, tilted(0, 32767)), [(PadKey::Left, false), (PadKey::Down, true)]);
        assert_eq!(feed(&mut p, tilted(0, 0)), [(PadKey::Down, false)]);
        assert_eq!(feed(&mut p, holding(Buttons::A | Buttons::B)), [(PadKey::Ok, true), (PadKey::Back, true)]);
        assert_eq!(feed(&mut p, holding(Buttons::START)), [(PadKey::Ok, false), (PadKey::Back, false)]);
        assert_eq!(feed(&mut p, holding(Buttons::START | Buttons::BACK)), [(PadKey::Main, true)]);
        assert_eq!(feed(&mut p, holding(Buttons::GUIDE)), []);
        let mut left = Vec::new();
        p.unplug(0, 0, |key, down| left.push((key, down)));
        assert_eq!(left, [(Key::Pad(PadKey::Main), false)]);
    }

    #[test]
    fn everything_else_does_nothing_in_the_menu() {
        let mut p = Players::default();
        p.plug(Who::default(), 0);
        let others = Buttons::LEFT_TRIGGER
            | Buttons::RIGHT_TRIGGER | Buttons::START | Buttons::LEFT_STICK | Buttons::RIGHT_STICK;
        assert_eq!(feed(&mut p, Pad::new(others, Stick::default(), Stick { x: 32767, y: 0 }, [255; 2])), []);
        // The shoulders go from menu to menu, but with Back one of them is for the next game.
        assert_eq!(feed(&mut p, holding(Buttons::RIGHT_SHOULDER)), [(PadKey::PageDown, true)]);
        assert_eq!(feed(&mut p, holding(Buttons::LEFT_SHOULDER)), [(PadKey::PageDown, false), (PadKey::PageUp, true)]);
        assert_eq!(feed(&mut p, holding(Buttons::BACK | Buttons::RIGHT_SHOULDER)), [(PadKey::PageUp, false), (PadKey::Next, true)]);
        // Only a list with marks has a use for these.
        assert_eq!(feed(&mut p, holding(Buttons::X | Buttons::Y)), [(PadKey::Next, false), (PadKey::Mark, true), (PadKey::More, true)]);
    }

    #[test]
    fn a_short_press_is_seen_once() {
        let mut p = Players::default();
        assert_eq!(p.look(0), None);
        p.plug(Who::default(), 0);
        feed(&mut p, holding(Buttons::A));
        feed(&mut p, holding(Buttons::NONE));
        let look = p.look(0).unwrap();
        assert!(look.pad.buttons == Buttons::A && look.pressed == Buttons::A);
        assert_eq!(p.look(0), Some(Look::default()));
        feed(&mut p, holding(Buttons::B));
        assert_eq!(p.look(0).unwrap().pressed, Buttons::B);
        let look = p.look(0).unwrap();
        assert!(look.pad.buttons == Buttons::B && look.pressed == Buttons::NONE);
    }

    #[test]
    fn places_are_kept_and_freed() {
        let mut p = Players::default();
        let who = |id, socket| Who { id: (1, id), socket, number: 0 };
        assert_eq!([1, 2, 3].map(|n| p.plug(who(n, n as u32), 0)), [Some(0), Some(1), None]);
        p.unplug(0, 0, |_, _| panic!("nothing was held"));
        assert!(p.look(0).is_none() && p.look(1).is_some());
        // The other one stays where it is, whoever comes.
        assert_eq!(p.plug(who(3, 3), 1), Some(0));
        p.update(7, Pad::default(), |_, _| panic!("there is no player 7"));
        assert!(p.look(7).is_none());
    }

    #[test]
    fn whoever_comes_back_has_its_old_place() {
        let who = |id, socket| Who { id: (1, id), socket, number: 0 };
        let both = |first, second, at| {
            let mut p = Players::default();
            assert_eq!([first, second].map(|w| p.plug(w, 0)), [Some(0), Some(1)]);
            (0..PLAYERS).for_each(|n| p.unplug(n, at, |_, _| {}));
            p
        };
        // In the other order, two of a kind in their sockets; and two kinds in other sockets.
        let mut p = both(who(1, 1), who(1, 2), 10);
        assert_eq!([who(1, 2), who(1, 1)].map(|w| p.plug(w, 20)), [Some(1), Some(0)]);
        let mut p = both(who(1, 1), who(2, 2), 10);
        assert_eq!([who(2, 1), who(1, 2)].map(|w| p.plug(w, 20)), [Some(1), Some(0)]);
        // Another one is the first player, and so is one that comes back late.
        let mut p = both(who(1, 1), who(2, 2), 10);
        assert_eq!([who(3, 2), who(1, 1)].map(|w| p.plug(w, 20)), [Some(0), Some(1)]);
        let mut p = both(who(1, 1), who(2, 2), 10);
        assert_eq!(p.plug(who(2, 2), 10 + KEPT_US), Some(0));
    }

    #[test]
    fn both_move_the_menu() {
        let mut p = Players::default();
        p.plug(Who::default(), 0);
        p.plug(Who { socket: 1, ..Who::default() }, 0);
        for (held, wanted) in [(Buttons::GUIDE, PadKey::Main), (Buttons::START | Buttons::BACK, PadKey::Main), (Buttons::BACK | Buttons::RIGHT_SHOULDER, PadKey::Next)] {
            for player in 0..PLAYERS {
                let mut keys = Vec::new();
                p.update(player, holding(held), |key, down| keys.push((key, down)));
                p.update(player, holding(Buttons::NONE), |key, down| keys.push((key, down)));
                assert_eq!(keys, [(Key::Pad(wanted), true), (Key::Pad(wanted), false)]);
            }
        }
    }
}
