//! What is in a NES's processor and chips.

use luneo_beam_nes::Nes as Core;

use super::Nes;
use crate::inside::{Value, Values};

/// In the order of their names, like all folders.
static CPU: [Value<Core>; 6] = [
    Value::new("a", 255, |c| c.cpu.a.into(), |c, v| c.cpu.a = v as u8),
    Value::new("flags", 255, |c| c.cpu.flags().into(), |c, v| c.cpu.set_flags(v as u8)),
    Value::new("pc", u16::MAX, |c: &Core| c.cpu.pc.into(), |c, v| c.cpu.pc = v).hex(),
    Value::new("sp", 255, |c| c.cpu.s.into(), |c, v| c.cpu.s = v as u8),
    Value::new("x", 255, |c| c.cpu.x.into(), |c, v| c.cpu.x = v as u8),
    Value::new("y", 255, |c| c.cpu.y.into(), |c, v| c.cpu.y = v as u8),
];

static VIDEO: [Value<Core>; 6] = [
    Value::new("background", 63, |c| c.ppu.palette[0].into(), |c, v| c.ppu.set_background(v as u8)),
    Value::fixed("control", |c: &Core| c.ppu.ctrl.into()).hex(),
    Value::fixed("line", |c| c.ppu.line.into()),
    Value::fixed("mapper", |c| c.cart.header.mapper.into()),
    Value::fixed("mask", |c: &Core| c.ppu.mask.into()).hex(),
    Value::fixed("place", |c: &Core| c.ppu.v.into()).hex(),
];

impl Values for Nes {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("cpu", &CPU), ("video", &VIDEO)];
    /// Where the chips are is nothing to be seen: looking would change something.
    const MEMORY: usize = 0x1_0000;

    fn chips(&self) -> &Core {
        &self.core
    }

    fn chips_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        out.iter_mut().zip(from..).for_each(|(b, at)| *b = self.core.peek(at as u16));
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.core.poke(address as u16, value);
    }
}
