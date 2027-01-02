//! What the shell and its commands outside of the kernel say to each other: `Say`, and as the answer `Hear`.

use super::{Favour, Plan, pack::{Bytes, Pack, Raw, enums, structs}};
use alloc::{string::String, sync::Arc, vec::Vec};
use flyback_home::{BlockDeed, Cell, Cells, Entry, Fault, Ink, Letters, Line, Link, News, Photo, Platter, Room, SocketAddrV4, Span, Stage, Way, Why, Zone};
use flyback_tty::{Held, How, Key, Mouse, MouseAct, MouseButton};

/// Of a file, or for the network, at a time.
pub const PIECE: usize = 512 << 10;

/// So much of a text to be rescued goes with something else.
pub const RESCUED: usize = 64 << 10;

/// More of these in one message nobody says: the shell looks at each, and has a picture to make in between.
pub const TELLS: usize = 64;
pub const NAMES: usize = 16;
/// Bytes of a question, or of what is still to be said when somebody stops it.
pub const QUESTION: usize = 1000;
/// For an answer: so many, and letters in one.
pub const BUTTONS: usize = 8;
pub const BUTTON: usize = 200;

/// What a command has to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Job {
    pub command: String,
    pub flags: Vec<(char, String)>,
    /// And whether each was in quotes.
    pub words: Vec<(String, bool)>,
    pub folder: String,
    pub columns: usize,
    /// `Ctx::shown`: with `sure` nobody is there to be asked.
    pub screen: bool,
    pub elsewhere: bool,
    pub sure: bool,
    pub before: bool,
    /// Something comes through the pipe, `true`: a file from its beginning.
    pub input: Option<bool>,
    pub reads: Vec<String>,
    pub zone: Zone,
    /// Only for `ask`.
    pub about: Option<About>,
}

/// What Stan may know of this device, and of the computer that finds his words: neither its address nor the key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// What people call that computer.
    pub place: String,
    /// Empty: whichever it has first.
    pub model: String,
    pub version: String,
    /// Where the person is.
    pub folder: String,
    /// Folders of `/`.
    pub tops: Vec<String>,
    pub sticks: Vec<String>,
    pub shares: Vec<String>,
    /// Apps and scripts that a line may begin with.
    pub programs: Vec<String>,
    pub settings: Vec<String>,
    /// Of the picture, as they are called in full.
    pub modes: Vec<String>,
    pub game: Option<String>,
    /// The line before this one, what it said, and in which folder.
    pub last: Option<(String, String, String)>,
    /// For `ask next`: what ran since he spoke, and what it said.
    pub done: Vec<(String, String)>,
    /// All lines of this task until now that went well, and the texts that were written in it.
    pub ran: Vec<String>,
    pub wrote: Vec<String>,
    /// He can search the web.
    pub search: bool,
    /// That began in a talk, and goes back there.
    pub talks: bool,
}

/// What a command has set in its `Port`, when it has changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub reading: bool,
    pub secret: bool,
    pub awake: bool,
    pub open: bool,
    /// Escape is for the command.
    pub escape: bool,
    /// It has the keys: 1 as a command, 2 as a story.
    pub call: u8,
    pub failure: Option<i32>,
    /// The files that the line reads are read, and may be written.
    pub has_read: bool,
    pub unfinished: Vec<String>,
    pub farewell: Vec<String>,
}

/// In the order in which it was said.
#[derive(Clone, Debug, PartialEq)]
pub enum Tell {
    More(Line),
    Lines(Vec<Line>),
    Status(String),
    Question(String, Vec<String>),
    Cells(Cells),
    Fault(String),
    Code(i32),
    Bells(Vec<bool>),
    /// For the clipboard, if it is stopped now or crashes: from this byte on it goes on so, for now to its end.
    Rescue(usize, String),
}

