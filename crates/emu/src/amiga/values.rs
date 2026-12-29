//! What is in an Amiga's processor and chips.

use luneo_beam_a500::Amiga as Core;

use super::Amiga;
use crate::inside::{Value, Values};

const BACKGROUND: u16 = 0x180;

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
    // Two words are already read.
    Value::fixed("pc", |c: &Core| c.cpu.pc.wrapping_sub(4) & 0xFF_FFFF).hex(),
    Value::fixed("sr", |c: &Core| c.cpu.sr().into()).hex(),
];

static DRIVE: [Value<Core>; 3] = [
    // Doesn't wait for the disk to turn. Some programs notice.
    Value::new("fast", 1, |c| c.board.disk.fast.into(), |c, v| c.board.disk.fast = v != 0),
    Value::fixed("motor", |c| c.board.drives[0].motor.into()),
    Value::fixed("track", |c| c.board.drives[0].track() as u32),
];

static SOUND: [Value<Core>; 1] = [Value::new("filter", 1, |c| c.board.mixer.filter.into(), |c, v| c.board.mixer.filter = v != 0)];

static VIDEO: [Value<Core>; 5] = [
    Value::new("background", 0xFFF, |c: &Core| c.board.shows(BACKGROUND).into(), |c, v| c.board.set(BACKGROUND, v)).hex(),
    Value::fixed("line", |c| c.board.v as u32),
    Value::fixed("mode", |c: &Core| c.board.shows(0x100).into()).hex(),
    Value::fixed("planes", |c| (c.board.shows(0x100) >> 12 & 7).into()),
    Value::new("sprites", 1, |c| (c.board.dmacon >> 5 & 1).into(), |c, v| c.board.set(0x096, if v != 0 { 0x8020 } else { 0x20 })),
];

impl Values for Amiga {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("cpu", &CPU), ("drive", &DRIVE), ("sound", &SOUND), ("video", &VIDEO)];
    /// Every address the processor has. Where the chips are is nothing to be seen: looking would change something.
    const MEMORY: usize = 1 << 24;

    fn chips(&self) -> &Core {
        &self.core
    }

    fn chips_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        let board = &self.core.board;
        out.iter_mut().zip(from as u32..).for_each(|(b, at)| *b = board.peek(at).to_be_bytes()[at as usize & 1]);
    }

    fn poke(&mut self, address: usize, value: u8) {
        let at = address as u32 & !1;
        let mut word = self.core.board.peek(at).to_be_bytes();
        word[address & 1] = value;
        self.core.board.poke(at, u16::from_be_bytes(word));
    }
}
