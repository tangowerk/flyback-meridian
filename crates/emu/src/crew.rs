//! More than one processor for one machine.

/// A piece of work for one processor.
pub type Job<'a> = &'a mut (dyn FnMut() + Send);

/// Processors that help with a picture. What comes out must never depend on how many there are, or on who is faster: a machine splits
/// its work so that no piece needs what another one makes, e.g. it draws the picture before while it computes this one.
pub trait Crew {
    /// How many jobs run at the same time, 1 if nobody helps.
    fn hands(&self) -> usize;

    /// Does all of them and returns when the last one is done. The first is done by whoever calls. The jobs themselves have no crew.
    fn work(&self, jobs: &mut [Job]);
}

/// Nobody helps: one after the other.
pub struct Alone;

impl Crew for Alone {
    fn hands(&self) -> usize {
        1
    }

    fn work(&self, jobs: &mut [Job]) {
        jobs.iter_mut().for_each(|job| job());
    }
}
