//! What is in the processor and the picture of a Macintosh.

use alloc::format;

use luneo_beam_quadra::{HEIGHT, Quadra, WIDTH};

use super::Mac;
use crate::inside::{Value, Values};

macro_rules! registers {
    ($($name:literal $get:ident $n:literal)*) => { [$(Value::fixed($name, |c: &Quadra| c.cpu.$get($n)).hex(),)* Value::fixed("pc", |c: &Quadra| c.cpu.pc()).hex()] };
}

/// In the order of their names, like all folders.
static CPU: [Value<Quadra>; 17] = registers!("a0" a 0 "a1" a 1 "a2" a 2 "a3" a 3 "a4" a 4 "a5" a 5 "a6" a 6 "a7" a 7 "d0" d 0 "d1" d 1 "d2" d 2 "d3" d 3 "d4" d 4 "d5" d 5 "d6" d 6 "d7" d 7);

static VIDEO: [Value<Quadra>; 2] = [Value::fixed("bits", |c: &Quadra| c.cpu.bus.video.bits()), Value::words("size", |_| format!("{WIDTH}x{HEIGHT}"))];

impl Values for Mac {
    type Chips = Quadra;
    const FOLDERS: &'static [(&'static str, &'static [Value<Quadra>])] = &[("cpu", &CPU), ("video", &VIDEO)];

    fn memory(&self) -> usize {
        (self.memory as usize) << 20
    }

    fn chips(&self) -> &Quadra {
        &self.core
    }

    fn chips_mut(&mut self) -> &mut Quadra {
        &mut self.core
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.core.cpu.mem[from..from + out.len()]);
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.core.cpu.mem[address] = value;
        self.core.cpu.changed(address as u32, 1);
    }
}
