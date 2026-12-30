//! What is in the board's processor and chips.

use luneo_beam_neogeo::NeoGeo as Core;

use super::NeoGeo;
use crate::inside::{Value, Values};

/// In the order of their names, like all folders.
static CPU: [Value<Core>; 1] = [Value::fixed("sr", |c: &Core| c.cpu().sr().into()).hex()];

static VIDEO: [Value<Core>; 3] = [
    Value::fixed("animation", |c| c.board.video.animation().into()),
    Value::fixed("mode", |c: &Core| c.board.video.mode.into()).hex(),
    Value::fixed("shadow", |c| c.board.video.shadow.into()),
];

impl Values for NeoGeo {
    type Chips = Core;
    const FOLDERS: &'static [(&'static str, &'static [Value<Core>])] = &[("cpu", &CPU), ("video", &VIDEO)];
    const MEMORY: usize = 0x100_0000;

    fn chips(&self) -> &Core {
        &self.core
    }

    fn chips_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        out.iter_mut().zip(from..).for_each(|(b, at)| *b = self.core.board.peek(at as u32));
    }

    fn poke(&mut self, address: usize, value: u8) {
        self.core.board.poke(address as u32, value);
    }
}
