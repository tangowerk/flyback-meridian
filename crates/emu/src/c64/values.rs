//! What is in a C64's chips.

use badline_core::c64::C64 as Core;
use badline_core::c64::pla::{Target, decode};
use badline_core::machine::Machine as _;

use super::{C64, Game};
use crate::inside::{Files, Value, Values};

fn video(c: &mut Core, register: u8, value: u16) {
    c.bus.vic.write(register, value as u8);
}

fn sound(c: &mut Core, register: u8, value: u8) {
    let now = c.bus.now;
    c.bus.sid.write(register, value, now);
}

fn tone(c: &mut Core, voice: u8, value: u16) {
    let [low, high] = value.to_le_bytes();
    sound(c, voice * 7, low);
    sound(c, voice * 7 + 1, high);
}

/// In the order of their names, like all folders.
static CPU: [Value<Core>; 6] = [
    Value::new("a", 255, |c| c.cpu.a.into(), |c, v| c.cpu.a = v as u8),
    Value::new("flags", 255, |c| c.cpu.p.into(), |c, v| c.cpu.p = v as u8),
    Value::new("pc", u16::MAX, |c: &Core| c.cpu.pc.into(), |c, v| c.cpu.set_pc(v)).hex(),
    Value::new("sp", 255, |c| c.cpu.s.into(), |c, v| c.cpu.s = v as u8),
    Value::new("x", 255, |c| c.cpu.x.into(), |c, v| c.cpu.x = v as u8),
    Value::new("y", 255, |c| c.cpu.y.into(), |c, v| c.cpu.y = v as u8),
];

static VIDEO: [Value<Core>; 9] = [
    Value::new("background", 15, |c| (c.bus.vic.regs[0x21] & 15).into(), |c, v| video(c, 0x21, v)),
    Value::new("background1", 15, |c| (c.bus.vic.regs[0x22] & 15).into(), |c, v| video(c, 0x22, v)),
    Value::new("background2", 15, |c| (c.bus.vic.regs[0x23] & 15).into(), |c, v| video(c, 0x23, v)),
    Value::new("background3", 15, |c| (c.bus.vic.regs[0x24] & 15).into(), |c, v| video(c, 0x24, v)),
    Value::new("border", 15, |c| (c.bus.vic.regs[0x20] & 15).into(), |c, v| video(c, 0x20, v)),
    Value::fixed("line", |c| c.bus.vic.line.into()),
    // Where the letters of the screen are in memory.
    Value::fixed("screen", |c: &Core| c.bus.vic_bank() as u32 | (c.bus.vic.regs[0x18] as u32 >> 4) << 10).hex(),
    Value::new("sprites", 255, |c| c.bus.vic.regs[0x15].into(), |c, v| video(c, 0x15, v)),
    Value::new("sprites_behind", 255, |c| c.bus.vic.regs[0x1B].into(), |c, v| video(c, 0x1B, v)),
];

static SOUND: [Value<Core>; 9] = [
    Value::new("control1", 255, |c| c.bus.sid.voices[0].ctrl.into(), |c, v| sound(c, 4, v as u8)),
    Value::new("control2", 255, |c| c.bus.sid.voices[1].ctrl.into(), |c, v| sound(c, 11, v as u8)),
    Value::new("control3", 255, |c| c.bus.sid.voices[2].ctrl.into(), |c, v| sound(c, 18, v as u8)),
    Value::new("filter", 2047, |c| c.bus.sid.fc.into(), |c, v| {
        sound(c, 21, v as u8 & 7);
        sound(c, 22, (v >> 3) as u8);
    }),
    Value::new("resonance", 15, |c| (c.bus.sid.res_filt >> 4).into(), |c, v| sound(c, 23, c.bus.sid.res_filt & 15 | (v as u8) << 4)),
    Value::new("tone1", u16::MAX, |c| c.bus.sid.voices[0].freq.into(), |c, v| tone(c, 0, v)),
    Value::new("tone2", u16::MAX, |c| c.bus.sid.voices[1].freq.into(), |c, v| tone(c, 1, v)),
    Value::new("tone3", u16::MAX, |c| c.bus.sid.voices[2].freq.into(), |c, v| tone(c, 2, v)),
    Value::new("volume", 15, |c| (c.bus.sid.mode_vol & 15).into(), |c, v| sound(c, 24, c.bus.sid.mode_vol & 0xF0 | v as u8)),
];

impl Values for C64 {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("cpu", &CPU), ("sound", &SOUND), ("video", &VIDEO)];
    const MEMORY: usize = 0x1_0000;

    fn chips(&self) -> &Core {
        &self.core
    }

    fn chips_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        let bus = &mut self.core.bus;
        let has_chips = decode(bus.lines()).read[0xD] == Target::Io;
        for (address, to) in (from..).zip(out) {
            let address = address as u16;
            // `peek` would make a copy of the sound chip for every byte.
            *to = if has_chips && (0xD400..0xD800).contains(&address) {
                let now = bus.now;
                bus.sid.peek_mut(address as u8, now)
            } else {
                bus.peek(address)
            };
        }
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.core.poke(address as u16, value);
    }

    fn disk(&mut self) -> Option<&mut dyn Files> {
        matches!(self.game, Game::Disks(_)).then_some(self)
    }
}