/// Something of the world, or of the shell. Paths are whole ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The first of all, with the version of whoever asks.
    Job(u32),
    List(String),
    Entry(String),
    Read { path: String, from: u64, len: usize },
    Write { path: String, from: u64, data: Raw },
    MakeFolder(String),
    Remove(String),
    Rename(String, String),
    Replace(String, String),
    Settle(String),
    /// The folder of the game in front.
    Guest,
    Link,
    Open(Way),
    Stage(u32),
    /// Sends what it can, and hears so much of what is new.
    Turn { line: u32, out: Raw, most: usize },
    SendTo { line: u32, to: SocketAddrV4, data: Raw },
    Finish(u32),
    Close(u32),
    Favour(Favour),
    /// More of what comes through the pipe.
    Input,
    /// The disks, for `part`.
    Platters,
    /// Into the image that `Favour::Alters` has given it.
    Patch { path: String, from: u64, data: Raw },
    /// Blocks of one of them.
    Platter(u32, BlockDeed),
    /// As `World::doubt`: what is read then comes from the disk itself.
    Doubt(String),
    /// How much is free there.
    Room(String),
    /// To the screen and the keys: a message of `flyback_control`. The answer is one, too.
    Steer(Raw),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Job(alloc::boxed::Box<Job>),
    Entries(Result<Vec<Entry>, Fault>),
    Entry(Result<Entry, Fault>),
    Bytes(Result<Raw, Fault>),
    Done(Result<(), Fault>),
    Guest(Option<String>),
    Link(Option<Link>),
    Line(Result<u32, Fault>),
    Stage(Stage),
    Turn(usize, Vec<News>, Stage),
    Sent(Option<u64>),
    /// With what there was to be seen, if it was for that.
    Favour(Result<String, String>),
    Platters(Vec<Platter>),
    Room(Result<Room, Fault>),
    /// `None`: that was all.
    Input(Result<Option<Raw>, String>),
}

