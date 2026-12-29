//! A picture that is pulled down at its bar, as on an Amiga, to see what is behind it: with the button of the mouse held, or with keys.

/// From top to bottom with a key that is held, and how long after it went down that begins.
const WAY_US: i64 = 1_500_000;
const HOLD_US: u64 = 250_000;
/// One press goes this part of the height.
const STEP: i32 = 48;

/// How high the picture is, and its bar: that is always on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub height: i32,
    pub bar: i32,
}

impl Room {
    fn most(self) -> i32 {
        (self.height - self.bar).max(0)
    }
}

#[derive(Clone, Copy, Debug)]
enum Held {
    /// The line of the picture that has the pointer, and whether it went anywhere.
    Mouse { at: i32, moved: bool },
    /// Where it was before, which way it goes, since when, and so many lines since then.
    Keys { from: i32, way: i32, since: u64, gone: i32 },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pull {
    lines: i32,
    held: Option<Held>,
}

impl Pull {
    /// So many lines down it is.
    pub fn lines(&self) -> i32 {
        self.lines
    }

    /// Pulled down, or about to be.
    pub fn is_there(&self) -> bool {
        self.lines > 0 || self.held.is_some()
    }

    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub fn has_mouse(&self) -> bool {
        matches!(self.held, Some(Held::Mouse { .. }))
    }

    pub fn has_keys(&self) -> bool {
        matches!(self.held, Some(Held::Keys { .. }))
    }

    /// The button went down on the bar, with the pointer in this line of the screen.
    pub fn grab(&mut self, y: i32) {
        self.held = Some(Held::Mouse { at: y - self.lines, moved: false });
    }

    /// The pointer is in this line now.
    pub fn drag(&mut self, y: i32, room: Room) {
        if let Some(Held::Mouse { at, moved }) = &mut self.held {
            let lines = (y - *at).clamp(0, room.most());
            *moved |= lines != self.lines;
            self.lines = lines;
        }
    }

    /// From now on arrows move it.
    pub fn take_keys(&mut self, now: u64) {
        self.held = Some(Held::Keys { from: self.lines, way: 0, since: now, gone: 0 });
    }

    /// An arrow went down or up.
    pub fn arrow(&mut self, is_down: bool, pressed: bool, now: u64, room: Room) {
        let Some(Held::Keys { way, since, gone, .. }) = &mut self.held else { return };
        let to = if is_down { 1 } else { -1 };
        if pressed {
            (*way, *since, *gone) = (to, now + HOLD_US, 0);
            self.lines = (self.lines + to * (room.height / STEP).max(2)).clamp(0, room.most());
        } else if *way == to {
            *way = 0;
        }
    }

    /// Call it for every picture.
    pub fn turn(&mut self, now: u64, room: Room) {
        if let Some(Held::Keys { way, since, gone, .. }) = &mut self.held
            && *way != 0
            && let Some(us) = now.checked_sub(*since)
        {
            let all = (us.min(WAY_US as u64) as i64 * room.height as i64 / WAY_US) as i32;
            self.lines += *way * (all - core::mem::replace(gone, all));
        }
        self.lines = self.lines.clamp(0, room.most());
    }

    /// The button went up, or OK was pressed: it stays where it is. True: that is right at the bottom, and what is behind it comes to the front.
    pub fn let_go(&mut self, room: Room) -> bool {
        let moved = match self.held.take() {
            Some(Held::Mouse { moved, .. }) => moved,
            Some(Held::Keys { .. }) => true,
            None => false,
        };
        // Nobody wants to see so little of anything.
        let near = room.bar / 2;
        if self.lines < near {
            self.lines = 0;
        }
        moved && self.lines > 0 && self.lines >= room.most() - near
    }

    /// Back to where it was before the keys moved it.
    pub fn give_up(&mut self) {
        if let Some(Held::Keys { from, .. }) = self.held.take() {
            self.lines = from;
        }
    }

    /// The pictures have another height now.
    pub fn fit(&mut self, before: i32, room: Room) {
        self.lines = (self.lines * room.height / before.max(1)).clamp(0, room.most());
        if let Some(Held::Mouse { .. }) = self.held {
            self.held = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room { height: 288, bar: 44 };

    #[test]
    fn the_mouse_pulls() {
        let mut p = Pull::default();
        p.grab(10);
        assert!(p.is_there() && p.has_mouse());
        assert!(!p.let_go(ROOM) && !p.is_there(), "only a click");
        p.grab(10);
        p.drag(110, ROOM);
        assert!((p.lines(), p.let_go(ROOM), p.lines()) == (100, false, 100) && p.is_there());
        // Taken again at another place of the bar it doesn't jump.
        p.grab(120);
        p.drag(121, ROOM);
        assert_eq!(p.lines(), 101);
        p.drag(-500, ROOM);
        assert_eq!((p.lines(), p.let_go(ROOM), p.is_there()), (0, false, false));
        // Nearly at the top is at the top.
        p.grab(10);
        p.drag(25, ROOM);
        assert!(p.lines() == 15 && !p.let_go(ROOM) && p.lines() == 0);
        // The bar is always there; let go down there, and what is behind comes.
        p.grab(10);
        p.drag(10_000, ROOM);
        assert_eq!((p.lines(), p.let_go(ROOM)), (244, true));
        p.drag(50, ROOM);
        assert_eq!(p.lines(), 244, "nobody holds it");
    }

    #[test]
    fn keys_pull() {
        let mut p = Pull::default();
        p.take_keys(0);
        p.arrow(true, true, 0, ROOM);
        p.turn(100_000, ROOM);
        p.arrow(true, false, 100_000, ROOM);
        assert_eq!(p.lines(), 6, "one press, one step");
        p.arrow(true, true, 1_000_000, ROOM);
        (0..=45).for_each(|i| p.turn(1_250_000 + i * 16_667, ROOM));
        // Half of the way in half of the time.
        assert!((150..160).contains(&p.lines()), "{}", p.lines());
        // The other arrow goes down before this one goes up.
        p.arrow(false, true, 2_000_000, ROOM);
        p.arrow(true, false, 2_000_000, ROOM);
        p.turn(9_000_000, ROOM);
        assert_eq!(p.lines(), 0);
        p.arrow(false, false, 9_000_000, ROOM);
        p.arrow(true, true, 9_000_000, ROOM);
        p.turn(99_000_000, ROOM);
        assert_eq!((p.lines(), p.let_go(ROOM)), (244, true));
    }

    #[test]
    fn it_can_be_given_up_and_fits_other_pictures() {
        let mut p = Pull::default();
        p.grab(0);
        p.drag(100, ROOM);
        p.let_go(ROOM);
        p.take_keys(0);
        p.arrow(true, true, 0, ROOM);
        p.give_up();
        assert_eq!((p.lines(), p.has_keys()), (100, false));
        p.fit(288, Room { height: 576, bar: 80 });
        assert_eq!(p.lines(), 200);
        p.fit(0, Room { height: 0, bar: 80 });
        assert_eq!(p.lines(), 0);
    }
}
