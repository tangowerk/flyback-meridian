//! Files, guests and settings, as the shell sees them.

use crate::{Door, Event, Geometry, Menus, Net, Playing, Voice, Wish, Zone};
use alloc::format;
use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};
use core::task::Poll;
use flyback_process::{Begin, End, News, Reply, Want};

/// 0xRRGGBB, line by line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

pub use flyback_app::{Entry, Fault, Kind};

/// What a folder lies on, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub free: u64,
    pub all: u64,
    /// Not counted, only noted by whoever used the card last: a little more or less is free if the power went then.
    pub about: bool,
}

/// What the buttons of the controllers do in the program in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    /// As the card has them: `button-a fire auto-3`, one a line.
    pub lines: String,
    /// What there is to choose from, besides `nothing` and `key-2c`.
    pub does: Vec<&'static str>,
}

/// What this device can choose from for its next start, each with what holds now. `None`: there is nothing to choose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Board {
    /// One of `OUTPUTS`.
    pub output: Option<&'static str>,
    /// One of `CLOCKS`.
    pub clock: Option<&'static str>,
}

/// `auto`: what is on the pins decides.
pub const OUTPUTS: [&str; 3] = ["auto", "crt", "hdmi"];
/// Of the processor, in MHz.
pub const CLOCKS: [&str; 2] = ["1500", "1800"];
/// Test sounds, by the names of their buttons.
pub const TONES: [&str; 4] = ["left", "right", "both", "sweep"];

/// What of Flyback runs here, and on what.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Make {
    /// Of this release, for people.
    pub codename: String,
    /// When it was built, seconds since 1970; `None`: nobody knows.
    pub built: Option<u64>,
    /// The file it was started from. Empty: from RAM.
    pub kernel: String,
    /// It runs once, until it has shown that it can.
    pub on_trial: bool,
    /// Started from a disk at USB.
    pub from_usb: bool,
    /// As the Pi's firmware tells it, 0: unknown.
    pub board: u32,
}

/// What a new partition for the whole card would bring, in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Growth {
    pub now: u64,
    pub then: u64,
    /// Has to go to the card and back, whatever is on it.
    pub fixed: u64,
    /// Why nothing came of it the last time.
    pub last: Option<String>,
}

/// `Pending`: ask the same again in the next turn of the main loop, nothing else in between. An answer may take many turns, but no
/// turn may take longer than 2 ms: a game's sound has no more in reserve.
pub type Answer<T> = Poll<Result<T, Fault>>;

/// A machine that runs, or is frozen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guest {
    pub title: String,
    /// Name of its folder: `/c64`, that of its system. In `/open` it has one of its own.
    pub folder: String,
    pub frozen: bool,
    /// Changes with every new picture.
    pub frame: u32,
    /// The one it has in `opened`.
    pub id: u32,
}

/// A game or an app that is open. Only the one in front may run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub id: u32,
    pub title: String,
    /// Its system or app: `C64`, `Music player`.
    pub what: &'static str,
    /// `/open/Galaga`
    pub folder: String,
    /// It is the `guest`.
    pub front: bool,
    /// False: it had to make room, and is loaded again when it is brought.
    pub whole: bool,
}

/// Something that is at work: a game or an app, or a part of the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// As in `Open`, of what can be ended.
    pub id: Option<u32>,
    pub name: String,
    /// A word: `running`, `frozen`, `stored`, `hangs`, `on`, `off`.
    pub state: &'static str,
    /// Bytes, if that is known.
    pub memory: Option<u64>,
    /// How long processors worked for it, in microseconds; `None` if its machine is only on the card.
    pub spent: Option<u64>,
    /// Thousandths of one processor, in the last second.
    pub share: u32,
}

/// What there is from a tool. It is over once there is an `end`, and what it said before comes along.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub news: Vec<News>,
    /// It waits for the answer to this.
    pub want: Option<Want>,
    pub end: Option<End>,
}

/// Something that can be set for the game in front, one of a few words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub name: &'static str,
    pub values: &'static [&'static str],
    /// Which one holds from the next start or reset on.
    pub now: usize,
    /// It doesn't wait for that.
    pub at_once: bool,
    /// What the first value comes to, if it only says that it is as for all games.
    pub means: Option<&'static str>,
}

