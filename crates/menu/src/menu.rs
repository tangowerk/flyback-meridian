//! The pages of the menu: what each key does on them, and what that looks like. What leads to them is the bar of the shell (crates/home/src/bar.rs).

use crate::files::{Folder, ItemId};
use crate::games::{List, cut};
use crate::buttons::{self as pads, SCOPE};
use crate::change::{Change, words};
use crate::column::{Form, Known, ROWS, Rail, plain, view as column};
use crate::{geometry, icons, letters, part};
use crate::view::{ACCENT, DARK, DIM, EDGE, HOVER, LETTER, LIGHT, LINE, MARKED, PANEL, Spot, Text, View, WHITE};
use crate::{Button, Image, Knob, Meter, Pace, Settings, States, Tone, laced, overlay, states, watch};
use crate::knobs::Said;
use alloc::{format, string::String, vec::Vec};
use core::fmt;
use flyback_games::buttons::{BUTTONS, Bind, Does, Layout};
use flyback_games::{Choice, DRIVE_SOUND, DRIVE_SOUNDS, Drives, FOR_ALL, GameId, Library, State, System};
use flyback_gpu::{Control, Effect};
use flyback_home::{Bar, FOR_PC, Passes, Question, Section, Sheet, Use, Zone};
use flyback_proto::{Mode, Place, Remote, SceneNames, Shape};
use flyback_saver::Saver;
use flyback_signal::adapter::Found;
use flyback_signal::output::{Chosen, Output};
use flyback_synth::{Event, Level};
use flyback_usb::{PLAYERS, Seat};

/// A mode or size on trial goes back after this long without OK: nobody may see it.
const TRIAL_US: u64 = 15_000_000;
/// A page that only lists closes after this long without a key.
const IDLE_US: u64 = 60_000_000;
const NOTE_US: u64 = 2_500_000;
const MESSAGE_US: u64 = 5_000_000;
/// More for every letter that is one more than fits in a line of 40.
const LETTER_US: u64 = 60_000;
/// Letters: three files that are missing, each with its size.
const MESSAGE: usize = 200;
/// Held keys: the first repeat, then the others.
const REPEAT_US: (u64, u64) = (400_000, 80_000);
/// After the last change, so that not every step is written to the card.
const SAVE_US: u64 = 3_000_000;
/// A side of the picture that moved is told to the sender after this long: its screen gets another size.
const SETTLE_US: u64 = 700_000;
/// The pointer goes when nobody moves it.
const POINTER_US: u64 = 4_000_000;
const VOLUME_STEP: u8 = 5;
/// Of an effect's controls, in percent.
const CONTROL_STEP: u8 = 5;
/// Of the lag test, and how long the mark is on its way.
const BEAT_US: u64 = 1_500_000;

/// Of a question over a picture.
const WIDTH: i32 = 188;

/// What the kernel has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Show this mode, whatever the sender wants.
    Try(Mode),
    /// Back to the mode before the trial.
    Revert,
    /// The place or size of the picture changed in the settings.
    Place,
    /// Volume or mute changed.
    Volume,
    Sound(Option<Tone>),
    /// Lets somebody hear one of Flyback's own sounds.
    Event(Event),
    /// And what the terminal sounds like.
    Terminal,
    /// This screen saver, now.
    Saver(Saver),
    Restart,
    /// `anyway`: also if something can't be stored.
    PowerOff { anyway: bool },
    PreviousKernel,
    /// The processor at 1800 MHz from the next start on, or as usual: first on trial.
    Clock { fast: bool },
    /// This output from the next start on, which is now; `None`: what is on the pins decides then.
    Output(Option<Output>),
    Play(GameId),
    /// Read the list of games from the card, from the beginning.
    ReadGames,
    /// What a person says to the app that asks (`Passes::asks`); `None`: neither yes nor no.
    Answer(Option<bool>),
    /// The same for this row of `Passes::rows`; `None`: it asks again.
    Pass { row: usize, may: Option<bool> },
    /// `Facts::files` for this app, in the folder where it was last.
    Files(System),
    /// Into the folder that is this item, or with the file to its app.
    OpenItem(usize),
    /// One folder up.
    FolderUp,
    /// The same folder again.
    ReadFolder,
    /// The running game from the beginning, with its disk as the game left it, or as it is in its image.
    ResetGame { new_disk: bool },
    /// 1 to 8.
    SaveState(u8),
    /// 0: where one was before the last loading or reset, then as above.
    LoadState(u8),
    /// Everything is written to this disk, see `Usb::number`, and it can be pulled out.
    Eject(u32),
    /// The shell asks, twice, and erases it. It gets exFAT then, or FAT32.
    Format { number: u32, exfat: bool },
    /// This one of the game's disks into this drive, both from 0; `None`: none.
    InsertDisk { drive: u8, disk: Option<u8> },
    /// One of the settings of the running game, for its next start.
    SetOption { option: u8, value: u8 },
    /// All of them that make this one of its machines, for its next start.
    SetMachine(u8),
    /// This one of `FOR_ALL` in all games of the running one's system, unless a game says something else.
    SetForAll { which: u8, value: u8 },
    /// What this button of the controllers does from now on, in the running game or in all of its system.
    Bind { all: bool, button: usize, bind: Bind },
    /// All of them as if nobody had said anything there.
    ResetButtons { all: bool },
    /// The shell runs this, as if somebody had typed it: what it asks can be answered with OK.
    Line(Line),
    /// Whether computers of the network may come in.
    LetIn(bool),
    /// For the line of the shell: a letter, `\n` is Enter and `\x08` deletes the one before.
    Type(char),
}

/// A line for the shell.
pub type Line = Text<160>;

/// A name as one word of a line, whatever is in it.
struct Quoted<'a>(&'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if !self.0.is_empty() && self.0.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b)) {
            return f.write_str(self.0);
        }
        f.write_str("'")?;
        for (i, part) in self.0.split('\'').enumerate() {
            write!(f, "{}{part}", if i > 0 { "'\\''" } else { "" })?;
        }
        f.write_str("'")
    }
}

/// `None`: it is too long, and half of it would be something else.
fn line(words: fmt::Arguments) -> Option<Action> {
    let mut text = Line::new();
    let _ = fmt::write(&mut text, words);
    (!text.is_full()).then_some(Action::Line(text))
}

/// One that is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub id: u32,
    pub title: String,
    /// Its name behind `go` and `stop`.
    pub name: String,
    /// `in front`, `frozen`
    pub state: &'static str,
}

/// One that is paired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    /// It is in use, and how full it is if it has said so.
    pub here: bool,
    pub battery: Option<String>,
}

/// Storage in the network, by its name in `/net`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub name: String,
    /// It comes back with the next start.
    pub kept: bool,
}

/// What the pages tell of the system, as long as one of them is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    /// The one in front first.
    pub open: Vec<Opened>,
    pub devices: Vec<Device>,
    /// What this device is called in the network, and where it is; empty: nobody knows yet.
    pub name: String,
    pub address: String,
    pub place: Near,
    pub lets_in: bool,
    pub shares: Vec<Share>,
    /// The disk that has the games, by its name in `/usb`; empty: they are on the card.
    pub home: String,
    pub stan: Helper,
}

/// Who answers questions, as `ask setup` tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Helper {
    pub is_on: bool,
    /// The computer with the language model; empty: none yet.
    pub place: String,
    /// Empty: whichever it has first.
    pub model: String,
    pub has_key: bool,
}

/// Where this device is in the network, as `ip` tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Near {
    pub has_cable: bool,
    /// Somebody has set the address, or it is from the network.
    pub is_fixed: bool,
    /// `192.168.1.50/24`. Empty, as the others: there is none.
    pub address: String,
    pub gateway: String,
    /// The first who knows names.
    pub names: String,
    /// Seconds until the one before comes back, if nobody keeps this one.
    pub left: Option<u64>,
}

/// The game in front, that stands still while the menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running<'a> {
    pub system: System,
    /// Something else has the screen: the shell, or a sender.
    pub frozen: bool,
    /// It has a disk that it can write to.
    pub disk: bool,
    /// If there is something to change.
    pub drives: Option<Drives>,
    /// What can be set for this game, and which value holds.
    pub options: &'a [(&'static Choice, usize)],
    /// What holds of each of `FOR_ALL` in all games of its system, if it can do that.
    pub for_all: [Option<usize>; FOR_ALL.len()],
    /// What the buttons of the controllers do, if that can be changed.
    pub layout: Option<Layout>,
    pub states: &'a States,
    /// Seconds since 1970, 0: unknown.
    pub now: u64,
}

/// Only the network can be asked again.
fn place_rows(place: &Near) -> usize {
    match (place.left, place.is_fixed) {
        (Some(_), _) => PLACE.len(),
        (None, true) => 4,
        (None, false) => 5,
    }
}

impl Running<'_> {
    /// Which of its system's machines it is set to be, if it is one of them.
    fn machine(&self) -> Option<usize> {
        let options = self.options.iter().map(|o| o.0);
        self.system.machines().iter().position(|m| m.places(options.clone()).all(|(i, value)| self.options[i].1 == value))
    }
}

/// What this board can choose from for its processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// 1800 MHz are more than the maker promises for this board.
    pub over: bool,
    pub fast: bool,
    /// It runs that way for the first time, and goes back by itself if it doesn't get far.
    pub trial: bool,
}

/// A disk or stick that is plugged in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Usb {
    /// The same as long as it is plugged in.
    pub number: u32,
    /// Of its first volume, or what the device calls itself.
    pub name: String,
    /// How large, and of which kind.
    pub about: String,
    /// It has files that somebody can use.
    pub ejects: bool,
}

/// The app of this folder, as people know it.
fn title(folder: &str) -> &str {
    apps().find(|a| a.folder() == folder).map_or(folder, |a| a.about().title)
}

/// What the kernel knows.
pub struct Facts<'a> {
    pub mode: Mode,
    /// The one output there is. `None`: both, as in QEMU, which has neither.
    pub output: Option<Chosen>,
    pub sender: bool,
    /// Lines of a name, a tab and a value.
    pub details: &'a str,
    /// What the digits do at the sender, by name; nothing while it is locked.
    pub scenes: SceneNames<'a>,
    pub locked: bool,
    pub passes: &'a Passes,
    pub games: &'a Library,
    /// What `Action::Files` asked for.
    pub files: &'a Folder,
    pub usb: &'a [Usb],
    /// The controllers. What they send is only there once `Menu::watches` says that somebody looks.
    pub pads: &'a [Option<Seat>; PLAYERS],
    /// `None`: this board has no choice.
    pub clock: Option<Clock>,
    pub game: Option<Running<'a>>,
    pub around: &'a Around,
    /// The menu itself, if it is to be seen as a column.
    pub bar: Option<&'a Bar>,
}

impl Facts<'_> {
    fn has(&self, output: Output) -> bool {
        self.output.is_none_or(|o| o.output == output)
    }

    /// The picture of a PC is on the screen, or it would be without the menu.
    fn shows_pc(&self) -> bool {
        self.sender && self.game.is_none_or(|g| g.frozen)
    }
}

/// Somebody sees the screen and has the keys from afar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sign {
    pub name: String,
    /// A person here goes first right now.
    pub waits: bool,
    /// Something else that is on the screen and that it doesn't cover: left, top, width and height in pixels.
    pub beside: Option<(i32, i32, i32, i32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Closed,
    Games,
    /// What they may do.
    Passes,
    /// What is open, and one of them.
    Open,
    One { id: u32 },
    /// Who may come in, and storage in the network; and one of that.
    Network,
    /// The address in it.
    Address,
    Stan,
    Share { share: usize },
    Bluetooth,
    Forget { device: usize },
    /// Letters to choose from.
    Letters { capital: bool },
    /// The one in front asks for something.
    May,
    /// Files for one of them.
    Files(System),
    /// Saved states of the game in front.
    States { save: bool },
    Reset,
    Disks { drive: usize },
    /// The settings of the game.
    Options,
    /// What the buttons of the controllers do, in this game or in all of its system; one of them; and the key for it, which is to be pressed.
    Buttons { all: bool },
    Button { all: bool, button: usize },
    Key { all: bool, button: usize },
    Mode,
    Trial { mode: Mode, until: u64 },
    /// Place and size, both to be seen; `size`: the arrows change that. With the image for it, or over the running picture.
    Position { edges: bool, size: bool, trial: Option<Trial> },
    /// Of a PC's picture. The same choice.
    Shape { image: bool },
    Images,
    Sound,
    Terminal,
    Saver,
    Lag,
    /// What the controllers send.
    Pads,
    Details,
    Effects,
    System,
    /// `alone`: not from the page of the system.
    Sure { what: Sure, alone: bool },
    /// How fast the processor is, and the question before that changes.
    Clock,
    Faster { fast: bool },
    /// Which output there is after the next start, and the question before that changes.
    Output,
    Other { row: usize },
    /// What is plugged in, and one of them.
    Usb,
    Stick { number: u32 },
}

/// What nobody may do by accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sure {
    Restart,
    Previous,
    Off,
    /// To switch off although something isn't stored: `Menu::trouble`.
    Lose,
}

/// Letters in a line about it, and as many lines as there is room for.
const TROUBLE: usize = 28;
const TROUBLE_LINES: usize = 7;

/// A size nobody has said OK to: the place before, in which mode, and when it comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Trial {
    before: Place,
    mode: Mode,
    until: u64,
    /// By a line of the shell: the page is there only to ask.
    typed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Note {
    Volume,
    Image,
    Failed,
    /// Not further in this direction.
    Limit,
    Scene(u8),
    /// What `message` says.
    Message,
}

/// As many rows as fit on the screen; a longer list moves.
const LONGEST: usize = ROWS;
const STICK: [&str; 5] = ["Eject", "Erase: new FAT32", "Erase: new exFAT", "Keep games here", "Start from it"];
const TO_CARD: &str = "Games to the card";
const ONE: [&str; 3] = ["Go on", "End, keep its state", "End at once"];
const SHARE: [&str; 2] = ["Keep it for later", "End it"];
/// Before what is paired, and before the shares.
const RADIO: usize = 2;
const NET: usize = 6;
/// On the page of the address. The last two are only there while a new one is on trial.
const PLACE: [&str; 6] = ["From", "Address", "Gateway", "Name server", "Keep it", "Go back"];
const HELPER: [&str; 5] = ["Ask him", "At home", "Address", "Model", "Key"];
const ASK_AGAIN: &str = "Ask the network again";
/// The outputs to choose from, and in which row each is.
const OUTPUTS: [(&str, Option<Output>); 3] = [("Automatic", None), ("CRT", Some(Output::Crt)), ("HDMI", Some(Output::Hdmi))];
const CLOCKS: [&str; 2] = ["1500 MHz", "1800 MHz"];
/// What one can say to an app that asks for the network. The first one is the one that OK alone says.
const MAY: [(&str, Option<bool>); 3] = [("Not now", None), ("Yes, always", Some(true)), ("No, never", Some(false))];
/// Of an app by others: the next version of it asks again.
const MAY_THIS: [&str; 3] = [MAY[0].0, "Yes", "No"];
const MACHINE: &str = "Machine";
const RESET: [&str; 3] = ["No", "Yes", "Yes, disk as new"];
const SHAPES: [&str; 8] = ["Black left", "Black right", "Black top", "Black bottom", "Pincushion", "Trapezoid", "Slant", "Bow"];
const TONES: [(Tone, &str); 4] =
    [(Tone::Left, "Left"), (Tone::Right, "Right"), (Tone::Both, "Both"), (Tone::Sweep, "Sweep 40-15000 Hz")];

/// Of the sound page.
const DRIVES_ROW: usize = 1 + TONES.len();
const EVENTS_ROW: usize = DRIVES_ROW + 1;
const MODEM_ROW: usize = EVENTS_ROW + 1;
const OUT_ROW: usize = MODEM_ROW + 1;

/// The rows of the terminal's page.
/// Of the page for the screen saver: these, and one to see it.
const SAVER: [&str; 2] = ["saver", "saver-after"];
const TERMINAL: [&str; 4] = ["baud", "tick", "tick-volume", "tick-pitch"];

pub struct Menu {
    pub settings: Settings,
    pub muted: bool,
    page: Page,
    /// The marked row.
    row: usize,
    /// Why it can't be switched off yet.
    trouble: String,
    /// The page was chosen in the bar, and its end leads back there.
    from_bar: bool,
    returns: bool,
    games: List<GameId>,
    files: List<ItemId>,
    /// The key that is being handled repeats.
    repeated: bool,
    image: usize,
    tone: Option<Tone>,
    note: Option<(Note, u64)>,
    /// The mode is told after it has changed.
    change: Change,
    /// The box with what there is to know about the picture is there, until somebody takes it away. A page or the column goes over it.
    pub overlay: bool,
    /// The numbers in it. It only comes when somebody has counted.
    pub meter: Meter,
    pub sign: Option<Sign>,
    message: Text<MESSAGE>,
    held: Option<(Button, u64)>,
    last_key: u64,
    /// When the settings changed, while they aren't saved.
    changed: Option<u64>,
    file: File,
    lag: Lag,
    /// What the sender knows of the shape, and in which mode.
    told: Option<(Mode, Option<Shape>)>,
    /// When the shape last changed.
    shaped: u64,
    /// The scene last called, and how many were.
    scene: (u8, u8),
    /// Of the running game: there is a sender, and that was said.
    told_sender: bool,
    /// Tip of the mouse pointer in pixels, and when it was moved last.
    pointer: Option<((i32, i32), u64)>,
    pace: Pace,
    /// The wheel: a list has two ends.
    ends: bool,
    /// The question of an app has its answer, and the kernel hasn't seen it yet.
    answered: bool,
}

/// Taps against a mark that arrives every `BEAT_US`.
#[derive(Clone, Copy, Default)]
struct Lag {
    start: u64,
    beats: u64,
    last: i32,
    sum: i32,
    count: i32,
}

/// The running app, if it isn't a game of some machine.
fn app(facts: &Facts) -> Option<System> {
    facts.game.map(|g| g.system).filter(|s| s.about().app)
}

/// All apps, as they are listed.
fn apps() -> impl Iterator<Item = System> {
    System::ALL.iter().copied().filter(|s| s.about().app)
}

/// Only a disk can be as new. What an app keeps isn't one.
fn reset_rows(facts: &Facts) -> usize {
    RESET.len() - (app(facts).is_some() || !facts.game.is_some_and(|g| g.disk)) as usize
}

/// All disks, and of more than one drive one may be empty.
fn disk_rows(drives: &Drives) -> usize {
    drives.disks + (drives.count > 1) as usize
}

fn modes(facts: &Facts) -> impl Iterator<Item = (&'static str, Mode)> + use<> {
    let tv = facts.has(Output::Crt);
    Mode::PRESETS.into_iter().filter(move |(_, m)| m.is_scart() == tv)
}

/// The start mode, the restart, the kernel before, and what this device has to choose; behind them what every device has.
fn system_rows(facts: &Facts) -> usize {
    own_rows(facts) + 3
}

fn own_rows(facts: &Facts) -> usize {
    3 + facts.output.is_some() as usize + facts.clock.is_some() as usize
}

/// Only one with files has a name for the shell.
fn stick_rows(usb: &Usb) -> usize {
    if usb.ejects { STICK.len() } else { 3 }
}

/// The next zone of those with a name.
fn next_zone(now: Zone, more: bool) -> Zone {
    let count = Zone::NAMED.len();
    let at = Zone::NAMED.iter().position(|n| n.1 == now).map_or(0, |at| (at + if more { 1 } else { count - 1 }) % count);
    Zone::NAMED[at].1
}

/// In which menu a page is.
fn section(page: Page) -> Section {
    let sheet = match page {
        Page::Closed | Page::May | Page::Stan | Page::Network | Page::Address | Page::Share { .. } | Page::Bluetooth | Page::Forget { .. } | Page::Lag | Page::Pads | Page::Details | Page::System | Page::Sure { .. } | Page::Clock | Page::Faster { .. } | Page::Output | Page::Other { .. } | Page::Usb | Page::Stick { .. } | Page::Sound => return Section::Flyback,
        Page::Games => Sheet::Games,
        Page::Files(_) => Sheet::Files(""),
        Page::Passes => Sheet::Passes,
        Page::Open | Page::One { .. } => Sheet::Open,
        Page::Letters { .. } => Sheet::Letters,
        Page::Mode | Page::Trial { .. } => Sheet::Mode,
        Page::Position { .. } => Sheet::Position,
        Page::Shape { .. } => Sheet::Shape,
        Page::Images => Sheet::Images,
        Page::Effects => Sheet::Effects,
        Page::Terminal => Sheet::Terminal,
        Page::Saver => Sheet::Saver,
        Page::States { .. } => Sheet::SaveState,
        Page::Reset => Sheet::Reset,
        Page::Disks { .. } => Sheet::Disks,
        Page::Options => Sheet::Options,
        Page::Buttons { .. } | Page::Button { .. } | Page::Key { .. } => Sheet::Buttons,
    };
    sheet.section()
}

/// What holds from the next start on.
fn output_row(facts: &Facts) -> usize {
    let fixed = facts.output.and_then(|o| o.fixed());
    OUTPUTS.iter().position(|o| o.1 == fixed).unwrap_or(0)
}

/// What somebody has set that autoexec.sh doesn't say yet.
struct File {
    /// As far as `keys` goes.
    known: Settings,
    keys: Vec<String>,
    /// The file runs, and this is `changed` from before its turn.
    turn: Option<Option<u64>>,
    /// Nobody but the file has changed anything since the settings were written, as these.
    alone: bool,
    written: Option<Settings>,
}

impl File {
    fn new(settings: Settings) -> Self {
        Self { known: settings, keys: Vec::new(), turn: None, alone: false, written: Some(settings) }
    }

    /// What has changed until now was a person.
    fn note(&mut self, now: &Settings) {
        if self.known == *now {
            return;
        }
        for key in part::differing(&self.known, now) {
            if !self.keys.contains(&key) {
                self.keys.push(key);
            }
        }
        self.known = *now;
    }
}

