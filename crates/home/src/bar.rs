//! The bar at the upper edge of the screen, and the menu that hangs from one of its titles. The shell fills it and moves the mark; it
//! is drawn at the top of the shell's own screen, or over whatever else is on the screen.

use alloc::{string::String, vec::Vec};

/// A page of the device's own menu (crates/menu), over whatever is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Games,
    /// Files for the app with this folder.
    Files(&'static str),
    /// What is open, to go on with it or to end it.
    Open,
    /// The place in the network, who may come in, and storage of others.
    Network,
    /// Who answers questions, and where his words are from.
    Stan,
    /// What apps may do: use the network, see the files.
    Passes,
    Mode,
    /// Place and size of every picture.
    Position,
    /// Black sides and bends of a PC's one.
    Shape,
    Images,
    Effects,
    Sound,
    /// How the shell writes, and what that sounds like.
    Terminal,
    /// What comes when nobody has pressed a key for a while.
    Saver,
    Usb,
    /// Controllers, keyboards and mice without a cable.
    Bluetooth,
    /// What the controllers send.
    Pads,
    System,
    Details,
    Lag,
    /// Letters for whoever has no keyboard.
    Letters,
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

/// The menu that a page belongs to, in the order of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Flyback,
    File,
    Edit,
    View,
    Apps,
    /// Of the program in front.
    Program,
}

impl Section {
    /// Those that are always there, and what they are called.
    pub const ALL: [(Self, &'static str); 5] = [(Self::Flyback, "Flyback"), (Self::File, "File"), (Self::Edit, "Edit"), (Self::View, "View"), (Self::Apps, "Apps")];
}

impl Sheet {
    /// All but `Files`, which every app has for itself: the word for it behind `menu`, what it is called in a menu and above the page, and where it is.
    /// Nothing else says what a page is called.
    pub const ALL: [(Self, &'static str, &'static str, Section); 28] = [
        (Self::Sound, "sound", "Sound", Section::Flyback),
        (Self::Pads, "pads", "Controllers", Section::Flyback),
        (Self::Bluetooth, "bluetooth", "Bluetooth", Section::Flyback),
        (Self::Usb, "usb", "USB disks", Section::Flyback),
        (Self::Network, "network", "Network", Section::Flyback),
        (Self::Stan, "stan", "Stan", Section::Flyback),
        (Self::System, "system", "System", Section::Flyback),
        (Self::Details, "diagnostics", "Diagnostics", Section::Flyback),
        (Self::Lag, "lag", "Lag test", Section::Flyback),
        (Self::Restart, "restart", "Restart", Section::Flyback),
        (Self::PowerOff, "off", "Switch off", Section::Flyback),
        (Self::Letters, "letters", "Letters", Section::Edit),
        (Self::Mode, "mode", "Mode", Section::View),
        (Self::Position, "geometry", "Geometry", Section::View),
        (Self::Shape, "shape", "PC picture", Section::View),
        (Self::Effects, "effects", "Effects", Section::View),
        (Self::Images, "images", "Test images", Section::View),
        (Self::Terminal, "terminal", "Terminal", Section::View),
        (Self::Saver, "saver", "Screen saver", Section::View),
        (Self::Games, "games", "Games", Section::Apps),
        (Self::Open, "open", "Open", Section::Apps),
        (Self::Passes, "apps", "What apps may do", Section::Apps),
        (Self::SaveState, "save", "Save state", Section::Program),
        (Self::LoadState, "load", "Load state", Section::Program),
        (Self::Disks, "disks", "Disks", Section::Program),
        (Self::Options, "settings", "Settings", Section::Program),
        (Self::Buttons, "controller", "Controller", Section::Program),
        (Self::Reset, "reset", "Reset", Section::Program),
    ];

    fn row(self) -> Option<&'static (Self, &'static str, &'static str, Section)> {
        const { &Self::ALL }.iter().find(|s| s.0 == self)
    }

    /// What it is called.
    pub fn title(self) -> &'static str {
        self.row().map_or("Files", |s| s.2)
    }

    pub fn section(self) -> Section {
        self.row().map_or(Section::Apps, |s| s.3)
    }

    /// The page for the word behind `menu`.
    pub fn of_word(word: &str) -> Option<Self> {
        Self::ALL.iter().find(|s| s.1.eq_ignore_ascii_case(word)).map(|s| s.0)
    }
}

/// What a menu asks of the device, as there is no line for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Show(Sheet),
    /// The page for somebody who typed its name: the shell comes after it, and not the bar.
    Page(Sheet),
    /// Whatever page is open goes, as with Escape, and the bar doesn't come back: something else has to be seen.
    Away,
    /// The first player's joystick into the other port.
    SwapPorts,
    /// The program in front goes on, if it is frozen.
    GoOn,
    /// Whatever has the screen gives it to the shell, and a program is frozen.
    ToShell,
    /// The picture in front is pulled down with the arrows.
    Pull,
    /// The box with what there is to know about the picture comes, or goes.
    Overlay,
    /// The program in front goes on faster than time, or as usual again.
    Hurry,
    /// It goes back by some seconds.
    Rewind,
    /// The program in front ends.
    End,
    /// The song behind the shell stops where it is, or goes on.
    Pause,
    /// This path is started, without the shell between.
    Start(String),
    /// The picture in the mode of this name, on trial: somebody has to say that it stays.
    Try(&'static str),
    /// The picture goes where the settings have it now.
    Place,
    /// It starts again, with this one of `OUTPUTS`, with this one of `CLOCKS` on trial, or with the kernel before on trial.
    Output(&'static str),
    Clock(&'static str),
    Previous,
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
    /// Where the first joystick is, 1 or 2: a port, or whose it is.
    pub port: Option<u8>,
    /// That is a player.
    pub players: bool,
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
    /// For where there is room for it.
    pub sign: Sign,
}

/// The little picture before an entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sign {
    #[default]
    None,
    Page(Sheet),
    About,
    Help,
    GoOn,
    ToShell,
    End,
    Hurry,
    Rewind,
    Port,
    Pull,
    App,
    Find,
    Call,
    Gopher,
    News,
    Receive,
    Folder,
    Line,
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
    /// The menu isn't to hang from the bar: it stands at the left edge, over whatever is there, as somebody with a controller wants it.
    pub column: bool,
    /// The arrows go from menu to menu there, not through the open one.
    pub on_edge: bool,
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
