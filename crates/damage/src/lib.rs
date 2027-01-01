//! Damage for everything that reads bytes from outside: disks, the network, files. Each `Target` is one such reader with a few whole examples; what
//! comes out of any input is an error or something odd, never a panic, an endless loop, or memory without a limit.
//!
//! `cargo test -p flyback-damage` tries a few thousand cases of each, always the same ones. `scripts/damage.sh` looks for as long as you like,
//! and learns from the branches that a case takes.

#[path = "../../net/tests/common/mod.rs"]
mod cable;
#[path = "../../bluetooth/tests/chip/mod.rs"]
mod chip;
#[path = "../../shell/tests/common/mod.rs"]
mod common;
pub mod memory;
pub mod random;
pub mod seen;
mod ssh;
#[path = "../../wifi/tests/chip/mod.rs"]
mod wifi_chip;
#[path = "../../story/tests/common/mod.rs"]
mod table;
pub mod targets;

use std::cell::{Cell, RefCell};

#[global_allocator]
static MEMORY: memory::Counting = memory::Counting;

pub struct Target {
    pub name: &'static str,
    /// Whole ones, small. Called before `run`, which may use what this has made.
    pub seeds: fn() -> Vec<Vec<u8>>,
    /// Panics if something is wrong.
    pub run: fn(&[u8]),
    /// How long an input may be, and how much memory it may take.
    pub longest: usize,
    pub memory: usize,
    /// How many of them `cargo test` tries.
    pub cases: usize,
}

thread_local! {
    static CHECKS: Cell<bool> = const { Cell::new(false) };
    /// Where the last panic was, and what it said.
    static WHERE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Panics of a target aren't told but kept, for `check`.
pub fn listen() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !CHECKS.get() || std::env::var_os("LOUD").is_some() {
            before(info);
        }
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let text = info.payload_as_str().unwrap_or("?");
        WHERE.replace(format!("{place}: {text}"));
    }));
}

/// Whether the last panic was in this file or folder.
fn was_in(place: &str) -> bool {
    WHERE.with_borrow(|w| w.split(": ").next().is_some_and(|w| w.contains(place)))
}

/// Why it is wrong, if it is.
pub fn check(target: &Target, data: &[u8]) -> Result<(), String> {
    CHECKS.set(true);
    let (done, most) = memory::most(|| std::panic::catch_unwind(|| (target.run)(data)).is_ok());
    CHECKS.set(false);
    if !done {
        return Err(WHERE.take());
    }
    if most > target.memory { Err(format!("memory: {} KB, not {}", most >> 10, target.memory >> 10)) } else { Ok(()) }
}