impl Menu {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings, muted: false, page: Page::Closed, row: 0, trouble: String::new(), from_bar: false, returns: false, games: List::default(), files: List::default(), repeated: false, image: 0, tone: None, note: None, change: Change::default(), overlay: false, meter: Meter::default(), message: Text::new(), sign: None, held: None,
            last_key: 0, changed: None, file: File::new(settings), lag: Lag::default(), told: None, shaped: 0, scene: (0, 0), told_sender: false, pointer: None, pace: Pace::default(), ends: false, answered: false,
        }
    }

    /// Closed: the modes of the sender count.
    pub fn is_open(&self) -> bool {
        self.page != Page::Closed
    }

    /// Something may be lost, let in or paired here, or a person has to say that a picture stays. Any page that isn't named is one of these.
    pub fn is_for_people(&self) -> bool {
        match self.page {
            Page::Games | Page::Files(_) | Page::Open | Page::Disks { .. } | Page::Options | Page::Images | Page::Sound | Page::Terminal | Page::Saver | Page::Pads | Page::Details | Page::Effects => false,
            Page::Position { trial, .. } => trial.is_some(),
            _ => true,
        }
    }

    /// Whether every frame looks different.
    pub fn moves(&self) -> bool {
        match self.page {
            Page::Lag | Page::Pads => true,
            Page::Images => Image::ALL[self.image].0.moves(),
            _ => false,
        }
    }

    /// Whether somebody looks at what the controllers send: until then nothing is counted, and what is pressed on them isn't meant for the menu.
    pub fn watches(&self) -> bool {
        self.page == Page::Pads
    }

    /// For the next report to the sender. While the image for the shape is on the screen the sender's picture can't be
    /// seen: its windows needn't follow every step.
    pub fn remote(&mut self, now: u64, mode: Mode) -> Remote {
        let shape = self.settings.shape(mode);
        let told = self.told.filter(|(m, _)| *m == mode);
        let sides = |s: Option<Shape>| s.map(|s| (s.left, s.right, s.top, s.bottom)).unwrap_or_default();
        let wait = match self.page {
            Page::Shape { image: true } => true,
            Page::Shape { image: false } => told.is_some_and(|(_, t)| sides(t) != sides(shape)) && now < self.shaped + SETTLE_US,
            _ => false,
        };
        if !wait || told.is_none() {
            self.told = Some((mode, shape));
        }
        let (scene, calls) = self.scene;
        Remote { shape: self.told.and_then(|(_, s)| s), scene, calls }
    }

    /// Takes over the sender's shape if none was set here.
    pub fn adopt(&mut self, mode: Mode, shape: Shape, now: u64) {
        if self.settings.shape(mode).is_some() {
            return;
        }
        self.file.note(&self.settings);
        if self.settings.set_shape(mode, shape) {
            self.changed = Some(now);
        }
        // Nobody has set that.
        self.file.known = self.settings;
    }

    /// Call before and after each turn in which autoexec.sh may change something: that isn't written into it, and nobody is asked about it.
    pub fn by_file(&mut self, begins: bool) {
        if begins {
            self.file.note(&self.settings);
            self.file.turn = Some(self.changed);
            return;
        }
        let Some(before) = self.file.turn.take() else { return };
        self.file.alone |= before.is_none() && self.changed.is_some();
        if self.file.alone && self.file.written.as_ref() == Some(&self.settings) {
            // As with most starts: it says what is set already.
            (self.changed, self.file.alone) = (None, false);
        }
        self.file.known = self.settings;
    }

    /// Whether the one who changes something now is autoexec.sh.
    pub fn is_by_file(&self) -> bool {
        self.file.turn.is_some()
    }

    /// For the menu's part of autoexec.sh, when `unsaved` has given the settings: which ones somebody has changed since the last call.
    pub fn take_changed(&mut self) -> Vec<String> {
        self.file.note(&self.settings);
        core::mem::take(&mut self.file.keys)
    }

    /// Changes settings from elsewhere; they are saved like those of the menu.
    pub fn change(&mut self, now: u64, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.changed = Some(now);
    }

    /// The settings to write, once, when somebody is done changing them.
    pub fn unsaved(&mut self, now: u64) -> Option<Settings> {
        let done = self.is_unsaved();
        self.changed.take_if(|at| done && now >= at.saturating_add(SAVE_US))?;
        self.settings.number = self.settings.number.wrapping_add(1);
        (self.file.written, self.file.alone) = (Some(self.settings), false);
        Some(self.settings)
    }

    /// Whether there are any. What somebody still tries doesn't count.
    pub fn is_unsaved(&self) -> bool {
        self.changed.is_some() && !matches!(self.page, Page::Position { .. } | Page::Shape { .. } | Page::Trial { .. } | Page::Effects)
    }

    /// The last ones didn't get on the card. The next ones go into the same file: the other one is whole.
    pub fn not_saved(&mut self) {
        self.settings.number = self.settings.number.wrapping_sub(1);
        self.file.written = None;
    }

    /// The same at once: the device is about to restart.
    pub fn unsaved_now(&mut self) -> Option<Settings> {
        self.unsaved(u64::MAX)
    }

    /// Something can't be stored before the power goes: asks whether it shall go nevertheless.
    pub fn ask_to_lose(&mut self, why: &str, now: u64) {
        (self.last_key, self.from_bar, self.returns, self.trouble) = (now, false, false, why.into());
        self.open(Page::Sure { what: Sure::Lose, alone: true }, 0);
    }

    /// The mode to try didn't work; the one before is back.
    pub fn failed(&mut self, now: u64) {
        if let Page::Trial { .. } = self.page {
            self.page = Page::Mode;
        }
        self.note = Some((Note::Failed, now + NOTE_US));
    }

    /// Says something for a moment, in as many lines as it takes.
    pub fn tell(&mut self, message: core::fmt::Arguments, now: u64) {
        let mut text = Text::new();
        // Never fails: what doesn't fit is cut off.
        let _ = core::fmt::write(&mut text, message);
        let long = text.bytes().len().saturating_sub(40) as u64;
        self.message = text;
        self.note = Some((Note::Message, now + MESSAGE_US + long * LETTER_US));
    }

    /// Call in every turn, with the mode of the display and whether its signal is there. `front`: the program that has the screen. `bar`: that is open. True: it is told from now on, or no more.
    pub fn follow_mode(&mut self, mode: Mode, front: Option<u32>, stands: bool, bar: bool, now: u64) -> bool {
        // A message has a place of its own, and one comes with most games. What a key has called has all of the screen.
        let hidden = bar || self.is_open() || self.returns || self.note.is_some_and(|(note, _)| note != Note::Message);
        // The overlay tells it anyway.
        self.change.poll(mode, front, stands, hidden, self.settings.show_mode && !self.overlay, now)
    }

    /// The mode that is told now.
    pub fn told_mode(&self) -> Option<Mode> {
        self.change.shown()
    }

    /// What was said is over.
    pub fn hush(&mut self) {
        self.note = None;
    }

    /// A key went down or up.
    pub fn key(&mut self, button: Button, down: bool, now: u64, facts: &Facts) -> Option<Action> {
        if !down {
            self.held.take_if(|(b, _)| *b == button);
            return None;
        }
        self.held = button.repeats().then_some((button, now + REPEAT_US.0));
        self.press(button, now, facts)
    }

    /// The mouse went so many pixels.
    pub fn point(&mut self, (x, y): (i32, i32), size: (usize, usize), now: u64) {
        let (width, height) = (size.0 as i32, size.1 as i32);
        let y = self.pace.down(y, size);
        let (px, py) = self.pointer.map_or((width / 2, height / 2), |p| p.0);
        self.pointer = Some(((px.saturating_add(x).clamp(0, width - 1), py.saturating_add(y).clamp(0, height - 1)), now));
        self.last_key = now;
    }

    /// Where the pointer is while the column is open: the shell or what is over a game moves it. `None`: nobody sees it.
    /// True: it is somewhere else than before.
    pub fn set_pointer(&mut self, at: Option<(i32, i32)>, now: u64) -> bool {
        let before = self.pointed(now);
        self.pointer = at.map(|at| (at, now));
        before != at
    }

    fn pointed(&self, now: u64) -> Option<(i32, i32)> {
        self.pointer.filter(|(_, at)| now < at + POINTER_US).map(|p| p.0)
    }

    /// The left button. Without a pointer in sight it is OK.
    pub fn click(&mut self, size: (usize, usize), now: u64, facts: &Facts) -> Option<Action> {
        if !self.is_open() || self.pointed(now).is_none() {
            return self.press(Button::Ok, now, facts);
        }
        // The hand rests on it.
        self.point((0, 0), size, now);
        let button = match self.view(size, now, 0, facts).under? {
            Spot::Key(button) => button,
            // That is the shell's.
            Spot::Bar(_) => return None,
            Spot::Row(row) => {
                self.mark(row, facts)?;
                Button::Ok
            }
            Spot::Side(row, more) => {
                self.mark(row, facts)?;
                if more { Button::Right } else { Button::Left }
            }
        };
        self.press(button, now, facts)
    }

    /// Up is positive. On a value it changes that, elsewhere it moves the mark.
    pub fn wheel(&mut self, steps: i32, size: (usize, usize), now: u64, facts: &Facts) -> Option<Action> {
        // There the arrows don't move a mark.
        if matches!(self.page, Page::Closed | Page::Trial { .. } | Page::Position { .. } | Page::Lag | Page::Pads | Page::Details) {
            return None;
        }
        let button = match self.view(size, now, 0, facts).under {
            Some(Spot::Side(row, _)) => {
                self.mark(row, facts)?;
                if steps > 0 { Button::Right } else { Button::Left }
            }
            _ if steps > 0 => Button::Up,
            _ => Button::Down,
        };
        (self.repeated, self.ends) = (true, true);
        let action = (0..steps.unsigned_abs().min(10)).fold(None, |last, _| self.press(button, now, facts).or(last));
        (self.repeated, self.ends) = (false, false);
        action
    }

    fn mark(&mut self, row: usize, facts: &Facts) -> Option<()> {
        match self.page {
            Page::Games => self.games.choose(row, facts.games).map(|_| ()),
            Page::Files(_) => self.files.choose(row, facts.files).map(|_| ()),
            _ => {
                self.row = row;
                Some(())
            }
        }
    }

    /// Call often: what time alone brings.
    pub fn tick(&mut self, now: u64, facts: &Facts) -> Option<Action> {
        self.note.take_if(|(_, until)| now >= *until);
        let sender = facts.game.is_some_and(|g| !g.frozen) && facts.sender;
        if sender && !self.told_sender {
            self.tell(format_args!("The PC sends: End {} shows it", if app(facts).is_some() { "app" } else { "game" }), now);
        }
        self.told_sender = sender;
        if let Page::Position { size: true, .. } = self.page {
            self.held = None; // every step is a new signal
        }
        if let Some((button, at)) = self.held.filter(|(_, at)| now >= *at) {
            self.held = Some((button, (at + REPEAT_US.1).max(now)));
            self.repeated = true;
            let action = self.press(button, now, facts);
            self.repeated = false;
            return action;
        }
        self.answered &= facts.passes.asks.is_some();
        match self.page {
            // The question comes over whatever the app shows, and goes if nobody waits for the answer any more.
            Page::Closed if facts.passes.asks.is_some() && !self.answered => {
                self.last_key = now;
                self.from_bar = false;
                self.open(Page::May, 0);
                None
            }
            Page::May if facts.passes.asks.is_none() => {
                self.page = Page::Closed;
                None
            }
            Page::May if now >= self.last_key + IDLE_US => {
                (self.page, self.answered) = (Page::Closed, true);
                Some(Action::Answer(None))
            }
            Page::Trial { until, .. } if now >= until => self.leave_trial(facts),
            Page::Position { trial: Some(Trial { until, .. }), .. } if now >= until => self.leave_size(now),
            // It ended or makes way for another one, and not by this menu: somebody at a PC did it.
            Page::States { .. } | Page::Reset | Page::Options | Page::Disks { .. } if facts.game.is_none() => {
                self.page = Page::Closed;
                None
            }
            Page::Buttons { .. } | Page::Button { .. } | Page::Key { .. } if facts.game.is_none_or(|g| g.layout.is_none()) => {
                self.page = Page::Closed;
                None
            }
            Page::Games | Page::Passes | Page::Stan | Page::Open | Page::One { .. } | Page::Network | Page::Address | Page::Share { .. } | Page::Bluetooth | Page::Forget { .. } | Page::Files(_) | Page::States { .. } | Page::Reset | Page::Disks { .. } | Page::Options | Page::Buttons { .. } | Page::Button { .. } | Page::Key { .. } | Page::Mode | Page::System | Page::Sure { .. } | Page::Clock | Page::Faster { .. } | Page::Output | Page::Other { .. } | Page::Usb | Page::Stick { .. } if now >= self.last_key + IDLE_US => {
                self.page = Page::Closed;
                None
            }
            Page::Pads if facts.pads.iter().flatten().any(|s| s.gauge.leaving(now) == Some(100)) => {
                self.back();
                None
            }
            Page::Lag if (now - self.lag.start) / BEAT_US > self.lag.beats => {
                self.lag.beats = (now - self.lag.start) / BEAT_US;
                Some(Action::Sound(Some(Tone::Beep)))
            }
            _ => None,
        }
    }

    /// An arrow that is held moves nothing there: a question would have another answer marked than the one that changes nothing.
    fn open(&mut self, page: Page, row: usize) {
        (self.page, self.row, self.held) = (page, row, None);
    }

    /// Out of a page, to where one came from.
    fn back(&mut self) {
        self.page = Page::Closed;
        self.returns = core::mem::take(&mut self.from_bar);
    }

    /// The bar is about to come back.
    pub fn is_returning(&self) -> bool {
        self.returns
    }

    /// Once: a page has ended, and the bar comes back.
    pub fn take_return(&mut self) -> bool {
        core::mem::take(&mut self.returns)
    }

    /// The list is read the first time somebody wants to see it, and again after an error.
    fn games_page(&mut self, facts: &Facts) -> Option<Action> {
        self.page = Page::Games;
        matches!(facts.games.state(), State::New | State::Failed).then_some(Action::ReadGames)
    }

    fn files_page(&mut self, app: System) -> Option<Action> {
        self.page = Page::Files(app);
        Some(Action::Files(app))
    }

    /// The modes to choose from, for whoever types.
    pub fn list_modes(&self, tv: bool) -> Vec<(&'static str, Mode)> {
        Mode::PRESETS.into_iter().filter(|(_, m)| m.is_scart() == tv).chain(self.settings.made().filter(|_| tv)).collect()
    }

    /// Also those that games use by themselves, each with a geometry of its own.
    fn all_modes(&self, facts: &Facts) -> impl Iterator<Item = (&'static str, Mode)> + use<> {
        let tv = facts.has(Output::Crt);
        modes(facts).chain(self.settings.made().filter(move |_| tv))
    }

    fn mode_page(&mut self, mode: Mode, facts: &Facts) {
        self.open(Page::Mode, self.all_modes(facts).position(|(_, m)| m == mode).unwrap_or(0));
    }

    /// To the list, or away for whoever typed the mode.
    fn end_trial(&mut self, facts: &Facts) {
        match self.page {
            Page::Trial { mode, .. } if self.from_bar => self.mode_page(mode, facts),
            _ => self.back(),
        }
    }

    fn leave_trial(&mut self, facts: &Facts) -> Option<Action> {
        self.end_trial(facts);
        Some(Action::Revert)
    }

    /// Back to the size before the trial, if there is one.
    fn leave_size(&mut self, now: u64) -> Option<Action> {
        let Page::Position { trial, .. } = &mut self.page else { return None };
        let Trial { before, mode, typed, .. } = trial.take()?;
        self.settings.set_place(mode, before);
        self.changed = Some(now);
        if typed {
            self.back();
        }
        Some(Action::Place)
    }

    /// Ends what the page was doing.
    fn stop(&mut self, now: u64) -> Option<Action> {
        if let Page::Position { trial: Some(_), .. } = self.page {
            return self.leave_size(now);
        }
        if let Page::Trial { .. } = self.page {
            return Some(Action::Revert);
        }
        self.tone.take().map(|_| Action::Sound(None))
    }

    fn press(&mut self, button: Button, now: u64, facts: &Facts) -> Option<Action> {
        self.last_key = now;
        let button = match button {
            Button::Context => Button::Back,
            Button::Click => Button::Ok,
            Button::Main | Button::Guide | Button::Home if self.page == Page::May => Button::Back,
            button => button,
        };
        match button {
            Button::Middle | Button::Mark | Button::More => return None,
            Button::VolumeUp | Button::VolumeDown => return self.volume(button == Button::VolumeUp, now),
            Button::Mute => {
                self.muted = !self.muted;
                self.note = Some((Note::Volume, now + NOTE_US));
                return Some(Action::Volume);
            }
            Button::Overlay => {
                self.overlay = !self.overlay;
                return None;
            }
            Button::Main | Button::Guide => {
                let action = self.stop(now);
                self.page = Page::Closed;
                return action;
            }
            Button::Home => {
                let action = self.stop(now);
                self.from_bar = false;
                self.open(Page::Details, 0);
                return action;
            }
            Button::Letter(_) if !matches!(self.page, Page::Games | Page::Files(_)) => return None,
            _ => {}
        }
        match self.page {
            // The keys are the game's.
            Page::Closed if facts.game.is_some_and(|g| !g.frozen) => None,
            Page::Closed if button == Button::Ok => {
                self.from_bar = false;
                self.games_page(facts)
            }
            Page::Closed => {
                if let Button::Digit(n @ 1..) = button {
                    self.note = Some((Note::Scene(n), now + NOTE_US));
                    if facts.sender && !facts.locked && !facts.scenes.get(n).is_empty() {
                        self.scene = (n, self.scene.1.wrapping_add(1));
                    }
                }
                None
            }
            Page::Games => match button {
                Button::Ok => {
                    let game = facts.games.get(self.games.marked(facts.games)?)?;
                    self.page = Page::Closed;
                    Some(Action::Play(game.id))
                }
                Button::Digit(0) => Some(Action::ReadGames),
                Button::Back => {
                    self.back();
                    None
                }
                _ => {
                    self.games.key(button, self.repeated, facts.games);
                    None
                }
            },
            Page::May => {
                let may = match self.choose(button, MAY.len())? {
                    Pick::Row(row) => MAY[row].1,
                    Pick::Back => None,
                    Pick::Side(_) => return None,
                };
                (self.page, self.answered) = (Page::Closed, true);
                Some(Action::Answer(may))
            }
            Page::Open => match self.choose(button, facts.around.open.len().max(1))? {
                Pick::Row(row) => {
                    let id = facts.around.open.get(row)?.id;
                    self.open(Page::One { id }, 0);
                    None
                }
                Pick::Back => {
                    self.back();
                    None
                }
                Pick::Side(_) => None,
            },
            Page::One { id } => {
                let pick = self.choose(button, ONE.len())?;
                let Some(at) = facts.around.open.iter().position(|o| o.id == id) else {
                    self.open(Page::Open, 0);
                    return None;
                };
                let name = Quoted(&facts.around.open[at].name);
                match pick {
                    Pick::Row(row) => self.shell(line(format_args!("{} {name}", ["go", "stop", "kill"][row])), now),
                    Pick::Back => {
                        self.open(Page::Open, at);
                        None
                    }
                    Pick::Side(_) => None,
                }
            }
            Page::Network => match (self.choose(button, NET + facts.around.shares.len())?, self.row) {
                (Pick::Back, _) => {
                    self.back();
                    None
                }
                (_, 0) => Some(Action::LetIn(!facts.around.lets_in)),
                (_, 4) => {
                    self.turn("wifi", true, now);
                    None
                }
                (Pick::Side(_), _) => None,
                (_, 1) => self.shell(line(format_args!("ssh pair")), now),
                (_, 2) => {
                    self.open(Page::Passes, 0);
                    None
                }
                (_, 3) => {
                    self.open(Page::Address, 0);
                    None
                }
                (_, 5) => self.shell(line(format_args!("wifi join")), now),
                (_, row) => {
                    self.open(Page::Share { share: row - NET }, 0);
                    None
                }
            },
            Page::Stan => {
                let stan = &facts.around.stan;
                let words = match (self.choose(button, HELPER.len())?, self.row) {
                    (Pick::Back, _) => {
                        self.back();
                        return None;
                    }
                    // All of it, one after the other.
                    _ if stan.place.is_empty() => "ask setup",
                    (_, 1) => if stan.is_on { "ask off" } else { "ask on" },
                    (Pick::Side(_), _) => return None,
                    (_, 0) => "ask",
                    (_, 2) => "ask setup address",
                    (_, 3) => "ask setup model",
                    _ => "ask setup key",
                };
                self.shell(line(format_args!("{words}")), now)
            }
            Page::Address => {
                let place = &facts.around.place;
                let pick = self.choose(button, place_rows(place))?;
                let words = match (pick, self.row) {
                    (Pick::Back, _) => {
                        self.open(Page::Network, 3);
                        return None;
                    }
                    (_, 0) if place.is_fixed => "ip dhcp",
                    // It asks for each of them.
                    (_, 0) => "ip set",
                    (Pick::Side(_), _) => return None,
                    (_, 1..=3) => "ip set",
                    (_, 4) if place.left.is_some() => "ip keep",
                    (_, 5) => "ip back",
                    _ => "ip renew",
                };
                self.shell(line(format_args!("{words}")), now)
            }
            Page::Share { share } => {
                let pick = self.choose(button, SHARE.len())?;
                let one = facts.around.shares.get(share);
                match (pick, one) {
                    (Pick::Side(_), _) => None,
                    (Pick::Row(0), Some(s)) if s.kept => {
                        self.tell(format_args!("It comes back after each start"), now);
                        None
                    }
                    (Pick::Row(row), Some(s)) => self.shell(line(format_args!("{} {}", ["mount -k", "umount"][row], Quoted(&s.name))), now),
                    _ => {
                        self.open(Page::Network, NET - 1 + one.map_or(0, |_| 1 + share));
                        None
                    }
                }
            }
            Page::Bluetooth => match (self.choose(button, RADIO + facts.around.devices.len())?, self.row) {
                (Pick::Back, _) => {
                    self.back();
                    None
                }
                (_, 0) => {
                    self.turn("bluetooth", true, now);
                    None
                }
                (Pick::Side(_), _) => None,
                (_, 1) => self.shell(line(format_args!("bluetooth pair")), now),
                (_, row) => {
                    self.open(Page::Forget { device: row - RADIO }, 0);
                    None
                }
            },
            Page::Forget { device } => match self.choose(button, 2)? {
                Pick::Row(1) if device < facts.around.devices.len() => self.shell(line(format_args!("bluetooth remove {}", device + 1)), now),
                Pick::Side(_) => None,
                _ => {
                    self.open(Page::Bluetooth, RADIO + device);
                    None
                }
            },
            Page::Letters { capital } => match letters::press(&mut self.row, button, capital) {
                letters::Does::Type(c) => Some(Action::Type(c)),
                letters::Does::Shift => {
                    self.page = Page::Letters { capital: !capital };
                    None
                }
                letters::Does::Nothing => None,
                // To the shell, and not to the menu: there is what was typed.
                letters::Does::Leave => {
                    (self.page, self.from_bar) = (Page::Closed, false);
                    None
                }
            },
            Page::Passes => {
                let rows = facts.passes.rows().count();
                let pick = self.choose(button, rows.max(1))?;
                let now = facts.passes.rows().nth(self.row).map(|r| r.2);
                match (pick, now) {
                    (Pick::Back, _) => {
                        self.back();
                        None
                    }
                    (_, None) => None,
                    // Asks, yes, no.
                    (Pick::Side(false), Some(now)) => Some(Action::Pass { row: self.row, may: match now { None => Some(false), Some(false) => Some(true), Some(true) => None } }),
                    (_, Some(now)) => Some(Action::Pass { row: self.row, may: match now { None => Some(true), Some(true) => Some(false), Some(false) => None } }),
                }
            }
            Page::Files(_) => {
                let i = match button {
                    Button::Ok => self.files.marked(facts.files)?,
                    Button::Digit(0) => return Some(Action::ReadFolder),
                    Button::Digit(n) => self.files.choose(n as usize - 1, facts.files)?,
                    Button::Back if !facts.files.is_top() => return Some(Action::FolderUp),
                    Button::Back => {
                        self.back();
                        return None;
                    }
                    _ => {
                        self.files.key(button, self.repeated, facts.files);
                        return None;
                    }
                };
                if !facts.files.item(i)?.is_folder {
                    self.page = Page::Closed;
                }
                Some(Action::OpenItem(i))
            }
            Page::States { .. } | Page::Reset | Page::Options if facts.game.is_none() => {
                self.back();
                None
            }
            Page::Disks { .. } if facts.game.is_none_or(|g| g.drives.is_none()) => {
                self.back();
                None
            }
            Page::States { save } => match self.choose(button, states::rows(save))? {
                Pick::Back => {
                    self.back();
                    None
                }
                Pick::Side(_) => None,
                Pick::Row(row) => {
                    let n = states::state(row);
                    if !save && facts.game.is_none_or(|g| g.states[n].is_none()) {
                        self.tell(format_args!("Nothing saved there"), now);
                        return None;
                    }
                    self.page = Page::Closed;
                    Some(if save { Action::SaveState(n as u8) } else { Action::LoadState(n as u8) })
                }
            },
            Page::Reset => match self.choose(button, reset_rows(facts))? {
                Pick::Row(row @ 1..) => {
                    self.page = Page::Closed;
                    Some(Action::ResetGame { new_disk: row == 2 })
                }
                Pick::Side(_) => None,
                _ => {
                    self.back();
                    None
                }
            },
            Page::Disks { drive } => {
                let drives = facts.game?.drives?;
                match self.choose(button, disk_rows(&drives))? {
                    Pick::Row(row) => {
                        self.page = Page::Closed;
                        Some(Action::InsertDisk { drive: drive as u8, disk: (row < drives.disks).then_some(row as u8) })
                    }
                    Pick::Side(_) => {
                        self.page = Page::Disks { drive: (drive + 1) % drives.count.max(1) };
                        None
                    }
                    Pick::Back => {
                        self.back();
                        None
                    }
                }
            }
            Page::Options => {
                let game = facts.game?;
                let (options, machines, for_all) = (game.options, game.system.machines(), game.for_all);
                // Whole machines are one row above the others.
                let above = !machines.is_empty() as usize;
                let below = above + options.len();
                let last = below + for_all.iter().flatten().count();
                let next = |now: usize, count: usize| (now + if button == Button::Left { count - 1 } else { 1 }) % count;
                match self.choose(button, last + 1)? {
                    // The last row makes them count.
                    Pick::Row(row) if row == last => {
                        self.open(Page::Reset, 0);
                        None
                    }
                    // Whoever has a mixture of their own begins at the usual one.
                    Pick::Row(_) | Pick::Side(_) if self.row < above => Some(Action::SetMachine(game.machine().map_or(0, |now| next(now, machines.len())) as u8)),
                    Pick::Row(_) | Pick::Side(_) if self.row < below => {
                        let option = self.row - above;
                        let (choice, now) = options[option];
                        Some(Action::SetOption { option: option as u8, value: next(now, choice.values.len()) as u8 })
                    }
                    Pick::Row(_) | Pick::Side(_) if self.row < last => {
                        let (which, now) = (0..).zip(for_all).filter_map(|(i, now)| Some((i, now?))).nth(self.row - below)?;
                        Some(Action::SetForAll { which: which as u8, value: next(now, FOR_ALL[which].values.len() - 1) as u8 })
                    }
                    Pick::Back => {
                        self.back();
                        None
                    }
                    _ => None,
                }
            }
            Page::Buttons { all } => {
                let is_side = matches!(button, Button::Left | Button::Right);
                match button {
                    Button::Ok if self.row < SCOPE => self.button_page(all, self.row, facts),
                    Button::Ok if self.row == pads::RESET => return Some(Action::ResetButtons { all }),
                    _ if self.row == SCOPE && (is_side || button == Button::Ok) => self.page = Page::Buttons { all: !all },
                    Button::Back => self.back(),
                    _ => self.row = pads::step(self.row, button),
                }
                None
            }
            Page::Button { all, button: which } => {
                let game = facts.game?;
                let now = game.layout?.get(game.system, all, which);
                let bind = match button {
                    Button::Ok | Button::Left | Button::Right if self.row == 0 => Bind { auto: pads::next_rate(now.auto, button != Button::Left), ..now },
                    Button::Ok => {
                        let does = match pads::choice(game.system, self.row - 1)? {
                            pads::Choice::Function(f) => f.does,
                            pads::Choice::Nothing => Does::Nothing,
                            pads::Choice::Key => {
                                self.page = Page::Key { all, button: which };
                                return None;
                            }
                        };
                        self.open(Page::Buttons { all }, which);
                        Bind { does, ..now }
                    }
                    Button::Back => {
                        self.open(Page::Buttons { all }, which);
                        return None;
                    }
                    _ => {
                        self.row = pads::step_choice(game.system, self.row, button);
                        return None;
                    }
                };
                Some(Action::Bind { all, button: which, bind })
            }
            Page::Key { all, button: which } => {
                if button == Button::Back {
                    self.button_page(all, which, facts);
                }
                None
            }
            Page::Mode => match self.choose(button, self.all_modes(facts).count())? {
                Pick::Row(row) => {
                    let (_, mode) = self.all_modes(facts).nth(row).filter(|(_, m)| *m != facts.mode)?;
                    self.page = Page::Trial { mode, until: now + TRIAL_US };
                    Some(Action::Try(mode))
                }
                Pick::Back => {
                    self.back();
                    None
                }
                Pick::Side(_) => None,
            },
            Page::Trial { .. } => match button {
                Button::Ok => {
                    self.end_trial(facts);
                    None
                }
                Button::Back => self.leave_trial(facts),
                _ => None,
            },
            Page::Position { edges, size, trial } => {
                let Mode::Scart(signal) = facts.mode else {
                    self.back();
                    return None;
                };
                let at = self.settings.place(facts.mode);
                let to = match (button, size) {
                    (Button::Left, false) => Some(Place { x: at.x.saturating_sub(1), ..at }),
                    (Button::Right, false) => Some(Place { x: at.x.saturating_add(1), ..at }),
                    (Button::Up, false) => Some(Place { y: at.y.saturating_sub(1), ..at }),
                    (Button::Down, false) => Some(Place { y: at.y.saturating_add(1), ..at }),
                    (Button::Digit(0), false) => Some(Place { x: 0, y: 0, ..at }),
                    (Button::Left | Button::Right, true) => signal.stretched(at, true, button == Button::Right),
                    (Button::Up | Button::Down, true) => signal.stretched(at, false, button == Button::Up),
                    (Button::Digit(0), true) => Some(Place { wide: 0, high: 0, ..at }),
                    (Button::Digit(5), _) => {
                        self.page = Page::Position { edges: !edges, size, trial };
                        return None;
                    }
                    (Button::Ok, _) => {
                        // First it keeps a size, then it changes what the arrows do.
                        if trial.is_some_and(|t| t.typed) {
                            self.back();
                            return None;
                        }
                        self.page = Page::Position { edges, size: if trial.is_some() { size } else { !size }, trial: None };
                        return None;
                    }
                    (Button::Back, _) => {
                        let action = self.leave_size(now);
                        if action.is_none() {
                            self.back();
                        }
                        return action;
                    }
                    _ => return None,
                };
                let Some(to) = to.filter(|to| self.settings.set_place(facts.mode, *to)) else {
                    self.note = Some((Note::Limit, now + NOTE_US));
                    return None;
                };
                if to == at {
                    return None;
                }
                if size {
                    let before = trial.map_or(at, |t| t.before);
                    let trial = (to != before).then_some(Trial { before, mode: facts.mode, until: now + TRIAL_US, typed: false });
                    self.page = Page::Position { edges, size, trial };
                }
                self.changed = Some(now);
                Some(Action::Place)
            }
            Page::Shape { image } => {
                match button {
                    Button::Digit(5) => self.page = Page::Shape { image: !image },
                    Button::Digit(0) => self.shape(0, now, facts),
                    Button::Digit(_) => {}
                    _ => match self.choose(button, SHAPES.len())? {
                        Pick::Back => self.back(),
                        Pick::Side(more) => self.shape(if more { 1 } else { -1 }, now, facts),
                        Pick::Row(_) => {}
                    },
                }
                None
            }
            Page::Images => {
                let count = Image::ALL.len();
                match button {
                    Button::Right | Button::Down | Button::PageDown | Button::Ok => self.image = (self.image + 1) % count,
                    Button::Left | Button::Up | Button::PageUp => self.image = (self.image + count - 1) % count,
                    Button::Digit(n) => self.image = (n as usize + 9) % 10,
                    _ => {
                        self.back();
                        return None;
                    }
                }
                self.note = Some((Note::Image, now + NOTE_US));
                None
            }
            Page::Terminal => match self.choose(button, TERMINAL.len())? {
                Pick::Back => {
                    self.back();
                    None
                }
                _ => {
                    self.turn(TERMINAL[self.row], button != Button::Left, now);
                    // What it sounds like now, but the speed has no sound of its own.
                    (self.row > 0).then_some(Action::Terminal)
                }
            },
            Page::Saver => match self.choose(button, SAVER.len() + 1)? {
                Pick::Back => {
                    self.back();
                    None
                }
                _ if self.row < SAVER.len() => {
                    self.turn(SAVER[self.row], button != Button::Left, now);
                    None
                }
                Pick::Row(_) if self.settings.saver != Saver::Off => {
                    self.page = Page::Closed;
                    Some(Action::Saver(self.settings.saver))
                }
                _ => None,
            },
            Page::Sound => {
                let pick = self.choose(button, OUT_ROW + facts.has(Output::Hdmi) as usize)?;
                match (pick, self.row) {
                    (Pick::Back, _) => {
                        self.back();
                        self.stop(now)
                    }
                    (Pick::Side(up), 0) => self.volume(up, now),
                    // Last, as each tone keeps its digit.
                    (Pick::Row(_) | Pick::Side(_), DRIVES_ROW | EVENTS_ROW | MODEM_ROW | OUT_ROW) => {
                        let name = match self.row {
                            DRIVES_ROW => "drive-sound",
                            EVENTS_ROW => "system-sound",
                            MODEM_ROW => "modem-sound",
                            _ => "sound-out",
                        };
                        self.turn(name, button != Button::Left, now);
                        // One of them, to know how loud that is.
                        (self.row == EVENTS_ROW && self.settings.system_sound != Level::Off).then_some(Action::Event(Event::Done))
                    }
                    (Pick::Row(row), _) if row > 0 => {
                        let tone = TONES[row - 1].0;
                        self.tone = if self.tone == Some(tone) { None } else { Some(tone) };
                        Some(Action::Sound(self.tone))
                    }
                    _ => None,
                }
            }
            Page::Lag => {
                match button {
                    Button::Ok => self.lag.tap(now),
                    Button::Digit(0) => self.lag = Lag { start: self.lag.start, beats: self.lag.beats, ..Lag::default() },
                    Button::Back => self.back(),
                    _ => {}
                }
                None
            }
            Page::Details | Page::Pads => {
                if matches!(button, Button::Back | Button::Ok) {
                    self.back();
                }
                None
            }
            Page::Effects => {
                let look = self.settings.look();
                // A mode set by the sender may have come meanwhile.
                let rows = if facts.mode.is_scart() { 1 } else { 1 + look.effect.controls().len() };
                self.row = self.row.min(rows - 1);
                match button {
                    Button::Digit(0) => self.effect(None, now, facts),
                    Button::Digit(_) => {}
                    _ => match self.choose(button, rows)? {
                        Pick::Back => self.back(),
                        Pick::Side(up) => self.effect(Some(up), now, facts),
                        Pick::Row(0) => self.effect(Some(true), now, facts),
                        Pick::Row(_) => {}
                    },
                }
                None
            }
            Page::System => {
                let pick = self.choose(button, system_rows(facts))?;
                let own = own_rows(facts);
                match (pick, self.row) {
                    (Pick::Back, _) => self.back(),
                    (_, row) if row == own => self.turn("keyboard", button != Button::Left, now),
                    (_, row) if row == own + 1 => self.change(now, |s| s.zone = next_zone(s.zone, button != Button::Left)),
                    (Pick::Row(row), _) if row > own => return self.shell(line(format_args!("grow")), now),
                    (Pick::Row(3), _) if facts.output.is_some() => self.open(Page::Output, output_row(facts)),
                    (Pick::Row(3 | 4), _) => self.open(Page::Clock, facts.clock.is_some_and(|c| c.fast) as usize),
                    (Pick::Side(up), 0) => self.next_start(up, now, facts),
                    (Pick::Row(0), _) => self.next_start(true, now, facts),
                    (Pick::Row(row), _) => self.open(Page::Sure { what: if row == 1 { Sure::Restart } else { Sure::Previous }, alone: false }, 0),
                    _ => {}
                }
                None
            }
            Page::Usb => {
                match self.choose(button, facts.usb.len().clamp(1, LONGEST))? {
                    Pick::Row(row) => {
                        let number = facts.usb.get(row)?.number;
                        self.open(Page::Stick { number }, 0);
                    }
                    Pick::Back => self.back(),
                    Pick::Side(_) => {}
                }
                None
            }
            Page::Stick { number } => {
                let at = facts.usb.iter().position(|u| u.number == number);
                let pick = self.choose(button, at.map_or(1, |at| stick_rows(&facts.usb[at])))?;
                let Some(at) = at else {
                    self.open(Page::Usb, 0);
                    return None;
                };
                match pick {
                    Pick::Row(0) if !facts.usb[at].ejects => {
                        self.tell(format_args!("Nothing on it is in use: it can be pulled out"), now);
                        None
                    }
                    Pick::Row(3) if facts.usb[at].name == facts.around.home => self.shell(line(format_args!("home set card")), now),
                    Pick::Row(row @ (3 | 4)) => self.shell(line(format_args!("{} {}", ["home set", "bootdisk"][row - 3], Quoted(&alloc::format!("/usb/{}", facts.usb[at].name)))), now),
                    Pick::Row(row) => {
                        self.page = Page::Closed;
                        Some(if row == 0 { Action::Eject(number) } else { Action::Format { number, exfat: row == 2 } })
                    }
                    Pick::Back => {
                        self.open(Page::Usb, at);
                        None
                    }
                    Pick::Side(_) => None,
                }
            }
            Page::Clock => {
                let pick = self.choose(button, CLOCKS.len())?;
                let Some(clock) = facts.clock else {
                    self.open(Page::System, 0);
                    return None;
                };
                match pick {
                    Pick::Row(_) if clock.trial => self.tell(format_args!("On trial: it is decided in a minute"), now),
                    Pick::Row(row) if clock.fast != (row == 1) => self.open(Page::Faster { fast: row == 1 }, 0),
                    Pick::Back => self.open(Page::System, own_rows(facts) - 1),
                    _ => {}
                }
                None
            }
            Page::Faster { fast } => match self.choose(button, 2)? {
                Pick::Row(1) => {
                    self.page = Page::Closed;
                    Some(Action::Clock { fast })
                }
                Pick::Side(_) => None,
                _ => {
                    self.open(Page::Clock, !fast as usize);
                    None
                }
            },
            Page::Output => {
                match self.choose(button, OUTPUTS.len())? {
                    Pick::Row(row) if row != output_row(facts) => self.open(Page::Other { row }, 0),
                    Pick::Back => self.open(Page::System, 3),
                    _ => {}
                }
                None
            }
            Page::Other { row } => match self.choose(button, 2)? {
                Pick::Row(1) => {
                    self.page = Page::Closed;
                    Some(Action::Output(OUTPUTS[row].1))
                }
                Pick::Side(_) => None,
                _ => {
                    self.open(Page::Output, row);
                    None
                }
            },
            Page::Sure { what, alone } => match self.choose(button, 2)? {
                Pick::Row(1) => {
                    self.page = Page::Closed;
                    Some(match what {
                        Sure::Restart => Action::Restart,
                        Sure::Previous => Action::PreviousKernel,
                        Sure::Off => Action::PowerOff { anyway: false },
                        Sure::Lose => Action::PowerOff { anyway: true },
                    })
                }
                Pick::Side(_) => None,
                _ if alone => {
                    self.back();
                    None
                }
                _ => {
                    self.open(Page::System, if what == Sure::Restart { 1 } else { 2 });
                    None
                }
            },
        }
    }

    /// The page for somebody who typed its name: no bar comes after it.
    pub fn show_page(&mut self, sheet: Sheet, now: u64, facts: &Facts) -> Option<Action> {
        let action = self.open_sheet(sheet, now, facts);
        self.from_bar = false;
        action
    }

    /// The mode of this name on trial, for somebody who typed it.
    pub fn try_mode(&mut self, name: &str, now: u64, facts: &Facts) -> Option<Action> {
        if self.is_open() {
            self.tell(format_args!("Close this page first"), now);
            return None;
        }
        let (_, mode) = self.all_modes(facts).find(|(n, m)| *n == name && *m != facts.mode)?;
        (self.last_key, self.from_bar, self.returns, self.page) = (now, false, false, Page::Trial { mode, until: now + TRIAL_US });
        Some(Action::Try(mode))
    }

    /// The mode of this name comes with the power from now on, or (`None`) the one that did before anybody chose. False: there is none.
    pub fn start_with(&mut self, name: Option<&str>, now: u64) -> bool {
        let start = name.map(|name| Mode::PRESETS.iter().find(|p| p.0 == name).map(|p| p.0));
        if start != Some(None) {
            self.change(now, |s| s.start = start.flatten());
        }
        start != Some(None)
    }

    /// Place and size that somebody typed for this mode, and what comes of them. If it `is_on`, another size is on trial, and the page asks. The kernel
    /// has to do `Action::Place` then.
    pub fn set_place(&mut self, mode: Mode, is_on: bool, to: [i16; 4], now: u64) -> Result<[i16; 4], String> {
        let Mode::Scart(signal) = mode else { return Err("only a CRT has that".into()) };
        let before = self.settings.place(mode);
        let place = geometry::fit(&signal, before, to)?;
        let stretches = (place.wide, place.high) != (before.wide, before.high);
        if stretches && !is_on && (place.wide, place.high) != (0, 0) {
            return Err("a size can only be tried while the picture has this mode: mode puts it on".into());
        }
        if matches!(self.page, Page::Position { .. }) || stretches && is_on && self.is_open() {
            return Err("a page of the menu is open on the screen".into());
        }
        if stretches && is_on && self.is_by_file() {
            return Err("another size is only tried when somebody is there to see it: type the line".into());
        }
        if place != before && self.settings.set_place(mode, place) {
            self.changed = Some(now);
            if stretches && is_on {
                (self.last_key, self.from_bar, self.returns) = (now, false, false);
                self.open(Page::Position { edges: true, size: true, trial: Some(Trial { before, mode, until: now + TRIAL_US, typed: true }) }, 0);
            }
        }
        Ok(geometry::numbers(self.settings.place(mode)))
    }

    /// The same for what a PC does to its picture.
    pub fn set_shape(&mut self, mode: Mode, to: [i16; 8], now: u64) -> Result<[i16; 8], String> {
        let shape = geometry::fit_shape((mode.width(), mode.height()), to)?;
        if !self.settings.set_shape(mode, shape) {
            return Err("not in this mode".into());
        }
        (self.changed, self.shaped) = (Some(now), now);
        Ok(geometry::shape_numbers(shape))
    }

    /// The page that somebody chose in the bar.
    pub fn open_sheet(&mut self, sheet: Sheet, now: u64, facts: &Facts) -> Option<Action> {
        let action = self.stop(now);
        (self.last_key, self.from_bar, self.returns) = (now, true, false);
        match sheet {
            Sheet::Games => return self.games_page(facts),
            Sheet::Files(folder) => {
                if let Some(app) = apps().find(|a| a.folder() == folder) {
                    return self.files_page(app);
                }
            }
            Sheet::Open => self.open(Page::Open, 0),
            Sheet::Network => self.open(Page::Network, 0),
            Sheet::Passes => self.open(Page::Passes, 0),
            Sheet::Stan => self.open(Page::Stan, 0),
            Sheet::Bluetooth => self.open(Page::Bluetooth, 0),
            Sheet::Letters => self.open(Page::Letters { capital: false }, letters::FIRST),
            Sheet::Mode => self.mode_page(facts.mode, facts),
            Sheet::Position => self.open(Page::Position { edges: true, size: false, trial: None }, 0),
            Sheet::Shape if facts.shows_pc() => self.open(Page::Shape { image: true }, 0),
            // A digit opens it anywhere: then that says what it is.
            Sheet::Shape => {
                (self.page, self.from_bar) = (Page::Closed, false);
                self.tell(format_args!("{FOR_PC}"), now);
            }
            Sheet::Images => {
                self.page = Page::Images;
                self.note = Some((Note::Image, now + NOTE_US));
            }
            Sheet::Effects => self.open(Page::Effects, 0),
            Sheet::Sound => self.open(Page::Sound, 0),
            Sheet::Terminal => self.open(Page::Terminal, 0),
            Sheet::Saver => self.open(Page::Saver, 0),
            Sheet::Usb => self.open(Page::Usb, 0),
            Sheet::System => self.open(Page::System, 0),
            Sheet::Details => self.page = Page::Details,
            Sheet::Pads => self.page = Page::Pads,
            Sheet::Lag => {
                self.lag = Lag { start: now, ..Lag::default() };
                self.page = Page::Lag;
            }
            Sheet::Restart => self.open(Page::Sure { what: Sure::Restart, alone: true }, 0),
            Sheet::PowerOff => self.open(Page::Sure { what: Sure::Off, alone: true }, 0),
            Sheet::SaveState | Sheet::LoadState => {
                let save = sheet == Sheet::SaveState;
                self.open(Page::States { save }, facts.game.map_or(0, |g| states::first_row(g.states, save)));
            }
            Sheet::Disks => {
                // Mostly it is the next one that a game asks for.
                let next = facts.game.and_then(|g| g.drives).map_or(0, |d| d.inside[0].map_or(0, |inside| (inside + 1) % d.disks.max(1)));
                self.open(Page::Disks { drive: 0 }, next);
            }
            Sheet::Options => self.open(Page::Options, 0),
            Sheet::Buttons => self.open(Page::Buttons { all: false }, pads::FIRST),
            Sheet::Reset => self.open(Page::Reset, 0),
        }
        action
    }

    /// The page is over, and the shell goes on with this.
    fn shell(&mut self, line: Option<Action>, now: u64) -> Option<Action> {
        if line.is_none() {
            self.tell(format_args!("Its name is too long for that"), now);
            return None;
        }
        self.page = Page::Closed;
        line
    }

    /// The next value of a setting.
    fn turn(&mut self, name: &str, more: bool, now: u64) {
        if let Some(knob) = Knob::of(name) {
            self.change(now, |s| knob.turn(s, more));
        }
    }

    fn button_page(&mut self, all: bool, button: usize, facts: &Facts) {
        let row = facts.game.and_then(|g| Some(pads::row_of(g.system, g.layout?.get(g.system, all, button).does)));
        self.open(Page::Button { all, button }, row.unwrap_or(0));
    }

    /// These buttons of a controller went down, as bits by their places in `BUTTONS`: on the pages for them that says which one is meant.
    pub fn pressed(&mut self, buttons: u32, now: u64, facts: &Facts) {
        if let (Page::Buttons { all } | Page::Button { all, .. }, Some(button)) = (self.page, pads::meant(buttons)) {
            self.last_key = now;
            self.button_page(all, button, facts);
        }
    }

    /// The next key of a keyboard isn't for the menu, but for `take_key`.
    pub fn wants_key(&self) -> bool {
        matches!(self.page, Page::Key { .. })
    }

    /// The key by its usage.
    pub fn take_key(&mut self, usage: u8, now: u64, facts: &Facts) -> Option<Action> {
        let Page::Key { all, button } = self.page else { return None };
        let game = facts.game?;
        let auto = game.layout?.get(game.system, all, button).auto;
        self.last_key = now;
        self.open(Page::Buttons { all }, button);
        Some(Action::Bind { all, button, bind: Bind { does: Does::Key(usage), auto } })
    }

    /// Changes the marked value; `by` 0: back to nothing.
    fn shape(&mut self, by: i16, now: u64, facts: &Facts) {
        let old = self.settings.shape(facts.mode).unwrap_or_default();
        let mut new = old;
        let side = |v: &mut u8| *v = if by == 0 { 0 } else { (*v as i16 + by).clamp(0, 255) as u8 };
        let bend = |v: &mut i8| *v = if by == 0 { 0 } else { (*v as i16 + by).clamp(-127, 127) as i8 };
        match self.row {
            0 => side(&mut new.left),
            1 => side(&mut new.right),
            2 => side(&mut new.top),
            3 => side(&mut new.bottom),
            4 => bend(&mut new.pincushion),
            5 => bend(&mut new.trapezoid),
            6 => bend(&mut new.slant),
            _ => bend(&mut new.bow),
        }
        if !self.settings.set_shape(facts.mode, new) {
            return;
        }
        if by != 0 && self.settings.shape(facts.mode) == Some(old) {
            self.note = Some((Note::Limit, now + NOTE_US));
        }
        (self.changed, self.shaped) = (Some(now), now);
    }

    /// Changes the effect or the marked control; `None`: back to the standard.
    fn effect(&mut self, up: Option<bool>, now: u64, facts: &Facts) {
        if facts.mode.is_scart() {
            return;
        }
        let mut look = self.settings.look();
        let control = self.row.checked_sub(1).map(|i| look.effect.controls()[i] as usize);
        match (control, up) {
            (None, None) => look = look.effect.standard(),
            (Some(c), None) => look.controls[c] = look.effect.standard().controls[c],
            (None, Some(up)) => {
                let count = Effect::ALL.len();
                self.settings.effect = Effect::ALL[(look.effect as usize + if up { 1 } else { count - 1 }) % count];
                look = self.settings.look();
            }
            (Some(c), Some(up)) => {
                let v = &mut look.controls[c];
                *v = if up { (*v + CONTROL_STEP).min(100) } else { v.saturating_sub(CONTROL_STEP) };
            }
        }
        self.settings.set_look(look);
        self.changed = Some(now);
    }

    fn volume(&mut self, up: bool, now: u64) -> Option<Action> {
        let v = self.settings.volume;
        self.settings.volume = if up { (v + VOLUME_STEP).min(100) } else { v.saturating_sub(VOLUME_STEP) };
        self.muted = false;
        self.note = Some((Note::Volume, now + NOTE_US));
        self.changed = Some(now);
        Some(Action::Volume)
    }

    fn next_start(&mut self, up: bool, now: u64, facts: &Facts) {
        let count = modes(facts).count();
        let at = modes(facts).position(|(n, _)| Some(n) == self.settings.start);
        let next = match (at, up) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        };
        self.settings.start = modes(facts).nth(next).map(|(name, _)| name);
        self.changed = Some(now);
    }

    /// Moves the mark of a list of `count` rows.
    fn choose(&mut self, button: Button, count: usize) -> Option<Pick> {
        match button {
            Button::Up if self.ends => self.row = self.row.saturating_sub(1),
            Button::Down if self.ends => self.row = (self.row + 1).min(count - 1),
            Button::Up => self.row = (self.row + count - 1) % count,
            Button::Down => self.row = (self.row + 1) % count,
            Button::Digit(n @ 1..) if n as usize <= count => {
                self.row = n as usize - 1;
                return Some(Pick::Row(self.row));
            }
            Button::Ok => return Some(Pick::Row(self.row)),
            Button::Back => return Some(Pick::Back),
            Button::Left => return Some(Pick::Side(false)),
            Button::Right => return Some(Pick::Side(true)),
            _ => {}
        }
        None
    }

    /// What it looks like at `time`, when the picture will be on the screen, in frame `frame`.
    pub fn view(&self, size: (usize, usize), time: u64, frame: u32, facts: &Facts) -> View {
        let mut v = View::new(size);
        if let (true, Some(at)) = (self.is_open(), self.pointed(time)) {
            v.point(at);
        }
        v.rail = Some(Rail { section: section(self.page), program: facts.game.is_some(), has_keys: false, is_live: false });
        // Where there is no list a click anywhere is OK.
        if matches!(self.page, Page::Images | Page::Lag | Page::Pads | Page::Details) {
            let (w, h) = v.size();
            v.spot(0, 0, w, h + 1, Spot::Key(Button::Ok));
        }
        match self.page {
            Page::Closed => {
                if let Some(bar) = facts.bar {
                    let known = Known { system: facts.game.map_or("", |g| g.system.name()), states: facts.game.map(|g| (g.states, g.now)), zone: self.settings.zone };
                    column(&mut v, bar, &known);
                }
            }
            Page::Games => self.games.view(&mut v, facts.games),
            Page::Open => {
                let open = &facts.around.open;
                let mut p = Panel::new(&mut v, Sheet::Open.title(), open.len().clamp(1, LONGEST), if open.is_empty() { "B back" } else { "A choose  B back" });
                if open.is_empty() {
                    p.row(0, false, "Nothing is open");
                }
                p.first = (self.row + 1).saturating_sub(LONGEST);
                for (i, o) in open.iter().enumerate().skip(p.first).take(LONGEST) {
                    let title = plain(&o.title);
                    let (name, dots) = cut(&title, p.form.letters().saturating_sub(o.state.len() + 1));
                    let y = p.row(i - p.first, i == self.row, &alloc::format!("{name}{dots}"));
                    p.faint(y, format_args!("{}", o.state));
                }
                p.track(open.len());
            }
            Page::One { id } => {
                let one = facts.around.open.iter().find(|o| o.id == id);
                let mut p = Panel::new(&mut v, &one.map_or("It has ended".into(), |o| plain(&o.title)), ONE.len(), "A choose  B back");
                p.note(one.map_or("", |o| o.state), format_args!(""));
                for (i, name) in ONE.iter().enumerate() {
                    p.row(i, i == self.row, name);
                }
            }
            Page::Network => {
                let around = facts.around;
                let mut p = Panel::new(&mut v, Sheet::Network.title(), NET + 1, "A choose  B back");
                p.note(&plain(&around.name), format_args!("{}", if around.address.is_empty() { "no network" } else { &around.address }));
                p.first = (self.row + 1).saturating_sub(LONGEST);
                for i in (p.first..NET + around.shares.len()).take(LONGEST) {
                    let (at, is_marked) = (i - p.first, i == self.row);
                    match i {
                        0 => {
                            let y = p.row(at, is_marked, "PCs may come in");
                            p.choice(0, y, format_args!("{}", if around.lets_in { "yes" } else { "no" }));
                        }
                        1 => _ = p.row(at, is_marked, "Let a new PC in"),
                        2 => _ = p.row(at, is_marked, Sheet::Passes.title()),
                        3 => {
                            let y = p.row(at, is_marked, "Address");
                            match around.place.left {
                                Some(left) => p.value(y, format_args!("trial {left} s")),
                                None => p.faint(y, format_args!("{}", if around.place.is_fixed { "fixed" } else { "DHCP" })),
                            }
                        }
                        4 => {
                            let y = p.row(at, is_marked, "Wi-Fi");
                            p.choice(4, y, format_args!("{}", Knob::of("wifi").map_or(Said::Word(""), |k| k.said(&self.settings))));
                        }
                        5 => _ = p.row(at, is_marked, "Join a Wi-Fi"),
                        _ => {
                            let name = plain(&around.shares[i - NET].name);
                            let (name, dots) = cut(&name, p.form.letters() - 6);
                            let y = p.row(at, is_marked, &alloc::format!("{name}{dots}"));
                            p.faint(y, format_args!("share"));
                        }
                    }
                }
                p.track(NET + around.shares.len());
            }
            Page::Stan => {
                let stan = &facts.around.stan;
                let mut p = Panel::wide(&mut v, Sheet::Stan.title(), HELPER.len(), "A choose  B back", 28);
                p.note(if stan.place.is_empty() { "nobody finds his words yet" } else { "repairs TV sets since 1974" }, format_args!(""));
                for (i, name) in HELPER.into_iter().enumerate() {
                    let y = p.row(i, i == self.row, name);
                    let value = match i {
                        1 if !stan.place.is_empty() => {
                            p.choice(i, y, format_args!("{}", if stan.is_on { "yes" } else { "no" }));
                            continue;
                        }
                        2 => &stan.place,
                        3 if stan.model.is_empty() && !stan.place.is_empty() => "the first",
                        3 => &stan.model,
                        4 if stan.has_key => "kept",
                        4 if !stan.place.is_empty() => "none",
                        _ => "",
                    };
                    let value = plain(value);
                    let (value, dots) = cut(&value, p.form.letters().saturating_sub(name.len() + 1));
                    p.faint(y, format_args!("{value}{dots}"));
                }
            }
            Page::Address => {
                let place = &facts.around.place;
                let mut p = Panel::wide(&mut v, "Address", place_rows(place), "A choose  B back", 28);
                match place.left {
                    Some(left) => p.note("on trial", format_args!("{left} s left")),
                    None => p.note(&plain(&facts.around.name), format_args!("{}", if place.has_cable { "" } else { "no cable" })),
                }
                for (i, name) in PLACE.into_iter().enumerate().take(place_rows(place)) {
                    let value = match i {
                        0 => {
                            let y = p.row(i, i == self.row, name);
                            p.choice(i, y, format_args!("{}", if place.is_fixed { "by hand" } else { "DHCP" }));
                            continue;
                        }
                        1 => &place.address,
                        2 => &place.gateway,
                        3 => &place.names,
                        _ => {
                            p.row(i, i == self.row, if place.left.is_some() { name } else { ASK_AGAIN });
                            continue;
                        }
                    };
                    let y = p.row(i, i == self.row, name);
                    if value.is_empty() { p.faint(y, format_args!("none")) } else { p.value(y, format_args!("{value}")) }
                }
            }
            Page::Share { share } => {
                let one = facts.around.shares.get(share);
                let mut p = Panel::new(&mut v, &one.map_or("It is gone".into(), |s| plain(&s.name)), SHARE.len(), "A choose  B back");
                p.note(if one.is_some_and(|s| s.kept) { "kept" } else { "until Flyback restarts" }, format_args!(""));
                for (i, name) in SHARE.iter().enumerate() {
                    p.row(i, i == self.row, name);
                }
            }
            Page::Bluetooth => {
                let devices = &facts.around.devices;
                let mut p = Panel::new(&mut v, Sheet::Bluetooth.title(), RADIO + 1, "A choose  B back");
                p.first = (self.row + 1).saturating_sub(LONGEST);
                for i in (p.first..RADIO + devices.len()).take(LONGEST) {
                    let (at, is_marked) = (i - p.first, i == self.row);
                    match i {
                        0 => {
                            let y = p.row(at, is_marked, "Bluetooth");
                            p.choice(0, y, format_args!("{}", Knob::of("bluetooth").map_or(Said::Word(""), |k| k.said(&self.settings))));
                        }
                        1 => _ = p.row(at, is_marked, "Pair a new one"),
                        _ => {
                            let d = &devices[i - RADIO];
                            let state = match &d.battery {
                                _ if !d.here => "away".into(),
                                Some(battery) => plain(battery),
                                None => "here".into(),
                            };
                            let name = plain(&d.name);
                            let (name, dots) = cut(&name, p.form.letters().saturating_sub(state.len() + 1));
                            let y = p.row(at, is_marked, &alloc::format!("{name}{dots}"));
                            p.faint(y, format_args!("{state}"));
                        }
                    }
                }
                p.track(RADIO + devices.len());
            }
            Page::Forget { device } => {
                let mut p = Panel::new(&mut v, "Forget it?", 2, "A choose  B back");
                let name = facts.around.devices.get(device).map_or("It is gone".into(), |d| plain(&d.name));
                p.note(cut(&name, p.form.letters()).0, format_args!(""));
                p.row(0, self.row == 0, "No");
                p.row(1, self.row == 1, "Yes");
            }
            Page::Letters { capital } => letters::view(&mut v, self.row, capital),
            Page::Passes => {
                let rows = facts.passes.rows().count();
                let mut p = Panel::new(&mut v, Sheet::Passes.title(), rows.max(1), "A change  B back");
                for (i, (app, what, may)) in facts.passes.rows().enumerate() {
                    // Beside its answer. The modem of a game only ever wants the internet.
                    let what = if app.contains('/') { String::new() } else { format!(" {}", what.word()) };
                    let (name, dots) = p.fitting(app, 5 + what.len());
                    let y = p.row(i, i == self.row, &format!("{name}{dots}{what}"));
                    p.choice(i, y, format_args!("{}", match may { None => "asks", Some(true) => "yes", Some(false) => "no" }));
                }
                if rows == 0 {
                    p.row(0, false, "No app wants anything");
                }
            }
            Page::May => if let Some(Question { who, what, is_new }) = &facts.passes.asks {
                const HINT: &str = "A choose  B not now";
                let mut p = match &who.by {
                    None => {
                        let mut p = Panel::new(&mut v, if *what == Use::Internet { "Network?" } else { "Your files?" }, 2 + MAY.len(), HINT);
                        let (name, dots) = p.fitting(title(&who.app), 0);
                        p.words(0, &format!("{name}{dots}"));
                        p.words(1, if *what == Use::Internet { "wants to go online." } else { "wants to see them." });
                        p.y += 2 * p.row;
                        p
                    }
                    // Its own words are always in the same two places, in quotes, and as long as there is room.
                    Some(by) => {
                        let mut p = Panel::new(&mut v, if *is_new { "A new version asks" } else { "An app by others" }, 3 + MAY.len(), HINT);
                        p.quote(0, "", &who.title);
                        p.quote(1, "by ", &by.name);
                        p.words(2, if *what == Use::Internet { "May it go online?" } else { "May it see files?" });
                        p.y += 3 * p.row;
                        p
                    }
                };
                for (i, (name, _)) in MAY.iter().enumerate() {
                    p.row(i, i == self.row, if who.by.is_some() { MAY_THIS[i] } else { name });
                }
            }
            Page::Files(_) => self.files.view(&mut v, facts.files),
            Page::Options => {
                let options = facts.game.map_or(&[][..], |g| g.options);
                let machines = facts.game.map_or(&[][..], |g| g.system.machines());
                let above = !machines.is_empty() as usize;
                // Room for `as set (normal)`.
                let for_all = facts.game.map_or([None; FOR_ALL.len()], |g| g.for_all);
                let as_set = |(choice, now): &(&Choice, usize)| match FOR_ALL.iter().position(|c| c.name == choice.name) {
                    _ if *now != 0 => None,
                    Some(which) => for_all[which].map(|all| choice.values[1 + all]),
                    None => (choice.name == DRIVE_SOUND.name).then(|| DRIVE_SOUNDS[self.settings.drive_sound]),
                };
                let below = above + options.len();
                let last = below + for_all.iter().flatten().count();
                let longest = machines.iter().map(|m| MACHINE.len() + 2 + m.name.len()).max().unwrap_or(0);
                let mut p = Panel::wide(&mut v, Sheet::Options.title(), last + 1, "A change  B back", if options.iter().any(|o| as_set(o).is_some()) { longest.max(27) } else { longest } as i32);
                if above > 0 {
                    let y = p.row(0, self.row == 0, MACHINE);
                    p.choice(0, y, format_args!("{}", facts.game.and_then(|g| g.machine()).map_or("a mixture", |m| machines[m].name)));
                }
                for (i, option @ (choice, now)) in options.iter().enumerate().map(|(i, option)| (above + i, option)) {
                    let y = p.row(i, i == self.row, choice.name);
                    match as_set(option) {
                        Some(all) => p.choice(i, y, format_args!("{} ({all})", choice.values[0])),
                        None => p.choice(i, y, format_args!("{}", choice.values[*now])),
                    }
                }
                let system = facts.game.map_or("", |g| g.system.name());
                let set = FOR_ALL.iter().zip(for_all).filter_map(|(choice, all)| Some((choice, all?)));
                for (i, (choice, all)) in (below..).zip(set) {
                    let y = p.row(i, self.row == i, &alloc::format!("{}: all {system}", choice.name));
                    p.choice(i, y, format_args!("{}", choice.values[1 + all]));
                }
                p.row(last, self.row == last, "Reset to apply");
            }
            Page::Buttons { all } => {
                if let Some((system, layout)) = facts.game.and_then(|g| Some((g.system, g.layout?))) {
                    pads::view(&mut v, system, &layout, all, self.row);
                }
            }
            Page::Button { all, button } => {
                if let Some((system, layout)) = facts.game.and_then(|g| Some((g.system, g.layout?))) {
                    pads::view_one(&mut v, system, &layout, (all, button), self.row);
                }
            }
            Page::Key { button, .. } => {
                let mut p = Panel::new(&mut v, "Press a key", 2, "B none");
                p.words(0, "on the keyboard, for");
                p.words(1, &alloc::format!("button {}", BUTTONS[button].1));
            }
            Page::Disks { drive } => {
                let drives = facts.game.and_then(|g| g.drives).unwrap_or_default();
                let (inside, count) = (drives.inside[drive], disk_rows(&drives));
                let first = (self.row + 1).saturating_sub(LONGEST);
                let mut title = Text::<8>::new();
                let _ = core::fmt::write(&mut title, format_args!("Drive {}", drive + 1));
                let title = if drives.count > 1 { core::str::from_utf8(title.bytes()).unwrap_or("") } else { Sheet::Disks.title() };
                let mut p = Panel::new(&mut v, title, count.min(LONGEST), if drives.count > 1 { "A insert  </> drive" } else { "A insert  B back" });
                p.first = first;
                if drives.count > 1 {
                    p.title_spot(Spot::Key(Button::Right));
                }
                for i in first..count.min(first + LONGEST) {
                    let mut name = Text::<8>::new();
                    let _ = core::fmt::write(&mut name, format_args!("Disk {}", i + 1));
                    let name = if i < drives.disks { core::str::from_utf8(name.bytes()).unwrap_or("") } else { "Empty" };
                    let y = p.row(i - first, i == self.row, name);
                    if inside == Some(i) || inside.is_none() && i >= drives.disks {
                        p.dot(y);
                    }
                }
            }
            Page::States { save } => {
                if let Some(game) = facts.game {
                    states::view(&mut v, game.states, save, self.row, (game.now, self.settings.zone));
                }
            }
            Page::Reset => {
                let mut p = Panel::new(&mut v, "Reset?", reset_rows(facts), "A choose  B back");
                for (i, name) in RESET[..reset_rows(facts)].iter().enumerate() {
                    p.row(i, i == self.row, name);
                }
            }
            Page::Mode => {
                let hint = if facts.sender { "A try  B the PC's" } else { "A try  B back" };
                let first = (self.row + 1).saturating_sub(LONGEST);
                let mut p = Panel::new(&mut v, Sheet::Mode.title(), self.all_modes(facts).count().min(LONGEST), hint);
                p.first = first;
                for (i, (name, mode)) in self.all_modes(facts).enumerate().skip(first).take(LONGEST) {
                    let y = p.row(i - first, i == self.row, name);
                    let mhz = 1_000_000_000_000 / mode.period_ns();
                    p.value(y, format_args!("{}.{:02} Hz", mhz / 1000, mhz % 1000 / 10));
                    if mode == facts.mode || laced(mode) == Some(facts.mode) {
                        p.dot(y);
                    }
                }
                p.track(self.all_modes(facts).count());
            }
            Page::Trial { mode, until } => {
                v.image = Some((Image::Card, 0));
                let left = until.saturating_sub(time).div_ceil(1_000_000).min(TRIAL_US / 1_000_000);
                let (w, h) = v.size();
                let (x, y) = ((w - WIDTH) / 2, h / 2 - 30);
                boxed(&mut v, (x, y, WIDTH, 60), self.settings.name(mode).unwrap_or("mode"), format_args!("{left} s"));
                v.spot(x, y, WIDTH, 60, Spot::Key(Button::Ok));
                v.text(x + 8, y + 23, WHITE, format_args!("Keep this mode?"));
                v.hints(x + 8, y + 42, "A keep  B back");
            }
            Page::Position { edges, size, trial } => self.place_view(&mut v, (edges, size), trial.map(|t| t.until.saturating_sub(time)), facts),
            Page::Shape { image } => self.shape_view(&mut v, image, facts),
            Page::Images => v.image = Some((Image::ALL[self.image].0, frame)),
            Page::Sound => {
                let mut p = Panel::new(&mut v, Sheet::Sound.title(), OUT_ROW + facts.has(Output::Hdmi) as usize, "A play  B back");
                let y = p.row(0, self.row == 0, "Volume");
                p.choice(0, y, format_args!("{} %", self.settings.volume));
                for (i, (tone, name)) in TONES.iter().enumerate() {
                    let y = p.row(i + 1, self.row == i + 1, name);
                    if self.tone == Some(*tone) {
                        p.dot(y);
                    }
                }
                let set = |p: &mut Panel, row: usize, name: &str| {
                    if let Some(knob) = Knob::of(name) {
                        let y = p.row(row, self.row == row, knob.title);
                        p.choice(row, y, format_args!("{}", knob.said(&self.settings)));
                    }
                };
                set(&mut p, DRIVES_ROW, "drive-sound");
                set(&mut p, EVENTS_ROW, "system-sound");
                set(&mut p, MODEM_ROW, "modem-sound");
                // A CRT has it from the jack, always.
                if facts.has(Output::Hdmi) {
                    set(&mut p, OUT_ROW, "sound-out");
                }
            }
            Page::Terminal => {
                let mut p = Panel::new(&mut v, Sheet::Terminal.title(), TERMINAL.len(), "A choose  B back");
                for (row, knob) in TERMINAL.iter().filter_map(|name| Knob::of(name)).enumerate() {
                    let y = p.row(row, self.row == row, knob.title);
                    p.choice(row, y, format_args!("{}", knob.said(&self.settings)));
                }
            }
            Page::Saver => {
                let mut p = Panel::new(&mut v, Sheet::Saver.title(), SAVER.len() + 1, "A choose  B back");
                for (row, knob) in SAVER.iter().filter_map(|name| Knob::of(name)).enumerate() {
                    let y = p.row(row, self.row == row, knob.title);
                    p.choice(row, y, format_args!("{}", knob.said(&self.settings)));
                }
                let y = p.row(SAVER.len(), self.row == SAVER.len(), "Show it now");
                if self.settings.saver == Saver::Off {
                    p.faint(y, format_args!("off"));
                }
            }
            Page::Lag => self.lag.view(&mut v, time),
            Page::Pads => watch::view(&mut v, facts.pads, time),
            Page::Details => {
                // Names of 9 letters, and values that are longer than a page is wide.
                let form = Form::new(&v, Some(34 * LETTER + 24));
                let rail = Rail { section: Section::Flyback, program: facts.game.is_some(), has_keys: false, is_live: false };
                form.draw(&mut v, rail, Sheet::Details.title(), DARK);
                let (most, count) = (form.letters() - 9, facts.details.lines().count() as i32);
                let step = ((form.hint - form.rows) / count.max(1)).clamp(9, 14);
                for (i, line) in facts.details.lines().enumerate() {
                    let (name, value) = line.split_once('\t').unwrap_or((line, ""));
                    let y = form.rows - 2 + i as i32 * step;
                    v.text(form.text(), y, DIM, format_args!("{name}"));
                    v.text(form.text() + 9 * LETTER, y, WHITE, format_args!("{}", value.get(..most).unwrap_or(value)));
                }
                v.hints(form.text(), form.hint + 2, "B back");
            }
            Page::Effects => self.effects_view(&mut v, facts),
            Page::System => {
                let mut p = Panel::new(&mut v, Sheet::System.title(), system_rows(facts), "A choose  B back");
                let y = p.row(0, self.row == 0, "Start");
                // One of the other output counts for nothing.
                let start = self.settings.start.filter(|start| modes(facts).any(|(name, _)| name == *start));
                p.choice(0, y, format_args!("{}", start.unwrap_or("as before")));
                p.row(1, self.row == 1, "Restart");
                p.row(2, self.row == 2, "Previous kernel");
                let mut row = 3;
                if facts.output.is_some() {
                    let y = p.row(row, self.row == row, "Output");
                    p.value(y, format_args!("{}", OUTPUTS[output_row(facts)].0));
                    row += 1;
                }
                if let Some(clock) = facts.clock {
                    let y = p.row(row, self.row == row, "Processor");
                    p.value(y, format_args!("{}", CLOCKS[clock.fast as usize]));
                    row += 1;
                }
                if let Some(knob) = Knob::of("keyboard") {
                    let y = p.row(row, self.row == row, knob.title);
                    p.choice(row, y, format_args!("{}", knob.said(&self.settings)));
                }
                let y = p.row(row + 1, self.row == row + 1, "Time zone");
                match Zone::NAMED.iter().find(|n| n.1 == self.settings.zone) {
                    Some(zone) => p.choice(row + 1, y, format_args!("{}", zone.0)),
                    None => p.choice(row + 1, y, format_args!("UTC{}", self.settings.zone)),
                }
                p.row(row + 2, self.row == row + 2, "Use the whole card");
            }
            Page::Usb => {
                let rows = facts.usb.len().clamp(1, LONGEST);
                let mut p = Panel::wide(&mut v, Sheet::Usb.title(), rows, if facts.usb.is_empty() { "B back" } else { "A choose  B back" }, 26);
                if facts.usb.is_empty() {
                    p.row(0, false, "Nothing is plugged in");
                }
                for (i, usb) in facts.usb.iter().take(LONGEST).enumerate() {
                    let mut short = Text::<14>::new();
                    let _ = core::fmt::write(&mut short, format_args!("{}", usb.name));
                    let y = p.row(i, i == self.row, &plain(short.as_str()));
                    p.value(y, format_args!("{}", usb.about));
                }
            }
            Page::Stick { number } => {
                let usb = facts.usb.iter().find(|u| u.number == number);
                let rows = usb.map_or(1, stick_rows);
                let is_home = usb.is_some_and(|u| u.ejects && u.name == facts.around.home);
                let mut p = Panel::new(&mut v, &usb.map_or("It is gone".into(), |u| plain(&u.name)), rows, "A choose  B back");
                p.note(usb.map_or("", |u| &u.about), format_args!("{}", if is_home { "games" } else { "" }));
                for (i, name) in STICK[..rows].iter().enumerate() {
                    p.row(i, i == self.row, if i == 3 && is_home { TO_CARD } else { name });
                }
            }
            Page::Clock => {
                let clock = facts.clock.unwrap_or(Clock { over: false, fast: false, trial: false });
                // How it is now, over as many lines as it takes.
                let now = facts.details.lines().find_map(|l| l.strip_prefix("Chip\t")).unwrap_or("");
                let told = || lines(now, 26);
                let mut p = Panel::wide(&mut v, "Processor", CLOCKS.len() + told().count().min(LONGEST - 2), "A choose  B back", 26);
                for (i, name) in CLOCKS.iter().enumerate() {
                    let y = p.row(i, i == self.row, name);
                    let on = i == clock.fast as usize;
                    if on {
                        p.dot(y);
                    }
                    if on && clock.trial {
                        p.value(y, format_args!("on trial"));
                    } else if i == 1 && clock.over {
                        p.value(y, format_args!("overclocked"));
                    }
                }
                for (i, words) in told().take(LONGEST - 2).enumerate() {
                    p.words(CLOCKS.len() + i, words);
                }
            }
            Page::Faster { fast } => {
                let mut p = Panel::new(&mut v, if fast { "1800 MHz?" } else { "1500 MHz?" }, 2, "A choose  B back");
                p.row(0, self.row == 0, "No");
                p.row(1, self.row == 1, "Yes, restart now");
            }
            Page::Output => {
                let mut p = Panel::wide(&mut v, "Output", OUTPUTS.len() + 1, "A choose  B back", 26);
                for (i, (name, _)) in OUTPUTS.iter().enumerate() {
                    let y = p.row(i, i == self.row, name);
                    if i == output_row(facts) {
                        p.dot(y);
                    }
                }
                if let Some(now) = facts.output {
                    let mut text = Text::<26>::new();
                    let _ = core::fmt::write(&mut text, format_args!("Now {now}"));
                    p.words(OUTPUTS.len(), text.bytes().utf8_chunks().next().map_or("", |c| c.valid()));
                }
            }
            Page::Other { row } => {
                let (title, words): (_, &[&str]) = match OUTPUTS[row].1 {
                    None => ("Automatic?", &["CRT with an adapter,", "else HDMI"]),
                    Some(Output::Crt) if facts.output.is_some_and(|o| o.found == Found::Nothing) => ("CRT?", &["No adapter was found!", "HDMI will be dark"]),
                    Some(Output::Crt) => ("CRT?", &["HDMI will be dark"]),
                    Some(Output::Hdmi) => ("HDMI?", &["The CRT will be dark"]),
                };
                let mut p = Panel::wide(&mut v, title, 2 + words.len(), "A choose  B back", 26);
                p.row(0, self.row == 0, "No");
                p.row(1, self.row == 1, "Yes, restart now");
                for (i, words) in words.iter().enumerate() {
                    p.words(2 + i, words);
                }
            }
            Page::Sure { what: Sure::Lose, .. } => {
                let words: Vec<_> = lines(&self.trouble, TROUBLE).take(TROUBLE_LINES).collect();
                let mut p = Panel::wide(&mut v, "Not all is stored", 2 + words.len(), "A choose  B back", TROUBLE as i32);
                p.row(0, self.row == 0, "Not now");
                p.row(1, self.row == 1, "Switch off anyway");
                for (i, words) in words.iter().enumerate() {
                    p.words(2 + i, words);
                }
            }
            Page::Sure { what, .. } => {
                let title = match what {
                    Sure::Restart => "Restart?",
                    Sure::Previous => "Previous kernel?",
                    _ => "Switch off?",
                };
                let mut p = Panel::new(&mut v, title, 2, "A choose  B back");
                p.row(0, self.row == 0, "No");
                p.row(1, self.row == 1, if what == Sure::Off { "Yes, switch off" } else { "Yes, restart now" });
            }
        }
        if self.shows_overlay(facts) {
            overlay::view(&mut v, facts.mode, &self.settings, &self.meter);
        }
        if let Some((note, _)) = self.note {
            self.show_note(note, &mut v, facts);
        }
        if let Some(mode) = self.change.shown().filter(|_| !self.is_open()) {
            show_mode(mode, &mut v);
        }
        if let Some(sign) = &self.sign {
            sign.view(&mut v);
        }
        v.draw_pointer();
        v
    }

    /// The sign, if there is nothing else to see.
    pub fn only_sign(&self) -> Option<&Sign> {
        self.sign.as_ref().filter(|_| !self.overlay && self.is_still())
    }

    /// Nothing is there that changes by itself, but for the sign and the overlay.
    pub fn is_still(&self) -> bool {
        self.page == Page::Closed && self.note.is_none() && self.change.shown().is_none()
    }

    /// Whether the overlay is on the screen now.
    fn shows_overlay(&self, facts: &Facts) -> bool {
        self.overlay && self.meter.number != 0 && self.page == Page::Closed && facts.bar.is_none()
    }

    /// `left`: so long until a size on trial goes, in microseconds.
    fn place_view(&self, v: &mut View, (edges, size): (bool, bool), left: Option<u64>, facts: &Facts) {
        // Narrow enough for the numbers at the sides of the image, in 256 pixels too, and so low that in 240 lines one sees the circle above and below.
        const WIDTH: i32 = 180;
        const HEIGHT: i32 = 133;
        const ROW: i32 = 17;
        if edges {
            v.image = Some((Image::Edges, 0));
        }
        let (w, h) = v.size();
        let (x, y) = ((w - WIDTH) / 2, h / 2 - HEIGHT / 2);
        let is_there = facts.mode.is_scart();
        boxed(v, (x, y, WIDTH, HEIGHT), Sheet::Position.title(), format_args!("{}", if is_there { self.settings.name(facts.mode).unwrap_or("game") } else { "" }));
        // Beside the box the picture goes to where the click is.
        for (x, y, width, height, button) in [(0, 0, w, y, Button::Up), (0, y + HEIGHT, w, h, Button::Down), (0, y, x, HEIGHT, Button::Left), (x + WIDTH, y, w, HEIGHT, Button::Right), (x, y, WIDTH, HEIGHT, Button::Ok)] {
            v.spot(x, y, width, height, Spot::Key(button));
        }
        let (start, end, hint) = (x + 8, x + WIDTH - 8, y + HEIGHT - 15);
        if !is_there {
            v.text(start, y + 26, WHITE, format_args!("Only over SCART"));
            v.hints(start, hint, "B back");
            return;
        }
        let at = self.settings.place(facts.mode);
        let toward = |by: i8, less: &str, more: &str| match by {
            0 => "0".into(),
            _ => format!("{} {}", by.unsigned_abs(), if by < 0 { less } else { more }),
        };
        let pairs = [
            ("Place", [toward(at.x, "left", "right"), toward(at.y, "up", "down")]),
            ("Size", [format!("{} wide", geometry::percent(at.wide.into())), format!("{} high", geometry::percent(at.high.into()))]),
        ];
        for (i, (name, values)) in pairs.into_iter().enumerate() {
            let (y, marked) = (y + 19 + i as i32 * (2 * ROW + 1), (i == 1) == size);
            if marked {
                v.fill(x + 4, y, WIDTH - 8, 2 * ROW, MARKED);
                v.fill(x + 4, y, 2, 2 * ROW, ACCENT);
            }
            v.text(start + 2, y + 5, if marked { WHITE } else { DIM }, format_args!("{name}"));
            for (j, (value, icon)) in values.iter().zip(icons::of_place(i == 1)).enumerate() {
                let y = y + j as i32 * ROW;
                v.icon(start + 48, y + 1, if marked { ACCENT } else { DIM }, icon);
                v.text(start + 70, y + 5, if marked { WHITE } else { LIGHT }, format_args!("{value}"));
            }
        }
        v.text(start, y + 93, LIGHT, format_args!("{}", if size { "Make the circle round" } else { "Equal steps all round" }));
        v.hints(start, y + 104, "0 none  5 image");
        match left {
            Some(left) => {
                v.hints(start, hint, "A keep  B old");
                v.text_right(end, hint + 2, ACCENT, format_args!("{} s", left.div_ceil(1_000_000).min(TRIAL_US / 1_000_000)));
            }
            None => _ = v.hints(start, hint, if size { "A place  B back" } else { "A size  B back" }),
        }
    }

    fn shape_view(&self, v: &mut View, image: bool, facts: &Facts) {
        // As narrow as the words allow: the sides are what matters.
        const WIDTH: i32 = 184;
        const ROW: i32 = 12;
        let shape = self.settings.shape(facts.mode);
        let s = shape.unwrap_or_default();
        if image {
            v.image = Some((Image::Shape(s), 0));
        }
        let (w, h) = v.size();
        let height = SHAPES.len() as i32 * ROW + 56;
        let (x, y) = ((w - WIDTH) / 2, (h - height) / 2);
        boxed(v, (x, y, WIDTH, height), Sheet::Shape.title(), format_args!("{}", self.settings.name(facts.mode).unwrap_or("")));
        if !self.settings.clone().set_shape(facts.mode, s) {
            let why = if facts.mode.is_scart() { "Not in this mode" } else { "Only over SCART" };
            v.text(x + 8, y + 24, WHITE, format_args!("{why}"));
            v.hints(x + 8, y + height - 17, "B back");
            return;
        }
        let values = [s.left.into(), s.right.into(), s.top.into(), s.bottom.into(), s.pincushion as i16, s.trapezoid.into(), s.slant.into(), s.bow.into()];
        for (i, (name, value)) in SHAPES.iter().zip(values).enumerate() {
            let (y, marked) = (y + 20 + i as i32 * ROW, i == self.row);
            let hot = v.spot(x + 4, y, WIDTH - 4, ROW, Spot::Row(i));
            if marked || hot {
                v.fill(x + 4, y, WIDTH - 8, ROW, if marked { MARKED } else { HOVER });
            }
            if marked {
                v.fill(x + 4, y, 2, ROW, ACCENT);
            }
            v.icon(x + 8, y + 1, if marked { ACCENT } else { LIGHT }, icons::of_shape(i, value));
            v.text(x + 30, y + 2, if marked { WHITE } else { LIGHT }, format_args!("{name}"));
            match i {
                0..4 => v.choice((x + WIDTH - 8, y + 2), i, hot, format_args!("{value}")),
                _ => v.choice((x + WIDTH - 8, y + 2), i, hot, format_args!("{value:+}")),
            }
        }
        v.text(x + 8, y + height - 30, DIM, format_args!("Left/right change"));
        v.hints(x + 8, y + height - 17, "0 none  5 image");
    }

    fn effects_view(&self, v: &mut View, facts: &Facts) {
        // Narrow, in the corner: the picture is what matters.
        const WIDTH: i32 = 148;
        const ROW: i32 = 11;
        let look = self.settings.look();
        let controls = if facts.mode.is_scart() { &[] } else { look.effect.controls() };
        let height = 56 + ROW * (1 + Control::ALL.len() as i32);
        let (x, y) = (12, 12);
        boxed(v, (x, y, WIDTH, height), Sheet::Effects.title(), format_args!(""));
        if facts.mode.is_scart() {
            v.text(x + 8, y + 24, WHITE, format_args!("Only over HDMI:"));
            v.text(x + 8, y + 36, WHITE, format_args!("a TV set has it"));
            v.text(x + 8, y + 48, WHITE, format_args!("all by itself"));
            v.hints(x + 8, y + height - 17, "B back");
            return;
        }
        v.look = Some(look);
        for i in 0..=controls.len() {
            let (y, marked) = (y + 20 + i as i32 * ROW, i == self.row);
            let hot = v.spot(x + 4, y, WIDTH - 4, ROW, Spot::Row(i));
            if marked || hot {
                v.fill(x + 4, y, WIDTH - 8, ROW, if marked { MARKED } else { HOVER });
            }
            if marked {
                v.fill(x + 4, y, 2, ROW, ACCENT);
            }
            let colour = if marked { WHITE } else { LIGHT };
            match i.checked_sub(1).map(|i| controls[i]) {
                None => {
                    v.text(x + 8, y + 2, colour, format_args!("Effect"));
                    v.choice((x + WIDTH - 8, y + 2), i, hot, format_args!("{}", look.effect.name()));
                }
                Some(c) => {
                    v.text(x + 8, y + 2, colour, format_args!("{}", c.name()));
                    v.choice((x + WIDTH - 8, y + 2), i, hot, format_args!("{}", look.controls[c as usize]));
                }
            }
        }
        v.text(x + 8, y + height - 30, DIM, format_args!("Left/right change"));
        v.hints(x + 8, y + height - 17, "0 usual  B back");
    }

    fn show_note(&self, note: Note, v: &mut View, facts: &Facts) {
        let (w, (column, y)) = (v.size().0, self.note_place(v, facts));
        let left = |width: i32| column.map_or((w - width) / 2, |x| x.min(w - width).max(0));
        let mut text = Text::<48>::new();
        let _ = match note {
            Note::Volume => {
                // A bar of 20 parts.
                let (x, on) = (left(224), (self.settings.volume / VOLUME_STEP) as i32);
                v.fill(x, y, 224, 16, PANEL);
                v.text(x + 6, y + 4, if self.muted { DIM } else { ACCENT }, format_args!("VOL"));
                for i in 0..20 {
                    let colour = if self.muted || i >= on { LINE } else { ACCENT };
                    v.fill(x + 36 + i * 7, y + 4, 5, 8, colour);
                }
                match self.muted {
                    true => v.text(x + 180, y + 4, WHITE, format_args!("mute")),
                    false => v.text(x + 180, y + 4, WHITE, format_args!("{}", self.settings.volume)),
                };
                return;
            }
            Note::Image if self.page == Page::Images => {
                core::fmt::write(&mut text, format_args!("{} {}", self.image + 1, Image::ALL[self.image].1))
            }
            Note::Image => return,
            Note::Scene(_) if !facts.sender => core::fmt::write(&mut text, format_args!("luneo isn't there")),
            Note::Scene(_) if facts.locked => core::fmt::write(&mut text, format_args!("luneo is locked")),
            Note::Scene(n) => match facts.scenes.get(n) {
                "" => core::fmt::write(&mut text, format_args!("Scene {n} isn't set")),
                name => core::fmt::write(&mut text, format_args!("{n} {name}")),
            },
            Note::Message => return self.show_message(self.message.as_str(), (column, y), v),
            Note::Limit => core::fmt::write(&mut text, format_args!("No further")),
            Note::Failed => core::fmt::write(&mut text, format_args!("That didn't work")),
        };
        let text = core::str::from_utf8(text.bytes()).unwrap_or("");
        let width = text.len() as i32 * LETTER + 16;
        // Over a page its lines would show through.
        v.fill(left(width), y, width, 16, if self.is_open() { MARKED } else { PANEL });
        v.text(left(width) + 8, y + 4, WHITE, format_args!("{text}"));
    }

    /// Where a note is: a little above the lower edge in the middle (`None`), and in a column right over the line that tells the buttons.
    fn note_place(&self, v: &View, facts: &Facts) -> (Option<i32>, i32) {
        let has_column = match self.page {
            Page::Closed => facts.bar.is_some(),
            Page::Trial { .. } | Page::Position { .. } | Page::Shape { .. } | Page::Images | Page::Effects | Page::Lag | Page::Pads | Page::Letters { .. } => false,
            _ => true,
        };
        let h = v.size().1;
        let form = Form::new(v, Some(0));
        if has_column { (Some(form.x + 4), form.hint - 3) } else { (None, h - h / 10 - 16) }
    }

    /// Its last line is there.
    fn show_message(&self, message: &str, (column, last): (Option<i32>, i32), v: &mut View) {
        let w = v.size().0;
        let most = ((w - 40) / LETTER) as usize;
        let count = lines(message, most).count() as i32;
        let width = lines(message, most).map(|l| l.chars().count()).max().unwrap_or(0) as i32 * LETTER + 16;
        let (x, y) = (column.map_or((w - width) / 2, |x| x.min(w - width).max(0)), last - (count - 1) * 10);
        v.fill(x, y, width, 6 + count * 10, if self.is_open() { MARKED } else { PANEL });
        for (i, line) in lines(message, most).enumerate() {
            v.text(x + 8, y + 4 + i as i32 * 10, WHITE, format_args!("{line}"));
        }
    }
}

