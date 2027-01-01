//! What is in a Mega Drive's processors and chips.

use flyback_megadrive::MegaDrive as Core;

use super::MegaDrive;
use crate::inside::{Value, Values};

/// In the order of their names, like all folders.
static CPU: [Value<Core>; 18] = [
    Value::fixed("a0", |c: &Core| c.cpu.a[0]).hex(),
    Value::fixed("a1", |c: &Core| c.cpu.a[1]).hex(),
    Value::fixed("a2", |c: &Core| c.cpu.a[2]).hex(),
    Value::fixed("a3", |c: &Core| c.cpu.a[3]).hex(),
    Value::fixed("a4", |c: &Core| c.cpu.a[4]).hex(),
    Value::fixed("a5", |c: &Core| c.cpu.a[5]).hex(),
    Value::fixed("a6", |c: &Core| c.cpu.a[6]).hex(),
    Value::fixed("a7", |c: &Core| c.cpu.a[7]).hex(),
    Value::fixed("d0", |c: &Core| c.cpu.d[0]).hex(),
    Value::fixed("d1", |c: &Core| c.cpu.d[1]).hex(),
    Value::fixed("d2", |c: &Core| c.cpu.d[2]).hex(),
    Value::fixed("d3", |c: &Core| c.cpu.d[3]).hex(),
    Value::fixed("d4", |c: &Core| c.cpu.d[4]).hex(),
    Value::fixed("d5", |c: &Core| c.cpu.d[5]).hex(),
    Value::fixed("d6", |c: &Core| c.cpu.d[6]).hex(),
    Value::fixed("d7", |c: &Core| c.cpu.d[7]).hex(),
    Value::fixed("pc", |c: &Core| c.cpu.pc).hex(),
    Value::fixed("sr", |c: &Core| c.cpu.sr().into()).hex(),
];

static SOUND: [Value<Core>; 6] = [
    // Which of the six channels have a key pressed, a bit for each.
    Value::fixed("keys", |c| c.sound().pressed().into()),
    Value::fixed("noise", |c| c.tones().loudness()[3].into()),
    Value::fixed("pc", |c: &Core| c.sound_pc().into()).hex(),
    Value::fixed("tone1", |c| c.tones().loudness()[0].into()),
    Value::fixed("tone2", |c| c.tones().loudness()[1].into()),
    Value::fixed("tone3", |c| c.tones().loudness()[2].into()),
];

static VIDEO: [Value<Core>; 4] = [
    Value::new("background", 0xEEE, |c: &Core| c.background().into(), |c, v| c.set_background(v)).hex(),
    Value::fixed("height", |c| c.picture().1 as _),
    // 0: everything is as the colour around it.
    Value::fixed("on", |c| (c.video().register(1) >> 6 & 1).into()),
    Value::fixed("width", |c| if c.video().register(12) & 1 != 0 { 320 } else { 256 }),
];

impl Values for MegaDrive {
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
        out.iter_mut().zip(from..).for_each(|(b, at)| *b = self.core.peek(at as u32).to_be_bytes()[at & 1]);
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.core.poke(address as u32, value);
    }
}
