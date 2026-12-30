//! What is in a PC's processor and graphics card.

use alloc::format;

use luneo_beam_pc::Pc as Core;

use super::Pc;
use crate::inside::{Value, Values};

/// In the order of their names, like all folders.
static CPU: [Value<Core>; 18] = [
    Value::fixed("cs", |c: &Core| c.cpu.selector(1).into()).hex(),
    Value::fixed("ds", |c: &Core| c.cpu.selector(3).into()).hex(),
    Value::fixed("eax", |c: &Core| c.cpu.r[0]).hex(),
    Value::fixed("ebp", |c: &Core| c.cpu.r[5]).hex(),
    Value::fixed("ebx", |c: &Core| c.cpu.r[3]).hex(),
    Value::fixed("ecx", |c: &Core| c.cpu.r[1]).hex(),
    Value::fixed("edi", |c: &Core| c.cpu.r[7]).hex(),
    Value::fixed("edx", |c: &Core| c.cpu.r[2]).hex(),
    Value::fixed("eflags", |c: &Core| c.cpu.eflags()).hex(),
    Value::fixed("eip", |c: &Core| c.cpu.eip).hex(),
    Value::fixed("es", |c: &Core| c.cpu.selector(0).into()).hex(),
    Value::fixed("esi", |c: &Core| c.cpu.r[6]).hex(),
    Value::fixed("esp", |c: &Core| c.cpu.r[4]).hex(),
    Value::fixed("fs", |c: &Core| c.cpu.selector(4).into()).hex(),
    Value::fixed("gs", |c: &Core| c.cpu.selector(5).into()).hex(),
    // Real mode or protected, with pages or without.
    Value::fixed("paging", |c: &Core| c.cpu.cr0 >> 31),
    Value::fixed("protected", |c: &Core| c.cpu.cr0 & 1),
    Value::fixed("ss", |c: &Core| c.cpu.selector(2).into()).hex(),
];

static VIDEO: [Value<Core>; 1] = [Value::words("size", |c: &Core| {
    let (width, height, _) = c.picture();
    format!("{width}x{height}")
})];

impl Values for Pc {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("cpu", &CPU), ("video", &VIDEO)];

    fn memory(&self) -> usize {
        (self.memory as usize) << 20
    }

    fn chips(&self) -> &Core {
        &self.core
    }

    fn chips_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.core.cpu.mem[from..from + out.len()]);
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.core.cpu.wake();
        self.core.cpu.mem[address] = value;
        self.core.cpu.changed(address as u32, 1);
    }
}