/// Two lines on the right, below the bar of the shell, as far from the edge as the notes are.
fn show_mode(mode: Mode, v: &mut View) {
    let ((w, h), words) = (v.size(), words(mode));
    let width = words.iter().map(|t| t.bytes().len()).max().unwrap_or(0) as i32 * LETTER + 16;
    let (x, y) = (w - w / 12 - width, h / 9);
    v.fill(x, y, width, 27, PANEL);
    for (i, (text, colour)) in words.iter().zip([WHITE, LIGHT]).enumerate() {
        v.text(x + 8, y + 4 + i as i32 * 11, colour, format_args!("{}", core::str::from_utf8(text.bytes()).unwrap_or("")));
    }
}

/// Broken at spaces, or anywhere if a word is longer than `most` letters.
pub(crate) fn lines(text: &str, most: usize) -> impl Iterator<Item = &str> {
    let mut rest = text;
    core::iter::from_fn(move || {
        rest = rest.trim_start();
        let end = rest.char_indices().nth(most).map_or(rest.len(), |(i, _)| i);
        let end = if end == rest.len() || rest[end..].starts_with(' ') { end } else { rest[..end].rfind(' ').unwrap_or(end) };
        let (line, after) = rest.split_at(end);
        rest = after;
        (!line.is_empty()).then_some(line)
    })
}

