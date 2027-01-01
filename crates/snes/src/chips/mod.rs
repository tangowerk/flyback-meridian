//! Processors in cartridges.

pub mod fx;
pub mod sa1;
pub mod upd;

use alloc::{boxed::Box, sync::Arc};

use crate::cart::{Cart, Chip, Page};
use crate::state::{Keep, Keeper};
use fx::Fx;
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
    pub partner: Option<Partner>,
}

/// One that computes by itself beside the console and has the cartridge's memory in common with it. Everything that the console sees of it is up to date: it has been run up to then.
#[derive(Clone)]
pub enum Partner {
    Sa1(Box<Sa1>),
    Fx(Box<Fx>),
}

macro_rules! both {
    ($self:expr, $one:ident => $what:expr) => {
        match $self {
            Partner::Sa1($one) => $what,
            Partner::Fx($one) => $what,
        }
    };
}

impl Partner {
    fn new(cart: &Cart, lines: u16) -> Option<Partner> {
        match cart.header.chip {
            Chip::Sa1 => Some(Partner::Sa1(Box::new(Sa1::new(cart, lines)))),
            Chip::Fx => Some(Partner::Fx(Box::new(Fx::new()))),
            _ => None,
        }
    }

    fn reset(&mut self, cart: &Cart) {
        match self {
            Partner::Sa1(sa1) => sa1.reset(cart),
            Partner::Fx(fx) => fx.reset(),
        }
    }

    /// Up to a clock of the console.
    pub fn run(&mut self, until: u64, cart: &mut Cart) {
        both!(self, p => p.run(until, cart))
    }

    /// Whether it wants something from the console.
    pub fn calls(&self) -> bool {
        both!(self, p => p.calls())
    }

    /// Whether [`Partner::page`] has other answers now.
    pub fn wants_map(&mut self) -> bool {
        both!(self, p => p.wants_map())
    }

    /// Before all pages are asked for.
    pub fn settle(&mut self, cart: &Cart) {
        if let Partner::Sa1(sa1) = self {
            sa1.settle(cart);
        }
        self.wants_map();
    }

    /// 8 KB of the console's memory.
    pub fn page(&self, cart: &Cart, number: usize) -> Page {
        both!(self, p => p.page(cart, number))
    }

    /// Its registers.
    pub fn read(&mut self, at: u16) -> Option<u8> {
        both!(self, p => p.read(at))
    }

    pub fn write(&mut self, at: u16, value: u8, cart: &mut Cart) {
        both!(self, p => p.write(at, value, cart))
    }

    /// The memory of both; `moving`: without the console's processor.
    pub fn look(&self, at: u32, moving: bool, cart: &Cart) -> Option<u8> {
        match self {
            Partner::Sa1(sa1) => Some(sa1.look(at, moving, cart)),
            Partner::Fx(fx) => fx.look(at, cart),
        }
    }

    pub fn put(&mut self, at: u32, value: u8, cart: &mut Cart) {
        both!(self, p => p.put(at, value, cart))
    }

    /// What is there instead of the ROM.
    pub fn vector(&self, at: u32) -> Option<u8> {
        match self {
            Partner::Sa1(sa1) => sa1.vector(at),
            Partner::Fx(fx) => Some(fx.vector(at)),
        }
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
            both!(partner, p => p.keep(k));
            k.refuse_if(!both!(partner, p => p.is_sound()));
        }
    }
}

impl Chips {
    /// `lines`: of a picture of this console.
    pub fn new(cart: &Cart, lines: u16) -> Chips {
        Chips { upd: None, partner: Partner::new(cart, lines) }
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
