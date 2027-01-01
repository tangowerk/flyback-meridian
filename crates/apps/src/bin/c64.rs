#![no_std]
#![no_main]

use flyback_apps::{Core, System, app};

app!(System::C64, Core::C64);