enum Pick {
    Row(usize),
    Back,
    /// Right: true.
    Side(bool),
}

impl Lag {
    fn tap(&mut self, now: u64) {
        // Against the nearest arrival.
        let since = ((now - self.start) % BEAT_US) as i64;
        let off = if since > BEAT_US as i64 / 2 { since - BEAT_US as i64 } else { since };
        self.last = (off / 1000) as i32;
        self.sum += self.last;
        self.count += 1;
    }

    fn view(&self, v: &mut View, time: u64) {
        let (w, h) = v.size();
        v.image = Some((Image::Black, 0));
        v.letters((w / 10, h / 8 - 4), (2, 2), ACCENT, format_args!("{}", Sheet::Lag.title()));
        v.text(w / 10, h / 8 + 18, LIGHT, format_args!("Press A when the"));
        v.text(w / 10, h / 8 + 28, LIGHT, format_args!("mark is in the gate"));
        let (since, middle) = (time.saturating_sub(self.start) % BEAT_US, h / 2);
        // From the left into the middle, there at the beat.
        let track = w * 7 / 10;
        let at = w / 10 + (track as u64 * since / BEAT_US) as i32;
        let gate = w / 10 + track;
        v.fill(w / 10, middle - 1, track, 2, LINE);
        let flash = since < 70_000 && time > self.start + BEAT_US;
        v.fill(gate - 10, middle - 14, 20, 28, if flash { WHITE } else { MARKED | 0xFF00_0000 });
        if !flash {
            v.fill(at - 3, middle - 10, 6, 20, ACCENT);
        }
        let y = middle + 28;
        if self.count > 0 {
            v.text(w / 10, y, WHITE, format_args!("Last    {:+} ms", self.last));
            v.text(w / 10, y + 12, WHITE, format_args!("Average {:+} ms of {}", self.sum / self.count, self.count));
        }
        v.text(w / 10, y + 30, DIM, format_args!("+ late, - early"));
        v.hints(w / 10, y + 42, "A now  B back  0 new");
    }
}

