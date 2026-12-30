//! Pictures of many passes: maps of shadows, a mirrored one for the water, the scene in half floats, smoke, bloom, and the last one that makes colours for the
//! screen of it. The shaders are in crates/scene/film/shaders, tools/scene/film/make.py makes the programs, tools/scene/README.md says what there is to draw.

mod data;
mod dust;
pub mod ground;
pub mod pieces;
mod night;
mod pass;
mod program;
mod script;
mod show;
mod stage;
mod surface;
mod things;
mod words;

pub use data::{CORNER, Data, Part, SIDE};
pub use night::Moon;
pub use pass::Commands;
pub use program::{Name, Texture};
pub use script::{Script, Track};
pub use show::{Counts, Film, Moment, Task, Written};
pub use stage::{Count, Item, Land, Mood, PASSES, Shade, Shot, Stage, Surfaces};
pub use things::Seen;
pub use surface::{Format, Surface};