/// Where the command is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// At work, before it has said how it begins. `us`: nothing to do for so long, if nothing happens.
    Works { us: u32 },
    /// It could begin, or not. The answer comes when somebody wants to have its words.
    Began(Result<(), String>),
    /// Words for whoever is behind it in the pipe. `open`: the last line goes on. The same.
    Lines { rows: Vec<Line>, open: bool },
    Bytes { data: Raw, open: bool },
    /// That was all.
    Ends(Result<(), String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Say {
    pub tells: Vec<Tell>,
    pub state: Option<State>,
    /// `true`: it waits for the answer to this, and for nothing else. Otherwise that may come later.
    pub ask: Option<(Ask, bool)>,
    pub step: Step,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Key(Key, Held),
    Mouse(Mouse),
    /// A remote's button for going back.
    Menu,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hear {
    pub now: u64,
    /// Seconds since 1970, 0: unknown.
    pub time: u64,
    pub asleep: bool,
    pub screen: usize,
    pub terminal: Option<(usize, usize)>,
    pub dressed: bool,
    pub did: Vec<Did>,
    pub line: Option<String>,
    pub answer: Option<usize>,
    /// Somebody has pressed it.
    pub escape: bool,
    pub reply: Option<Reply>,
}

macro_rules! as_apps_say_it {
    ($($t:ident)*) => { $(impl Pack for $t {
        fn put(&self, out: &mut Vec<u8>) {
            let mut one = Vec::new();
            flyback_app::answer::Answer::put(self, &mut one);
            Raw(one).put(out);
        }

        fn get(from: &mut Bytes) -> Option<Self> {
            flyback_app::answer::Bytes::new(&Raw::get(from)?.0).whole()
        }
    })* };
}
as_apps_say_it!(Entry Fault);

structs! {
    Job { command, flags, words, folder, columns, screen, elsewhere, sure, before, input, reads, zone, about }
    About { place, model, version, folder, tops, sticks, shares, programs, settings, modes, game, last, done, ran, wrote, search, talks }
    Plan { file, lines, more, does }
    State { reading, secret, awake, open, escape, call, failure, has_read, unfinished, farewell }
    Say { tells, state, ask, step }
    Hear { now, time, asleep, screen, terminal, dressed, did, line, answer, escape, reply }
    Cell { letter, ink, paper, underline, blink }
    Cells { columns, rows, cells, colours, border, letters, cursor, status, open, framed, photo }
    Span { ink, text }
    Link { address, prefix, router, names, mac }
    Held { shift, ctrl, alt, how }
    Mouse { row, column, act, held }
    Platter { number, name, blocks, volumes, locked }
    Room { free, all, about }
}
enums! {
    Tell { 0 More(a); 1 Lines(a); 2 Status(a); 3 Question(a, b); 4 Cells(a); 5 Fault(a); 6 Code(a); 7 Bells(a); 8 Rescue(a, b); }
    Ask {
        0 Job(a); 1 List(a); 2 Entry(a); 3 Read { path, from, len }; 4 Write { path, from, data }; 5 MakeFolder(a); 6 Remove(a); 7 Rename(a, b); 8 Replace(a, b); 9 Settle(a); 10 Guest;
        11 Link; 12 Open(a); 13 Stage(a); 14 Turn { line, out, most }; 15 SendTo { line, to, data }; 16 Finish(a); 17 Close(a); 18 Favour(a); 19 Input; 20 Steer(a);
        21 Platters; 22 Platter(a, b); 23 Patch { path, from, data }; 24 Doubt(a); 25 Room(a);
    }
    Reply {
        0 Job(a); 1 Entries(a); 2 Entry(a); 3 Bytes(a); 4 Done(a); 5 Guest(a); 6 Link(a); 7 Line(a); 8 Stage(a); 9 Turn(a, b, c); 10 Sent(a); 11 Favour(a); 12 Input(a); 13 Platters(a); 14 Room(a);
    }
    Step { 0 Works { us }; 1 Began(a); 2 Lines { rows, open }; 3 Bytes { data, open }; 4 Ends(a); }
    Favour { 0 Edit(a); 1 Launch(a); 2 Telnet { address, port, name, login }; 3 Placed(a); 4 Open(a); 5 Offer(a); 6 See(a); 7 Check(a); 8 Weigh(a); 9 Search(a); 10 Page(a); 11 Takes(a, b); 12 Alters(a, b); }
    Did { 0 Key(a, b); 1 Mouse(a); 2 Menu; }
    How { 0 Anew; 1 Held; 2 Perhaps; }
    Ink { 0 Shade; 1 Dim; 2 Normal; 3 Bright; }
    Letters { 0 Ansi; 1 Petscii; 2 Topaz; }
    Zone { 0 Utc; 1 Central; 2 Uk; 3 Fixed(a); }
    Key {
        0 Char(a); 1 Enter; 2 Backspace; 3 Tab; 4 Escape; 5 Up; 6 Down; 7 Left; 8 Right; 9 Home; 10 End; 11 PageUp; 12 PageDown; 13 Insert; 14 Delete; 15 F(a);
    }
    MouseButton { 0 Left; 1 Middle; 2 Right; }
    MouseAct { 0 Down(a); 1 Up(a); 2 Move(a); 3 Wheel { up }; }
    // Those that no command has here are nothing (`_`).
    Way { 0 Tcp(a); 1 Listen(a); 2 Udp(a); 3 Tls { to, host }; 4 Private { to, host }; 5 Trust { to, host }; 6 Floppy; }
    Stage { 0 Opening; 1 Open(a); 2 Ended(a); 3 Failed(a); }
    Why { 0 Hops; 1 NoHost; 2 NoPort; 3 Other(a, b); }
}

/// The blocks at once.
impl Pack for BlockDeed {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            BlockDeed::Read { at, count } => (0u8, *at, *count).put(out),
            BlockDeed::Write { at, data } => (1u8, *at, Raw(data.clone())).put(out),
            BlockDeed::Store => 2u8.put(out),
            BlockDeed::Take => 3u8.put(out),
            BlockDeed::GiveBack => 4u8.put(out),
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        Some(match u8::get(from)? {
            0 => <(u64, u32)>::get(from).map(|(at, count)| BlockDeed::Read { at, count })?,
            1 => <(u64, Raw)>::get(from).map(|(at, data)| BlockDeed::Write { at, data: data.0 })?,
            2 => BlockDeed::Store,
            // `Favour::Takes` is the way to that.
            4 => BlockDeed::GiveBack,
            _ => return None,
        })
    }
}

/// Its dots at once, as there are many.
impl Pack for Arc<Photo> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.left, self.columns, self.width).put(out);
        (self.height, self.halves.clone()).put(out);
        Raw(self.dots.clone()).put(out);
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        let ((left, columns, width), (height, halves), dots) = (<(_, _, _)>::get(from)?, <(_, _)>::get(from)?, Raw::get(from)?);
        Some(Arc::new(Photo { left, columns, width, height, halves, dots: dots.0 }))
    }
}

impl Pack for News {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            News::Bytes(data, is_error) => (0u8, Raw(data.clone()), *is_error).put(out),
            News::Packet { from, data, at } => {
                1u8.put(out);
                (*from, Raw(data.clone()), *at).put(out);
            }
            News::Lost { from, number, why, at } => {
                2u8.put(out);
                (*from, *number).put(out);
                (*why, *at).put(out);
            }
            // Only for `ping`.
            News::Echo { .. } => 255u8.put(out),
        }
    }

    fn get(from: &mut Bytes) -> Option<Self> {
        Some(match u8::get(from)? {
            0 => {
                let (data, is_error) = <(Raw, bool)>::get(from)?;
                News::Bytes(data.0, is_error)
            }
            1 => {
                let (from, data, at) = <(SocketAddrV4, Raw, u64)>::get(from)?;
                News::Packet { from, data: data.0, at }
            }
            2 => {
                let ((ip, number), (why, at)) = <((_, _), (_, _))>::get(from)?;
                News::Lost { from: ip, number, why, at }
            }
            _ => return None,
        })
    }
}