impl Sign {
    /// Small, on the right, below the bar; if something is there, somewhere else, or with less of the name.
    fn view(&self, v: &mut View) {
        const MOST: usize = 24;
        const HEIGHT: i32 = 12;
        let (w, h) = v.size();
        let (long, first) = (self.name.chars().take(MOST).count(), v.begin_sign());
        let widths = [long, long.min(8), 0].map(|len| if len == 0 { 16 } else { len as i32 * LETTER + 20 });
        // Not where a volume or a message comes.
        let (right, lines) = (w - w / 16, [h / 9, h - h / 10 - 32, h / 2]);
        let places = widths.into_iter().flat_map(|width| [right - width, w / 16].into_iter().flat_map(move |x| lines.map(|y| (x, y, width, HEIGHT))));
        let find = |v: &View, ground| places.clone().find(|p| v.is_free(*p, ground) && self.beside.is_none_or(|other| v.is_beside(*p, other)));
        // With everything full it is over it, as small as it gets.
        let place @ (x, y, width, _) = find(v, false).or_else(|| find(v, true)).unwrap_or((right - widths[2], lines[0], widths[2], HEIGHT));
        v.fill(x, y, width, HEIGHT, PANEL);
        // Red while they have the keys.
        v.fill(x + 5, y + 3, 6, 6, if self.waits { DIM } else { 0xFFE0_2020 });
        let mut name = Text::<MOST>::new();
        // Never fails: what doesn't fit is cut off.
        let _ = core::fmt::write(&mut name, format_args!("{}", self.name.chars().take(((width - 16) / LETTER) as usize).collect::<String>()));
        v.text(x + 15, y + 2, if self.waits { DIM } else { LIGHT }, format_args!("{}", core::str::from_utf8(name.bytes()).unwrap_or("?")));
        v.sign(place, first);
    }
}

/// A page with a list.
pub(crate) struct Panel<'a> {
    pub v: &'a mut View,
    form: Form,
    y: i32,
    /// Height of a row.
    row: i32,
    /// The first one in sight of a longer list.
    pub first: usize,
    /// The pointer is on the row written last.
    hot: bool,
}

impl<'a> Panel<'a> {
    pub fn new(v: &'a mut View, title: &str, rows: usize, hint: &str) -> Self {
        Self::wide(v, title, rows, hint, 0)
    }

    /// Wide enough for so many letters in a row, name and value.
    pub fn wide(v: &'a mut View, title: &str, rows: usize, hint: &str, letters: i32) -> Self {
        let form = Form::new(v, Some(letters * LETTER + 24));
        form.draw(v, v.rail.unwrap_or(Rail { section: Section::Flyback, program: false, has_keys: false, is_live: false }), title, DARK);
        // One row more than fits is one that nobody finds: closer together then.
        let row = if rows > LONGEST { LONGEST as i32 * form.row / rows as i32 } else { form.row };
        v.hints(form.text(), form.hint, hint);
        Self { v, form, y: form.rows, row, first: 0, hot: false }
    }

    /// Where the text of a row is.
    fn middle(&self, i: usize) -> i32 {
        self.y + i as i32 * self.row + (self.row - LETTER) / 2
    }

    /// What of a name fits into a row beside so many other letters, and dots if that isn't all.
    fn fitting<'n>(&self, name: &'n str, others: usize) -> (&'n str, &'static str) {
        cut(name, self.form.letters().saturating_sub(others))
    }

    /// Returns the height of the row's text.
    pub fn row(&mut self, i: usize, marked: bool, name: &str) -> i32 {
        let y = self.y + i as i32 * self.row;
        let (x, width) = self.form.across();
        self.hot = self.v.spot(x, y, width, self.row, Spot::Row(self.first + i));
        self.form.mark(self.v, (x, y, width), self.row, marked, self.hot);
        let y = self.middle(i);
        self.v.text(self.form.text(), y, if marked { WHITE } else { LIGHT }, format_args!("{name}"));
        y
    }

    /// Below the title: what it is about, and something at the right.
    pub fn note(&mut self, left: &str, right: core::fmt::Arguments) {
        self.form.below(self.v, left, right);
    }

    /// One of several beside each other in a line, `spot` as a click has it: where its text begins, and how much room it has.
    pub fn cell(&mut self, spot: usize, (column, columns): (usize, usize), line: usize, marked: bool) -> (i32, i32, i32) {
        let (left, width) = self.form.across();
        let width = width / columns as i32;
        let (x, y) = (left + column as i32 * width, self.y + line as i32 * self.row);
        let is_hot = self.v.spot(x, y, width, self.row, Spot::Row(spot));
        self.form.mark(self.v, (x, y, width - 2), self.row, marked, is_hot);
        (x + 7, self.middle(line), width - 13)
    }

    /// Words in the place of a row.
    fn words(&mut self, i: usize, words: &str) {
        debug_assert!(words.chars().count() <= self.form.letters(), "too long: {words}");
        let y = self.middle(i);
        self.v.text(self.form.text(), y, LIGHT, format_args!("{words}"));
    }

    /// Words of somebody else.
    fn quote(&mut self, i: usize, before: &str, words: &str) {
        let most = self.form.letters() - before.len() - 2;
        let is_long = words.chars().count() > most;
        let words: String = words.chars().take(if is_long { most - 3 } else { most }).collect();
        self.words(i, &format!("{before}\"{words}{}\"", if is_long { "..." } else { "" }));
    }

    pub fn value(&mut self, y: i32, value: core::fmt::Arguments) {
        self.v.text_right(self.form.right(), y, ACCENT, value);
    }

    /// One that a click changes, of the row written last.
    pub fn choice(&mut self, row: usize, y: i32, value: core::fmt::Arguments) {
        self.v.choice((self.form.right(), y), row, self.hot, value);
    }

    fn title_spot(&mut self, spot: Spot) {
        self.v.spot(self.form.x, 0, self.form.width, self.y - 4, spot);
    }

    /// A value that is none.
    pub fn faint(&mut self, y: i32, value: core::fmt::Arguments) {
        self.v.text_right(self.form.right(), y, DIM, value);
    }

    /// Where something next to the page can begin, if there is room.
    pub fn beside(&self) -> Option<i32> {
        self.form.aside
    }

    /// Which rows of a longer list are in sight.
    fn track(&mut self, len: usize) {
        self.form.track(self.v, self.first, LONGEST, len);
    }

    /// This one is on.
    fn dot(&mut self, y: i32) {
        self.v.fill(self.form.text() - 7, y + 2, 4, 4, ACCENT);
    }
}

