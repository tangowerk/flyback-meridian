//! The made-up system that does everything wrong: whether an app from a file can hurt anybody.
#![no_std]
#![no_main]

use luneo_beam_apps::{Core, System, app};

app!(System::Probe, Core::PROBE);
