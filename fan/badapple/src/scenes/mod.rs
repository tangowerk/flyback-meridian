//! All scenes in their order, each with the bar it begins with. Where one ends is where the next begins.

use alloc::boxed::Box;

use crate::play::Scene;

mod apple;
mod double;
mod end;
mod flower;
mod gatekeeper;
mod machine;
mod maid;
mod maiden;
mod run;
mod spin;
mod vampire;
mod witch;

type Make = fn() -> Box<dyn Scene>;

pub const ALL: &[(f32, Make)] = &[
    (0.0, || Box::new(apple::Fall)), (8.0, || Box::new(apple::Throw)), (16.0, || Box::new(maiden::Maiden::new())), (24.0, || Box::new(witch::Witch::new())), (32.0, || Box::new(spin::Spin::new())),
    (40.0, || Box::new(maid::Maid::new())), (48.0, || Box::new(vampire::Vampire::new())), (56.0, || Box::new(gatekeeper::Gatekeeper::new())), (64.0, || Box::new(flower::Flower::new())),
    (72.0, || Box::new(double::Double::new())), (88.0, || Box::new(machine::Machine::new())), (104.0, || Box::new(run::Run::new())), (120.0, || Box::new(end::End)),
];