impl Choice {
    /// This value for a person: `as set (normal)`.
    pub fn said(&self, i: usize) -> String {
        match self.means {
            Some(all) if i == 0 => format!("{} ({all})", self.values[0]),
            _ => self.values[i].into(),
        }
    }
}

/// What is in the drives of the game in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disks {
    /// How many disks the game has.
    pub count: usize,
    /// The one in each drive, from 0.
    pub drives: Vec<Option<usize>>,
}

/// Something with a value between two others, for a slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    pub value: i32,
    pub min: i32,
    pub max: i32,
    /// Each value has a word, from `min` on: then it is no slider. Else empty. With fewer words than values the others are numbers.
    pub words: &'static [&'static str],
}

impl Setting {
    /// Whether there are values without a word.
    pub fn has_numbers(&self) -> bool {
        self.words.len() < (self.max - self.min + 1) as usize
    }
}

/// Storage that is plugged in: a volume with files, or something that can't be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// Its folder in `/usb`; empty: it has none.
    pub name: String,
    /// What the device calls itself.
    pub device: String,
    /// `FAT32`, or what it is instead.
    pub kind: String,
    pub bytes: u64,
    /// Why it can't be used, or only be read. Empty: nothing is wrong.
    pub why: String,
}

/// A disk or stick, whatever is on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    /// The same as long as it is plugged in, and never again.
    pub number: u32,
    /// What the device calls itself.
    pub name: String,
    pub bytes: u64,
    pub protected: bool,
    pub volumes: Vec<Volume>,
}

/// A disk down to its blocks of 512 bytes, for `part`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Platter {
    /// As `Media::number`; 0: the card.
    pub number: u32,
    pub name: String,
    pub blocks: u64,
    /// Its volumes in `/usb` and the block where each begins. Empty name: what the folders in `/` are on.
    pub volumes: Vec<(String, u64)>,
    /// Why nobody may change it now; empty: it may be.
    pub locked: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockDeed {
    /// So many at most; the answer may be shorter.
    Read { at: u64, count: u32 },
    /// Only between `Take` and `GiveBack`.
    Write { at: u64, data: Vec<u8> },
    /// All of it is stored, and what is read next comes from the disk itself.
    Store,
    /// Its volumes go out of `/usb` until it is given back.
    Take,
    GiveBack,
}

/// Where Flyback's games, states and the like are. The names are those of folders in `/usb`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    Card,
    /// It was chosen and may still come.
    Looks(String),
    /// It wasn't there when Flyback started: this time it is the card. True: it is there now.
    Missed(String, bool),
    Disk(String),
    /// It was pulled out: nothing can be saved.
    Gone(String),
}

/// What a disk is to be made into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    pub divide: Divide,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Divide {
    Fat32,
    Exfat,
    /// A small partition with FAT32 that Flyback can start from, and the rest with exFAT, which gets the name.
    System,
}

/// Storage of another computer in the network that is to have a folder in `/net`.
#[derive(Clone, PartialEq, Eq)]
pub struct Mount {
    /// Its folder in `/net`.
    pub name: String,
    pub server: String,
    /// `None`: where such servers usually listen.
    pub port: Option<u16>,
    pub share: String,
    /// With the password. `None`: as a guest.
    pub user: Option<(String, String)>,
}

/// One that has its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mounted {
    pub name: String,
    /// `//server/share`
    pub from: String,
    pub user: Option<String>,
    /// It comes back after the next start.
    pub kept: bool,
    /// How it stands, for a person: `SMB 3.1.1, signed`, or what is wrong.
    pub state: String,
}

/// A device at a USB socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub speed: &'static str,
    /// What it may take; 0: it doesn't say.
    pub milliamperes: u32,
}

