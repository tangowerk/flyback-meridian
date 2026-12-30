//! The kernel as a program. Everything is in lib.rs, because that is built for size: the level of the program itself is also the one at which all crates
//! are linked, and for size nothing is done for several pixels at once any more, in none of them.
#![no_std]
#![no_main]

use luneo_beam_kernel as _;
