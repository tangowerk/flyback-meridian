//! Says what comes from keyboards, mice and controllers.

use crate::{println, time};
use core::cell::Cell;
use luneo_beam_usb::{Buttons, Key, Pad, Players, Who};

pub struct Keys(Cell<Players>);

impl Keys {
    pub fn new() -> Self {
        Self(Cell::new(Players::NONE))
    }

    fn change<R>(&self, with: impl FnOnce(&mut Players) -> R) -> R {
        let mut players = self.0.get();
        let result = with(&mut players);
        self.0.set(players);
        result
    }

    pub fn push(&self, key: Key, down: bool) {
        println!("key: {key:?} {down}");
    }

    pub fn move_mouse(&self, x: i16, y: i16, wheel: i16) {
        println!("mouse: {x} {y} {wheel}");
    }

    pub fn set_device(&self, device: Option<((u16, u16), &str)>, _types: bool) {
        println!("keys from: {device:?}");
    }

    pub fn plug_pad(&self, who: Who) -> Option<usize> {
        self.change(|players| players.plug(who, time::micros()))
    }

    pub fn unplug_pad(&self, player: usize) {
        self.change(|players| players.unplug(player, time::micros(), |_, _| {}));
        println!("player {player} gone");
    }

    pub fn update_pad(&self, player: usize, pad: Pad) {
        let held = |players: &mut Players| players.look(player).map_or(Buttons::NONE, |l| l.pad.buttons);
        let (before, now) = self.change(|players| {
            let before = held(players);
            players.update(player, pad, |_, _| {});
            (before, held(players))
        });
        if before != now {
            println!("player {player} holds {:#x}", now.0);
        }
    }
}
