//! What is in a Super Nintendo's processors and chips.

use luneo_beam_snes::Snes as Core;

use super::Snes;
use crate::inside::{Value, Values};

/// In the order of their names, like all folders.
static CPU: [Value<Core>; 9] = [
    Value::new("a", u16::MAX, |c: &Core| c.cpu.a.into(), |c, v| c.cpu.a = v).hex(),
    // Of the data.
    Value::new("bank", 255, |c: &Core| c.cpu.db.into(), |c, v| c.cpu.db = v as u8).hex(),
    Value::new("dp", u16::MAX, |c: &Core| c.cpu.d.into(), |c, v| c.cpu.d = v).hex(),
    Value::new("flags", 255, |c| c.cpu.flags().into(), |c, v| c.cpu.set_flags(v as u8)),
    Value::new("pc", u16::MAX, |c: &Core| c.cpu.pc.into(), |c, v| c.cpu.pc = v).hex(),
    // Of the program.
    Value::new("program", 255, |c: &Core| c.cpu.pb.into(), |c, v| c.cpu.pb = v as u8).hex(),
    Value::new("sp", u16::MAX, |c: &Core| c.cpu.s.into(), |c, v| c.set_register(2, v)).hex(),
    Value::new("x", u16::MAX, |c: &Core| c.cpu.x.into(), |c, v| c.set_register(0, v)).hex(),
    Value::new("y", u16::MAX, |c: &Core| c.cpu.y.into(), |c, v| c.set_register(1, v)).hex(),
];

static SOUND: [Value<Core>; 9] = [
    Value::fixed("pc", |c: &Core| c.sound_pc().into()).hex(),
    Value::fixed("voice1", |c| c.voices()[0].into()),
    Value::fixed("voice2", |c| c.voices()[1].into()),
    Value::fixed("voice3", |c| c.voices()[2].into()),
    Value::fixed("voice4", |c| c.voices()[3].into()),
    Value::fixed("voice5", |c| c.voices()[4].into()),
    Value::fixed("voice6", |c| c.voices()[5].into()),
    Value::fixed("voice7", |c| c.voices()[6].into()),
    Value::fixed("voice8", |c| c.voices()[7].into()),
];

static VIDEO: [Value<Core>; 4] = [
    Value::new("background", 0x7FFF, |c: &Core| c.background().into(), |c, v| c.colours()[0] = v & 0x7FFF).hex(),
    Value::fixed("brightness", |c| c.display().0.into()),
    Value::fixed("height", |c| c.shown().2.into()),
    Value::fixed("mode", |c| c.display().1.into()),
];

impl Values for Snes {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("cpu", &CPU), ("sound", &SOUND), ("video", &VIDEO)];
    /// Where the chips are is nothing to be seen: looking would change something.
    const MEMORY: usize = 0x100_0000;

    fn chips(&self) -> &Core {
        &self.core
    }

    fn chips_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        out.iter_mut().zip(from..).for_each(|(b, at)| *b = self.core.peek(at as u32));
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.core.poke(address as u32, value);
    }
}
