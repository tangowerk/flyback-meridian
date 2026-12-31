//! The bar at the upper edge of the screen, and the menu that hangs from one of its titles. The shell fills it and moves the mark; it
//! is drawn at the top of the shell's own screen, or over whatever else is on the screen.

use alloc::{string::String, vec::Vec};

/// A page of the device's own menu (crates/menu), over whatever is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Games,
    /// Files for the app with this folder.
    Files(&'static str),
    /// Which apps may use the network.
    Network,
    Mode,
    Position,
    Shape,
    Images,
    Effects,
    Sound,
    Usb,
    /// What the controllers send.
    Pads,
    System,
    Details,
    Lag,
    Restart,
    PowerOff,
    // Of the program in front.
    SaveState,
    LoadState,
    Disks,
    Options,
    Buttons,
    Reset,
}

/// What a menu asks of the device, as there is no line for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Show(Sheet),
    /// The page of `Sheet::Pads`, and the shell after it instead of the bar.
    Pads,
    /// The first player's joystick into the other port.
    SwapPorts,
    /// The program in front goes on, if it is frozen.
    GoOn,
    /// Whatever has the screen gives it to the shell, and a program is frozen.
    ToShell,
    /// The picture in front is pulled down with the arrows.
    Pull,
    /// The program in front goes on faster than time, or as usual again.
    Hurry,
    /// It goes back by some seconds.
    Rewind,
    /// The program in front ends.
    End,
    /// This path is started, without the shell between.
    Start(String),
}

/// An app that can be started, or wants a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct App {
    pub folder: &'static str,
    pub title: &'static str,
    pub for_files: bool,
}

/// What the menus need to know besides what the shell knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menus {
    pub apps: Vec<App>,
    /// Of the program in front: its app, if it is none of the machines.
    pub app: Option<App>,
    /// It can be saved.
    pub states: bool,
    /// Where the first player's joystick is, 1 or 2.
    pub port: Option<u8>,
    pub disks: bool,
    pub options: bool,
    /// One of the options is which machine it runs on.
    pub machines: bool,
    /// What the buttons of the controllers do can be changed.
    pub buttons: bool,
    /// It can go forward faster than time, and does (true), or back.
    pub hurry: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Choice,
    /// A name for what follows, or something that can't be done now.
    Dim,
    /// Only a line.
    Rule,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// At the right side, dim: the key that does the same.
    pub note: String,
    pub kind: Kind,
    /// This one holds, of several.
    pub is_on: bool,
}

/// The menu that hangs from a title.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hanging {
    /// Which title.
    pub title: usize,
    pub entries: Vec<Entry>,
    pub mark: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    /// None: there is no bar. The last one may be the name of a program, which can be cut off.
    pub titles: Vec<String>,
    /// The last title is a program's.
    pub program: bool,
    /// Empty: the clock isn't set.
    pub clock: String,
    pub open: Option<Hanging>,
    /// It was called over something that has the whole screen, and goes again.
    pub called: bool,
}

/// What of the bar is at some place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarSpot {
    Title(usize),
    Entry(usize),
    /// Between the titles, or something that can't be chosen.
    Ground,
}

impl Bar {
    /// Letters before the names of the open menu: room for the sign of the one that holds.
    pub fn indent(entries: &[Entry]) -> usize {
        if entries.iter().any(|e| e.is_on) { 2 } else { 0 }
    }

    /// Letters that the names and notes of a menu need.
    pub fn width(entries: &[Entry]) -> usize {
        let long = |e: &Entry| e.name.chars().count() + if e.note.is_empty() { 0 } else { 2 + e.note.chars().count() };
        Self::indent(entries) + entries.iter().map(long).max().unwrap_or(0)
    }
}