/// All paths are whole ones, without `.`, `..` or `~`: `/`, `/games/c64/Name.d64`, `/c64/disk/scores.seq`. Letters: upper and lower
/// case are the same, but kept.
pub trait World {
    /// In the order they are to be shown in: folders first, then by name.
    fn list(&mut self, path: &str) -> Answer<Vec<Entry>>;
    fn entry(&mut self, path: &str) -> Answer<Entry>;
    /// What people should know of what is in this folder.
    fn remarks(&mut self, _path: &str) -> Answer<Vec<String>> {
        Poll::Ready(Ok(Vec::new()))
    }
    /// How many bytes there were at `from`; 0: the end.
    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize>;
    /// Makes the file if there is none. `from` is 0 (a new file, whatever was there), or where the last writing ended.
    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()>;
    /// Into a file that is there, whose length stays: the image of a disk. It begins with nothing (`data`): from then on states of a game with this
    /// image don't fit any more. Not while a game has it open.
    fn patch(&mut self, _path: &str, _from: u64, _data: &[u8]) -> Answer<()> {
        Poll::Ready(Err(Fault::ReadOnly))
    }
    fn make_folder(&mut self, path: &str) -> Answer<()>;
    /// A file, or an empty folder.
    fn remove(&mut self, path: &str) -> Answer<()>;
    /// Within one folder or to another one on the same card.
    fn rename(&mut self, from: &str, to: &str) -> Answer<()>;
    /// Like `rename`, but a file that is at `to` makes way. Whenever the power goes, all of the old one or all of the new one is there.
    fn replace(&mut self, from: &str, to: &str) -> Answer<()>;
    /// Of what `path` lies on. On a large card it takes a while until that is counted; nobody waits for it.
    fn room(&mut self, path: &str) -> Answer<Room>;
    /// Whether a program may write so many bytes there. `Fault::Full`: the card has only what Flyback needs itself.
    fn leaves_room(&mut self, _path: &str, _len: usize) -> Answer<()> {
        Poll::Ready(Ok(()))
    }
    /// Where the answers to questions about this path come from, as a number. Questions about different places may be open at the same time;
    /// `None`: this one has to be alone.
    fn queue(&mut self, _path: &str) -> Option<u32> {
        None
    }
    /// Whether everything that was written at this path is there for good: a stick may still be busy with it.
    fn settle(&mut self, _path: &str) -> Answer<()> {
        Poll::Ready(Ok(()))
    }
    /// Whether that is so for all of the card, with what Flyback itself has still to write there: states, settings and lists.
    fn sync(&mut self) -> Answer<()> {
        self.settle("/")
    }
    fn make(&self) -> Make {
        Make::default()
    }
    /// Stores everything on the disk with this path, lets it rest, and forgets what is known of its contents: whoever reads then hears from the
    /// disk itself whether it has kept them. Takes seconds.
    fn doubt(&mut self, path: &str) -> Answer<()> {
        self.settle(path)
    }
    /// What the memory is given to: a name for people, how much of it is used, and all of it, in bytes.
    fn memory(&self) -> Vec<(&'static str, u64, u64)> {
        Vec::new()
    }
    /// All that is at work, games and apps first.
    fn tasks(&self) -> Vec<Task> {
        Vec::new()
    }
    /// Ends an open game at once, whatever it does, and keeps no state. There is an answer when it is gone.
    fn kill(&mut self, _id: u32) -> Answer<()> {
        Poll::Ready(Err(Fault::NoGuest))
    }
    fn volumes(&self) -> Vec<Volume> {
        Vec::new()
    }
    /// What is at the USB sockets, and how much current they all can deliver.
    fn devices(&self) -> (Vec<Device>, u32) {
        (Vec::new(), 0)
    }
    /// Writes what is still to be written and ends the use of a volume and all others on the same device: their names.
    fn eject(&mut self, _name: &str) -> Answer<Vec<String>> {
        Poll::Ready(Err(Fault::NotFound))
    }
    /// Everything that could be formatted: never the card that the system starts from.
    fn media(&self) -> Vec<Media> {
        Vec::new()
    }
    /// The name as the new volume would have it, or why this one can't be formatted.
    fn may_format(&self, _number: u32, _how: &Format) -> Result<String, Fault> {
        Err(Fault::NotFound)
    }
    /// ERASES all of it, without asking. The name of its folder in `/usb`.
    fn format(&mut self, _number: u32, _how: &Format) -> Answer<String> {
        Poll::Ready(Err(Fault::NotFound))
    }
    /// How far that is: done, and all.
    fn formatted(&self) -> Option<(u64, u64)> {
        None
    }
    /// All disks and the card.
    fn platters(&mut self) -> Vec<Platter> {
        Vec::new()
    }
    /// Blocks of one of them. Whoever asks for more than to read has asked a person.
    fn platter(&mut self, _number: u32, _deed: &BlockDeed) -> Answer<Vec<u8>> {
        Poll::Ready(Err(Fault::NotFound))
    }
    /// Storage in the network.
    fn mounts(&self) -> Vec<Mounted> {
        Vec::new()
    }
    /// Ready when it can be used. It is given up if nobody asks any more before that.
    fn mount(&mut self, _mount: &Mount) -> Answer<()> {
        Poll::Ready(Err(Fault::Other("there is no network here".into())))
    }
    /// Has it come back after each start, or not any more. For that its password is on the card, in a form that opens this server.
    fn keep_mount(&mut self, _name: &str, _keep: bool) -> Result<(), Fault> {
        Err(Fault::NotFound)
    }
    /// Stores what was written there, and takes the folder away. It is gone also after a fault.
    fn unmount(&mut self, _name: &str) -> Answer<()> {
        Poll::Ready(Err(Fault::NotFound))
    }
    fn home(&self) -> Where {
        Where::Card
    }
    /// Nothing may be started until it is switched off again. Ready as soon as what was saved before is there; an error if something is open.
    fn hold(&mut self, _on: bool) -> Answer<()> {
        Poll::Ready(Ok(()))
    }
    /// After `from` was copied to another disk: a line for `/saves/moved.txt` there, if it needs one to be known again.
    fn copied(&mut self, _from: &str, _to: &str) -> Answer<Option<String>> {
        Poll::Ready(Ok(None))
    }
    /// From the next start on the home is this volume in `/usb` as it is, or the card. The system restarts for that.
    fn set_home(&mut self, _disk: Option<&str>) -> Answer<()> {
        Poll::Ready(Err(Fault::NotFound))
    }
    /// Gives `NAME.new` in the root of the volume in `/usb` its name, also if it is one that the bootloader looks for, which nothing else may do.
    /// Nothing of this name may be there.
    fn fit(&mut self, _disk: &str, _name: &str) -> Answer<()> {
        Poll::Ready(Err(Fault::NotFound))
    }
    /// The other volumes on the same disk as this one in `/usb`, and whether Flyback was started from that disk; what it was started from isn't among them.
    fn beside(&self, _name: &str) -> (Vec<String>, bool) {
        (Vec::new(), false)
    }
    /// Flyback was started from a USB disk, which has the place of the card.
    fn is_from_usb(&self) -> bool {
        false
    }
    /// Where the bootloader looks for something to start from, as BOOT_ORDER has it: a digit each, from the right, 1 the card, 4 USB.
    fn boot_order(&self) -> Option<u32> {
        None
    }
    /// What `grow` would bring, or why there is nothing to be done.
    fn growth(&mut self) -> Answer<Growth> {
        Poll::Ready(Err(Fault::Other("there is no card that could grow".into())))
    }
    /// Gives the files a partition of the whole card. For that the system restarts, as soon as everything is written.
    fn grow(&mut self) -> Answer<()> {
        self.growth().map_ok(|_| ())
    }
    /// The system restarts from its card or disk, a moment from now: the answer still gets to whoever is connected. Games keep their states.
    fn restart(&mut self) -> Answer<()> {
        Poll::Ready(Err(Fault::Other("nothing here can restart".into())))
    }
    /// Stores everything, as before a restart, and switches the device off, a moment after the answer. An error says what can't be stored, and nothing
    /// is switched off then, unless that is to happen `anyway`.
    fn power_off(&mut self, _anyway: bool) -> Answer<()> {
        Poll::Ready(Err(Fault::Other("nothing here can switch it off".into())))
    }
    /// What an empty disk of the kind that the name's ending says has in it: formatted with a name, or as it comes out of the box. `None`: there is
    /// no such kind.
    fn blank_disk(&self, _path: &str, _name: Option<&str>) -> Option<Vec<u8>> {
        None
    }

