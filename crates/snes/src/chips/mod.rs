//! Chips in cartridges: processors, and what unpacks, sorts or counts the time.

pub mod clock;
pub mod cx4;
pub mod fx;
pub mod obc1;
pub mod sa1;
pub mod sdd1;
pub mod spc7110;
pub mod upd;

use alloc::{boxed::Box, sync::Arc};

use crate::cart::{Cart, Chip, Page};
use crate::state::{Keep, Keeper};
use clock::{Clock, Srtc};
use cx4::Cx4;
use fx::Fx;
use obc1::Obc1;
use sa1::Sa1;
use sdd1::Sdd1;
use spc7110::Spc7110;
use upd::{Program, Upd};

/// What is added to an address that leads to a chip, as each board has its registers elsewhere: the upper one is at 0x4000, at 0x1000, or at every other byte; and the memory of the large ones.
pub const FAR: u32 = 0;
pub const NEAR: u32 = 1 << 16;
pub const NEXT: u32 = 2 << 16;
pub const MEMORY: u32 = 3 << 16;

/// As long as nobody has brought a chip's program it isn't there: all that is read is 0.
#[derive(Clone, Default)]
pub struct Chips {
    upd: Option<Upd>,
    pub(crate) partner: Option<Box<dyn Partner>>,
}

/// What a processor in a cartridge catches up with at most, half a second: one that nobody asked for long doesn't hold up the console.
const MOST: u64 = 10_000_000;

/// One that does something by itself beside the console and may have the cartridge's memory in common with it. Everything that the console sees of it is up to date: it has been run up to then.
pub(crate) trait Partner: Keep + Send {
    fn copy(&self) -> Box<dyn Partner>;
    fn reset(&mut self, cart: &Cart);

    /// Whether what came from a state can be true.
    fn is_sound(&self) -> bool {
        true
    }

    /// Up to a clock of the console.
    fn run(&mut self, until: u64, cart: &mut Cart) {
        let _ = (until, cart);
    }

    /// Whether it wants something from the console.
    fn calls(&self) -> bool {
        false
    }

    /// Whether [`Partner::page`] has other answers than the last time.
    fn wants_map(&mut self) -> bool {
        false
    }

    /// It took the ROM for itself (`true`) or gave it back: all pages of this kind are of the other one now. Quicker than asking for each.
    fn takes_rom(&mut self) -> Option<bool> {
        None
    }

    /// Before all pages are asked for.
    fn settle(&mut self, cart: &Cart) {
        let _ = cart;
    }

    /// 8 KB of the console's memory.
    fn page(&self, cart: &Cart, number: usize) -> Page {
        cart.page(number)
    }

    /// Its registers.
    fn read(&mut self, at: u16, cart: &Cart) -> Option<u8> {
        let _ = (at, cart);
        None
    }

    fn write(&mut self, at: u16, value: u8, cart: &mut Cart) {
        let _ = (at, value, cart);
    }

    /// The memory of both; `moving`: without the console's processor.
    fn look(&mut self, at: u32, moving: bool, cart: &Cart) -> Option<u8> {
        let _ = (at, moving, cart);
        None
    }

    fn put(&mut self, at: u32, value: u8, cart: &mut Cart) {
        let _ = (at, value, cart);
    }

    /// What is there instead of the ROM.
    fn vector(&self, at: u32) -> Option<u8> {
        let _ = at;
        None
    }

    /// A transfer on this channel begins at an address of the console. `true`: what it reads is asked for by [`Partner::moved`].
    fn moves(&mut self, channel: usize, at: u32, cart: &Cart) -> bool {
        let _ = (channel, at, cart);
        false
    }

    fn moved(&mut self, cart: &Cart) -> u8 {
        let _ = cart;
        0
    }

    /// The time of the day, for one that has a clock.
    fn clock(&mut self) -> Option<&mut Clock> {
        None
    }
}

impl Clone for Box<dyn Partner> {
    fn clone(&self) -> Self {
        self.copy()
    }
}

impl Keep for Chips {
    fn keep(&mut self, k: &mut Keeper) {
        let (is, mut was) = (self.upd.is_some(), self.upd.is_some());
        was.keep(k);
        k.refuse_if(is != was);
        if let Some(upd) = &mut self.upd {
            upd.keep(k);
            k.refuse_if(!upd.is_sound());
        }
        if let Some(partner) = &mut self.partner {
            partner.keep(k);
            k.refuse_if(!partner.is_sound());
        }
    }
}

impl Chips {
    /// `lines`: of a picture of this console.
    pub fn new(cart: &Cart, lines: u16) -> Chips {
        let partner: Option<Box<dyn Partner>> = match cart.header.chip {
            Chip::Sa1 => Some(Box::new(Sa1::new(cart, lines))),
            Chip::Fx => Some(Box::new(Fx::new())),
            Chip::Cx4 => Some(Box::new(Cx4::new())),
            Chip::Obc1 => Some(Box::new(Obc1)),
            Chip::Clock => Some(Box::new(Srtc::new())),
            Chip::Sdd1 => Some(Box::new(Sdd1::new())),
            Chip::Spc7110 => Some(Box::new(Spc7110::new())),
            _ => None,
        };
        Chips { upd: None, partner }
    }

    /// The chip with a program of its own; `false`: this isn't one for it.
    pub fn set_program(&mut self, chip: Chip, program: &[u8]) -> bool {
        let Some(program) = Program::read(program).filter(|p| p.is_large() == matches!(chip, Chip::St(_)) && chip.file().is_some()) else { return false };
        self.upd = Some(Upd::new(Arc::new(program)));
        true
    }

    /// The button was pressed.
    pub fn reset(&mut self, cart: &Cart) {
        if let Some(partner) = &mut self.partner {
            partner.reset(cart);
        }
        if let Some(upd) = &mut self.upd {
            upd.reset();
        }
    }

    fn is_status(at: u32) -> bool {
        match at & 3 << 16 {
            NEAR => at & 0x1000 != 0,
            NEXT => at & 1 != 0,
            _ => at & 0x4000 != 0,
        }
    }

    pub fn read(&mut self, at: u32, now: u64) -> u8 {
        let Some(upd) = &mut self.upd else { return 0 };
        if at & 3 << 16 == MEMORY {
            upd.memory(at, now)
        } else if Self::is_status(at) {
            upd.status(now)
        } else {
            upd.read(now)
        }
    }

    pub fn write(&mut self, at: u32, value: u8, now: u64) {
        let Some(upd) = &mut self.upd else { return };
        if at & 3 << 16 == MEMORY {
            upd.put(at, value, now);
        } else if !Self::is_status(at) {
            upd.write(value, now);
        }
    }

    /// What a battery keeps in the chip itself.
    pub fn battery(&self) -> Option<&[u8]> {
        self.upd.as_ref().filter(|u| u.is_large()).map(|u| &u.ram[..])
    }

    pub fn set_battery(&mut self, kept: &[u8]) -> bool {
        match &mut self.upd {
            Some(upd) if kept.len() == upd.ram.len() => {
                upd.ram.copy_from_slice(kept);
                true
            }
            _ => false,
        }
    }

    /// Since somebody asked.
    pub fn written(&mut self) -> Option<&mut bool> {
        self.upd.as_mut().filter(|u| u.is_large()).map(|u| &mut u.written)
    }
}
