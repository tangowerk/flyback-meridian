#![no_std]
#![no_main]

use flyback_apps::{Core, System, app};

app!(System::Viewer, Core::VIEWER);