    /// Starts a game or a state, or brings that game if it is open. The guest that is there stays open behind it. It fills the screen; the shell
    /// comes back when it is frozen or ends.
    fn start(&mut self, path: &str) -> Answer<()>;
    /// The same for an app that takes words, by its path: one that is open already comes to the front and hears them there.
    fn start_with(&mut self, _app: &str, _words: &str) -> Answer<()> {
        Poll::Ready(Err(Fault::NoGuest))
    }
    fn guest(&self) -> Option<Guest>;
    /// Only its folder.
    fn guest_at(&mut self) -> Option<String> {
        self.guest().map(|g| g.folder)
    }
    /// Why the guest that isn't there any more crashed, once; `None` if somebody ended it.
    fn crash(&mut self) -> Option<String>;
    /// One guest makes way for another, or ends: who is there in the end isn't known yet.
    fn is_changing(&self) -> bool {
        false
    }
    /// The guest's last picture, also when it has just ended.
    fn guest_picture(&self) -> Option<Arc<Picture>>;
    /// Stops the guest between two pictures and gives the screen back, until `go_on`.
    fn freeze(&mut self) -> Result<(), Fault>;
    /// Lets a frozen guest go on, on the whole screen.
    fn go_on(&mut self) -> Result<(), Fault>;
    /// `None`: there is nothing to change.
    fn disks(&self) -> Option<Disks>;
    /// Changes the disk in a drive, as a person would do it; `None` takes it out.
    fn insert_disk(&mut self, drive: usize, disk: Option<usize>) -> Result<(), Fault>;
    /// What can be set for the guest, for this game alone.
    fn options(&self) -> Vec<Choice>;
    fn set_option(&mut self, name: &str, value: usize) -> Result<(), Fault>;
    /// The same for all games of its system that don't say something else.
    fn for_all(&self) -> Vec<Choice> {
        Vec::new()
    }
    fn set_for_all(&mut self, _name: &str, _value: usize) -> Result<(), Fault> {
        Err(Fault::NotFound)
    }
    /// What several options together make of it, for people, and which of these it is now.
    fn machines(&self) -> (Vec<&'static str>, Option<usize>) {
        (Vec::new(), None)
    }
    fn set_machine(&mut self, _machine: usize) {}
    /// In this game, or in `all` of its system. `None`: nothing there can be changed.
    fn pad(&self, _all: bool) -> Option<Pad> {
        None
    }
    /// One of its lines, changed; an empty one: all as if nobody had said anything.
    fn set_pad(&mut self, _all: bool, _line: &str) -> Result<(), Fault> {
        Err(Fault::NotFound)
    }
    /// The guest from the beginning, with its disks as it left them, or (`new_disk`) as they are in their files.
    fn reset(&mut self, new_disk: bool) -> Result<(), Fault>;
    /// All that are open: the guest first, then the one used last.
    fn opened(&self) -> Vec<Open>;
    /// To the front, where it goes on; the guest that is there stays open.
    fn bring(&mut self, id: u32) -> Answer<()>;
    /// Keeps the state of one that is open in one of the places, 1 to 8, whatever was there. It stays where it is: in front or not, frozen or not. Ready
    /// when it is on the card.
    fn save(&mut self, id: u32, place: u8) -> Answer<()>;
    /// Ends one that is open; its state is kept for the next time.
    fn close(&mut self, id: u32) -> Result<(), Fault>;
    /// Ends the guest in the same way.
    fn end(&mut self) -> Result<(), Fault>;
    /// The game that was played last, and its path: for the line of a fresh shell.
    fn last_game(&self) -> Option<(String, String)>;

