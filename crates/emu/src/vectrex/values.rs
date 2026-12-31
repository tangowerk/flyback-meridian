//! What is in a Vectrex's processor and chips.

use luneo_beam_vectrex::Vectrex as Core;

use super::Vectrex;
use crate::inside::{Value, Values};

/// In the order of their names, like all folders.
static BEAM: [Value<Core>; 4] = [
    Value::words("light", |c| if c.board.beam.is_lit() { "on" } else { "off" }.into()),
    Value::fixed("strokes", |c| c.trail().iter().count() as u32),
    Value::words("x", |c| alloc::format!("{}", c.board.beam.place()[0] as i32)),
    Value::words("y", |c| alloc::format!("{}", c.board.beam.place()[1] as i32)),
];

static CPU: [Value<Core>; 9] = [
    Value::new("a", 255, |c| c.cpu.a.into(), |c, v| c.cpu.a = v as u8),
    Value::new("b", 255, |c| c.cpu.b.into(), |c, v| c.cpu.b = v as u8),
    Value::new("dp", 255, |c| c.cpu.dp.into(), |c, v| c.cpu.dp = v as u8),
    Value::new("flags", 255, |c| c.cpu.cc.into(), |c, v| c.cpu.cc = v as u8),
    Value::new("pc", u16::MAX, |c: &Core| c.cpu.pc.into(), |c, v| c.cpu.pc = v).hex(),
    Value::new("s", u16::MAX, |c: &Core| c.cpu.s.into(), |c, v| c.cpu.s = v).hex(),
    Value::new("u", u16::MAX, |c: &Core| c.cpu.u.into(), |c, v| c.cpu.u = v).hex(),
    Value::new("x", u16::MAX, |c: &Core| c.cpu.x.into(), |c, v| c.cpu.x = v).hex(),
    Value::new("y", u16::MAX, |c: &Core| c.cpu.y.into(), |c, v| c.cpu.y = v).hex(),
];

fn sound(c: &Core, at: usize) -> u32 {
    c.board.psg.registers()[at & 15].into()
}

fn tone(c: &Core, at: usize) -> u32 {
    sound(c, 2 * at) | (sound(c, 2 * at + 1) & 15) << 8
}

static SOUND: [Value<Core>; 8] = [
    Value::fixed("mixer", |c: &Core| sound(c, 7)).hex(),
    Value::fixed("noise", |c| sound(c, 6)),
    Value::fixed("tone1", |c| tone(c, 0)),
    Value::fixed("tone2", |c| tone(c, 1)),
    Value::fixed("tone3", |c| tone(c, 2)),
    Value::fixed("volume1", |c| sound(c, 8)),
    Value::fixed("volume2", |c| sound(c, 9)),
    Value::fixed("volume3", |c| sound(c, 10)),
];

impl Values for Vectrex {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("beam", &BEAM), ("cpu", &CPU), ("sound", &SOUND)];
    /// Where the chips are is nothing to be seen: looking would change something.
    const MEMORY: usize = 0x1_0000;

    fn chips(&self) -> &Core {
        &self.core
    }

    fn chips_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        out.iter_mut().zip(from..).for_each(|(b, at)| *b = self.core.board.peek(at as u16));
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.core.board.poke(address as u16, value);
    }
}
