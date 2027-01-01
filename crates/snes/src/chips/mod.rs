//! Processors in cartridges.

pub mod sa1;
pub mod upd;

use alloc::{boxed::Box, sync::Arc};

use crate::cart::{Cart, Chip};
use crate::state::{Keep, Keeper};
use sa1::Sa1;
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
    pub sa1: Option<Box<Sa1>>,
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
        if let Some(sa1) = &mut self.sa1 {
            sa1.keep(k);
            k.refuse_if(!sa1.is_sound());
        }
    }
}

impl Chips {
    /// `lines`: of a picture of this console.
    pub fn new(cart: &Cart, lines: u16) -> Chips {
        Chips { upd: None, sa1: (cart.header.chip == Chip::Sa1).then(|| Box::new(Sa1::new(cart, lines))) }
    }

    /// The chip with a program of its own; `false`: this isn't one for it.
    pub fn set_program(&mut self, chip: Chip, program: &[u8]) -> bool {
        let Some(program) = Program::read(program).filter(|p| p.is_large() == matches!(chip, Chip::St(_)) && chip.file().is_some()) else { return false };
        self.upd = Some(Upd::new(Arc::new(program)));
        true
    }

    /// The button was pressed.
    pub fn reset(&mut self, cart: &Cart) {
        if let Some(sa1) = &mut self.sa1 {
            sa1.reset(cart);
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
