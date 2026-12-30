//! Says what comes from keyboards, mice and controllers.

use crate::{println, time};
use core::cell::{Cell, RefCell};
use luneo_beam_usb::{Buttons, Key, Link, Pad, Players, Seats, Swap, Who};

/// Who has which place, and what the page that shows it would say.
pub struct Keys(Cell<Players>, RefCell<Seats>);

impl Keys {
    pub fn new() -> Self {
        let mut seats = Seats::NONE;
        seats.look(true, |_| Pad::default());
        Self(Cell::new(Players::NONE), RefCell::new(seats))
    }

    fn change<R>(&self, with: impl FnOnce(&mut Players) -> R) -> R {
        let mut players = self.0.get();
        let result = with(&mut players);
        self.0.set(players);
        result
    }

    /// As with the German layout.
    pub fn push_of(&self, swap: Swap, key: Key, down: bool) {
        self.push(swap.turn(key, true), down);
    }

    pub fn push(&self, key: Key, down: bool) {
        println!("key: {key:?} {down}");
    }

    pub fn move_mouse(&self, x: i16, y: i16, wheel: i16) {
        println!("mouse: {x} {y} {wheel}");
    }

    pub fn set_device(&self, device: Option<(u16, u16)>, _types: bool) {
        println!("keys from: {device:?}");
    }

    pub fn plug_pad(&self, who: Who) -> Option<usize> {
        let player = self.change(|players| players.plug(who, time::micros()))?;
        self.1.borrow_mut().plug(player, who.id, time::micros());
        Some(player)
    }

    pub fn name_pad(&self, player: usize, link: Link, name: &str) {
        self.1.borrow_mut().name(player, link, name);
        println!("player {player} is {name:?}, {link:?}");
    }

    pub fn unplug_pad(&self, player: usize) {
        self.change(|players| players.unplug(player, time::micros(), |_, _| {}));
        self.1.borrow_mut().unplug(player, time::micros());
        println!("player {player} gone");
        self.tell(player);
    }

    pub fn update_pad(&self, player: usize, pad: Pad) {
        let held = |players: &mut Players| players.look(player).map_or(Buttons::NONE, |l| l.pad.buttons);
        let (before, now) = self.change(|players| {
            let before = held(players);
            players.update(player, pad, |_, _| {});
            (before, held(players))
        });
        self.1.borrow_mut().report(player, pad, time::micros());
        if before != now {
            println!("player {player} holds {:#x}", now.0);
            self.tell(player);
        }
    }

    fn tell(&self, player: usize) {
        if let Some(seat) = &self.1.borrow().all()[player] {
            let g = &seat.gauge;
            println!("page {player}: presses {:?}, sticks {} {} {} {}, counts as {:#x}, triggers {:?}, gone {}, came back {}", g.presses, g.pad.left.x, g.pad.left.y, g.pad.right.x, g.pad.right.y, g.stick.0, g.pad.triggers, seat.gone(time::micros()).is_some(), seat.returns);
        }
    }
}