    /// Lets this program run as a tool (`flyback_process`). The answer is the tool's number.
    fn start_tool(&mut self, _file: &Arc<Vec<u8>>, _begin: &Begin) -> Answer<u32> {
        Poll::Ready(Err(Fault::Other("programs don't run here".into())))
    }
    /// What it has said and what it wants, each once. `None`: it computes. Whoever doesn't ask makes it wait.
    fn look_at_tool(&mut self, _id: u32) -> Option<Look> {
        None
    }
    fn tell_tool(&mut self, _id: u32, _reply: Reply) {}
    /// The terminal has another size, columns and rows.
    fn resize_tool(&mut self, _id: u32, _size: (u16, u16)) {}
    /// Nobody will ask for it any more, whether it is over or not.
    fn end_tool(&mut self, _id: u32) {}

    /// The file of a helper of Flyback, and whether it is one that Flyback knows (`sum`: SHA-256 of all of it).
    fn helper(&mut self, _name: &str) -> Answer<Option<String>> {
        Poll::Ready(Ok(None))
    }
    fn is_ours(&mut self, _name: &str, _sum: &[u8; 32]) -> Answer<bool> {
        Poll::Ready(Ok(false))
    }
    /// For a command in such a file: a message of `flyback_control` for this device, and the answer.
    fn steer(&mut self, _message: &[u8]) -> Answer<Vec<u8>> {
        Poll::Ready(Err(Fault::NotFound))
    }
    /// The same for more of what comes through the pipe. `None`: that was all.
    fn fed(&mut self) -> Answer<Option<Vec<u8>>> {
        Poll::Ready(Ok(None))
    }