/// A small page over a picture that matters: its ground, its title, and at the right what it is about.
pub(crate) fn boxed(v: &mut View, (x, y, width, height): (i32, i32, i32, i32), title: &str, right: core::fmt::Arguments) {
    v.fill(x, y, width, height, PANEL);
    v.fill(x, y, 2, height, ACCENT);
    v.fill(x + width, y, 2, height, EDGE);
    v.text(x + 8, y + 7, ACCENT, format_args!("{title}"));
    v.text_right(x + width - 8, y + 7, DIM, right);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KNOBS, KnobPlace, SoundOut, letters_a_second};
    use flyback_signal::output::Why;
    use crate::files::Item;
    use crate::games::tests::library;

    const S: u64 = 1_000_000;
    const HDMI: Chosen = Chosen { output: Output::Hdmi, why: Why::Pins, found: Found::Nothing };
    const CRT: Chosen = Chosen { output: Output::Crt, why: Why::Line, found: Found::Adapter { tv: true } };

    fn facts(mode: &str) -> Facts<'static> {
        static GAMES: std::sync::LazyLock<&Library> = std::sync::LazyLock::new(|| {
            let names: Vec<_> = (0..90).map(|i| format!("Game {i:02}, a title longer than any screen is wide, and then some.prg")).collect();
            library(names.iter().map(String::as_str).chain(["Boxes (Disk 1 of 2).d64", "Boxes (Disk 2 of 2).d64"]))
        });
        static FILES: Folder = Folder::new();
        static NO_PADS: [Option<Seat>; PLAYERS] = [const { None }; PLAYERS];
        static PASSES: Passes = Passes::new();
        static AROUND: std::sync::LazyLock<Around> = std::sync::LazyLock::new(Around::default);
        Facts { passes: &PASSES, games: *GAMES, files: &FILES, usb: &[], pads: &NO_PADS, clock: None, mode: Mode::from_name(mode).unwrap(), output: None, sender: false, details: "Mode\t480i60\nUp\t1 s", scenes: SceneNames::new(["", "", "Games", "", "", "", "", "", ""]), locked: false, game: None, around: &AROUND, bar: None }
    }

    /// What gets into autoexec.sh is what a person has set: neither the file itself nor a sender counts.
    #[test]
    fn who_has_set_it() {
        let mode = Mode::from_name("288p50").unwrap();
        let mut m = Menu::new(Settings::default());
        m.change(S, |s| s.volume = 40);
        assert_eq!(m.unsaved(S + SAVE_US).map(|s| s.volume), Some(40));
        assert_eq!((m.take_changed(), m.take_changed()), (vec!["volume".into()], vec![]));

        // The file says what is set already: nothing is to be saved.
        m.by_file(true);
        m.change(10 * S, |s| s.volume = 100);
        m.by_file(false);
        m.by_file(true);
        m.change(11 * S, |s| s.volume = 40);
        m.by_file(false);
        assert_eq!((m.unsaved(u64::MAX), m.take_changed()), (None, vec![]));
        // It says something else: that gets on the card, and not into the file.
        m.by_file(true);
        assert!(m.is_by_file());
        m.change(20 * S, |s| s.volume = 50);
        m.by_file(false);
        assert!(!m.is_by_file());
        assert_eq!((m.unsaved(u64::MAX).map(|s| s.volume), m.take_changed()), (Some(50), vec![]));
        // Somebody at the menu between two of its lines.
        m.by_file(true);
        m.change(30 * S, |s| s.volume = 60);
        m.by_file(false);
        m.change(31 * S, |s| s.large = true);
        m.by_file(true);
        m.change(32 * S, |s| s.volume = 50);
        m.by_file(false);
        assert_eq!((m.unsaved(u64::MAX).map(|s| (s.volume, s.large)), m.take_changed()), (Some((50, true)), vec!["letters".into()]));
        // A card that fails: also what the file says is to be written again.
        m.not_saved();
        m.by_file(true);
        m.change(40 * S, |s| s.volume = 50);
        m.by_file(false);
        assert!(m.unsaved(u64::MAX).is_some());

        // A sender brings the shape of its picture.
        let shape = Shape { left: 10, ..Shape::default() };
        m.adopt(mode, shape, 50 * S);
        assert!(m.settings.shape(mode).is_some());
        assert_eq!((m.unsaved(u64::MAX).is_some(), m.take_changed()), (true, vec![]));
    }

    /// Nobody may be there when the file runs: a place is taken, another size is not tried.
    #[test]
    fn no_trial_by_the_file() {
        let mode = Mode::from_name("288p50").unwrap();
        let mut m = Menu::new(Settings::default());
        m.by_file(true);
        assert!(m.set_place(mode, true, [2, 1, 0, 0], S).is_ok());
        assert!(m.set_place(mode, true, [2, 1, -12, 0], S).unwrap_err().contains("somebody is there"));
        m.by_file(false);
        assert!(!m.is_open() && m.settings.place(mode).wide == 0);
    }

    #[test]
    fn disks() {
        let usb = |number: u32, ejects| super::Usb { number, name: format!("DISK {number} with a long name"), about: "32G FAT32".into(), ejects };
        let (mut m, none) = (menu(), facts("576i50"));
        assert_eq!(open(&mut m, S, &none, Sheet::Usb, &[Ok, Down, Ok]), None);
        let both = [usb(4, true), usb(9, false)];
        let f = Facts { usb: &both, ..facts("576i50") };
        assert_eq!(press(&mut m, S, &f, &[Ok, Ok]), Some(Action::Eject(4)));
        assert!(!m.is_open());
        assert_eq!(open(&mut m, S, &f, Sheet::Usb, &[Down, Ok, Down, Ok]), Some(Action::Format { number: 9, exfat: false }));
        assert_eq!(open(&mut m, S, &f, Sheet::Usb, &[Down, Ok, Down, Down, Ok]), Some(Action::Format { number: 9, exfat: true }));
        // One without files is in nobody's way.
        assert_eq!((open(&mut m, S, &f, Sheet::Usb, &[Down, Ok, Ok]), m.is_open()), (None, true));
        // It is pulled out meanwhile, and another one is there: nothing happens to that.
        assert_eq!(press(&mut m, S, &Facts { usb: &both[..1], ..facts("576i50") }, &[Down, Ok]), None);
        assert_eq!(m.page, Page::Usb);
    }

    /// A page as the TV set has it, and as whoever controls gets it: without the sign.
    fn drawn(m: &Menu, size: (usize, usize), f: &Facts) -> (Vec<u32>, Vec<u32>) {
        let v = m.view(size, 0, 0, f);
        let mut cover = v.cover();
        let (mut all, mut line) = ((Vec::new(), Vec::new()), vec![0; size.0]);
        for y in 0..size.1 {
            v.draw(y, &mut line);
            if let Some(cover) = &mut cover {
                v.draw_sign(y, &mut line, cover);
            }
            all.0.extend(&line);
            if let Some((cover, under)) = cover.as_ref().and_then(|c| Some((c, c.line(y)?))) {
                line[cover.across.clone()].copy_from_slice(under);
            }
            all.1.extend(&line);
        }
        all
    }

    #[test]
    fn the_sign_covers_nothing_and_is_always_there() {
        for (mode, size) in [("240p60-256", (256, 240)), ("576i50", (720, 576)), ("720p50", (1280, 720))] {
            let f = Facts { sender: true, ..facts(mode) };
            let lit = |picture: &[u32]| picture.iter().filter(|p| **p == 0xFFE0_2020).count();
            for name in ["pc", "somebody@a-very-long-name.example"] {
                let sheets = [Sheet::Games, Sheet::Network, Sheet::Mode, Sheet::Position, Sheet::Shape, Sheet::Images, Sheet::Effects, Sheet::Sound, Sheet::Terminal, Sheet::Saver, Sheet::Usb, Sheet::Pads, Sheet::System, Sheet::Details, Sheet::Lag, Sheet::Restart, Sheet::PowerOff];
                for (sheet, keys) in [None].into_iter().chain(sheets.map(Some)).flat_map(|s| [(s, &[][..]), (s, &[Down, Down][..])]) {
                    let mut m = menu();
                    if let Some(sheet) = sheet {
                        open(&mut m, S, &f, sheet, keys);
                    }
                    let without = drawn(&m, size, &f).0;
                    m.sign = Some(Sign { name: name.into(), waits: false, beside: None });
                    assert_eq!(m.only_sign().is_some(), !m.is_open());
                    let (with, for_them) = drawn(&m, size, &f);
                    assert!(lit(&with) >= 36, "{mode} {sheet:?}");
                    assert!(for_them == without, "{mode} {sheet:?}: another picture for whoever controls");
                    // But for the test pictures, which are everywhere, and the ground of a page as wide as the screen.
                    let covers = with.iter().zip(&without).filter(|(w, o)| w != o && ![0, PANEL].contains(o)).count();
                    assert!(covers == 0 || without.iter().all(|p| *p != 0), "{mode} {sheet:?} {keys:?}: it covers something");
                }
            }
            // Beside a menu that hangs from the bar, as small as it has to be.
            let mut m = menu();
            for other in [(size.0 / 2, size.1 / 10, size.0 / 2, size.1 / 2), (size.0 / 12, size.1 / 10, size.0 * 3 / 4, size.1), (size.0 / 12, size.1 / 10, size.0, size.1 / 2)] {
                let (x, y, width, height) = other;
                m.sign = Some(Sign { name: "somebody@a-very-long-name.example".into(), waits: false, beside: Some((x as i32, y as i32, width as i32, height as i32)) });
                let (with, _) = drawn(&m, size, &f);
                let mut there = with.iter().enumerate().filter(|(_, p)| **p != 0).map(|(i, _)| (i % size.0, i / size.0));
                assert!(lit(&with) >= 36 && there.all(|(px, py)| !(x..x + width).contains(&px) || !(y..y + height).contains(&py)), "{mode} {other:?}");
            }
            // No room at all: it is there, and whoever controls sees what it covers.
            m.sign = Some(Sign { name: "pc".into(), waits: false, beside: Some((0, 0, size.0 as i32, size.1 as i32)) });
            assert!(lit(&drawn(&m, size, &f).0) >= 36);
            m.sign = Some(Sign { name: String::new(), waits: true, beside: None });
            assert_eq!(lit(&drawn(&m, size, &f).0), 0);
        }
    }

    #[test]
    fn a_new_mode_is_told_beside_what_else_is_there() {
        const SHOWN: u64 = S + 1_000_000;
        for (name, _) in Mode::PRESETS {
            let f = facts(name);
            let size = (f.mode.width(), f.mode.height());
            let other = facts(if name == "720p50" { "480p60" } else { "720p50" }).mode;
            let new = || {
                let mut m = menu();
                assert!(!m.follow_mode(other, None, true, false, S - 1) && !m.follow_mode(f.mode, None, true, false, S));
                m
            };
            let mut m = new();
            assert!(m.follow_mode(f.mode, None, true, false, SHOWN) && m.told_mode() == Some(f.mode));
            let told = drawn(&m, size, &f).0;
            // All of it within what every TV set shows, and nothing in the middle.
            let lit: Vec<_> = told.iter().enumerate().filter(|(_, p)| **p != 0).map(|(i, _)| (i % size.0, i / size.0)).collect();
            assert!(!lit.is_empty() && lit.iter().all(|(x, y)| x * 14 >= size.0 && x * 14 <= size.0 * 13 && y * 14 >= size.1 && y * 10 < size.1 * 3), "{name}");
            // A message and the sign of somebody from afar have other places.
            m.tell(format_args!("Goes on where you stopped"), SHOWN);
            assert!(!m.follow_mode(f.mode, None, true, false, SHOWN + 1));
            let both = drawn(&m, size, &f).0;
            assert!(both != told && told.iter().zip(&both).all(|(t, b)| *t == 0 || t == b), "{name}");
            m.sign = Some(Sign { name: "somebody".into(), waits: false, beside: None });
            assert!(m.only_sign().is_none());
            let all = drawn(&m, size, &f).0;
            assert!(all != both && both.iter().zip(&all).all(|(b, a)| *b == 0 || b == a), "{name}");
            // It goes for good when the volume is changed, a page opens or the bar comes, and after its time.
            for how in 0..4 {
                let mut m = new();
                m.follow_mode(f.mode, None, true, false, SHOWN);
                let later = SHOWN + if how == 3 { crate::change::SHOW_US } else { 1 };
                match how {
                    0 => _ = m.key(VolumeUp, true, later, &f),
                    1 => _ = m.open_sheet(Sheet::Mode, later, &f),
                    _ => (),
                }
                assert!(m.follow_mode(f.mode, None, true, how == 2, later) && m.told_mode().is_none(), "{name} {how}");
                assert!(!m.follow_mode(f.mode, None, true, false, later + 1), "{name} {how}");
            }
        }
    }

    /// In every mode, with all that can be in it, the numbers as long as they get: within what a TV set shows, no text in another one or out of the box, and
    /// nothing of a note, a message or the sign of somebody from afar over it.
    #[test]
    fn the_overlay_fits_in_every_mode() {
        use crate::{Chip, Count, Tally, Who};
        let own = Settings::default().made().flat_map(|(_, m)| [Some(m), laced(m)]).flatten().collect::<Vec<_>>();
        for mode in Mode::PRESETS.iter().map(|p| p.1).chain(own).chain([Mode::from_name("384x256@55").unwrap()]) {
            let size = (mode.width(), mode.height());
            for who in [Who::Flyback, Who::Program { id: 1, wanted: 59_940 }, Who::Still, Who::Sender] {
                let mut meter = Meter::default();
                (meter.line_ns, meter.chip) = (63_556, Some(Chip { celsius: 85, mhz: 1500, limit: Some("too little voltage") }));
                for i in 1..5u32 {
                    let all = |n: u32| Tally { count: i * n, last: i as u64 * S };
                    meter.look(who, 1, i as u64 * S, Count { vsyncs: all(60), made: all(1200), fresh: all(1200), took: i as u64 * S, longest: 900_000, late: 200 * i, gaps: 200 * i });
                }
                let f = Facts { mode, ..facts("576i50") };
                let mut m = menu();
                m.meter = meter;
                m.settings.set_place(mode, at(-12, 12));
                m.settings.set_shape(mode, Shape { left: 200, right: 200, top: 200, bottom: 200, pincushion: -99, trapezoid: 99, slant: -99, bow: 99 });
                assert_eq!(press(&mut m, S, &f, &[Overlay]), None);
                assert!(m.overlay && !m.is_open() && m.is_still());
                let v = m.view(size, S, 0, &f);
                assert!(v.has_all_in_it() && v.is_within(), "{mode} {who:?}");
                let alone = drawn(&m, size, &f).0;
                let lit: Vec<_> = alone.iter().enumerate().filter(|(_, p)| **p != 0).map(|(i, _)| (i % size.0, i / size.0)).collect();
                assert!(!lit.is_empty() && lit.iter().all(|(x, y)| x * 14 >= size.0 && x * 14 <= size.0 * 13 && y * 14 >= size.1 && y * 14 <= size.1 * 13), "{mode} {who:?}");
                // A line is a name and a value, with a blank between them.
                let words = v.words();
                for two in words.split('|').collect::<Vec<_>>().chunks(2) {
                    assert!(two.concat().trim_end().len() < 22, "{mode} {who:?}: {two:?}");
                }
                assert_eq!((words.contains("Speed"), words.contains("fps")), (!matches!(who, Who::Flyback | Who::Sender), matches!(who, Who::Program { .. } | Who::Sender)), "{words}");
                let mut before = alone;
                for how in 0..3 {
                    match how {
                        0 => m.sign = Some(Sign { name: "somebody".into(), waits: false, beside: None }),
                        1 => m.tell(format_args!("Goes on where you stopped"), S),
                        _ => _ = press(&mut m, S, &f, &[VolumeUp]),
                    }
                    let after = drawn(&m, size, &f).0;
                    // The volume takes the place of the message, and the sign may be wherever nothing else is.
                    assert!(after != before && lit.iter().all(|(x, y)| after[y * size.0 + x] == before[y * size.0 + x]), "{mode} {who:?} {how}");
                    before = after;
                }
                assert!(m.only_sign().is_none());
            }
        }
    }

    #[test]
    fn the_overlay_stays_until_it_is_taken_away() {
        let (bar, f) = (Bar::default(), facts("576i50"));
        let there = |m: &Menu, f: &Facts| m.view((720, 576), S, 0, f).words().contains("Lines");
        let mut m = menu();
        assert!(!there(&m, &f));
        // By the keyboard's key, and by the one of a remote.
        assert_eq!((Button::with_super(0x3A), Button::from_key(flyback_usb::Key::Consumer(0xCF))), (Some(Overlay), Some(Overlay)));
        press(&mut m, S, &f, &[Overlay]);
        // Not until somebody has counted.
        assert!(!there(&m, &f));
        m.meter.look(crate::Who::Flyback, 1, S, crate::Count::default());
        for later in [S, 100 * S, 10_000 * S] {
            m.tick(later, &f);
            assert!(there(&m, &f));
        }
        // A page and the column have the screen, and it comes back after them.
        assert!(!there(&m, &Facts { bar: Some(&bar), ..facts("576i50") }));
        open(&mut m, S, &f, Sheet::Sound, &[]);
        assert!(!there(&m, &f));
        press(&mut m, S, &f, &[Main]);
        assert!(there(&m, &f));
        // It tells the mode already.
        for (mode, at) in [("576i50", 0), ("288p50", 1), ("288p50", 9)] {
            assert!(!m.follow_mode(Mode::from_name(mode).unwrap(), None, true, false, at * S));
        }
        press(&mut m, S, &f, &[Overlay]);
        assert!(!there(&m, &f) && m.view((720, 576), S, 0, &f).is_empty());
    }

    /// Puts the pointer there.
    fn point(m: &mut Menu, to: (i32, i32), f: &Facts) {
        let size = (f.mode.width(), f.mode.height());
        m.point((-5000, -9999), size, S);
        m.pace = Pace::default();
        m.point((to.0, if size.0 < 2 * size.1 { to.1 } else { to.1 * 2 }), size, S);
        assert_eq!(m.pointed(S), Some(to));
    }

    /// Points at this, wherever it is.
    fn find(m: &mut Menu, spot: Spot, f: &Facts) {
        let size = (f.mode.width(), f.mode.height());
        for y in (0..size.1 as i32).step_by(3) {
            for x in (0..size.0 as i32).step_by(5) {
                point(m, (x, y), f);
                if m.view(size, S, 0, f).under == Some(spot) {
                    return;
                }
            }
        }
        panic!("{spot:?} is nowhere on {:?}", m.page);
    }

    #[test]
    fn a_mouse_does_what_the_keys_do() {
        for mode in ["576i50", "288p50", "240p60-256"] {
            let (mut m, f) = (menu(), facts(mode));
            let size = (f.mode.width(), f.mode.height());
            // Without a pointer in sight it is OK.
            open(&mut m, S, &f, Sheet::Mode, &[]);
            assert_eq!(m.click(size, S, &f), None);
            open(&mut m, S, &f, Sheet::Games, &[]);
            // A game, and the wheel stops at the ends.
            m.wheel(3, size, S, &f);
            assert_eq!(m.games.marked(f.games), Some(0));
            m.wheel(-2, size, S, &f);
            assert_eq!(m.games.marked(f.games), Some(2));
            find(&mut m, Spot::Row(4), &f);
            assert_eq!(m.click(size, S, &f), Some(Action::Play(f.games.get(4).unwrap().id)));
            // Every row of a page leads where its digit does.
            for row in 0..3 {
                let (mut a, mut b) = (menu(), menu());
                open(&mut a, S, &f, Sheet::System, &[]);
                find(&mut a, Spot::Row(row), &f);
                let clicked = a.click(size, S, &f);
                assert_eq!((clicked, a.page), (open(&mut b, S, &f, Sheet::System, &[Digit(row as u8 + 1)]), b.page), "{mode} {row}");
                assert_eq!(press(&mut a, S, &f, &[Context]), None);
            }
            // The volume: at its sides, and with the wheel.
            open(&mut m, S, &f, Sheet::Sound, &[]);
            m.settings.volume = 50;
            let volume = m.settings.volume;
            find(&mut m, Spot::Side(0, true), &f);
            m.row = 3;
            assert_eq!((m.click(size, S, &f), m.settings.volume, m.row), (Some(Action::Volume), volume + 5, 0));
            assert_eq!((m.wheel(-2, size, S, &f), m.settings.volume), (Some(Action::Volume), volume - 5));
            find(&mut m, Spot::Side(0, false), &f);
            assert_eq!((m.click(size, S, &f), m.settings.volume), (Some(Action::Volume), volume - 10));
            find(&mut m, Spot::Row(1), &f);
            assert_eq!(m.click(size, S, &f), Some(Action::Sound(Some(Tone::Left))));
            assert_eq!((press(&mut m, S, &f, &[Context]), m.page), (Some(Action::Sound(None)), Page::Closed));
            assert!(m.take_return() && !m.take_return());
            // The picture goes to where the click is.
            open(&mut m, S, &f, Sheet::Position, &[]);
            find(&mut m, Spot::Key(Left), &f);
            assert_eq!((m.click(size, S, &f), m.settings.place(f.mode)), (Some(Action::Place), at(-1, 0)));
            press(&mut m, S, &f, &[Context]);
            open(&mut m, S, &f, Sheet::Images, &[]);
            m.click(size, S, &f);
            assert_eq!((m.page, m.image), (Page::Images, 1));
            // Where nothing is nothing happens, also not after the pointer has gone.
            press(&mut m, S, &f, &[Context]);
            open(&mut m, S, &f, Sheet::System, &[]);
            point(&mut m, (0, 0), &f);
            assert_eq!((m.click(size, S, &f), m.page, m.view(size, S, 0, &f).under), (None, Page::System, None));
            assert!(m.view(size, S + POINTER_US, 0, &f).pointer.is_none());
        }
    }

    fn menu() -> Menu {
        Menu::new(Settings::default())
    }

    fn press(m: &mut Menu, now: u64, f: &Facts, buttons: &[Button]) -> Option<Action> {
        let mut last = None;
        for &b in buttons {
            last = m.key(b, true, now, f);
            assert_eq!(m.key(b, false, now, f), None);
        }
        last
    }

    /// The page that was chosen in the bar, and then these keys.
    fn open(m: &mut Menu, now: u64, f: &Facts, sheet: Sheet, buttons: &[Button]) -> Option<Action> {
        let first = m.open_sheet(sheet, now, f);
        if buttons.is_empty() { first } else { press(m, now, f, buttons) }
    }

    use Button::*;

    fn at(x: i8, y: i8) -> Place {
        Place { x, y, ..Place::default() }
    }

    /// It is left with B held for a second, or at once by a key, to where one came from; and everything fits, however much there is.
    #[test]
    fn controllers_live() {
        use flyback_usb::{Buttons, Link, Pad, Seats, Stick};
        let mut seats = Seats::NONE;
        let long = "A Controller with a name as long as makers like them, and longer";
        for count in 0..=2 {
            if count > 0 {
                seats.plug(count - 1, (0xFFFF, 0xFFFF), 0);
                seats.name(count - 1, Link::Bluetooth, long);
            }
            seats.look(false, |_| Pad::default());
            seats.look(true, |_| Pad::default());
            let edge = Stick { x: i16::MIN, y: i16::MIN };
            for i in 0..2000 {
                let buttons = if i % 2 == 0 { Buttons(!0 >> 14 & !Buttons::B.0 & !Buttons::START.0 & !Buttons::GUIDE.0) } else { Buttons::NONE };
                (0..count).for_each(|player| seats.report(player, Pad { unknown: !0, ..Pad::new(buttons, edge, edge, [255; 2]) }, S + i));
            }
            for (name, mode) in Mode::PRESETS {
                let f = Facts { pads: seats.all(), ..facts(name) };
                let mut m = menu();
                open(&mut m, S, &f, Sheet::Pads, &[]);
                assert!(m.watches() && m.moves());
                let (width, height) = (mode.width(), mode.height());
                let v = m.view((width, height), S + 2000, 0, &f);
                assert!(v.has_all_in_it(), "{count} in {name}");
                // Nothing at the edge: it would be beside the page.
                let page = drawn(&m, (width, height), &f).0;
                assert!((0..height).all(|y| page[y * width] == 0 && page[y * width + width - 1] == 0) && page[..width].iter().chain(&page[(height - 1) * width..]).all(|p| *p == 0), "{count} in {name}");
            }
        }
        let f = Facts { pads: seats.all(), ..facts("480i60") };
        for (key, from_bar) in [(Back, true), (Ok, true), (Back, false)] {
            let mut m = menu();
            if from_bar { open(&mut m, S, &f, Sheet::Pads, &[]) } else { m.show_page(Sheet::Pads, S, &f) };
            m.tick(S + 3600 * S, &f);
            assert!(m.watches());
            press(&mut m, S, &f, &[key]);
            assert_eq!((m.is_open(), m.take_return()), (false, from_bar));
        }
        let mut m = menu();
        open(&mut m, S, &f, Sheet::Pads, &[]);
        seats.report(1, Pad { buttons: Buttons::B, ..Pad::default() }, 2 * S);
        let f = Facts { pads: seats.all(), ..facts("480i60") };
        m.tick(3 * S - 10_001, &f);
        assert!(m.watches());
        m.tick(3 * S, &f);
        assert!(!m.is_open() && m.is_returning());
    }

    #[test]
    fn a_size_on_trial_goes_back_by_itself() {
        let (mut m, f) = (menu(), facts("480i60"));
        open(&mut m, S, &f, Sheet::Position, &[Right, Ok]);
        let old = m.settings.place(f.mode);
        assert_eq!(press(&mut m, S, &f, &[Left]), Some(Action::Place));
        assert_eq!(press(&mut m, 5 * S, &f, &[Down]), Some(Action::Place));
        let small = m.settings.place(f.mode);
        assert!(small.wide < 0 && small.high < 0 && small.x == 1, "{small:?}");
        assert_eq!(m.tick(19 * S, &f), None);
        assert_eq!(m.tick(20 * S, &f), Some(Action::Place));
        assert_eq!((m.settings.place(f.mode), m.tick(21 * S, &f)), (old, None));
        // Every way out does the same, but for OK, which stays on the page.
        for (button, stays) in [(Back, false), (Main, false), (Home, false), (Ok, true)] {
            let mut m = menu();
            open(&mut m, S, &f, Sheet::Position, &[Right, Ok, Left, Down]);
            assert_eq!(press(&mut m, 2 * S, &f, &[button]), (!stays).then_some(Action::Place), "{button:?}");
            assert_eq!(m.settings.place(f.mode), if stays { small } else { old }, "{button:?}");
            assert_eq!(m.tick(40 * S, &f), None);
        }
        // Held keys don't repeat, and the end is one.
        m.key(Left, true, 30 * S, &f);
        assert_eq!(m.tick(31 * S, &f), None);
        let mut steps = 0;
        while press(&mut m, 32 * S, &f, &[Left]).is_some() {
            steps += 1;
        }
        assert!((3..30).contains(&steps), "{steps}");
    }

    #[test]
    fn what_is_typed_is_as_the_page_makes_it() {
        let f = facts("576i50");
        let with = |f: &dyn Fn(&mut Menu)| {
            let mut m = menu();
            m.settings.set_place(Mode::from_name("576i50").unwrap(), at(1, 0));
            f(&mut m);
            m
        };
        // A place is there at once, and nothing asks.
        let mut m = with(&|_| ());
        assert_eq!(m.set_place(f.mode, true, [2, -3, 0, 0], S), Result::Ok([2, -3, 0, 0]));
        assert_eq!((m.settings.place(f.mode), m.is_open(), m.unsaved(9 * S).is_some()), (at(2, -3), false, true));
        // A size asks: OK keeps it, everything else and the time bring back the one before; the page was there only for that.
        for (button, stays) in [(Some(Ok), true), (Some(Back), false), (Some(Main), false), (None, false)] {
            let mut m = with(&|_| ());
            let is = m.set_place(f.mode, true, [1, 0, -12, 0], S).unwrap();
            assert!(is[2] < -8 && m.is_open() && m.settings.place(f.mode).wide as i16 == is[2] && m.unsaved(9 * S).is_none());
            assert_eq!(m.set_place(f.mode, true, [1, 0, 0, 0], S), Err("a page of the menu is open on the screen".into()));
            match button {
                Some(button) => _ = press(&mut m, 2 * S, &f, &[button]),
                None => assert_eq!((m.tick(15 * S, &f), m.tick(16 * S, &f)), (None, Some(Action::Place))),
            }
            assert_eq!((m.settings.place(f.mode).wide != 0, m.is_open(), m.take_return()), (stays, false, false), "{button:?}");
        }
        // Whoever goes on with the arrows is on the page as always.
        let mut m = with(&|_| ());
        m.set_place(f.mode, true, [1, 0, -12, 0], S).unwrap();
        press(&mut m, 2 * S, &f, &[Left, Ok]);
        assert!(m.is_open() && m.settings.place(f.mode).wide < -12);
        // Another mode: its place can be set, and its own size be back, but nobody can say yes to a size there.
        let other = Mode::from_name("288p50").unwrap();
        let mut m = with(&|m| _ = m.settings.set_place(other, Place { wide: -10, ..at(0, 0) }));
        assert_eq!(m.set_place(other, false, [4, 1, -10, 0], S), Result::Ok([4, 1, -10, 0]));
        assert!(m.set_place(other, false, [4, 1, -20, 0], S).unwrap_err().contains("only be tried"));
        assert_eq!((m.set_place(other, false, [4, 1, 0, 0], S), m.is_open()), (Result::Ok([4, 1, 0, 0]), false));
        assert_eq!(m.set_place(other, false, [4, 100, 0, 0], S).unwrap_err().split(" no ").next(), Some("y goes"));
        assert!(m.set_place(Mode::Hdmi480p60, true, [0; 4], S).is_err());
        assert_eq!(m.set_shape(other, [4, 0, 0, 0, 0, 0, 0, -5], S), Result::Ok([4, 0, 0, 0, 0, 0, 0, -5]));
        assert_eq!(m.settings.shape(other), Some(Shape { left: 4, bow: -5, ..Shape::default() }));
        assert!(m.set_shape(Mode::from_name("384x240@59.63").unwrap(), [0; 8], S).is_err());
    }

    /// All four are there at once, whichever the arrows change.
    #[test]
    fn the_page_shows_place_and_size() {
        for name in ["576i50", "240p60-256"] {
            let (mut m, f) = (menu(), facts(name));
            m.settings.set_place(f.mode, Place { x: -2, y: 1, wide: 0, high: 0 });
            open(&mut m, S, &f, Sheet::Position, &[]);
            let size = (f.mode.width(), f.mode.height());
            let one = m.view(size, S, 0, &f);
            assert!(one.has_all_in_it());
            for words in ["2 left", "1 down", "+0.0% wide", "+0.0% high", "Place", "Size", "Equal steps", "size"] {
                assert!(one.words().contains(words), "{words}: {}", one.words());
            }
            press(&mut m, S, &f, &[Ok]);
            let two = m.view(size, S, 0, &f).words();
            assert!(two.contains("2 left") && two.contains("the circle round") && two.contains("place"), "{two}");
        }
    }

    /// Without a PC's picture there is nothing to straighten: a digit says what it is for.
    #[test]
    fn shape_is_only_for_the_picture_of_a_pc() {
        let f = facts("480i60");
        let mut m = menu();
        open(&mut m, S, &f, Sheet::Shape, &[]);
        assert!(!m.is_open() && !m.take_return());
        assert!(m.view((720, 480), S, 0, &f).words().contains("picture of a PC"));
        let f = Facts { sender: true, ..f };
        open(&mut m, S, &f, Sheet::Shape, &[]);
        assert!(m.is_open() && m.view((720, 480), S, 0, &f).words().contains("Black left"));
    }

    #[test]
    fn a_mode_on_trial_goes_back_by_itself() {
        let (mut m, f) = (menu(), facts("480i60"));
        let mode = Mode::from_name("240p60").unwrap();
        assert_eq!(open(&mut m, S, &f, Sheet::Mode, &[Digit(1)]), Some(Action::Try(mode)));
        let f = facts("240p60");
        assert_eq!(m.tick(15 * S, &f), None);
        assert_eq!(m.tick(16 * S, &f), Some(Action::Revert));
        assert_eq!(m.tick(17 * S, &f), None);
        assert!(m.is_open());
        // Every other way out goes back too, but for OK.
        for (button, action) in [(Back, Some(Action::Revert)), (Main, Some(Action::Revert)), (Home, Some(Action::Revert)), (Ok, None)] {
            let mut m = menu();
            open(&mut m, S, &facts("480i60"), Sheet::Mode, &[Digit(1)]);
            assert_eq!(press(&mut m, 2 * S, &f, &[button]), action, "{button:?}");
            assert_eq!(m.tick(40 * S, &f), None);
        }
        // The one that is on already needs no trial.
        assert_eq!(open(&mut menu(), S, &f, Sheet::Mode, &[Ok]), None);
    }

    #[test]
    fn position_moves_repeats_and_is_saved_after_leaving() {
        let (mut m, f) = (menu(), facts("480i60"));
        open(&mut m, S, &f, Sheet::Position, &[]);
        assert_eq!(m.key(Right, true, S, &f), Some(Action::Place));
        assert_eq!(m.tick(S + 300_000, &f), None);
        assert_eq!(m.tick(S + 400_000, &f), Some(Action::Place));
        assert_eq!(m.tick(S + 410_000, &f), None);
        assert_eq!(m.tick(S + 480_000, &f), Some(Action::Place));
        m.key(Right, false, S + 490_000, &f);
        assert_eq!(m.tick(2 * S, &f), None);
        assert_eq!(m.settings.place(f.mode), at(3, 0));
        assert_eq!(m.unsaved(20 * S), None);
        press(&mut m, 20 * S, &f, &[Back]);
        let saved = m.unsaved(20 * S).unwrap();
        assert_eq!((saved.number, saved.place(f.mode)), (1, at(3, 0)));
        assert_eq!(m.unsaved(30 * S), None);
        // As far as the signal allows, not further.
        open(&mut m, 30 * S, &f, Sheet::Position, &[]);
        for _ in 0..200 {
            press(&mut m, 30 * S, &f, &[Left]);
        }
        let Mode::Scart(s) = f.mode else { panic!() };
        let x = m.settings.place(f.mode).x;
        assert!(s.shifted(x.into(), 0).is_some() && s.shifted(i16::from(x) - 1, 0).is_none(), "{x}");
    }

    #[test]
    fn the_terminal_has_its_page() {
        let (mut m, f) = (Menu::new(Settings::default()), facts("480i60"));
        // From the usual 300 one down is what a teletype has, then none at all, and all around the fastest.
        assert_eq!(open(&mut m, S, &f, Sheet::Terminal, &[Left]), None);
        assert_eq!(m.settings.baud.map(letters_a_second), Some(11));
        press(&mut m, S, &f, &[Left, Left]);
        assert_eq!(m.settings.baud, Some(19_200));
        // One that was typed lies between two of the menu's.
        m.settings.baud = Some(5000);
        press(&mut m, S, &f, &[Left]);
        assert_eq!(m.settings.baud, Some(4800));
        assert_eq!(press(&mut m, S, &f, &[Down, Right]), Some(Action::Terminal));
        assert_eq!(press(&mut m, S, &f, &[Down, Right]), Some(Action::Terminal));
        assert_eq!(press(&mut m, S, &f, &[Down, Ok]), Some(Action::Terminal));
        assert_eq!(m.settings.manner, flyback_synth::Manner { kind: flyback_synth::Kind::Beep, volume: 30, pitch: 1500 });
        assert_eq!(m.unsaved(5 * S).map(|s| s.manner), Some(m.settings.manner));
    }

    #[test]
    fn disk_drives_are_set_beside_the_volume() {
        let (mut m, f) = (Menu::new(Settings::default()), facts("480i60"));
        open(&mut m, S, &f, Sheet::Sound, &[Up, Up, Up, Up]);
        assert_eq!(m.settings.drive_sound, 3);
        press(&mut m, S, &f, &[Right]);
        assert_eq!(m.settings.drive_sound, 0);
        press(&mut m, S, &f, &[Ok]);
        assert_eq!(m.settings.drive_sound, 1);
        press(&mut m, S, &f, &[Right]);
        assert_eq!(m.unsaved(5 * S).map(|s| s.drive_sound), Some(2));
        // Below it: Flyback itself, which says how loud that is.
        assert_eq!(press(&mut m, S, &f, &[Down, Right]), None);
        assert_eq!((m.settings.system_sound, press(&mut m, S, &f, &[Right])), (Level::Off, Some(Action::Event(Event::Done))));
        assert_eq!(m.settings.system_sound, Level::Quiet);
        // What a call sounds like.
        let before = m.settings.modem_sound;
        press(&mut m, S, &f, &[Down, Left]);
        assert_eq!((before, m.settings.modem_sound), (1, 0));
        // And where all of it goes.
        press(&mut m, S, &f, &[Down, Left]);
        assert_eq!(m.settings.sound_out, SoundOut::Hdmi);
        press(&mut m, S, &f, &[Ok, Ok]);
        assert_eq!(m.settings.sound_out, SoundOut::Jack);
    }

    #[test]
    fn volume_works_with_the_menu_closed() {
        let (mut m, f) = (menu(), facts("480i60"));
        assert_eq!(press(&mut m, S, &f, &[VolumeDown, Mute]), Some(Action::Volume));
        assert!(m.muted && !m.is_open() && !m.view((720, 480), S, 0, &f).is_empty());
        assert_eq!(press(&mut m, S, &f, &[VolumeDown]), Some(Action::Volume));
        assert!(!m.muted);
        assert_eq!(m.unsaved(2 * S), None);
        assert_eq!(m.unsaved(5 * S).map(|s| s.volume), Some(90));
        m.tick(5 * S, &f);
        assert!(m.view((720, 480), 5 * S, 0, &f).is_empty());
        press(&mut m, S, &f, &[Up, Down, Back, Digit(3), Letter(b'A'), PageUp]);
        assert!(!m.is_open());
    }

    #[test]
    fn tones_end_with_their_page() {
        let (mut m, f) = (menu(), facts("480i60"));
        assert_eq!(open(&mut m, S, &f, Sheet::Sound, &[Digit(3)]), Some(Action::Sound(Some(Tone::Right))));
        assert_eq!(press(&mut m, S, &f, &[Ok]), Some(Action::Sound(None)));
        assert_eq!(press(&mut m, S, &f, &[Ok]), Some(Action::Sound(Some(Tone::Right))));
        assert_eq!(press(&mut m, S, &f, &[Main]), Some(Action::Sound(None)));
        assert_eq!(open(&mut m, S, &f, Sheet::Sound, &[Down, Ok, Back]), Some(Action::Sound(None)));
    }

    #[test]
    fn restarts_ask_first() {
        let (mut m, f) = (menu(), facts("480i60"));
        assert_eq!(open(&mut m, S, &f, Sheet::System, &[Digit(2), Ok]), None);
        assert_eq!(press(&mut m, S, &f, &[Ok, Down, Ok]), Some(Action::Restart));
        assert_eq!(open(&mut m, S, &f, Sheet::System, &[Digit(3), Down, Ok]), Some(Action::PreviousKernel));
        open(&mut m, S, &f, Sheet::System, &[Left]);
        assert_eq!(m.settings.start, Some("240p60-384"));
        press(&mut m, S, &f, &[Right]);
        assert_eq!(m.settings.start, Some("240p60"));
    }

    #[test]
    fn switching_off_asks_first() {
        let (mut m, f) = (menu(), facts("480i60"));
        for no in [Ok, Back] {
            assert_eq!(open(&mut m, S, &f, Sheet::PowerOff, &[no]), None);
            assert!(!m.is_open());
        }
        assert_eq!(open(&mut m, S, &f, Sheet::PowerOff, &[Down, Ok]), Some(Action::PowerOff { anyway: false }));
        assert!(!m.is_open());
        // And once more if something would be lost.
        let why = "HOLIDAY isn't plugged in, and what Galaga has reached belongs there. ".repeat(9);
        for (buttons, does) in [(&[Ok][..], None), (&[Back], None), (&[Down, Ok], Some(Action::PowerOff { anyway: true }))] {
            m.ask_to_lose(&why, S);
            assert!(m.is_open());
            for mode in ["240p60", "480i60"] {
                m.view((Mode::from_name(mode).unwrap().width(), Mode::from_name(mode).unwrap().height()), S, 0, &f);
            }
            assert_eq!(press(&mut m, S, &f, buttons), does);
            assert!(!m.is_open() && !m.take_return());
        }
    }

    #[test]
    fn each_output_has_its_own() {
        for (output, start, other, rows) in [(CRT, "240p60", "720p60", OUT_ROW), (HDMI, "480p60", "576i50", OUT_ROW + 1)] {
            let f = Facts { output: Some(output), ..facts(start) };
            let mut m = menu();
            assert!(m.all_modes(&f).all(|(_, mode)| Output::of(mode) == output.output) && m.all_modes(&f).count() > 1);
            // The mode to start with goes round among them, also from one of the other output that an older card has.
            m.settings.start = Mode::from_name(other).and_then(Mode::name);
            open(&mut m, S, &f, Sheet::System, &[]);
            for _ in 0..30 {
                press(&mut m, S, &f, &[Right]);
                assert_eq!(Output::of(Mode::from_name(m.settings.start.unwrap()).unwrap()), output.output);
            }
            // Where the sound goes is only a question with HDMI.
            open(&mut m, S, &f, Sheet::Sound, &[Up]);
            assert_eq!(m.row, rows - 1);
        }
    }

    #[test]
    fn the_output_changes_with_a_restart() {
        let mut m = menu();
        // QEMU has no choice.
        open(&mut m, S, &facts("480i60"), Sheet::System, &[Digit(4)]);
        assert_eq!(m.page, Page::System);
        let f = Facts { output: Some(HDMI), clock: Some(Clock { over: true, fast: false, trial: false }), ..facts("480p60") };
        // It is automatic, so that is no change.
        assert_eq!((open(&mut m, S, &f, Sheet::System, &[Digit(4), Ok]), m.page, m.row), (None, Page::Output, 0));
        assert_eq!((press(&mut m, S, &f, &[Down, Ok, Ok]), m.page, m.row), (None, Page::Output, 1));
        assert_eq!((press(&mut m, S, &f, &[Ok, Down, Ok]), m.is_open()), (Some(Action::Output(Some(Output::Crt))), false));
        assert_eq!(open(&mut m, S, &f, Sheet::System, &[Digit(4), Digit(3), Down, Ok]), Some(Action::Output(Some(Output::Hdmi))));
        assert_eq!((open(&mut m, S, &f, Sheet::System, &[Digit(5)]), m.page), (None, Page::Clock));
        press(&mut m, S, &f, &[Back]);
        assert_eq!((m.page, m.row), (Page::System, 4));
        let f = Facts { output: Some(CRT), ..facts("480i60") };
        assert_eq!((open(&mut m, S, &f, Sheet::System, &[Digit(4)]), m.row), (None, 1));
        assert_eq!(press(&mut m, S, &f, &[Digit(1), Down, Ok]), Some(Action::Output(None)));
    }

    #[test]
    fn the_clock_is_only_changed_by_hand() {
        let (mut m, none) = (menu(), facts("480i60"));
        // Without a choice there is no such row.
        assert_eq!((open(&mut m, S, &none, Sheet::System, &[Digit(4)]), m.page), (None, Page::System));
        let with = |fast, trial| Facts { clock: Some(Clock { over: true, fast, trial }), ..facts("480i60") };
        let f = with(false, false);
        // What it is already needs no restart, and a question that nobody read isn't answered with yes.
        assert_eq!((open(&mut m, S, &f, Sheet::System, &[Digit(4), Ok]), m.page), (None, Page::Clock));
        assert_eq!((press(&mut m, S, &f, &[Down, Ok, Ok]), m.page, m.row), (None, Page::Clock, 0));
        assert_eq!((press(&mut m, S, &f, &[Down, Ok, Down, Ok]), m.is_open()), (Some(Action::Clock { fast: true }), false));
        let f = with(true, false);
        assert_eq!(open(&mut m, S, &f, Sheet::System, &[Digit(4), Up, Ok, Down, Ok]), Some(Action::Clock { fast: false }));
        // Not in the middle of a trial.
        let f = with(true, true);
        assert_eq!((open(&mut m, S, &f, Sheet::System, &[Digit(4), Up, Ok]), m.page), (None, Page::Clock));
        assert_eq!((press(&mut m, S, &f, &[Back, Back]), m.is_open()), (None, false));
    }

    #[test]
    fn messages_are_shown_whole() {
        let all = |text, most| lines(text, most).collect::<Vec<_>>();
        assert_eq!(all("missing: roms/c64/x (Ä, 5 bytes)", 12), ["missing:", "roms/c64/x", "(Ä, 5 bytes)"]);
        assert_eq!((all("abcdefgh ij", 3), all("  ", 3), all("abc de", 3)), (vec!["abc", "def", "gh", "ij"], vec![], vec!["abc", "de"]));
        // As much as there can be, in the smallest mode, fits.
        let (mut m, mut f) = (menu(), facts("240p60-256"));
        f.sender = false;
        m.tell(format_args!("{}", "wrong ROM ".repeat(30)), S);
        let v = m.view((f.mode.width(), f.mode.height()), S, 0, &f);
        let lit = |y| {
            let mut line = vec![0; f.mode.width()];
            v.draw(y, &mut line);
            line.iter().any(|&p| p != 0)
        };
        assert!(lit(f.mode.height() * 9 / 10 - 4) && !lit(f.mode.height() / 2));
    }

    #[test]
    fn back_leads_to_where_one_came_from() {
        let f = Facts { sender: true, ..facts("480i60") };
        for sheet in [Sheet::Games, Sheet::Files("player"), Sheet::Network, Sheet::Mode, Sheet::Position, Sheet::Shape, Sheet::Images, Sheet::Effects, Sheet::Sound, Sheet::Terminal, Sheet::Saver, Sheet::Usb, Sheet::Pads, Sheet::System, Sheet::Details, Sheet::Lag, Sheet::Restart, Sheet::PowerOff] {
            for (button, returns) in [(Back, true), (Main, false)] {
                let mut m = menu();
                open(&mut m, S, &f, sheet, &[]);
                assert!(m.is_open() && !m.take_return());
                press(&mut m, S, &f, &[button]);
                assert_eq!((m.is_open(), m.take_return(), m.take_return()), (false, returns, false), "{sheet:?}");
            }
        }
        // Nor after a while, nor from what has a key of its own.
        let mut m = menu();
        open(&mut m, S, &f, Sheet::System, &[Digit(2), Back]);
        assert_eq!((m.page, m.row), (Page::System, 1));
        m.tick(100 * S, &f);
        assert!(!m.is_open() && !m.take_return());
        press(&mut m, S, &f, &[Home, Back]);
        assert!(!m.is_open() && !m.take_return());
        open(&mut m, S, &f, Sheet::System, &[Home, Back]);
        assert!(!m.is_open() && !m.take_return());
    }

    fn folder(path: &str, names: &[&str], marked: &str) -> Folder {
        let mut folder = Folder::new();
        folder.read(System::Player, path.into());
        folder.fill(names.iter().map(|n| Item { name: n.trim_end_matches('/').into(), is_folder: n.ends_with('/') }).collect(), marked);
        folder
    }

    #[test]
    fn apps_and_their_files_need_only_arrows() {
        let (mut m, mut f) = (menu(), facts("480i60"));
        assert_eq!((open(&mut m, S, &f, Sheet::Files("player"), &[]), m.is_open()), (Some(Action::Files(System::Player)), true));
        // Nothing there yet.
        assert_eq!((press(&mut m, S, &f, &[Ok, Down, Digit(2)]), m.is_open()), (None, true));
        let names: Vec<String> = (0..40).map(|i| format!("Lied {i:02}.xm")).collect();
        let all: Vec<&str> = ["alt/", "Neu/", "Ärger.mod"].into_iter().chain(names.iter().map(String::as_str)).collect();
        let music = folder("/music", &all, "Neu");
        f.files = &music;
        assert_eq!((press(&mut m, S, &f, &[Ok]), m.is_open()), (Some(Action::OpenItem(1)), true));
        assert_eq!((press(&mut m, S, &f, &[Back]), m.page), (Some(Action::FolderUp), Page::Files(System::Player)));
        assert_eq!((press(&mut m, S, &f, &[Digit(0)]), press(&mut m, S, &f, &[Digit(1)])), (Some(Action::ReadFolder), Some(Action::OpenItem(0))));
        // A letter goes on from the mark, and an umlaut is one of the plain letters.
        assert_eq!((press(&mut m, S, &f, &[Letter(b'A'), Ok]), m.is_open()), (Some(Action::OpenItem(2)), false));
        open(&mut m, S, &f, Sheet::Files("player"), &[]);
        assert_eq!(press(&mut m, S, &f, &[Letter(b'l'), PageDown, PageDown, PageDown, PageDown, Ok]), Some(Action::OpenItem(42)));
        // The digit is the row on the screen, wherever the list is.
        open(&mut m, S, &f, Sheet::Files("player"), &[]);
        assert!(matches!(press(&mut m, S, &f, &[Digit(1)]), Some(Action::OpenItem(20..40))));
        // Another folder begins where it says, and the first one is under the apps.
        let top = folder("/", &["games/", "music/"], "music");
        f.files = &top;
        open(&mut m, S, &f, Sheet::Files("player"), &[]);
        assert_eq!(press(&mut m, S, &f, &[Ok]), Some(Action::OpenItem(1)));
        assert_eq!((press(&mut m, S, &f, &[Back]), m.page, m.take_return()), (None, Page::Closed, true));
    }

    fn around() -> Around {
        let opened = |id, name: &str| Opened { id, title: name.into(), name: name.into(), state: "frozen" };
        let share = |name: &str, kept| Share { name: name.into(), kept };
        let device = |name: &str| Device { name: name.into(), here: true, battery: None };
        Around { open: vec![opened(7, "Gal"), opened(9, "Kim's Game; rm x")], devices: vec![device("Pad"), device("Kübel & Söhne")], shares: vec![share("music", true), share("a b", false)], home: "STICK".into(), lets_in: true, ..Around::default() }
    }

    fn runs(line: &str) -> Option<Action> {
        super::line(format_args!("{line}"))
    }

    #[test]
    fn what_only_the_shell_could_do_before() {
        let around = around();
        let usb = [Usb { number: 1, name: "STICK".into(), about: "8G FAT32".into(), ejects: true }, Usb { number: 2, name: "MY DISK".into(), about: "8G FAT32".into(), ejects: true }, Usb { number: 3, name: "Maker".into(), about: "8G".into(), ejects: false }];
        let f = Facts { around: &around, usb: &usb, ..facts("576i50") };
        let mut m = menu();
        for (sheet, keys, line) in [
            (Sheet::Open, &[Ok, Ok][..], "go Gal"), (Sheet::Open, &[Down, Ok, Down, Ok], "stop 'Kim'\\''s Game; rm x'"), (Sheet::Open, &[Ok, Up, Ok], "kill Gal"),
            (Sheet::Network, &[Digit(2)], "ssh pair"), (Sheet::Network, &[Digit(8), Ok], "mount -k 'a b'"), (Sheet::Network, &[Digit(7), Down, Ok], "umount music"),
            (Sheet::Bluetooth, &[Digit(2)], "bluetooth pair"), (Sheet::Bluetooth, &[Digit(4), Down, Ok], "bluetooth remove 2"),
            (Sheet::Usb, &[Ok, Digit(4)], "home set card"), (Sheet::Usb, &[Digit(2), Digit(4)], "home set '/usb/MY DISK'"), (Sheet::Usb, &[Ok, Digit(5)], "bootdisk /usb/STICK"),
        ] {
            assert_eq!((open(&mut m, S, &f, sheet, keys), m.is_open()), (runs(line), false), "{line}");
        }
        // What has no files has no name for the shell either.
        assert_eq!((open(&mut m, S, &f, Sheet::Usb, &[Digit(3), Digit(4)]), m.is_open()), (None, true));
        assert_eq!(open(&mut m, S, &f, Sheet::Network, &[Ok]), Some(Action::LetIn(false)));
        assert_eq!((open(&mut m, S, &f, Sheet::Network, &[Digit(3)]), m.page), (None, Page::Passes));
        // It is kept already, and one never is on a long way to an accident.
        assert_eq!((open(&mut m, S, &f, Sheet::Network, &[Digit(7), Ok]), m.is_open()), (None, true));
        for (sheet, keys, back) in [(Sheet::Open, &[Ok, Back][..], Page::Open), (Sheet::Bluetooth, &[Digit(3), Ok], Page::Bluetooth), (Sheet::Network, &[Digit(7), Back], Page::Network), (Sheet::Network, &[Digit(4), Back], Page::Network), (Sheet::Network, &[Digit(4), Down, Left], Page::Address)] {
            assert_eq!((open(&mut m, S, &f, sheet, keys), m.page), (None, back));
        }
        // Who finds the words for Stan; as long as nobody does each row leads to that.
        let stan = |place: &str, is_on| Around { stan: Helper { is_on, place: place.into(), ..Helper::default() }, ..Around::default() };
        for (around, lines) in [(stan("", true), ["ask setup"; 5]), (stan("nas:8000", true), ["ask", "ask off", "ask setup address", "ask setup model", "ask setup key"]), (stan("nas:8000", false), ["ask", "ask on", "ask setup address", "ask setup model", "ask setup key"])] {
            let f = Facts { around: &around, ..facts("576i50") };
            for (n, line) in (1..).zip(lines) {
                assert_eq!((open(&mut m, S, &f, Sheet::Stan, &[Digit(n)]), m.is_open()), (runs(line), false), "{line}");
            }
        }
        // The address: what there is to do with it follows from how it stands.
        for (is_fixed, left, lines) in [(false, None, &["ip set", "ip set", "ip set", "ip set", "ip renew"][..]), (true, None, &["ip dhcp", "ip set", "ip set", "ip set"]), (true, Some(9), &["ip dhcp", "ip set", "ip set", "ip set", "ip keep", "ip back"])] {
            let near = Around { place: Near { is_fixed, left, ..Near::default() }, ..Around::default() };
            let f = Facts { around: &near, ..facts("576i50") };
            for (n, line) in (1..).zip(lines) {
                assert_eq!((open(&mut m, S, &f, Sheet::Network, &[Digit(4), Digit(n)]), m.is_open()), (runs(line), false), "{line}");
            }
            assert_eq!((open(&mut m, S, &f, Sheet::Network, &[Digit(4), Digit(lines.len() as u8 + 1)]), m.is_open()), (None, true));
        }
        // They have gone meanwhile.
        for (sheet, keys) in [(Sheet::Open, &[Ok][..]), (Sheet::Bluetooth, &[Digit(4), Down]), (Sheet::Network, &[Digit(8)])] {
            open(&mut m, S, &f, sheet, keys);
            assert_eq!((press(&mut m, S, &facts("576i50"), &[Ok]), m.is_open()), (None, true), "{sheet:?}");
        }
        // Half of a name would be another one.
        let long = Around { open: vec![Opened { id: 1, title: "x".into(), name: "x".repeat(300), state: "" }], ..Around::default() };
        let f = Facts { around: &long, ..facts("576i50") };
        assert_eq!((open(&mut m, S, &f, Sheet::Open, &[Ok, Ok]), m.is_open()), (None, true));
        // Letters go to the shell while the page stays.
        open(&mut m, S, &f, Sheet::Letters, &[]);
        assert_eq!((press(&mut m, S, &f, &[Ok]), m.is_open()), (Some(Action::Type('g')), true));
        press(&mut m, S, &f, &[Back]);
        assert!(!m.is_open() && !m.take_return());
    }

    #[test]
    fn the_system_page_has_the_settings_that_were_missing() {
        let (mut m, f) = (menu(), facts("576i50"));
        let own = own_rows(&f) as u8;
        assert_eq!(open(&mut m, S, &f, Sheet::System, &[Digit(own + 1)]), None);
        assert_eq!(m.settings.keyboard, flyback_home::Layout::Us);
        press(&mut m, S, &f, &[Left]);
        assert_eq!(m.settings.keyboard, flyback_home::Layout::German);
        // Round to the last one.
        press(&mut m, S, &f, &[Left]);
        assert_eq!(m.settings.keyboard, flyback_home::Layout::Spanish);
        press(&mut m, S, &f, &[Right]);
        let before = m.settings.zone;
        press(&mut m, S, &f, &[Down, Right]);
        assert!(m.settings.zone != before);
        press(&mut m, S, &f, &[Left]);
        assert_eq!(m.settings.zone, before);
        m.settings.zone = Zone::Fixed(330);
        assert!(m.view((720, 576), S, 0, &f).words().contains("UTC+5:30"));
        assert_eq!(press(&mut m, S, &f, &[Down, Ok]), runs("grow"));
    }

    /// Each setting has a row where the list of them says, and that changes it. Those with a line in a menu: tests/bar.rs of the shell.
    #[test]
    fn every_setting_is_on_its_page() {
        for knob in &KNOBS {
            let KnobPlace::Page(sheet) = knob.place else { continue };
            let f = facts(if knob.hdmi { "720p50" } else { "576i50" });
            let mut m = menu();
            m.settings.effect = if knob.control.is_some() { Effect::Tube } else { Effect::Off };
            open(&mut m, S, &f, sheet, &[]);
            assert!(m.view((f.mode.width(), f.mode.height()), S, 0, &f).words().contains(knob.title), "{}", knob.name);
            let before = (knob.get)(&m.settings);
            let changes = (0..12).any(|_| {
                press(&mut m, S, &f, &[Left]);
                let has = (knob.get)(&m.settings) != before;
                press(&mut m, S, &f, &[Down]);
                has
            });
            assert!(changes, "{}", knob.name);
        }
    }

    #[test]
    fn the_screen_saver_has_its_page() {
        let (mut m, f) = (menu(), facts("576i50"));
        assert_eq!(open(&mut m, S, &f, Sheet::Saver, &[Right, Down, Right, Right]), None);
        assert_eq!((m.settings.saver, m.settings.saver_after), (Saver::Black, 20));
        assert_eq!((press(&mut m, S, &f, &[Down, Right]), press(&mut m, S, &f, &[Ok]), m.is_open()), (None, Some(Action::Saver(Saver::Black)), false));
        assert_eq!(open(&mut m, 2 * S, &f, Sheet::Saver, &[Left, Left]), None);
        // There is nothing to be seen of none.
        assert_eq!((m.settings.saver, press(&mut m, 2 * S, &f, &[Up, Ok]), m.is_open()), (Saver::Off, None, true));
        let saved = m.unsaved_now().unwrap();
        assert_eq!(Settings::read(&saved.write()).map(|s| (s.saver, s.saver_after)), Some((Saver::Off, 20)));
    }

    /// Every page and the column itself in all modes, whatever is in them: nothing is left out, and no text goes beyond the screen.
    #[test]
    fn everything_fits_in_every_mode() {
        let around = around();
        let game = flyback_home::bar::Hanging { title: 5, entries: (0..19).map(|i| flyback_home::bar::Entry { name: format!("Entry {i} with a long name"), ..Default::default() }).collect(), mark: Some(0) };
        for (name, _) in Mode::PRESETS {
            let size = (Mode::from_name(name).unwrap().width(), Mode::from_name(name).unwrap().height());
            for (sheet, word, ..) in Sheet::ALL {
                let mut m = menu();
                let f = Facts { around: &around, ..facts(name) };
                open(&mut m, S, &f, sheet, &[]);
                let v = m.view(size, S, 0, &f);
                assert!(v.has_all_in_it() && v.is_within(), "{name} {word}");
            }
            for mark in 0..19 {
                let bar = Bar { titles: ["Flyback", "File", "Edit", "View", "Apps", "Kübel, a game with a long name"].map(String::from).into(), program: true, clock: "Thu 18:52".into(), open: Some(flyback_home::bar::Hanging { mark: Some(mark), ..game.clone() }), called: true, column: true, on_edge: false };
                let f = Facts { bar: Some(&bar), ..facts(name) };
                let v = menu().view(size, S, 0, &f);
                assert!(v.has_all_in_it() && v.is_within() && v.words().contains(&format!("Entry {mark} ")), "{name} {mark}");
                // Each that is seen can be clicked, and so can the menus.
                let mut seen = std::collections::BTreeSet::new();
                for y in (0..size.1 as i32).step_by(4) {
                    for x in [size.0 as i32 / 12, size.0 as i32 / 3] {
                        if let Some(spot) = crate::hit(size, &bar, (x, y)) {
                            seen.insert(format!("{spot:?}"));
                        }
                    }
                }
                assert!(seen.contains(&format!("Entry({mark})")) && (0..6).all(|i| seen.contains(&format!("Title({i})"))), "{name} {mark} {seen:?}");
                assert_eq!(crate::hit(size, &bar, (size.0 as i32 - 1, 5)), None);
            }
        }
    }

    #[test]
    fn a_long_name_stays_in_its_box() {
        assert_eq!(cut("amiga/calls", 11), ("amiga/calls", ""));
        assert_eq!(cut("amiga/a terminal", 9), ("amiga/a", ".."));
        assert_eq!(cut("c64/äöüäöü", 8), ("c64/äö", ".."));
        assert_eq!(cut("abc", 0), ("", ".."));
    }

    #[test]
    fn an_app_asks() {
        use flyback_home::{Author, Caller, May, Wants};
        let (mut m, mut f) = (menu(), facts("240p60"));
        let wants = |app: &str, uses: &[Use], is_other| Wants { app: app.into(), uses: uses.into(), is_other };
        let mut asks = Passes::new();
        asks.apps = vec![wants("viewer", &[Use::Internet], false), wants("notes", &Use::ALL, true)];
        asks.enter(&Caller { app: "notes".into(), title: "Notes".into(), by: Some(Author { name: "A".into(), sum: [1; 32] }) });
        asks.say("notes", Use::Internet, Some(true)).unwrap();
        assert_eq!(asks.ask(Use::Files, true, 0, 0), May::Waits);
        for (keys, answer) in [(&[Ok][..], None), (&[Down, Ok], Some(true)), (&[Digit(3)], Some(false)), (&[Back], None), (&[Main], None), (&[Home], None)] {
            f.passes = &asks;
            assert_eq!((m.tick(S, &f), m.page), (None, Page::May));
            assert_eq!(press(&mut m, S, &f, keys), Some(Action::Answer(answer)));
            // Not once more, until the kernel has heard the answer.
            assert_eq!((m.tick(S, &f), m.page), (None, Page::Closed));
            f.passes = facts("240p60").passes;
            m.tick(S, &f);
        }
        f.passes = &asks;
        m.tick(S, &f);
        assert_eq!((m.tick(S + IDLE_US, &f), m.page), (Some(Action::Answer(None)), Page::Closed));
        // The app has gone in the meantime.
        f.passes = facts("240p60").passes;
        m.tick(S, &f);
        f.passes = &asks;
        m.tick(S, &f);
        f.passes = facts("240p60").passes;
        assert_eq!((m.tick(S, &f), m.page), (None, Page::Closed));

        // Every question fits, whatever others call themselves.
        for (what, by, is_new) in [(Use::Internet, false, false), (Use::Files, false, false), (Use::Internet, true, false), (Use::Files, true, true)] {
            let long = "A name that goes on and on";
            let who = Caller { app: "weather".into(), title: long.into(), by: by.then(|| Author { name: long.into(), sum: [2; 32] }) };
            let mut asks = asks.clone();
            asks.asks = Some(Question { who, what, is_new });
            for (name, _) in Mode::PRESETS {
                let (mut m, f) = (menu(), Facts { passes: &asks, ..facts(name) });
                m.tick(S, &f);
                let v = m.view((f.mode.width(), f.mode.height()), S, 0, &f);
                assert!(m.page == Page::May && v.has_all_in_it() && v.is_within() && v.words().contains(if what == Use::Files { "files" } else { "online" }), "{name} {}", v.words());
            }
        }

        let mut told = asks.clone();
        told.asks = None;
        f.passes = &told;
        assert_eq!((open(&mut m, S, &f, Sheet::Passes, &[]), m.page), (None, Page::Passes));
        assert_eq!(press(&mut m, S, &f, &[Ok]), Some(Action::Pass { row: 0, may: Some(true) }));
        assert_eq!(press(&mut m, S, &f, &[Down, Ok]), Some(Action::Pass { row: 1, may: Some(false) }));
        assert_eq!(press(&mut m, S, &f, &[Right]), Some(Action::Pass { row: 1, may: Some(false) }));
        assert_eq!(press(&mut m, S, &f, &[Digit(3)]), Some(Action::Pass { row: 2, may: Some(true) }));
        assert_eq!((press(&mut m, S, &f, &[Back]), m.take_return()), (None, true));
    }

    #[test]
    fn what_an_app_has() {
        let (states, mut f) = (States::default(), facts("480i60"));
        f.game = Some(Running { system: System::Ringlet, frozen: false, disk: true, drives: None, options: &[], for_all: [None; 2], layout: None, states: &states, now: 0 });
        // Its table of the best isn't a disk that somebody puts in.
        let mut m = menu();
        assert_eq!((open(&mut m, S, &f, Sheet::Reset, &[Digit(3)]), press(&mut m, S, &f, &[Digit(2)])), (None, Some(Action::ResetGame { new_disk: false })));
        open(&mut m, S, &f, Sheet::Reset, &[]);
        assert_eq!((m.tick(S, &f), m.page), (None, Page::Reset));
        // Ended from a PC.
        f.game = None;
        assert_eq!((m.tick(S, &f), m.page), (None, Page::Closed));
    }

    /// Whoever holds OK or an arrow while a question comes doesn't answer it, and doesn't change what OK would say.
    #[test]
    fn what_is_held_answers_nothing() {
        let (states, mut f) = (States::default(), facts("480i60"));
        f.game = Some(Running { system: System::Ringlet, frozen: false, disk: true, drives: None, options: &[], for_all: [None; 2], layout: None, states: &states, now: 0 });
        for button in [Down, Ok, Digit(2)] {
            let mut m = menu();
            open(&mut m, S, &f, Sheet::System, &[]);
            assert_eq!(m.key(button, true, S, &f), None);
            m.open_sheet(Sheet::Reset, S, &f);
            assert!((0..300).all(|i| m.tick(S + i * 10_000, &f).is_none()), "{button:?}");
            assert_eq!((m.page, m.row), (Page::Reset, 0), "{button:?}");
            m.key(button, false, 5 * S, &f);
            assert_eq!(press(&mut m, 5 * S, &f, &[Down, Ok]), Some(Action::ResetGame { new_disk: false }));
        }
    }

    #[test]
    fn lag_counts_to_the_nearest_beat() {
        let (mut m, f) = (menu(), facts("480i60"));
        open(&mut m, S, &f, Sheet::Lag, &[]);
        assert_eq!(m.tick(S + BEAT_US, &f), Some(Action::Sound(Some(Tone::Beep))));
        assert_eq!(m.tick(S + BEAT_US + 1000, &f), None);
        press(&mut m, S + BEAT_US + 30_000, &f, &[Ok]);
        press(&mut m, S + 2 * BEAT_US - 10_000, &f, &[Ok]);
        assert_eq!((m.lag.last, m.lag.sum, m.lag.count), (-10, 20, 2));
    }

    #[test]
    fn lists_close_by_themselves_and_pages_to_look_at_stay() {
        for (sheet, stays) in [(Sheet::Games, false), (Sheet::Mode, false), (Sheet::Shape, true), (Sheet::Images, true), (Sheet::Details, true), (Sheet::System, false), (Sheet::Effects, true)] {
            let (mut m, f) = (menu(), Facts { sender: true, ..facts("480i60") });
            open(&mut m, S, &f, sheet, &[]);
            m.tick(100 * S, &f);
            assert_eq!(m.is_open(), stays, "{sheet:?}");
        }
    }

    #[test]
    fn scenes_are_called_with_the_menu_closed() {
        let (mut m, mut f) = (menu(), facts("480i60"));
        // Nobody there, not set, locked: only a note.
        press(&mut m, S, &f, &[Digit(3)]);
        f.sender = true;
        press(&mut m, S, &f, &[Digit(4), Digit(0)]);
        f.locked = true;
        press(&mut m, S, &f, &[Digit(3)]);
        assert_eq!(m.remote(S, f.mode), Remote::default());
        f.locked = false;
        press(&mut m, S, &f, &[Digit(3)]);
        let once = m.remote(S, f.mode);
        assert_eq!((once.scene, once.calls, m.is_open()), (3, 1, false));
        assert!(!m.view((720, 480), S, 0, &f).is_empty());
        // A held key is one call, and in the menu it is none.
        m.key(Digit(3), true, 2 * S, &f);
        m.tick(4 * S, &f);
        open(&mut m, 5 * S, &f, Sheet::Shape, &[Digit(3)]);
        assert_eq!(m.remote(5 * S, f.mode).calls, 2);
    }

    #[test]
    fn the_sender_hears_of_the_shape_when_its_picture_shows_it() {
        let (mut m, f) = (menu(), Facts { sender: true, ..facts("480i60") });
        assert_eq!(m.remote(S, f.mode).shape, None);
        m.adopt(f.mode, Shape { left: 58, ..Shape::default() }, S);
        m.adopt(f.mode, Shape { left: 9, ..Shape::default() }, S);
        let shape = |m: &mut Menu, now| m.remote(now, f.mode).shape.unwrap();
        assert_eq!(shape(&mut m, S).left, 58);
        open(&mut m, S, &f, Sheet::Shape, &[Right, Right]);
        assert_eq!((shape(&mut m, 9 * S).left, m.settings.shape(f.mode).unwrap().left), (58, 60));
        // Over the picture: the bends at once, the sides when they rest.
        press(&mut m, 9 * S, &f, &[Digit(5)]);
        assert_eq!(shape(&mut m, 9 * S).left, 60);
        press(&mut m, 10 * S, &f, &[Left]);
        assert_eq!((shape(&mut m, 10 * S).left, shape(&mut m, 11 * S).left), (60, 59));
        press(&mut m, 12 * S, &f, &[Up, Left]);
        assert_eq!(shape(&mut m, 12 * S).bow, -1);
        assert_eq!(m.unsaved(30 * S), None);
        // Nothing is a choice too: it isn't taken over again.
        press(&mut m, 30 * S, &f, &[Digit(0), Down, Digit(0), Back]);
        m.adopt(f.mode, Shape { left: 58, ..Shape::default() }, 30 * S);
        assert_eq!((shape(&mut m, 30 * S), m.unsaved(34 * S).unwrap().shape(f.mode)), (Shape::default(), Some(Shape::default())));
    }

    #[test]
    fn effects_are_chosen_over_hdmi_and_saved_after_leaving() {
        let (mut m, f) = (menu(), facts("720p50"));
        open(&mut m, S, &f, Sheet::Effects, &[Right, Down, Left]);
        let tube = m.settings.look();
        assert_eq!((tube.effect, tube.controls[0]), (Effect::Tube, Effect::Tube.standard().controls[0] - CONTROL_STEP));
        assert_eq!(m.view((1280, 720), S, 0, &f).look, Some(tube));
        // Each effect keeps its own controls.
        press(&mut m, S, &f, &[Up, Right, Left]);
        assert_eq!((m.settings.look(), m.unsaved(20 * S)), (tube, None));
        // From the last row of many to an effect with fewer.
        press(&mut m, S, &f, &[Up]);
        m.settings.effect = Effect::Off;
        press(&mut m, S, &f, &[Left]);
        assert_eq!(m.settings.effect, Effect::Soft);
        press(&mut m, S, &f, &[Right, Right, Digit(0), Back]);
        assert_eq!((m.settings.look(), m.unsaved(20 * S).unwrap().effect), (Effect::Tube.standard(), Effect::Tube));
        // Nothing to choose on a TV set.
        let f = facts("480i60");
        press(&mut m, 30 * S, &f, &[Digit(9), Right, Digit(0)]);
        assert_eq!((m.settings.effect, m.view((720, 480), S, 0, &f).look), (Effect::Tube, None));
    }

    #[test]
    fn games_are_chosen_from_the_main_page_and_without_it() {
        let (mut m, mut f) = (menu(), facts("480i60"));
        let play = |place: usize| Some(Action::Play(f.games.get(place).unwrap().id));
        assert_eq!(open(&mut m, S, &f, Sheet::Games, &[Ok]), play(0));
        assert_eq!((f.games.get(0).unwrap().title, f.games.get(0).unwrap().disks), ("Boxes", 2));
        assert!(!m.is_open());
        assert_eq!(press(&mut m, S, &f, &[Ok, Down, Letter(b'G'), Ok]), play(2));
        // The list remembers where one was.
        assert_eq!(open(&mut m, S, &f, Sheet::Games, &[Ok]), play(2));
        assert_eq!(press(&mut m, S, &f, &[Ok, Up, Ok]), play(1));
        press(&mut m, S, &f, &[Ok, Back]);
        assert!(!m.is_open());
        assert_eq!(press(&mut m, S, &f, &[Ok, Digit(0)]), Some(Action::ReadGames));
        // Held keys stop at the end of the list.
        m.key(Up, true, 2 * S, &f);
        (3..9).for_each(|t| _ = m.tick(t * S, &f));
        assert_eq!(press(&mut m, 9 * S, &f, &[Ok]), play(0));
        // The first time nothing is there yet.
        static NEW: Library = Library::new();
        f.games = &NEW;
        for direct in [true, false] {
            let mut m = menu();
            assert_eq!(if direct { press(&mut m, S, &f, &[Ok]) } else { open(&mut m, S, &f, Sheet::Games, &[]) }, Some(Action::ReadGames));
            assert_eq!(press(&mut m, S, &f, &[Ok, Down, Left, Letter(b'A'), Ok]), None);
        }
    }

    static CHIPS: Choice = Choice { name: "chips", values: &["ocs", "ecs"], standard: 0 };
    static MEMORY: Choice = Choice { name: "chip-memory", values: &["256k", "512k", "1m"], standard: 1 };
    static SET: [(&Choice, usize); 2] = [(&CHIPS, 0), (&MEMORY, 1)];

    fn one_drive(inside: usize, disks: usize) -> Drives {
        Drives { disks, count: 1, inside: [Some(inside), None, None, None] }
    }

    #[test]
    fn drives_and_settings_of_a_game() {
        let mut f = facts("480i60");
        let states = States::default();
        let drives = Drives { disks: 3, count: 2, inside: [Some(0), Some(1), None, None] };
        f.game = Some(Running { system: System::C64, frozen: false, disk: true, drives: Some(drives), options: &SET, for_all: [None; 2], layout: None, states: &states, now: 0 });
        let put = |drive, disk| Some(Action::InsertDisk { drive, disk });
        let set = |option, value| Some(Action::SetOption { option, value });
        for (sheet, keys, action, open_still) in [
            (Sheet::Disks, &[Ok][..], put(0, Some(1)), false), (Sheet::Disks, &[Right, Digit(1)], put(1, Some(0)), false), (Sheet::Disks, &[Right, Digit(4)], put(1, None), false),
            (Sheet::Disks, &[Left, Left, Digit(4)], put(0, None), false), (Sheet::Options, &[Ok], set(0, 1), true), (Sheet::Options, &[Down, Right], set(1, 2), true), (Sheet::Options, &[Down, Left], set(1, 0), true),
            (Sheet::Options, &[Up, Ok, Digit(2)], Some(Action::ResetGame { new_disk: false }), false),
        ] {
            let mut m = menu();
            assert_eq!((open(&mut m, S, &f, sheet, keys), m.is_open()), (action, open_still), "{sheet:?} {keys:?}");
        }
        // Pictures ahead in all games have a line of their own, before the one that makes the others count.
        f.game = f.game.map(|g| Running { for_all: [Some(0), None], ..g });
        for (keys, action) in [(&[Down, Down, Ok][..], Some(Action::SetForAll { which: 0, value: 1 })), (&[Down, Down, Left], Some(Action::SetForAll { which: 0, value: 2 })), (&[Up, Ok, Digit(2)], Some(Action::ResetGame { new_disk: false }))] {
            assert_eq!(open(&mut menu(), S, &f, Sheet::Options, keys), action, "{keys:?}");
        }
        // The one after it is the next that the system has.
        f.game = f.game.map(|g| Running { for_all: [None, Some(0)], ..g });
        assert_eq!(open(&mut menu(), S, &f, Sheet::Options, &[Down, Down, Ok]), Some(Action::SetForAll { which: 1, value: 1 }));
        f.game = f.game.map(|g| Running { for_all: [Some(0), Some(1)], ..g });
        assert_eq!(open(&mut menu(), S, &f, Sheet::Options, &[Down, Down, Down, Ok]), Some(Action::SetForAll { which: 1, value: 0 }));
        // Several disks in one drive: mostly it is the next one.
        for (inside, keys, disk) in [(0, &[Ok][..], 1), (11, &[Ok], 0), (2, &[Digit(1)], 0), (3, &[Up, Up, Ok], 2)] {
            f.game = f.game.map(|g| Running { drives: Some(one_drive(inside, 12)), ..g });
            assert_eq!(open(&mut menu(), S, &f, Sheet::Disks, keys), put(0, Some(disk)), "{keys:?}");
        }
        // They are gone while the page is open.
        let mut m = menu();
        open(&mut m, S, &f, Sheet::Disks, &[]);
        f.game = f.game.map(|g| Running { drives: None, ..g });
        assert_eq!((press(&mut m, S, &f, &[Ok]), m.page), (None, Page::Closed));
    }

    /// Every choice leads from one machine to the next one, and the options below it still are what they were.
    #[test]
    fn whole_machines() {
        let (f, states) = (facts("480i60"), States::default());
        let system = System::Amiga;
        let mut now: Vec<(&'static Choice, usize)> = system.options().iter().zip(system.standard()).collect();
        fn game<'a>(options: &'a [(&'static Choice, usize)], states: &'a States) -> Option<Running<'a>> {
            Some(Running { system: System::Amiga, frozen: false, disk: true, drives: None, options, for_all: [Some(1), Some(0)], layout: None, states, now: 0 })
        }
        for (key, machine) in [(Ok, 1), (Right, 2), (Ok, 0), (Left, 2)] {
            let set = now.clone();
            let f = Facts { game: game(&set, &states), ..f };
            assert_eq!(open(&mut menu(), S, &f, Sheet::Options, &[key]), Some(Action::SetMachine(machine)));
            system.machines()[machine as usize].places(system.options().iter()).for_each(|(i, value)| now[i].1 = value);
        }
        // The last one was that of the late games, and with other memory it is none of them.
        assert_eq!(game(&now, &states).unwrap().machine(), Some(2));
        now[2].1 = 0;
        let f = Facts { game: game(&now, &states), ..f };
        assert_eq!((f.game.unwrap().machine(), open(&mut menu(), S, &f, Sheet::Options, &[Ok])), (None, Some(Action::SetMachine(0))));
        assert_eq!(open(&mut menu(), S, &f, Sheet::Options, &[Down, Ok]), Some(Action::SetOption { option: 0, value: 0 }));
        assert_eq!(open(&mut menu(), S, &f, Sheet::Options, &[Up, Ok, Digit(2)]), Some(Action::ResetGame { new_disk: false }));
    }

    #[test]
    fn states_of_a_game() {
        let (mut m, mut f) = (menu(), facts("480i60"));
        let mut states = States::default();
        states[2] = Some(crate::Saved { number: 3, time: 5, picture: None });
        f.game = Some(Running { system: System::C64, frozen: false, disk: true, drives: None, options: &[], for_all: [None; 2], layout: None, states: &states, now: 0 });
        // The keys belong to the game.
        assert_eq!(press(&mut m, S, &f, &[Ok, Down, Digit(3), Back]), None);
        assert!(!m.is_open());
        for (sheet, keys, action, open_still) in [
            (Sheet::Reset, &[Ok][..], None, false), (Sheet::Reset, &[Digit(2)], Some(Action::ResetGame { new_disk: false }), false), (Sheet::Reset, &[Digit(3)], Some(Action::ResetGame { new_disk: true }), false),
            // Saving begins at the first empty place, loading at the newest state.
            (Sheet::SaveState, &[Ok], Some(Action::SaveState(1)), false), (Sheet::SaveState, &[Digit(2)], Some(Action::SaveState(2)), false), (Sheet::SaveState, &[Up, Ok], Some(Action::SaveState(8)), false),
            (Sheet::LoadState, &[Ok], Some(Action::LoadState(2)), false), (Sheet::LoadState, &[Digit(2)], Some(Action::LoadState(2)), false), (Sheet::LoadState, &[Digit(9)], None, true), (Sheet::LoadState, &[Back], None, false),
        ] {
            let mut m = menu();
            assert_eq!((open(&mut m, S, &f, sheet, keys), m.is_open()), (action, open_still), "{sheet:?} {keys:?}");
        }
        // A sender is mentioned once, but not if the game isn't seen.
        assert!(m.note.is_none());
        f.sender = true;
        f.game = f.game.map(|g| Running { frozen: true, ..g });
        m.tick(S, &f);
        assert!(m.note.is_none());
        f.game = f.game.map(|g| Running { frozen: false, ..g });
        m.tick(S, &f);
        assert!(m.note.is_some());
        m.tick(9 * S, &f);
        assert!(m.note.is_none());
        // Ended while its page is open.
        open(&mut m, 9 * S, &f, Sheet::SaveState, &[]);
        f.game = None;
        assert_eq!((press(&mut m, 9 * S, &f, &[Ok]), m.is_open()), (None, false));
    }

    #[test]
    fn modes_of_games_are_in_the_list_and_have_a_geometry() {
        let (mut m, mut f) = (menu(), facts("288p50"));
        let (name, made) = m.settings.made().next().unwrap();
        let at_row = m.all_modes(&f).position(|(n, _)| n == name).unwrap();
        // Without a game, from the list.
        assert_eq!(open(&mut m, S, &f, Sheet::Mode, &[Digit(1), Back, Up]), None);
        while m.row != at_row {
            press(&mut m, S, &f, &[Up]);
        }
        assert_eq!(press(&mut m, S, &f, &[Ok]), Some(Action::Try(made)));
        f.mode = made;
        press(&mut m, S, &f, &[Ok, Back]);
        open(&mut m, S, &f, Sheet::Position, &[]);
        assert_eq!(press(&mut m, S, &f, &[Right]), Some(Action::Place));
        assert_eq!((m.settings.place(made), m.settings.place(Mode::from_name("288p50").unwrap())), (at(1, 0), at(0, 0)));
        // Not over HDMI.
        f.output = Some(HDMI);
        assert!(m.all_modes(&f).all(|(_, mode)| !mode.is_scart()));
    }

    #[test]
    fn buttons_of_the_controller() {
        let (mut m, states) = (menu(), States::default());
        let of = |system, layout| Facts { game: Some(Running { system, frozen: false, disk: false, drives: None, options: &[], for_all: [None; 2], layout, states: &states, now: 0 }), ..facts("576i50") };
        let mut l = Layout::default();
        let f = of(System::C64, Some(l));
        let place = |name: &str| BUTTONS.iter().position(|b| b.0 == name).unwrap();
        let (a, x, start) = (place("a"), place("x"), place("start"));
        let bind = |all, button, does, auto| Some(Action::Bind { all, button, bind: Bind { does, auto } });
        // A is marked at first, and its page begins with what it does.
        assert_eq!(open(&mut m, S, &f, Sheet::Buttons, &[Ok]), None);
        assert_eq!((m.page, m.row), (Page::Button { all: false, button: a }, 5));
        // Up is the first one of its column, and the line above it autofire.
        assert_eq!(press(&mut m, S, &f, &[Up, Up, Up, Up, Ok]), bind(false, a, Does::Pad(1), 0));
        assert_eq!((m.page, m.row), (Page::Buttons { all: false }, a));
        // The others are chosen by pressing them, also from the page of another one; what moves the mark doesn't.
        m.pressed(0x3F, S, &f);
        assert_eq!(m.page, Page::Buttons { all: false });
        m.pressed(1 << x, S, &f);
        assert_eq!(m.page, Page::Button { all: false, button: x });
        m.pressed(1 << start, S, &f);
        assert_eq!(m.page, Page::Button { all: false, button: start });
        // Any key of the keyboard: only there, and Back is out of it.
        assert!(m.take_key(0x0A, S, &f).is_none() && !m.wants_key());
        m.row = pads::row_of(System::C64, Does::Key(0x0A));
        assert_eq!(press(&mut m, S, &f, &[Ok]), None);
        assert!(m.wants_key());
        press(&mut m, S, &f, &[Back]);
        assert_eq!(m.page, Page::Button { all: false, button: start });
        m.row = pads::row_of(System::C64, Does::Key(0x0A));
        press(&mut m, S, &f, &[Ok]);
        assert_eq!(m.take_key(0x0A, S, &f), bind(false, start, Does::Key(0x0A), 0));
        // For all games, with autofire, which stays when it does something else.
        press(&mut m, S, &f, &[Back]);
        l.all.0[a] = Some(Bind { does: Does::Pad(16), auto: 3 });
        let f = of(System::C64, Some(l));
        assert_eq!(open(&mut m, S, &f, Sheet::Buttons, &[Down, Down, Down, Down, Right, Up, Up, Up, Up, Ok]), None);
        assert_eq!(m.page, Page::Button { all: true, button: a });
        m.row = 0;
        assert_eq!(press(&mut m, S, &f, &[Right]), bind(true, a, Does::Pad(16), 5));
        assert_eq!(press(&mut m, S, &f, &[Left]), bind(true, a, Does::Pad(16), 2));
        assert_eq!(press(&mut m, S, &f, &[Down, Ok]), bind(true, a, Does::Pad(1), 3));
        assert_eq!(press(&mut m, S, &f, &[Down, Down, Down, Down, Down, Ok]), Some(Action::ResetButtons { all: true }));
        // With the mouse: on a button, and on the line for the games.
        point(&mut m, (0, 0), &f);
        find(&mut m, Spot::Row(x), &f);
        m.click((720, 576), S, &f);
        assert_eq!(m.page, Page::Button { all: true, button: x });
        press(&mut m, S, &f, &[Back]);
        find(&mut m, Spot::Side(SCOPE, true), &f);
        m.click((720, 576), S, &f);
        assert_eq!(m.page, Page::Buttons { all: false });
        // It ended, or there is another one that has nothing to choose.
        m.tick(S, &of(System::Ringlet, None));
        assert!(!m.is_open());
    }

    /// Any keys on any page in any mode: nothing panics, and all fits on the screen.
    #[test]
    fn random_keys() {
        let all = [Up, Down, Left, Right, Ok, Back, Main, Home, Overlay, PageUp, PageDown, Letter(b'B'), Digit(0), Digit(3), Digit(9), VolumeUp, VolumeDown, Mute];
        let sheets = [
            Sheet::Games, Sheet::Files("player"), Sheet::Files("nobody"), Sheet::Passes, Sheet::Stan, Sheet::Mode, Sheet::Position, Sheet::Shape, Sheet::Images, Sheet::Effects, Sheet::Sound, Sheet::Terminal, Sheet::Saver, Sheet::Usb, Sheet::System, Sheet::Details, Sheet::Lag, Sheet::Restart, Sheet::PowerOff,
            Sheet::SaveState, Sheet::LoadState, Sheet::Disks, Sheet::Options, Sheet::Buttons, Sheet::Reset,
        ];
        let (mut m, mut seed, mut now) = (menu(), 1u32, S);
        let states: States = core::array::from_fn(|i| {
            (i % 3 != 1).then(|| crate::Saved { number: i as u32, time: i as u64 * 9_000_000, picture: (i % 2 == 0).then(|| alloc::sync::Arc::new([0xABCDEF; _])) })
        });
        let long = "Größenwahn ".repeat(20);
        let files = [folder("/", &[&long, "a/", ".", "b.", "", "c.jpeg", "日本.gif"], ""), folder(&long, &[], "")];
        for i in 0..30_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let r = (seed >> 8) as usize;
            let mut f = facts(Mode::PRESETS[r % 13].0);
            f.output = if r.is_multiple_of(7) { Some(HDMI) } else { None };
            f.files = &files[r % 2];
            f.game = (i / 100 % 2 == 1).then_some(Running { system: System::ALL[i as usize / 200 % System::ALL.len()], frozen: i % 200 > 150, disk: i % 3 == 0, drives: (i % 5 == 0).then(|| Drives { count: 1 + i as usize % 3, ..one_drive(i as usize % 14, 14) }), options: if i % 4 == 0 { &SET } else { &[] }, for_all: [(i % 3 == 0).then_some(1), (i % 5 == 0).then_some(1)], layout: (i % 7 != 0).then(Layout::default), states: &states, now: now / S });
            now += (r % 3_000_000) as u64;
            if r.is_multiple_of(11) {
                m.open_sheet(sheets[r / 11 % sheets.len()], now, &f);
            }
            m.key(all[r / 13 % all.len()], !r.is_multiple_of(5), now, &f);
            m.pressed(if r.is_multiple_of(17) { r as u32 } else { 0 }, now, &f);
            if m.wants_key() && r.is_multiple_of(3) {
                m.take_key(r as u8, now, &f);
            }
            m.tick(now, &f);
            m.unsaved(now);
            let v = m.view((f.mode.width(), f.mode.height()), now, i, &f);
            if i % 50 == 0 {
                let mut line = vec![0; f.mode.width()];
                (0..f.mode.height()).for_each(|y| v.draw(y, &mut line));
            }
        }
    }
}
