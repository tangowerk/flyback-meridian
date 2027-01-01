//! What is in an Atari 2600's processor and chips.

use alloc::format;

use flyback_a2600::A2600 as Core;
use flyback_a2600::sound::Voice;

use super::A2600;
use crate::inside::{Value, Values};

// In the order of their names, like all folders.
static CART: [Value<Core>; 2] = [Value::words("kind", |c| c.board.cart.name()), Value::fixed("part", |c| c.board.cart.parts[0].into())];

static CPU: [Value<Core>; 6] = [
    Value::new("a", 255, |c| c.cpu.a.into(), |c, v| c.cpu.a = v as u8),
    Value::new("flags", 255, |c| c.cpu.flags().into(), |c, v| c.cpu.set_flags(v as u8)),
    Value::new("pc", u16::MAX, |c: &Core| c.cpu.pc.into(), |c, v| c.cpu.pc = v).hex(),
    Value::new("s", 255, |c| c.cpu.s.into(), |c, v| c.cpu.s = v as u8),
    Value::new("x", 255, |c| c.cpu.x.into(), |c, v| c.cpu.x = v as u8),
    Value::new("y", 255, |c| c.cpu.y.into(), |c, v| c.cpu.y = v as u8),
];

static PICTURE: [Value<Core>; 6] = [
    Value::new("background", 127, |c| c.board.tia.colours[3].into(), |c, v| c.board.tia.colours[3] = v as u8),
    // As many as the program makes, which decides itself.
    Value::fixed("lines", |c| c.board.tv.lines.into()),
    Value::new("player0", 127, |c| c.board.tia.colours[0].into(), |c, v| c.board.tia.colours[0] = v as u8),
    Value::new("player1", 127, |c| c.board.tia.colours[1].into(), |c, v| c.board.tia.colours[1] = v as u8),
    Value::new("playfield", 127, |c| c.board.tia.colours[2].into(), |c, v| c.board.tia.colours[2] = v as u8),
    Value::words("refresh", |c| {
        let hundredths = flyback_a2600::clock(c.config().colours) as u64 * 100 / c.told().1.max(1) as u64;
        format!("{}.{:02}", hundredths / 100, hundredths % 100)
    }),
];

fn voice(c: &Core, i: usize) -> &Voice {
    &c.board.tia.voices[i]
}

static SOUND: [Value<Core>; 6] = [
    Value::new("control0", 15, |c| voice(c, 0).control.into(), |c, v| c.board.tia.voices[0].control = v as u8),
    Value::new("control1", 15, |c| voice(c, 1).control.into(), |c, v| c.board.tia.voices[1].control = v as u8),
    Value::new("pitch0", 31, |c| voice(c, 0).pitch.into(), |c, v| c.board.tia.voices[0].pitch = v as u8),
    Value::new("pitch1", 31, |c| voice(c, 1).pitch.into(), |c, v| c.board.tia.voices[1].pitch = v as u8),
    Value::new("volume0", 15, |c| voice(c, 0).volume.into(), |c, v| c.board.tia.voices[0].volume = v as u8),
    Value::new("volume1", 15, |c| voice(c, 1).volume.into(), |c, v| c.board.tia.voices[1].volume = v as u8),
];

static TIMER: [Value<Core>; 1] = [Value::new("timer", 255, |c| c.board.riot.timer.into(), |c, v| c.board.riot.timer = v as u8)];

impl Values for A2600 {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("cart", &CART), ("cpu", &CPU), ("picture", &PICTURE), ("riot", &TIMER), ("sound", &SOUND)];
    /// Where the chips are is nothing to be seen: looking would change something.
    const MEMORY: usize = 0x2000;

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