    /// The start screen instead of the shell, until somebody presses a key.
    fn intro(&mut self);
    /// The same with the screen saver of this name, one of the words of the setting.
    fn saver(&mut self, _name: &'static str) {}
    /// For the menus of the bar.
    fn menus(&self) -> Menus {
        Menus::default()
    }
    /// What plays behind the shell, or would if nobody had paused it.
    fn playing(&self) -> Option<Playing> {
        None
    }
    /// What slows the processor down just now, in a word or two.
    fn strain(&self) -> Option<&'static str> {
        None
    }
    /// Something that only a menu asks for; it is done in the next turn.
    fn wish(&mut self, _wish: Wish) {}
    /// Whether a computer in the network may show its picture here. It fills the screen while it comes.
    fn receive(&mut self, on: bool);
    /// How it goes, for a person; `None`: off.
    fn receiving(&self) -> Option<String>;

    /// Who may come in from the network.
    fn door(&mut self) -> &mut Door;
    /// Lines to others.
    fn net(&mut self) -> &mut dyn Net;

    /// `volume` and the like; `settings` names them all.
    fn setting(&self, name: &str) -> Option<Setting>;
    fn set(&mut self, name: &str, value: i32) -> Result<(), Fault>;
    fn settings(&self) -> &'static [&'static str];
    /// What is another way than it was from the beginning, as lines that make it so again.
    fn changed(&self) -> Vec<String> {
        Vec::new()
    }
    /// The modes that the picture may have, each with its rate in hundredths of a Hz, and which one it has now.
    fn modes(&self) -> (Vec<(&'static str, u32)>, Option<usize>) {
        (Vec::new(), None)
    }

    /// The mode that comes with the power, if somebody has chosen one.
    fn start_mode(&self) -> Option<&'static str> {
        None
    }
    fn set_start_mode(&mut self, _name: Option<&str>) -> Result<(), Fault> {
        Err(Fault::NotFound)
    }
    fn board(&self) -> Board {
        Board::default()
    }

    /// Where the picture is in this mode, `None`: in the one it has now; or what is done to a PC's one there. `None`: no such mode, or it isn't for a CRT.
    fn geometry(&self, _mode: Option<&str>, _pc: bool) -> Option<Geometry> {
        None
    }
    /// Changes that and says what has come of it: sizes are those that the hardware can make. Another size of the picture that is there is on trial: somebody
    /// has to say at the screen that it stays.
    fn set_geometry(&mut self, _mode: Option<&str>, _pc: bool, _values: &[i16]) -> Result<Vec<i16>, Fault> {
        Err(Fault::NotFound)
    }
    /// The picture of a PC is on the screen.
    fn shows_pc(&self) -> bool {
        false
    }

    /// Something has happened that can be heard. `trial`: somebody only wants to know what it is like.
    fn sound(&mut self, _event: Event, _trial: bool) {}
    /// One of `TONES`, for some seconds.
    fn tone(&mut self, _name: &'static str) {}
    /// Plays something longer over all others, in place of what was played like this before. False: nobody would hear it.
    fn play(&mut self, _voice: Box<dyn Voice>) -> bool {
        false
    }
    /// Whether the box with what there is to know about the picture is over it: see `Wish::Overlay`.
    fn overlay(&self) -> bool {
        false
    }
    /// Whether there is a picture for a CRT, and whether there is one over HDMI. A device has one of them, until its next start.
    fn outputs(&self) -> (bool, bool) {
        (true, true)
    }
    /// Seconds since 1970, 0: unknown.
    fn now(&self) -> u64;
    /// Where the clock of whoever looks at it is; stays when the power goes.
    fn zone(&self) -> Zone;
    fn set_zone(&mut self, zone: Zone);
}
