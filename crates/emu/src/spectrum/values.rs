//! What is in a Spectrum's processor and chips.

use flyback_spectrum::{Model, Spectrum as Core};

use super::Spectrum;
use crate::inside::{Value, Values};

// In the order of their names, like all folders.
static CPU: [Value<Core>; 11] = [
    Value::new("a", 255, |c| c.cpu.a.into(), |c, v| c.cpu.a = v as u8),
    Value::new("bc", u16::MAX, |c: &Core| c.cpu.pair(0).into(), |c, v| c.cpu.set_pair(0, v)).hex(),
    Value::new("de", u16::MAX, |c: &Core| c.cpu.pair(2).into(), |c, v| c.cpu.set_pair(2, v)).hex(),
    Value::new("flags", 255, |c| c.cpu.f.into(), |c, v| c.cpu.f = v as u8),
    Value::new("hl", u16::MAX, |c: &Core| c.cpu.pair(4).into(), |c, v| c.cpu.set_pair(4, v)).hex(),
    Value::new("i", 255, |c| c.cpu.i.into(), |c, v| c.cpu.i = v as u8),
    Value::new("ix", u16::MAX, |c: &Core| c.cpu.ix.into(), |c, v| c.cpu.ix = v).hex(),
    Value::new("iy", u16::MAX, |c: &Core| c.cpu.iy.into(), |c, v| c.cpu.iy = v).hex(),
    Value::new("mode", 2, |c| c.cpu.mode.into(), |c, v| c.cpu.mode = v as u8),
    Value::new("pc", u16::MAX, |c: &Core| c.cpu.pc.into(), |c, v| c.cpu.pc = v).hex(),
    Value::new("sp", u16::MAX, |c: &Core| c.cpu.sp.into(), |c, v| c.cpu.sp = v).hex(),
];

static MACHINE: [Value<Core>; 2] = [
    Value::words("model", |c| if c.board.model() == Model::K128 { "128k" } else { "48k" }.into()),
    // What was last sent to port 7FFD: the bank at C000, which picture is shown, which ROM is there.
    Value::fixed("paging", |c: &Core| c.board.paging().into()).hex(),
];

static PICTURE: [Value<Core>; 1] = [Value::new("border", 7, |c| c.board.screen.border.into(), |c, v| c.board.screen.border = v as u8)];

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

static TAPE: [Value<Core>; 3] = [
    Value::fixed("block", |c| c.board.tape.as_ref().map_or(0, |t| t.at.block + 1)),
    Value::fixed("blocks", |c| c.board.tape.as_ref().map_or(0, |t| t.blocks() as u32)),
    Value::words("recorder", |c| if c.board.recorder.plays { "plays" } else { "stands" }.into()),
];

impl Values for Spectrum {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("cpu", &CPU), ("machine", &MACHINE), ("picture", &PICTURE), ("sound", &SOUND), ("tape", &TAPE)];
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
