#![no_std]
#![no_main]

use luneo_beam_apps::{Core, System, app, is_small};

app!(System::Pc, if is_small() { Core::PC_SMALL } else { Core::PC });
