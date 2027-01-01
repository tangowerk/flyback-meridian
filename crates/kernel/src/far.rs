//! Keys, mouse and pads from afar (the subsystem `control` of crates/remote) beside those of USB, and the screen for whoever has them. They go
//! where USB's go; as soon as a person here does anything, all that is held from afar is let go before that counts.

use crate::{display::Display, osd::{Keys, Private, change}, time};
use core::cell::Cell;
use flyback_home::Layout;
use flyback_remote::{Hands, Scene, Stage, Step};
use flyback_usb::{Buttons, Key, Look, Pad, PLAYERS};

/// Buttons held on a pad from afar, and those pressed since the last look.
type Far = Option<(u32, u32)>;

pub struct Hand {
    hands: Cell<Hands>,
    /// What comes right now comes from afar.
    busy: Cell<bool>,
    /// The mouse went somewhere from afar.
    moved: Cell<bool>,
    /// Plugged in with their first button.
    pads: Cell<[Far; PLAYERS]>,
}

impl Hand {
    pub const NONE: Self = Self { hands: Cell::new(Hands::NONE), busy: Cell::new(false), moved: Cell::new(false), pads: Cell::new([None; PLAYERS]) };

    /// Whether the mouse went somewhere from afar since the last call.
    pub fn take_moved(&self) -> bool {
        self.moved.take()
    }

    /// Together with the pad that is plugged in here.
    pub fn pad(&self, player: usize, here: Option<Look>) -> Option<Look> {
        let far = change(&self.pads, |pads| pads.get_mut(player)?.as_mut().map(|(held, pressed)| (Buttons(*held), Buttons(core::mem::take(pressed)))));
        let Some((held, pressed)) = far else { return here };
        let Look { pad, pressed: before } = here.unwrap_or_default();
        Some(Look { pad: Pad { buttons: pad.buttons | held | pressed, ..pad }, pressed: before | pressed })
    }
}

impl Keys {
    /// Before anything that comes from USB is passed on.
    fn touched(&self, tell: impl FnOnce(&mut Hands, u64)) {
        if self.hand.busy.get() {
            return;
        }
        let paused = change(&self.hand.hands, |h| {
            let now = time::micros();
            tell(h, now);
            h.paused(now).is_some()
        });
        if paused {
            self.let_go();
        }
    }

    pub fn person_presses(&self, down: bool) {
        self.touched(|h, now| h.press(down, now));
    }

    pub fn person_moves(&self, x: i16, y: i16, wheel: i16) {
        let way = x.unsigned_abs() as u32 + y.unsigned_abs() as u32 + 9 * wheel.unsigned_abs() as u32;
        self.touched(|h, now| h.mouse(way, now));
    }

    pub fn person_plays(&self, player: usize, pad: &Pad) {
        // A stick that doesn't come back to its middle isn't a person.
        let sticks = [pad.left, pad.right].iter().any(|s| s.directions(Buttons::NONE) != Buttons::NONE);
        let held = pad.buttons != Buttons::NONE || sticks;
        self.touched(|h, now| h.pad(player, held, now));
    }

    fn from_afar(&self, what: impl FnOnce()) {
        self.hand.busy.set(true);
        what();
        self.hand.busy.set(false);
    }

    /// Whatever is held from afar.
    fn let_go(&self) {
        let far = change(&self.hand.hands, |h| core::mem::take(&mut h.far));
        change(&self.hand.pads, |pads| pads.iter_mut().flatten().for_each(|p| *p = (0, 0)));
        self.from_afar(|| {
            far.usages().for_each(|u| self.push(Key::Keyboard(u), false));
            (0..3).filter(|n| far.buttons >> n & 1 != 0).for_each(|n| self.push(Key::Button(n), false));
        });
    }

    fn act(&self, step: Step) {
        self.from_afar(|| match step {
            Step::Key(usage, down) => {
                change(&self.hand.hands, |h| h.far.key(usage, down));
                self.push(Key::Keyboard(usage), down);
            }
            Step::Button(button, down) => {
                change(&self.hand.hands, |h| h.far.button(button, down));
                self.push(Key::Button(button), down);
            }
            Step::Mouse(x, y, wheel) => {
                self.hand.moved.set(true);
                self.move_mouse(x.into(), y.into(), wheel.into());
            }
            Step::Pad(player, held) => {
                let player = player as usize % PLAYERS;
                change(&self.hand.hands, |h| h.far.pads[player] = held);
                change(&self.hand.pads, |pads| {
                    let (before, pressed) = pads[player].unwrap_or_default();
                    pads[player] = Some((held, pressed | held & !before));
                });
            }
            Step::Rest(_) => {}
        });
    }
}

/// Screen and keys, for one turn of the main loop.
pub struct Eye<'a> {
    pub display: &'a mut Display,
    pub keys: &'a Keys,
    pub scene: Scene,
    pub menu: bool,
    pub over: bool,
    pub keyboard: Layout,
    /// Whoever isn't one has no business here: Stan.
    pub for_people: bool,
    /// Where the sign that somebody controls is, on each page over the picture: whoever looks doesn't get it.
    pub private: [Private; 2],
}

impl Stage for Eye<'_> {
    fn scene(&self) -> Scene {
        self.scene
    }

    fn menu(&self) -> bool {
        self.menu
    }

    fn over(&self) -> bool {
        self.menu || self.over
    }

    fn keyboard(&self) -> Layout {
        self.keyboard
    }

    fn size(&self) -> (usize, usize) {
        (self.display.fb.width, self.display.fb.height)
    }

    fn page(&self) -> usize {
        self.display.presented()
    }

    fn line(&mut self, y: usize, out: &mut [u32]) {
        let page = self.display.presented();
        // QEMU has everything in the page already, the sign that somebody controls, too: here it isn't there.
        if !self.display.has_hardware() {
            return out.copy_from_slice(self.display.fb.seen(page, y));
        }
        let over = self.display.overlay().filter(|_| self.over());
        let hidden = over.and_then(|over| self.private[over].as_deref());
        self.display.seen_line(y, page, over, hidden, self.display.pulled(), out);
    }

    fn act(&mut self, step: Step) {
        self.keys.act(step);
    }

    fn holds(&self) -> bool {
        self.keys.hand.hands.get().far != Default::default()
    }

    fn release(&mut self) {
        self.keys.let_go();
        self.keys.hand.pads.set([None; PLAYERS]);
    }

    fn paused(&self) -> Option<u64> {
        self.keys.hand.hands.get().paused(time::micros())
    }

    fn touched(&self) -> u32 {
        self.keys.hand.hands.get().touched
    }

    fn is_for_people(&self) -> bool {
        self.for_people
    }
}
