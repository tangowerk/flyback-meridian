#![no_std]
#![no_main]

use flyback_apps::{Core, System, app};

app!(System::A2600, Core::A2600);
