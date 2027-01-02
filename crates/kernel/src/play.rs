//! A game that runs here: its files from the card, its machine on core 1, its picture and sound to the TV set.
//!
//! The display sets the pace. For every vsync core 1 gets what is held and computes the next picture, so late that it is just ready in time
//! (`flyback_emu::pace`). The machine stays in its room, where core 0 never goes: it only gets copies of what comes out.

#[cfg(feature = "probe")]
pub mod built_in;
mod files;
mod gifts;
mod lace;
#[cfg(feature = "test-keys")]
mod lag;
mod later;
mod rewind;
mod song;
mod tally;

use crate::v3d::{Gpu, Progress as Drawn};
use crate::{audio::Audio, card::{self, Reading, Shelf, User}, cores, date, display::Display, heap, osd::Keys, picture::Picture, println, record, rest, roms, sweep::{self, Sweep}, time, zipped::Packed};
use crate::bench::{Part, timed};
use alloc::{borrow::Cow, boxed::Box, format, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use core::any::Any;
use core::cell::{Cell, RefCell, UnsafeCell};
use core::ops::Range;
use core::task::{Poll, ready};
use flyback_package::{App, Head as AppHead, choice::Parts, trust::{self, Sum}};
use flyback_emu::ahead::{Ahead, Off};
use flyback_emu::answer::{Answer as Answered, Bytes, Facts, MOST_STATE, Report};
use flyback_emu::ask::{self, Ask, Ran, Run};
use flyback_emu::buttons::{self, BUTTONS, Bind, Held, Layer, Layout, Seen};
use flyback_emu::pace::{Clock, Drawn as Came, Pace, Passed};
use flyback_emu::{self as emu, Book, DRIVES, Dialled, Drives, Input, JOURNAL, Roms, System, Told, Video, Wish, in_zip, is_zip};
use flyback_games::{GameId, Inside, Load, OneOf, Slow, State, Stored};
use flyback_gpu::{Fit, Look};
use flyback_home::{Answer, Author, Caller, Door, Fault, Ink, Net, places};
use flyback_menu::{Saved, States, made_for};
use flyback_net::Calls;
use flyback_proto::{Mode, SAMPLE_RATE, Sample, dither, dithers_alike};
use flyback_saves::{BLOCK, Head, OWN, Slot, head, thumb, unpack, unpacked_size};
use flyback_usb::{Clicks, Presses};
use sha2::{Digest, Sha256};
use later::{Later, packed};
pub use rewind::{BACK, FORWARD, KEEP, Say};
use files::{Pass, Steps};
use lace::Fields;
use rewind::Rush;

/// Drawn per turn of the main loop: with the graphics chip's help or not, sound and network never wait for a whole picture.
const LINES: usize = 32;
/// A game larger than this with all its disks isn't one.
const LARGEST: usize = 12 << 20;
/// The same for disks as a drive hears them, some 12 MB for every turn. Only what the machine makes of them goes into its own memory.
const LARGEST_HEARD: usize = 48 << 20;
// A copy of them goes to the guest, with its ROMs and its state.
const _: () = assert!(LARGEST_HEARD + LARGEST <= heap::TRAY.end - heap::TRAY.start);
/// Games that are remembered as open, also those whose machine had to make room.
const MOST_OPEN: usize = 24;
/// Of the journal of a hard disk: 8 MB, a state gets back what was written since then as long as that is less than half of it.
const JOURNAL_BLOCKS: usize = (8 << 20) / BLOCK + 1;
/// Disks beside the image of a hard disk that are at hand.
const BESIDE: usize = 8;
/// What a hard disk has still to write gets so much time at the end.
const SETTLE_US: u64 = 8_000_000;
/// An app hears of what it has asked for at once, if its next picture is at least so far away. What it does then may take a while.
const SERVES_US: u64 = 1_000;
/// So many times between two pictures it hears that nothing has come. Whoever asks again and again would keep core 1 busy with that.
const MOST_IDLE: u32 = 24;
/// How much of a game a power cut may cost.
const KEEP_US: u64 = 60_000_000;
/// A picture that was begun when somebody wants to get away gets so much time more. QEMU has a computer of its own to wait for.
const HURRY_US: u64 = if cfg!(feature = "qemu-card") { 3_000_000 } else { 1_000_000 };
/// The last state of a game that somebody leaves.
const LAST_US: u64 = cores::ANSWER_US;
/// After this long a person is told whom everybody waits for.
const SILENT_US: u64 = 1_500_000;
const LEAVES_US: u64 = 400_000;
/// Core 0 stays with a question for this long: most answers are there sooner, and the one who asked needs no turn more. In one turn all of them
/// together get `ASKING_US`.
const MOMENT_US: u64 = 150;
const ASKING_US: u64 = 1000;
/// An answer that nobody has fetched for so long isn't wanted any more, or isn't true any more.
const LEFT_US: u64 = 1_000_000;
/// A guest may want another mode this often, and a few times more at once: each one takes the TV set and core 0 some time.
const SCREEN_US: u64 = 3_000_000;
const SCREENS: u64 = 4;
/// Settings of games are written this often at most: they may come from the game itself, with every picture.
const NOTES_US: u64 = 1_000_000;
/// Longer than that no file with settings is, whatever a person writes into it.
const NOTES: usize = 4096;
/// Without guards nobody runs code of its own: the machines are slower then, and do the same.
const CODE: bool = !cfg!(feature = "unguarded");

/// What core 1 is to do with a machine, and what came of it. All of this is the kernel's; the machine itself is in its room (`Desk`).
struct Bench {
    room: usize,
    /// Of an app from a file, for the log.
    version: Option<String>,
    order: Order,
    /// There is a machine.
    whole: bool,
    input: Input,
    /// Samples per second for the pace of the display.
    rate: u32,
    /// How loud its drives are, a value of that option.
    drive_sound: usize,
    // The answers
    error: Option<emu::Error>,
    sound: Vec<Sample>,
    /// Which of the guest's two pictures is the last one; it draws the other.
    side: usize,
    /// Of the picture: it may change from one to the next.
    video: Option<Video>,
    /// How the machine is after that, so that core 0 needn't ask it.
    now: Now,
    /// Pictures computed, and the time all of them took.
    count: u32,
    took: u64,
    /// Of this, how long it took to fetch them from the room.
    fetched: u64,
    /// A state as a file.
    kept: Option<(Keep, Arc<Vec<u8>>)>,
    later: Later,
    /// Whether the game goes on from a state.
    resumed: bool,
    /// Whether its disk isn't as in the image.
    changed: bool,
    /// What the machine asked the card for, and what became of it.
    wish: Option<Wish>,
    told: Option<Told>,
    /// It was asked after its last picture or answer, and wants nothing of the card.
    content: bool,
    /// What it says about going back, after `Order::Run`.
    ran: Option<Ran>,
}

#[derive(Default)]
struct Now {
    starting: bool,
    /// It says that it can't go on.
    failed: Option<String>,
    drives: Drives,
    has_disk: bool,
    /// The mode it wants.
    screen: Option<&'static str>,
    /// It has ended itself.
    over: bool,
    /// Ctrl+Alt+Del didn't reach anybody in it.
    stuck: bool,
    /// The file it is at.
    file: Option<String>,
    /// Its options that can be set within, and a bit for each that somebody has set there.
    options: [Option<usize>; emu::WITHIN],
    set: u8,
}

enum Order {
    /// And the file of a state to go on from.
    Load(Box<Start>, Option<Arc<Vec<u8>>>),
    Picture,
    /// Another number of them, or one of before (rewind.rs).
    Run(Run),
    /// Only the answer to its wish and the next one, without a picture.
    Serve,
    /// Whether it may become a file later, when the game goes on.
    Keep(Keep, Head, bool),
    /// The file of a state of this game.
    Restore(Arc<Vec<u8>>),
}

/// The state in a file, on core 1: a large one takes milliseconds. Nothing if it is damaged, or if there is no room for it.
fn unpacked(file: &[u8]) -> Option<Cow<'_, [u8]>> {
    if heap::kernel_free() < unpacked_size(file) + (4 << 20) {
        return None;
    }
    unpack(file).map(|(_, state)| state)
}

struct Start {
    system: System,
    name: String,
    /// In their order, and which one it starts with.
    disks: Vec<Vec<u8>>,
    first: usize,
    options: Vec<usize>,
    roms: Roms,
    /// What the game wrote to its disk.
    changes: Option<Vec<u8>>,
    /// The file of the app. `None`: only for the one that kernels for tests have in themselves.
    program: Option<Vec<u8>>,
    /// Behind its name.
    words: String,
}

impl Start {
    /// On core 1: puts the app into its room, and tells about it, for the log. An error is for people.
    ///
    /// # Safety
    /// As `heap::load`.
    unsafe fn move_in(&self, room: usize, file: &[u8]) -> Result<String, String> {
        let app = App::read(file).map_err(|e| e.to_string())?;
        if !app.parts.name.eq_ignore_ascii_case(self.system.about().name) {
            return Err(format!("the file has another app: {}", app.parts.title));
        }
        // Its options and endings are those that were read before.
        if self.system.other().is_some_and(|o| o.text != app.parts.about) {
            return Err("the file has just changed: start it again".to_string());
        }
        let begin = time::micros();
        // SAFETY: the caller's word.
        unsafe { cores::move_in(room, &app) };
        Ok(format!("version {}, {} KB, in its room after {} ms", app.parts.version, file.len().div_ceil(1024), (time::micros() - begin).div_ceil(1000)))
    }

    /// For the guest, with a state to go on from.
    fn ask<'a>(&'a self, state: Option<&'a [u8]>) -> Ask<'a> {
        let Self { system, name, disks, first, options, roms, changes, program: _, words } = self;
        Ask::Load(ask::Start { system: *system, name, disks: disks.iter().map(|d| &d[..]).collect(), first: *first, options: options.clone(), roms: roms.iter().collect(), state, changes: changes.as_deref(), words })
    }
}

/// On core 1: puts a question on the tray.
fn tell(ask: &Ask) -> &'static [u8] {
    heap::tell(ask.len(), |out| ask.put(out))
}

/// A guest without a file. Only kernels for tests have one.
struct BuiltIn;

impl cores::Work for BuiltIn {
    #[cfg(feature = "probe")]
    fn work(told: &[u8], out: &mut Vec<u8>) {
        built_in::desk().answer(told, &built_in::Here, out);
    }

    #[cfg(not(feature = "probe"))]
    fn work(_: &[u8], _: &mut Vec<u8>) {}
}

/// What a state is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// Going on after the next start.
    Auto,
    Own(u8),
    /// The same for a command, which tells itself what became of it.
    Asked(u8),
    /// Going back, before another one is loaded.
    Undo,
}

impl Bench {
    /// On core 1, as the kernel.
    fn work(&mut self) {
        let start = time::micros();
        (self.count, self.error, self.content) = (0, None, false);
        self.sound.clear();
        if let Order::Load(start, _) = &self.order {
            self.changed = start.changes.is_some();
            self.now.drives.disks = start.disks.len();
            cores::clear_stacks();
            // SAFETY: the guest before is gone, and this one isn't there yet.
            let done = unsafe {
                match &start.program {
                    Some(file) => start.move_in(self.room, file).map(Some),
                    None => {
                        heap::scrub(self.room, CODE && start.system.about().makes_code);
                        Ok(None)
                    }
                }
            };
            match done {
                Ok(version) => self.version = version,
                Err(why) => {
                    self.error = Some(emu::Error::Game(why));
                    return;
                }
            }
        }
        let task = || match &self.order {
            // The state is unpacked in the kernel's memory, which it has left again before the guest begins.
            Order::Load(start, file) => tell(&start.ask(file.as_ref().and_then(|file| unpacked(file)).as_deref())),
            Order::Picture => tell(&Ask::Picture { input: self.input, rate: self.rate, drive_sound: self.drive_sound, side: 1 - self.side, told: self.told.clone() }),
            Order::Run(run) => tell(&Ask::Run(Run { input: self.input, rate: self.rate, drive_sound: self.drive_sound, side: 1 - self.side, told: self.told.clone(), ..run.clone() })),
            Order::Serve => tell(&Ask::Serve(self.told.clone())),
            Order::Keep(_, _, may_wait) => tell(&Ask::Keep(1 - self.side, *may_wait)),
            Order::Restore(file) => tell(&Ask::Restore(&unpacked(file).unwrap_or_default())),
        };
        let mut later = core::mem::take(&mut self.later);
        let done = cores::visit::<BuiltIn, _>(self.room, matches!(self.order, Order::Picture | Order::Run(_)), task, |mut answer| {
            let begin = time::micros();
            let report = Report::get(&mut answer)?;
            let file = match &self.order {
                Order::Keep(_, head, may_wait) => {
                    let (width, height) = report.video.map_or((0, 0), |v| (v.width, v.height));
                    let (picture, state) = (heap::drawn(self.room, 1 - self.side, width * height), answer.slice(MOST_STATE)?);
                    // Without a file it comes later.
                    if *may_wait {
                        later.begin(head, picture, width, state);
                        None
                    } else {
                        Some(packed(head, picture, width, state))
                    }
                }
                _ => None,
            };
            let ran = if let Order::Run(_) = self.order { Some(Ran::get(&mut answer)?) } else { None };
            Some((begin, report, file, ran))
        });
        let (begin, report, file, ran) = done;
        self.ran = ran;
        self.fetch(report, file);
        if let Some(file) = later.after(&self.order, self.kept.is_none()) {
            self.kept = Some((Keep::Auto, file));
        }
        self.took = time::micros() - start;
        if matches!(self.order, Order::Keep(..)) {
            later.waited = self.took;
        }
        self.later = later;
        self.fetched = time::micros() - begin;
    }

    /// Takes over what came of it, and a state as a file.
    fn fetch(&mut self, report: Report, file: Option<Vec<u8>>) {
        let Report { done, video, count, sound, wish, content, facts, used } = report;
        heap::note_used(self.room, used);
        self.video = video;
        match &self.order {
            Order::Keep(keep, ..) => {
                self.kept = file.map(|file| (*keep, Arc::new(file)));
                return;
            }
            Order::Picture | Order::Run(_) | Order::Serve => {
                // What it had asked for before it went back is of no use to it.
                if self.ran.is_some_and(|ran| ran.back > 0) {
                    self.wish = None;
                }
                (self.count, self.sound) = (count, sound);
                (self.told, self.content) = (None, content);
                if count > 0 {
                    self.side = 1 - self.side;
                }
                self.wish = wish.or(self.wish.take());
            }
            // What it had asked for was for the machine as it was before. One that refuses the state still waits for it.
            Order::Restore(_) if done.is_err() => {}
            Order::Restore(_) => (self.wish, self.told) = (None, None),
            Order::Load(..) => {}
        }
        match (&self.order, done) {
            (Order::Load(..), Ok(resumed)) => (self.whole, self.resumed) = (true, resumed),
            (_, Err(e)) => self.error = Some(e.into()),
            _ => {}
        }
        let Facts { starting, failed, drives, inside, has_disk, screen, over, stuck, file, options } = facts;
        let set = self.now.options.iter().zip(&options).enumerate().fold(self.now.set, |set, (i, (old, new))| set | ((old.is_some() && old != new) as u8) << i);
        let disks = self.now.drives.disks;
        // One of our own names, or none.
        let screen = screen.and_then(|name| Mode::PRESETS.into_iter().find(|(n, _)| *n == name)).map(|(name, _)| name);
        self.now = Now { starting, failed, drives: Drives { disks, count: drives, inside: known(inside, disks) }, has_disk, screen, over, stuck, file, options, set };
    }
}

/// Only disks that there are: others take these numbers for places in a list.
fn known(inside: [Option<usize>; DRIVES], disks: usize) -> [Option<usize>; DRIVES] {
    inside.map(|disk| disk.filter(|n| *n < disks))
}

/// A picture for the kernel to show.
#[derive(Clone)]
enum Shot {
    None,
    /// One of the two of a guest: only as long as nobody else gets its room.
    Of { room: usize, side: usize, size: (usize, usize) },
    Kept(Arc<flyback_home::Picture>),
}

impl Shot {
    fn pixels(&self) -> &[u32] {
        match self {
            Shot::None => &[],
            Shot::Of { room, side, size } => heap::drawn(*room, *side, size.0 * size.1),
            Shot::Kept(picture) => &picture.pixels,
        }
    }
}

/// Where the bench lies while core 1 works at it.
struct Shared(UnsafeCell<Option<Box<Bench>>>);
// SAFETY: core 0 touches it only while core 1 isn't busy, and core 1 only while it is.
unsafe impl Sync for Shared {}
static SHARED: Shared = Shared(UnsafeCell::new(None));

/// Core 1 must be free.
fn give(bench: Box<Bench>, patience: u64) {
    assert!(!cores::busy());
    // SAFETY: see Shared.
    unsafe { *SHARED.0.get() = Some(bench) };
    cores::run_guest(|| {
        // SAFETY: see Shared.
        if let Some(bench) = unsafe { &mut *SHARED.0.get() } {
            bench.work();
        }
    }, patience);
}

/// `None`: core 1 still works, or its machine has crashed.
fn take() -> Option<Box<Bench>> {
    if cores::busy() || cores::has_failed() {
        return None;
    }
    // SAFETY: see Shared.
    let mut bench = unsafe { (*SHARED.0.get()).take() }?;
    bench.order = Order::Picture;
    Some(bench)
}

/// After a crash. The machine may be in the middle of anything: nothing of it is looked at, its room is wiped. The bench was the kernel's all along.
fn clear_away(room: usize, bench: Option<Box<Bench>>) {
    // Core 1 may have finished a picture of another game that nobody has fetched yet: that one is whole.
    // SAFETY: see Shared; the other cores have been stopped.
    drop((bench, unsafe { (*SHARED.0.get()).take_if(|b| b.room == room) }));
    // SAFETY: the other cores have nothing to do.
    unsafe { heap::wipe(room) };
}

/// Something that core 1 is asked about a machine beside its pictures. Whoever wants to know it asks the same again in every turn of the main loop
/// until there is an answer.
struct Question {
    user: User,
    id: u32,
    what: String,
    /// When it was last asked.
    last: u64,
    reply: Reply,
}

enum Reply {
    /// Core 1 is at it: one at a time.
    Waits,
    Is(Box<dyn Any>),
    /// The guest has crashed over it.
    Crashed,
}

/// So many bytes of a buffer are made in one turn.
const ZEROED: usize = 1 << 20;

/// The next piece of a file into `data`. True: it is complete. An error is for people.
pub fn fetch(load: &mut Load, data: &mut Vec<u8>, shelf: &mut Shelf) -> Result<bool, String> {
    if data.len() != load.len() {
        if data.is_empty() {
            data.reserve_exact(load.len());
        }
        // All of a hard disk at once takes longer than a turn may.
        data.resize(load.len().min(data.len() + ZEROED), 0);
        if data.len() != load.len() {
            return Ok(false);
        }
    }
    shelf.load(load, data).map_err(|e| {
        println!("the game: {e:?}");
        if load.stored().volume == 0 { "the card can't be read" } else { "the stick can't be read, or isn't there any more" }.to_string()
    })
}

/// So large all files of a game like `name` may be together. Whoever else needs memory meanwhile gets some, too.
pub fn most(name: &str) -> usize {
    if emu::has_ending(name, "scp") { most_heard() } else { LARGEST }
}

fn most_heard() -> usize {
    LARGEST_HEARD.min(heap::kernel_free().saturating_sub(LARGEST))
}

/// What the game is loaded from.
struct Files {
    system: System,
    /// Only its ending says something.
    name: String,
    stored: Stored,
    /// Before anything else: what system it is for is only known then.
    packed: Option<Packed>,
    /// It comes out of a .zip.
    inside: Option<Inside>,
    /// Whether it has a file of its own is known first.
    program: Program,
    /// Looks for the ROMs, before anything else on the card.
    finder: Option<roms::Finder>,
    /// The disks of the game, the last one first.
    loads: Vec<Load>,
    data: Vec<u8>,
    /// Those that are read, and the number of `stored`.
    disks: Vec<Vec<u8>>,
    first: usize,
    roms: Roms,
    sum: Option<u64>,
    /// Its file stays on the card.
    hard: Option<Hard>,
    own: Option<Own>,
    past: Past,
}

/// The file of an app: of those of `/apps/FOLDER.app` the one that counts.
enum Program {
    /// Still to be looked for.
    New,
    /// It is here. How much memory it needs is still to be asked.
    Found(String, Parts),
    /// So many bytes, what is read of them, and the sum of that.
    Reads(OwnData, usize, Vec<u8>, Sha256),
    /// Whose is it?
    Asks(OwnData, Vec<u8>, Sum),
    /// `None`: the kernel has it, see `BuiltIn`.
    There(Option<Loaded>),
}

/// A program from a file.
struct Loaded {
    program: Vec<u8>,
    own: OwnData,
    /// `None`: it is Flyback's own.
    by: Option<Author>,
}

/// The data that an app has in its file.
struct OwnData {
    path: String,
    /// As in `Own`.
    volume: u32,
    whose: u64,
    at: u64,
    len: u64,
}

impl Program {
    /// The next piece. An error is for people.
    fn poll(&mut self, system: System, shelf: &mut Shelf) -> Poll<Result<(), String>> {
        const PIECE: usize = 16 << 10;
        match self {
            Program::There(_) => return Poll::Ready(Ok(())),
            Program::New => {
                *self = match ready!(shelf.app(system.folder())) {
                    Ok(Some(file)) if file.fits.is_ok() => Program::Found(file.path, file.parts),
                    _ if system.is_built_in() => Program::There(None),
                    Ok(Some(file)) => {
                        let why = shelf.remark(system.folder()).or_else(|| file.fits.err().map(|e| e.to_string()));
                        return Poll::Ready(Err(why.unwrap_or_default()));
                    }
                    _ => return Poll::Ready(Err(shelf.remark(system.folder()).unwrap_or_default())),
                };
            }
            Program::Found(path, parts) => {
                *self = match ready!(shelf.find(User::Play, path)) {
                    Ok(_) if heap::for_files().is_empty() && system.is_built_in() => Program::There(None),
                    Ok(_) if heap::for_files().is_empty() => return Poll::Ready(Err("this kernel has no guards, so it runs no apps from files".to_string())),
                    Ok(found) => {
                        let (len, (at, own)) = (parts.program, parts.own);
                        if len + LARGEST > heap::kernel_free() {
                            return Poll::Ready(Err("too little memory is free".to_string()));
                        }
                        let (volume, whose) = (shelf.volume(path), shelf.whose(&found, path));
                        Program::Reads(OwnData { path: core::mem::take(path), volume, whose, at, len: own }, len, Vec::with_capacity(len), Sha256::new())
                    }
                    Err(why) => return Poll::Ready(Err(format!("{path}: {why}"))),
                };
            }
            Program::Reads(own, len, data, sum) => {
                let path = &own.path;
                let mut piece = [0; PIECE];
                let n = PIECE.min(*len - data.len());
                let got = match ready!(shelf.at(User::Play, path, |t, p| t.read(p, data.len() as u64, &mut piece[..n]))) {
                    Ok(got) => got,
                    Err(why) => return Poll::Ready(Err(format!("{path}: {why}"))),
                };
                data.extend_from_slice(&piece[..got]);
                sum.update(&piece[..got]);
                if got == 0 || data.len() == *len {
                    println!("{path} read");
                    let Program::Reads(own, _, data, sum) = core::mem::replace(self, Program::New) else { return Poll::Pending };
                    *self = Program::Asks(own, data, sum.finalize().into());
                }
            }
            Program::Asks(_, _, sum) => {
                let is_ours = !system.is_other() && ready!(shelf.is_ours(system.name(), sum));
                let Program::Asks(own, program, sum) = core::mem::replace(self, Program::New) else { return Poll::Pending };
                let by = (!is_ours).then(|| Author { name: system.other().map_or("unknown", |o| o.author).to_string(), sum });
                if let Some(by) = &by {
                    println!("{}: by others ({:?}), {}", own.path, by.name, trust::hex(&sum));
                }
                *self = Program::There(Some(Loaded { program, own, by }));
            }
        }
        Poll::Pending
    }
}

/// Where a guest may go. `program`: of one from a file.
fn rooms(system: System, program: &Program) -> Range<usize> {
    match program {
        Program::There(Some(there)) if !(system.is_modest() && AppHead::read(&there.program).is_ok_and(|h| h.small)) => heap::for_files(),
        _ => 0..heap::guests(),
    }
}

/// What there is on the card of a game that starts, one after the other.
enum Past {
    /// What the buttons do in all games of its system.
    Buttons,
    Options,
    /// The beginning of each of its states.
    Heads(Reading),
    /// One of those for going on, and the one before if that is damaged.
    Auto(u8, Reading, Option<u8>),
    /// The one that somebody has chosen.
    Chosen(Reading),
    /// What it goes on from.
    There(Option<Arc<Vec<u8>>>),
}

/// The image of a hard disk (`Ending::whole` is false).
struct Hard {
    /// Where to look for it, as long as only its place is known.
    finder: Option<Finder>,
    path: String,
}

/// What a machine has on the card while it runs.
#[derive(Clone)]
struct Own {
    path: String,
    /// The stick that it is on, see `Shelf::volume`. When that was pulled out the machine doesn't know any more what is there.
    volume: u32,
    /// The number of the game: that of this file as it is. Somebody else may put another one in its place, which has another number.
    whose: u64,
    journal: String,
    /// What the journal says of it.
    note: String,
}

/// What is to be started.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    /// In the list, as long as it isn't read again.
    Listed(GameId),
    File(String),
    /// It has no file.
    App(System),
    /// One that is open already.
    Open(u32),
}

/// A game behind the one in front: it stands still between two pictures.
struct Parked {
    id: u32,
    choice: Option<Choice>,
    title: String,
    system: System,
    /// `None`: its machine had to make room, or was never whole; its state is on the card.
    bench: Option<Box<Bench>>,
    shown: Option<Arc<flyback_home::Picture>>,
    memory: Memory,
    mode: Option<Mode>,
    stored: Stored,
    inside: Option<Inside>,
    drives: Drives,
    screen: Option<&'static str>,
    asking: Option<Asking>,
    frame: u32,
    swapped: bool,
    period: u64,
    /// Its path, if it is known already.
    last: Option<Last>,
    /// Its state on the card is older than its machine.
    altered: bool,
    /// Core 1 makes this one.
    keeping: Option<Keep>,
    /// It was pulled away, so it is behind the shell, until that is in front.
    sunk: bool,
    /// Nobody sees it any more: it goes as soon as its state is on its way to the card.
    closing: bool,
}

/// Somebody wants the game in front to go on from a state on the card.
struct Back {
    slot: Slot,
    /// From the menu, which is told if that can't be. Others ask for it themselves.
    menu: bool,
    done: Option<bool>,
}

/// A game that is open, for whoever lists them.
pub struct Opened<'a> {
    pub id: u32,
    pub title: &'a str,
    pub system: System,
    /// Sum of its file.
    pub game: u64,
    /// Not only on the card.
    pub whole: bool,
    /// Where its machine is.
    pub room: Option<usize>,
    /// For a person.
    pub state: &'static str,
}

/// The game that was played last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Last {
    pub title: String,
    pub path: String,
    /// Sum of its file: its states have it, too.
    pub game: u64,
}

/// Of the settings that are to be written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NotesFolder {
    Unknown,
    Missing,
    Made,
}

/// On the card: title, path, sum.
const LAST: &str = "/saves/last.txt";

/// Finds the path of a game: the list knows only where it lies.
pub struct Finder {
    folders: Vec<String>,
    stored: Stored,
}

impl Finder {
    pub fn new(system: System, stored: Stored, shelf: &Shelf) -> Self {
        Self { folders: vec![format!("{}/games/{}", shelf.root(stored.volume).unwrap_or_default(), system.folder())], stored }
    }

    /// `None`: it isn't there.
    pub fn poll(&mut self, shelf: &mut Shelf) -> Poll<Option<String>> {
        let Some(folder) = self.folders.last() else { return Poll::Ready(None) };
        let list = core::task::ready!(shelf.list(User::Play, folder));
        let folder = self.folders.pop().unwrap_or_default();
        for found in list.unwrap_or_default() {
            let path = format!("{folder}/{}", found.entry.name);
            if found.entry.kind == flyback_home::Kind::Folder {
                // More than anybody has: a damaged card.
                if self.folders.len() < 1000 && path.len() < 500 {
                    self.folders.push(path);
                }
            } else if Stored::new(found.cluster, found.size()).on(self.stored.volume) == self.stored {
                return Poll::Ready(Some(path));
            }
        }
        Poll::Pending
    }
}

/// The number of the image of a hard disk. Our own writing changes nothing of it, nor does another time zone.
/// `identity`: see `Shelf::identity`, which has a `whose`, too, for whoever has only a path.
pub fn whose(found: &flyback_files::Found, identity: u64) -> u64 {
    emu::sum(format!("{} {} {} {}", found.entry.name.to_lowercase(), found.cluster, found.stamp, found.entry.size).as_bytes()) ^ identity
}

impl Hard {
    /// The disks beside it that are to be loaded, and what the machine has on the card.
    fn poll(&mut self, system: System, shelf: &mut Shelf) -> Poll<Result<(Vec<Stored>, Own), String>> {
        if let Some(finder) = &mut self.finder {
            let Some(path) = core::task::ready!(finder.poll(shelf)) else { return Poll::Ready(Err("it isn't on the card any more".to_string())) };
            (self.path, self.finder) = (path, None);
        }
        let (folder, name) = self.path.rsplit_once('/').unwrap_or(("", &self.path));
        let folder_or_root = if folder.is_empty() { "/" } else { folder };
        let list = core::task::ready!(shelf.list(User::Play, folder_or_root)).map_err(|why| why.to_string())?;
        let volume = shelf.volume(&self.path);
        // Others are damaged, or something else: they aren't in the way of the hard disk.
        let usual = emu::blank_disk(system, None).map(|d| d.len() as u64);
        let is_disk = |name: &str| system.endings().iter().any(|e| e.disk && emu::has_ending(name, e.name));
        let disks = list.iter().filter(|f| Some(f.entry.size) == usual && is_disk(&f.entry.name)).take(BESIDE).map(|f| Stored::new(f.cluster, f.size()).on(volume));
        let Some(found) = list.iter().find(|f| f.entry.name.eq_ignore_ascii_case(name)) else { return Poll::Ready(Err("it isn't on the card any more".to_string())) };
        let whose = shelf.whose(found, &self.path);
        // Beside its states, which go by the same number.
        let journal = format!("{:08X}.LOG", whose as u32 ^ (whose >> 32) as u32);
        let path = format!("{folder}/{}", found.entry.name);
        Poll::Ready(Ok((disks.collect(), Own { note: sweep::note(found, &path), path, volume, whose, journal })))
    }
}

/// What is known of the last game, on the card and here.
#[derive(Default)]
struct Lasts {
    known: Option<Last>,
    /// Somebody asked for it, and whether it was read.
    asked: Cell<bool>,
    read: bool,
    finder: Option<Finder>,
    /// To be written.
    new: bool,
    no_folder: bool,
}

/// A file that can be started.
struct Chosen {
    title: String,
    system: System,
    /// With the right ending.
    name: String,
    stored: Stored,
    /// All disks of its game in their order, or nothing if it is the only one.
    disks: Vec<Stored>,
    /// Of a .zip: its path, and the file in it if one was named.
    zip: Option<(String, Option<String>)>,
}

/// What there is of the game that is wanted.
enum Found {
    /// It isn't known yet, or its files are being read.
    Nothing,
    /// It is open, at this place.
    Parked(usize),
    /// Why it can't be started.
    Not(String),
}

enum Stage {
    Idle,
    Files(Box<Files>),
    /// Core 1 builds the machine.
    Building,
    Running,
    /// Core 1 may still have to finish its picture.
    Ending,
}

/// For the menu, and for whoever has the TV set after the game.
pub enum Event {
    /// True: where somebody stopped.
    Started(bool),
    /// It didn't start, or its system says that it can't go on.
    Failed(String),
    /// Its machine is gone; the state before is still on the card.
    Crashed(String),
    Ended,
    /// The state of this number can't be loaded; the game goes on.
    NotLoaded(u8),
}

#[derive(Default)]
struct Stats {
    pictures: u32,
    took: u64,
    fetched: u64,
    longest: u64,
    /// Vsyncs at which core 1 hadn't finished the picture before.
    late: u32,
    /// Pictures that weren't drawn when the vsync came that they were made for: the one before stayed.
    missed: u32,
}

enum Drawing {
    None,
    /// Page, next line, mode the page is for.
    Lines(usize, usize, Mode),
    /// By the graphics chip.
    Chip(usize, Mode),
}

pub struct Play {
    /// Nothing may start: what it saves would be missed by whoever copies all of it.
    pub held: bool,
    stage: Stage,
    /// How loud disk drives are in all games that don't say something else, one of `emu::DRIVE_SOUNDS`.
    pub drive_sound: usize,
    /// Of the game in front, and the last one given away.
    id: u32,
    ids: u32,
    /// The others that are open, the one used last at the end.
    parked: Vec<Parked>,
    /// The game in front stays open when another one comes.
    parks: bool,
    /// Somebody has chosen it by its file, not one that is open: an app begins there then, wherever it was the last time.
    anew: bool,
    /// Ctrl+Alt+Del went to a machine that may be hung.
    chord: bool,
    /// Without a state on the card: nobody shall wait.
    quick: bool,
    /// The one in front is being pulled away, for the wanted one.
    sinks: bool,
    /// Memory of the game in front.
    room: usize,
    /// To be started next.
    wanted: Option<Choice>,
    /// The file that is wanted, while the others of its game are looked for.
    beside: Option<(String, flyback_files::Found)>,
    /// A path that no file has by itself: it may lead into a .zip.
    no_file: Option<String>,
    /// The state for it, if not that where it stopped.
    from: Option<Slot>,
    /// The same, read from the card, for one that is open: its number, and nothing if it can't be read.
    from_file: Option<(u8, Option<Arc<Vec<u8>>>)>,
    back: Option<Back>,
    /// A state that is read: its folder and name.
    reading: Option<(&'static str, String, Reading)>,
    game: Option<Choice>,
    title: String,
    /// Of the game in front, or the one before.
    system: System,
    /// `None` while core 1 has it.
    bench: Option<Box<Bench>>,
    /// The last picture, not drawn yet if `fresh`.
    picture: Shot,
    size: (usize, usize),
    fit: Fit,
    fresh: bool,
    drawing: Drawing,
    /// The picture that `drawing` is about, and its size: until it is done the next one may have come, and nobody may draw into this one.
    drawn: (Shot, (usize, usize)),
    pace: Pace,
    rush: Rush,
    /// The mode before the game.
    before: Option<Mode>,
    hands: Hands,
    /// What the buttons do in all games of a system, as soon as one was started, with the lines that nobody understands.
    layouts: Vec<Common>,
    /// Pictures of later, if somebody wants them.
    ahead: Ahead,
    was_ahead: (u32, bool),
    /// The one that is being loaded was open, and had to make room.
    goes_on: bool,
    #[cfg(feature = "test-keys")]
    lag: lag::Lag,
    /// Autofire was switched with Select: on which button, and what it is now.
    turbo: Option<(usize, Bind)>,
    failed: bool,
    began: u64,
    /// Its machine is still at the start, or loads: no state is kept yet.
    loads: bool,
    stats: Stats,
    memory: Memory,
    /// The mode made for it.
    mode: Option<Mode>,
    /// Somebody looks at something else; the TV set is free as soon as `before` is `None`.
    frozen: bool,
    song: song::Song,
    /// Grows with every picture.
    frame: u32,
    /// A copy of the last picture for others.
    copy: RefCell<Option<(u32, Arc<flyback_home::Picture>)>>,
    /// Somebody wants to ask something, but core 1 is busy or the next picture goes first.
    asked: bool,
    /// Whoever asks goes before the picture in this turn.
    granted: bool,
    questions: Vec<Question>,
    /// Time that core 0 has spent with them in this turn.
    spent: u64,
    /// Somebody is in the menu.
    paused: bool,
    /// When core 1 last got something for the game in front, and whether a person was told that nothing comes of it.
    given: u64,
    silent: bool,
    /// When somebody wanted to leave it.
    left: Option<u64>,
    slow: Slow,
    /// There is a real one: only then its speed says something.
    on_display: bool,
    /// For a person.
    told: Option<String>,
    /// It was given a state to go on from.
    has_past: bool,
    /// Modes that the guest has wanted, as a time: see `SCREEN_US`.
    screens: u64,
    stored: Stored,
    /// If it came out of a .zip.
    inside: Option<Inside>,
    /// What became of the last start.
    result: Option<Result<(), String>>,
    last: Lasts,
    drives: Drives,
    /// Drive and disk, as soon as core 1 has done its picture.
    insert: Option<(usize, Option<usize>)>,
    /// The mode that the machine wants.
    screen: Option<&'static str>,
    /// What the game wants of the card.
    asking: Option<Asking>,
    /// Settings of games on their way to the card: file and text.
    notes: Vec<(String, String)>,
    notes_folder: NotesFolder,
    /// When the last ones were written.
    noted: u64,
    #[cfg(feature = "test-keys")]
    pub seen: lace::Seen,
    /// Why the last one crashed, for the shell.
    crash: Option<String>,
    /// The last one that somebody has killed.
    killed: Option<u32>,
    /// How long it may still write.
    ending: Option<u64>,
    /// Those of the app in front.
    pub calls: Calls,
    /// What is printed on the person's keys.
    pub keyboard: flyback_app::Layout,
    /// So often it has heard since its last picture that nothing has come.
    idle: u32,
    /// Its next picture has waited a turn for its call.
    lets: bool,
    /// What the overlay tells, as long as somebody looks.
    counts: Option<Box<tally::Counts>>,
    /// Words for this app, until it hears them.
    words: Option<(System, String)>,
    gifts: gifts::Gifts,
}

/// A wish on its way through the card.
struct Asking {
    wish: Wish,
    /// What was read of it.
    data: Vec<u8>,
    /// Bytes of it that are written.
    done: usize,
    /// Until core 1 has time for it.
    answer: Option<Told>,
    /// The file is still the one that was started.
    same: bool,
    /// Before a new journal is made, and the journals of other open machines.
    sweep: Option<(Sweep, Vec<String>)>,
    /// Its part of the journal is on its way.
    ticket: Option<u32>,
    pass: Pass,
    steps: Steps,
}

/// A state that a command wants in one of the places.
#[derive(Clone, Copy, Default)]
enum Command {
    #[default]
    None,
    Wanted(u8),
    /// Core 1 is at it.
    Making(u8),
    /// It is on its way to the card, or there is none.
    Made(u8, bool),
}

/// What is known and wanted of the states of the game.
#[derive(Default)]
struct Memory {
    options: Vec<usize>,
    /// What the buttons of the controllers do in this game, if it isn't what they do in all of its system.
    buttons: Layer,
    /// Lines of its settings that nobody here understands: they stay.
    strange: String,
    /// Of each button: the last autofire that it had.
    rates: [u8; BUTTONS.len()],
    /// Sum of the game's file.
    game: u64,
    own: Option<Own>,
    /// `None`: it has none, see `BuiltIn`.
    data: Option<OwnData>,
    /// For questions about what it may do.
    caller: Caller,
    /// Blocks for a state that it goes on from: the largest there are.
    room: usize,
    folder: &'static str,
    disk: bool,
    states: States,
    /// Of the newest one.
    number: u32,
    /// Which of the two for going on is the newest.
    auto: u8,
    /// The state before the last loading or reset, as a file.
    undo: Option<Arc<Vec<u8>>>,
    /// What a command wants, and when it last asked for it.
    command: (Command, u64),
    /// To be made as soon as core 1 has time.
    keep: Option<Keep>,
    /// To be loaded once the one before is kept.
    restore: Option<(u8, Arc<Vec<u8>>)>,
    /// When the last one for going on was made.
    since: u64,
    /// The menu was open in the last turn.
    paused: bool,
    /// Core 1 loads the state of this number.
    loading: Option<u8>,
    /// The last one of this game is made.
    last: bool,
    /// Of its pictures, if they are only halves.
    fields: Fields,
    /// The next start is a reset, with a new disk or this one.
    reset: Option<Option<Vec<u8>>>,
    new_disk: Option<bool>,
}

impl Memory {
    /// A state that goes before the next picture: a person waits for it, or it has waited for long enough because every picture is late.
    fn is_urgent(&self) -> bool {
        match self.keep {
            Some(Keep::Auto) => time::micros() > self.since + KEEP_US + 1_000_000,
            None => self.restore.is_some() || self.is_wanted(),
            _ => true,
        }
    }

    fn is_wanted(&self) -> bool {
        matches!(self.command.0, Command::Wanted(_))
    }

    /// Nothing is to be made or loaded.
    fn is_content(&self) -> bool {
        self.keep.is_none() && self.restore.is_none() && !self.is_wanted()
    }

    /// Whoever wants a state of it hears that there is none.
    fn give_up(&mut self) {
        if let Command::Wanted(n) | Command::Making(n) = self.command.0 {
            self.command.0 = Command::Made(n, false);
        }
    }

    /// The one that a command wants is made now.
    fn take_wanted(&mut self) -> Option<Keep> {
        let Command::Wanted(n) = self.command.0 else { return None };
        self.command.0 = Command::Making(n);
        Some(Keep::Asked(n))
    }

    fn file_name(&self, slot: Slot) -> String {
        slot.file_name(self.game)
    }

    /// Its settings go by the name of a hard disk, by the contents of others.
    fn settings(&self) -> u64 {
        self.own.as_ref().map_or(self.game, Own::name)
    }

    /// Of the game with this sum from here on, and what is to be read of it.
    fn begin(&mut self, system: System, game: u64, own: Option<Own>) -> Reading {
        let folder = system.name();
        let before = core::mem::take(self);
        *self = Self { game, own, folder, room: (system.about().state_kb << 10) / BLOCK, options: before.options, buttons: before.buttons, strange: before.strange, ..Self::default() };
        if before.game == game {
            (self.undo, self.states[0]) = (before.undo, before.states[0].clone());
            // It hadn't even begun when somebody reset it.
            self.reset = before.reset.or(before.new_disk.map(|_| None));
        }
        Reading::new(folder, Slot::all().map(|s| self.file_name(s)), false)
    }

    /// Takes the beginning of all states. Returns which of those for going on is the newest, and the other one.
    fn look(&mut self, files: Vec<Option<Vec<u8>>>) -> [Option<u8>; 2] {
        let mut autos = [None; 2];
        for (slot, data) in Slot::all().zip(&files) {
            let Some((data, head)) = data.as_ref().and_then(|d| Some((d, head(d)?))).filter(|(_, h)| h.game == self.game) else { continue };
            self.number = self.number.max(head.number);
            match slot {
                Slot::Auto(n) => autos[n as usize] = Some(head.number),
                Slot::Own(n) => self.states[n as usize] = Some(saved(&head, data)),
            }
        }
        self.auto = (autos[1] > autos[0]) as u8;
        println!("{} states of the game {:016x}", files.iter().flatten().count(), self.game);
        [self.auto, 1 - self.auto].map(|n| autos[n as usize].map(|_| n))
    }

    fn read_auto(&self, n: u8) -> Reading {
        Reading::new(self.folder, [self.file_name(Slot::Auto(n))], true)
    }

    fn head(&mut self, title: &str) -> Head {
        self.number += 1;
        Head { game: self.game, number: self.number, time: date::now(), title: title.to_string(), state: 0 }
    }

    /// Takes what core 1 has made.
    fn kept(&mut self, keep: Keep, file: Arc<Vec<u8>>, shelf: &mut Shelf) {
        let head = head(&file);
        if let Keep::Asked(n) = keep {
            let made = head.as_ref().is_some_and(|h| h.state > 0);
            self.command.0 = Command::Made(n, made);
            if !made {
                return;
            }
        }
        let Some(head) = head else {
            println!("no state of {:016x}: its memory is too full, or there is no room for the file", self.game);
            return;
        };
        match keep {
            Keep::Auto => {
                self.auto = 1 - self.auto;
                shelf.save(self.folder, self.file_name(Slot::Auto(self.auto)), file, self.room, None);
            }
            Keep::Own(n) | Keep::Asked(n) => {
                self.states[n as usize] = Some(saved(&head, &file));
                shelf.save(self.folder, self.file_name(Slot::Own(n)), file, 0, Some(n).filter(|_| matches!(keep, Keep::Own(_))));
            }
            Keep::Undo => {
                self.states[0] = Some(saved(&head, &file));
                self.undo = Some(file);
            }
        }
    }
}

fn saved(head: &Head, file: &[u8]) -> Saved {
    Saved { number: head.number, time: head.time, picture: thumb(file).map(Arc::new) }
}

impl Play {
    pub fn new() -> Self {
        Self {
            held: false,
            drive_sound: emu::DRIVE_SOUND_STANDARD,
            stage: Stage::Idle, id: 0, ids: 0, parked: Vec::new(), parks: false, anew: false, chord: false, quick: false, sinks: false, room: 0, wanted: None, beside: None, no_file: None, inside: None, from: None, game: None, title: String::new(), system: System::ALL[0], bench: None, picture: Shot::None, size: (0, 0), fit: Fit::default(), fresh: false, drawing: Drawing::None, drawn: (Shot::None, (0, 0)),
            pace: Pace::default(), rush: Rush::default(), before: None, hands: Hands::default(), layouts: Vec::new(), ahead: Ahead::default(), was_ahead: (0, false), goes_on: false, #[cfg(feature = "test-keys")] lag: Default::default(), turbo: None, failed: false, began: 0, loads: false, stats: Stats::default(), memory: Memory::default(),
            mode: None, frozen: false, song: song::Song::default(), frame: 0, copy: RefCell::new(None), asked: false, stored: Stored::default(), result: None, last: Lasts::default(), drives: Drives::default(), insert: None, screen: None, asking: None, notes: Vec::new(), notes_folder: NotesFolder::Unknown, noted: 0, crash: None, killed: None, ending: None,
            #[cfg(feature = "test-keys")]
            seen: lace::Seen::default(),
            granted: false, lets: false, questions: Vec::new(), spent: 0, paused: false, given: 0, silent: false, left: None, slow: Slow::default(), on_display: false, told: None, has_past: false, screens: 0, from_file: None, back: None, reading: None, calls: Calls::default(), keyboard: flyback_app::Layout::German, idle: 0, counts: None, words: None, gifts: gifts::Gifts::default(),
        }
    }

    /// The game in place of the one that runs, if there is one.
    pub fn start(&mut self, game: GameId) {
        self.choose(Choice::Listed(game), None);
    }

    /// The same for any file. It goes on where somebody stopped, or `from` one of its states. `result` tells what became of it.
    pub fn start_file(&mut self, path: &str, from: Option<Slot>) {
        let app = emu::app_of(path).and_then(System::alone);
        self.choose(app.map_or_else(|| Choice::File(path.to_string()), Choice::App), from);
    }

    /// The app with these words, a link for example. One that is open already comes to the front and hears them there.
    pub fn start_words(&mut self, app: System, words: &str) {
        let front = (self.runs() && self.system == app).then_some(self.id);
        let open = front.or_else(|| self.parked.iter().rev().find(|p| p.system == app && !p.closing).map(|p| p.id));
        if !open.is_some_and(|id| self.bring(id, None)) {
            self.choose(Choice::App(app), None);
        }
        self.words = Some((app, words.to_string()));
    }

    /// Words for an app that was open already, between two pictures. They are no answer to what it waits for.
    fn say_words(&mut self) {
        if let Some(bench) = self.bench.as_mut().filter(|b| b.whole && b.told.is_none())
            && !self.frozen
            && let Some((_, words)) = self.words.take_if(|(app, _)| *app == self.system)
        {
            bench.told = Some(Told::Words(words));
        }
    }

    fn choose(&mut self, choice: Choice, from: Option<Slot>) {
        let runs = self.runs();
        if self.game.as_ref() != Some(&choice) {
            self.memory.new_disk = None;
        }
        self.anew = from.is_none() && !matches!(choice, Choice::Open(_));
        // They were for whoever was to come before.
        self.words = None;
        self.chord = false;
        // It may be another file by now.
        self.beside = None;
        (self.wanted, self.from, self.from_file, self.result, self.quick, self.sinks, self.began) = (Some(choice), from, None, None, false, false, time::micros());
        self.wind_up();
        // One that is reset has nothing to stay open for, nor one that isn't whole yet.
        self.parks = (runs || self.parks) && self.memory.new_disk.is_none();
    }

    /// Whether anything is open, or being opened.
    pub fn has_any(&self) -> bool {
        !matches!(self.stage, Stage::Idle) || self.wanted.is_some() || !self.parked.is_empty()
    }

    /// Whether something that is open, or being opened, is on the stick with this mount.
    pub fn uses(&self, mount: u32, shelf: &Shelf) -> bool {
        // The states of all of them go to the home.
        if shelf.home().mount() == Some(mount) && self.has_any() {
            return true;
        }
        let is_there = |c: &Option<Choice>| matches!(c, Some(Choice::File(path)) if shelf.volume(path) == mount);
        let is_on = |stored: &Stored, own: &Option<Own>, choice: &Option<Choice>| stored.volume == mount || own.as_ref().is_some_and(|o| o.volume == mount) || is_there(choice);
        !matches!(self.stage, Stage::Idle) && is_on(&self.stored, &self.memory.own, &self.game) || is_there(&self.wanted) || self.parked.iter().any(|p| is_on(&p.stored, &p.memory.own, &p.choice))
            || matches!(self.wanted, Some(Choice::Listed(_)))
    }

    /// Whether one that is open, or being opened, has this file as its own. `whose`: see `Own`, if it is known.
    pub fn has_open(&self, path: &str, whose: Option<u64>) -> bool {
        let is_it = |p: &str| p.eq_ignore_ascii_case(path);
        let has = |own: &Option<Own>, choice: &Option<Choice>| own.as_ref().is_some_and(|o| is_it(&o.path) || Some(o.whose) == whose) || matches!(choice, Some(Choice::File(p)) if is_it(p));
        !matches!(self.stage, Stage::Idle) && has(&self.memory.own, &self.game) || has(&None, &self.wanted) || self.parked.iter().any(|p| has(&p.memory.own, &p.choice))
    }

    /// All open games, the one in front first and then the one used last.
    pub fn opened(&self) -> impl Iterator<Item = Opened<'_>> {
        let state = if self.silent { "hangs" } else if self.frozen && !self.plays_on() { "frozen" } else { "running" };
        let front = self.runs().then_some(Opened { id: self.id, title: &self.title, system: self.system, game: self.memory.game, whole: true, room: Some(self.room), state });
        front.into_iter().chain(self.parked.iter().rev().filter(|p| !p.closing).map(|p| Opened { id: p.id, title: &p.title, system: p.system, game: p.memory.game, whole: p.bench.is_some(), room: p.bench.as_ref().map(|b| b.room), state: if p.bench.is_some() { "frozen" } else { "stored" } }))
    }

    /// What is open and in memory, so that one can go there at once.
    pub fn at_hand(&self) -> Vec<u32> {
        let front = self.runs().then_some(self.id);
        self.parked.iter().filter(|p| p.bench.is_some() && !p.closing).map(|p| p.id).chain(front).collect()
    }

    /// Something else is about to come.
    pub fn is_choosing(&self) -> bool {
        self.wanted.is_some()
    }

    /// At once to one of those.
    pub fn jump(&mut self, id: u32) {
        if self.runs() && id == self.id {
            self.go_on();
        } else {
            self.choose(Choice::Open(id), None);
            self.quick = true;
        }
    }

    /// The open game that is right behind the shell, if that is in front, or behind the game in front; `None`: there the shell is. All of them lie
    /// upon each other: whatever comes to the front leaves the order of the others as it is, only what is pulled away goes behind the shell.
    pub fn behind(&self) -> Option<u32> {
        if self.runs() && self.frozen {
            return Some(self.id);
        }
        self.parked.iter().rev().find(|p| !p.closing && !p.sunk && p.shown.is_some()).map(|p| p.id)
    }

    /// An open game comes to the front, and the one that was there was pulled away.
    pub fn come(&mut self, id: u32) {
        if self.runs() && id == self.id {
            self.go_on();
        } else if let Some(p) = self.parked.iter().find(|p| p.id == id && !p.closing) {
            let (whole, sinks) = (p.bench.is_some(), self.runs() && !self.frozen);
            self.choose(Choice::Open(id), None);
            (self.quick, self.sinks) = (whole, sinks);
        }
    }

    /// The last picture of an open game.
    pub fn picture_of(&self, id: u32) -> Option<Arc<flyback_home::Picture>> {
        if self.runs() && id == self.id { self.shown() } else { self.parked.iter().find(|p| p.id == id)?.shown.clone() }
    }

    /// Brings an open game to the front, where it goes on. `result` tells what became of it. False: there is none.
    pub fn bring(&mut self, id: u32, from: Option<Slot>) -> bool {
        if self.runs() && id == self.id {
            self.go_on();
            self.result = Some(Ok(()));
            return true;
        }
        let there = self.parked.iter().any(|p| p.id == id && !p.closing);
        if there {
            self.choose(Choice::Open(id), from);
        }
        there
    }

    /// Ends an open game. What it has reached is on the card, or gets there.
    pub fn close(&mut self, id: u32) -> bool {
        if self.runs() && id == self.id {
            self.end();
            return true;
        }
        let Some(at) = self.parked.iter().position(|p| p.id == id && !p.closing) else { return false };
        self.shut(at);
        true
    }

    /// Ends an open game at once and keeps nothing of it, also if core 1 never comes back from it. False: there is no such one.
    pub fn kill(&mut self, id: u32) -> Poll<bool> {
        self.fetch_answer();
        // Core 1 answers something about this one, or about another, which has nothing to do with it.
        let asked = self.questions.iter().find(|q| matches!(q.reply, Reply::Waits)).map(|q| q.id);
        if self.runs() && id == self.id {
            self.killed = Some(id);
            let Some(bench) = &mut self.bench else {
                if asked.is_none() {
                    cores::hurry(0);
                }
                return Poll::Pending;
            };
            println!("game: {} was killed", self.title);
            bench.kept = None;
            (self.memory.keep, self.memory.restore, self.memory.loading, self.insert) = (None, None, None, None);
            self.memory.give_up();
            // What it wrote to its hard disk still gets there.
            self.memory.last = true;
            self.end();
            return Poll::Ready(true);
        }
        let Some(p) = self.parked.iter_mut().find(|p| p.id == id && !p.closing) else { return Poll::Ready(self.killed == Some(id)) };
        self.killed = Some(id);
        (p.altered, p.keeping) = (false, None);
        p.memory.give_up();
        if asked == Some(id) {
            cores::hurry(0);
            return Poll::Pending;
        }
        println!("game: {} was killed behind the others", p.title);
        p.closing = true;
        self.sweep_closed();
        Poll::Ready(true)
    }

    fn shut(&mut self, at: usize) {
        let p = &mut self.parked[at];
        if p.memory.is_wanted() {
            p.memory.command.0 = Command::None;
        }
        self.parked[at].closing = true;
        self.sweep_closed();
    }

    /// Those that are closed go once there is nothing left to be kept of them.
    fn sweep_closed(&mut self) {
        self.parked.retain(|p| !p.closing || !p.is_kept());
    }

    /// Before something is written into the machine of an open game.
    pub fn alter(&mut self, id: u32) {
        if let Some(p) = self.parked.iter_mut().find(|p| p.id == id) {
            p.altered = true;
        }
    }

    /// Before a restart: nothing begins any more, the game in front ends, and what was written into the others goes to their states. `is_done`
    /// tells when.
    pub fn finish(&mut self) {
        self.wanted = None;
        self.end();
    }

    /// Nothing runs, not even its end, and nothing is left to be brought to the card.
    pub fn is_done(&self) -> bool {
        self.is_over() && self.wanted.is_none() && self.notes.is_empty() && self.parked.iter().all(Parked::is_kept)
    }

    /// The state of the next parked game that needs a new one. Without `all` only of those that are to go. Call in every turn: core 1 makes them,
    /// one after the other.
    fn keep_parked(&mut self, all: bool, shelf: &mut Shelf) {
        // Whoever is to go to the front reads his own state first: until then none of those that had to make room is read for a command.
        let reads = self.wanted.is_none() && self.back.is_none();
        let waits = |p: &Parked| p.bench.is_none() && p.memory.is_wanted() && !reads;
        if let Some(p) = self.parked.iter().find(|p| p.keeping.is_some() || !p.is_kept() && !waits(p) && (all || p.closing || p.memory.is_wanted())) {
            self.keep_one(p.id, shelf);
            self.sweep_closed();
        }
    }

    fn keep_one(&mut self, id: u32, shelf: &mut Shelf) {
        const WHAT: &str = "state";
        let Some(at) = self.parked.iter().position(|p| p.id == id) else { return };
        if self.parked[at].keeping.is_none() {
            // Its machine had to make room: what is on the card is its last state.
            if self.parked[at].bench.is_none() && self.parked[at].memory.is_wanted() {
                let m = &self.parked[at].memory;
                let Poll::Ready(file) = self.state_file(m.folder, Slot::Auto(m.auto), m.game, shelf) else { return };
                let m = &mut self.parked[at].memory;
                if let Some(keep) = m.take_wanted() {
                    m.kept(keep, file.unwrap_or_default(), shelf);
                }
                return;
            }
            if !cores::is_free() {
                return;
            }
            let p = &mut self.parked[at];
            let Some(Bench { room, whole: true, side, video: Some(video), .. }) = p.bench.as_deref() else {
                // There is nothing to be made, and nobody may wait for it.
                p.altered = false;
                if let Some(Keep::Asked(n)) = p.memory.take_wanted() {
                    p.memory.command.0 = Command::Made(n, false);
                }
                return;
            };
            let (room, side, video) = (*room, *side, *video);
            let head = p.memory.head(&p.title);
            let keep = p.memory.take_wanted().unwrap_or(Keep::Auto);
            // What a person keeps doesn't count for going on.
            p.altered &= keep != Keep::Auto;
            p.keeping = Some(keep);
            // The next picture that core 1 makes there chooses its side again.
            self.put(User::Play, id, room, WHAT, || tell(&Ask::State), move |mut answer| match bool::get(&mut answer)? {
                true => answer.slice(MOST_STATE).map(|state| packed(&head, heap::drawn(room, side, video.width * video.height), video.width, state)),
                false => Some(Vec::new()),
            });
        }
        if let Some(Poll::Ready(file)) = self.reply::<Vec<u8>>(User::Play, id, WHAT) {
            let p = &mut self.parked[at];
            let keep = p.keeping.take().unwrap_or(Keep::Auto);
            if let Some(file) = file {
                p.memory.kept(keep, Arc::new(file), shelf);
            }
        }
    }

    /// Lets core 1 answer this. It must be free, and nobody have asked the same.
    fn put<K: 'static>(&mut self, user: User, id: u32, room: usize, what: &str, tell: impl Fn() -> &'static [u8] + 'static, take: impl Fn(Bytes) -> Option<K> + 'static) {
        self.fetch_answer();
        let begin = time::micros();
        self.pace.is_away();
        cores::ask::<BuiltIn, K>(room, tell, take);
        self.questions.push(Question { user, id, what: what.to_string(), last: begin, reply: Reply::Waits });
        cores::wait_a_moment(MOMENT_US);
        self.spent += time::micros() - begin;
    }

    /// The answer to this question, once: `None` if nobody has put it, and in it nothing if the guest has crashed over it. `K` is what its `take` makes.
    fn reply<K: 'static>(&mut self, user: User, id: u32, what: &str) -> Option<Poll<Option<K>>> {
        self.fetch_answer();
        let at = self.questions.iter().position(|q| q.user == user && q.id == id && q.what == what)?;
        self.questions[at].last = time::micros();
        if matches!(self.questions[at].reply, Reply::Waits) {
            return Some(Poll::Pending);
        }
        Some(Poll::Ready(match self.questions.swap_remove(at).reply {
            Reply::Is(answer) => answer.downcast().ok().map(|answer| *answer),
            _ => None,
        }))
    }

    /// Notes what core 1 has answered: from then on whatever it does is something else.
    fn fetch_answer(&mut self) {
        if cores::busy() || cores::has_failed() {
            return;
        }
        if let Some(question) = self.questions.iter_mut().find(|q| matches!(q.reply, Reply::Waits)) {
            question.reply = cores::answer().map_or(Reply::Crashed, Reply::Is);
        }
    }

    /// Whether somebody else than this module may ask something now. A picture that is due goes first, but every second time it waits.
    fn may_ask(&mut self) -> bool {
        self.fetch_answer();
        let due = self.runs() && !self.rests() && self.pace.begins_within(ASKING_US, time::micros());
        let may = (!due || self.granted) && self.spent < ASKING_US && cores::is_free();
        self.asked |= !may;
        may
    }

    /// Before core 1 gets something for the game in front: whether somebody who asks goes first.
    fn yields(&mut self) -> bool {
        self.granted = core::mem::take(&mut self.asked) && !self.granted;
        self.granted
    }

    /// Before core 1 gets something for the game in front: whether its call goes first, which `network` answers at the end of this turn. For one turn only.
    fn lets_call(&mut self) -> bool {
        let waits = self.bench.as_ref().is_some_and(|b| b.told.is_none() && b.wish.as_ref().is_some_and(|w| w.is_call()));
        self.lets = waits && !self.lets;
        self.lets
    }

    /// The game in front, for its next piece of work. Core 1 must be free.
    fn give(&mut self, bench: Box<Bench>, patience: u64) {
        self.fetch_answer();
        self.given = time::micros();
        give(bench, patience);
    }

    /// Core 0 has stopped a guest: the one that was asked something, or the one in front.
    fn guest_crashed(&mut self, why: String, audio: &mut Audio) -> Option<Event> {
        let asked = self.questions.iter_mut().find(|q| matches!(q.reply, Reply::Waits)).map(|q| {
            q.reply = Reply::Crashed;
            q.id
        });
        cores::forget_question();
        match asked.and_then(|id| self.parked.iter().position(|p| p.id == id)) {
            Some(at) => {
                self.parked_crashed(at, &why);
                None
            }
            // It was ended while core 1 was still with it.
            None if asked.is_some_and(|id| id != self.id) => None,
            None => {
                let event = self.crashed(why, audio);
                // Somebody wanted that.
                let killed = self.killed == Some(self.id);
                if killed {
                    println!("game: {} was killed", self.title);
                    self.crash = None;
                }
                Some(event).filter(|_| !killed)
            }
        }
    }

    /// The one in front had nothing to do with it. Its place in the list stays, as if it had made room.
    fn parked_crashed(&mut self, at: usize, why: &str) {
        let parked = &mut self.parked[at];
        println!("game: {} crashed behind the others: {why}", parked.title);
        crate::audio::tell(flyback_synth::Event::Crash);
        (parked.altered, parked.keeping) = (false, None);
        parked.memory.give_up();
        if let Some(bench) = parked.bench.take() {
            clear_away(bench.room, Some(bench));
        }
        self.sweep_closed();
    }

    /// How many of those behind have a machine.
    fn whole_ones(&self) -> usize {
        self.parked.iter().filter(|p| p.bench.is_some()).count()
    }

    /// A free one of these rooms, if there is one.
    fn free_room(&self, mut rooms: Range<usize>) -> Option<usize> {
        let used = |room: usize| self.parked.iter().any(|p| p.bench.as_ref().is_some_and(|b| b.room == room));
        rooms.find(|r| !used(*r)).filter(|_| self.whole_ones() < heap::GUESTS)
    }

    /// Memory for another game. The one that nobody has used for longest makes room, once its state is on its way to the card. `None`: ask again in
    /// the next turn.
    fn find_room(&mut self, rooms: Range<usize>, shelf: &mut Shelf) -> Option<usize> {
        if let Some(room) = self.free_room(rooms.clone()) {
            return Some(room);
        }
        // With as many as there may be any of them will do, otherwise one that has such a room.
        let any = self.whole_ones() >= heap::GUESTS;
        let fits = |p: &Parked| p.bench.as_ref().is_some_and(|b| any || rooms.contains(&b.room));
        let at = self.parked.iter().position(fits)?;
        if !self.parked[at].is_kept() {
            self.keep_one(self.parked[at].id, shelf);
        }
        // It may have crashed over it, and closed ones go.
        let p = self.parked.iter_mut().find(|p| fits(p)).filter(|p| p.is_kept())?;
        println!("{} makes room, its state is on the card", p.title);
        p.bench = None;
        self.free_room(rooms)
    }

    /// The last picture becomes the kernel's own: from here on somebody else may get the room it is of.
    fn keep_shown(&mut self) -> Option<Arc<flyback_home::Picture>> {
        let shown = self.shown();
        self.picture = shown.clone().map_or(Shot::None, Shot::Kept);
        shown
    }

    /// The game in front stays as it is, behind the others.
    fn park(&mut self, altered: bool) {
        let last = self.last.known.clone().filter(|l| self.last.finder.is_none() && l.game == self.memory.game);
        let shown = self.keep_shown();
        let Some(mut bench) = self.bench.take() else { return };
        // Without more pictures its last state would never become a file: another one is made as a whole.
        let altered = bench.later.stop() || altered;
        self.rush.forget();
        (self.ahead, self.was_ahead) = (Ahead::default(), (0, false));
        println!("{} stays open, {} KB; {} others", self.title, heap::guest_used(self.room) >> 10, self.parked.len());
        self.parked.push(Parked {
            id: self.id, choice: self.game.take(), title: core::mem::take(&mut self.title), system: self.system, bench: Some(bench), shown, memory: core::mem::take(&mut self.memory), mode: self.mode, stored: self.stored, inside: self.inside.take(),
            drives: self.drives, screen: self.screen, asking: self.asking.take(), frame: self.frame, swapped: self.hands.swapped, period: self.pace.machine, last, altered, keeping: None, sunk: core::mem::take(&mut self.sinks), closing: false,
        });
        // The first ones have made room long ago.
        if self.parked.len() > MOST_OPEN
            && let Some(at) = self.parked.iter().position(|p| p.bench.is_none())
        {
            self.parked.remove(at);
        }
    }

    /// The parked game at this place goes on in front.
    fn unpark(&mut self, at: usize, shelf: &Shelf, keys: &Keys, display: &mut Display, picture: &mut Picture, audio: &mut Audio) -> Option<Event> {
        let p = self.parked.remove(at);
        self.room = p.bench.as_ref().map_or(0, |b| b.room);
        (self.id, self.game, self.title, self.system, self.bench) = (p.id, p.choice, p.title, p.system, p.bench);
        (self.memory, self.mode, self.stored, self.inside) = (p.memory, p.mode, p.stored, p.inside);
        (self.drives, self.screen, self.asking, self.insert) = (p.drives, p.screen, p.asking, None);
        self.hands.swapped = p.swapped;
        // Others count by it whether there is a new picture.
        self.frame = self.frame.max(p.frame) + 1;
        (self.pace.machine, self.pace.display) = (p.period, 0);
        if let Some(shown) = p.shown {
            self.size = (shown.width, shown.height);
            self.picture = Shot::Kept(shown);
        }
        self.take_tv(keys, display, picture, audio);
        (self.fresh, self.failed, self.stats) = (!self.picture.pixels().is_empty(), false, Stats::default());
        (self.silent, self.slow) = (false, Slow::default());
        (self.frozen, self.asked, self.stage) = (false, false, Stage::Running);
        (self.memory.last, self.memory.paused) = (false, false);
        if !p.altered {
            self.memory.since = time::micros();
        }
        self.result = Some(match self.from_file.take() {
            None => Ok(()),
            Some((_, None)) => Err("the state can't be read".to_string()),
            Some((n, Some(file))) => {
                (self.memory.restore, self.memory.keep) = (Some((n, file)), Some(Keep::Undo));
                Ok(())
            }
        });
        match (&self.game, p.last) {
            (_, Some(last)) => self.note_last(last.path),
            (Some(Choice::File(path)), _) => self.note_last(path.clone()),
            (Some(Choice::App(system)), _) => self.note_last(format!("/apps/{}", system.folder())),
            _ => self.last.finder = Some(self.finder(shelf)),
        }
        println!("{} goes on, {} us after the key", self.title, time::micros() - self.began);
        Some(Event::Started(true))
    }

    /// Once after a start: `Ok` when the game runs.
    pub fn result(&mut self) -> Option<Result<(), String>> {
        self.result.take()
    }

    pub fn reset(&mut self, new_disk: bool) {
        if let Some(game) = self.game.clone() {
            self.memory.new_disk = Some(new_disk);
            self.choose(game, None);
        }
    }

    /// Ctrl+Alt+Del with this one in front: an imitated machine starts from the beginning. False: it is an app of Flyback's own, which has none.
    pub fn chord(&mut self) -> bool {
        if self.system.about().app {
            return false;
        }
        if self.system == System::Pc {
            // It has the keys already, and its BIOS or its system does what it does on a real one. Only if that doesn't start again ...
            self.chord = !self.is_changing();
        } else if !self.is_changing() {
            println!("{}: reset by Ctrl+Alt+Del", self.title);
            self.reset(false);
        }
        true
    }

    /// 1 to 8.
    pub fn save(&mut self, n: u8) {
        if (1..=OWN).contains(&n) {
            self.memory.keep = Some(Keep::Own(n));
        }
    }

    /// Keeps the state of an open game in a place from 1 to 8, as `save` does for the one in front. It stays where it is. Ready when that is on the
    /// card; until then the same has to be asked again.
    pub fn save_of(&mut self, id: u32, n: u8, shelf: &Shelf) -> Answer<()> {
        if !(1..=OWN).contains(&n) {
            return Poll::Ready(Err(Fault::NotFound));
        }
        if self.is_changing() {
            return Poll::Pending;
        }
        let front = self.runs() && self.id == id;
        let memory = match self.parked.iter_mut().find(|p| p.id == id && !p.closing) {
            Some(p) => &mut p.memory,
            None if front => &mut self.memory,
            None => return Poll::Ready(Err(Fault::NoGuest)),
        };
        let (now, name) = (time::micros(), memory.file_name(Slot::Own(n)));
        let last = core::mem::replace(&mut memory.command.1, now);
        match memory.command.0 {
            // An answer that nobody waits for any more was for somebody else.
            Command::Made(k, _) if k != n || now > last + LEFT_US => memory.command.0 = Command::Wanted(n),
            Command::None => memory.command.0 = Command::Wanted(n),
            Command::Wanted(_) | Command::Making(_) => {}
            Command::Made(_, false) => {
                memory.command.0 = Command::None;
                return Poll::Ready(Err(Fault::Other("there is no state of it".to_string())));
            }
            Command::Made(_, true) => {
                let done = ready!(shelf.is_saved(&name));
                memory.command.0 = Command::None;
                if done.is_err() {
                    memory.states[n as usize] = None;
                }
                return Poll::Ready(done);
            }
        }
        Poll::Pending
    }

    /// 0: the one before the last loading. `NotLoaded` tells if it can't be read.
    pub fn load(&mut self, n: u8) {
        let done = (n == 0).then(|| self.go_on_from(0, self.memory.undo.clone()));
        self.back = Some(Back { slot: Slot::Own(n), menu: true, done }).filter(|b| b.done != Some(true));
    }

    /// Goes on from one of the running game's states, also from those that the menu doesn't show. False: it can't be read.
    pub fn go_back(&mut self, slot: Slot) -> Poll<bool> {
        match &self.back {
            Some(Back { slot: s, menu: false, done: Some(done) }) if *s == slot => {
                let done = *done;
                self.back = None;
                return Poll::Ready(done);
            }
            Some(Back { done: None, .. }) => {}
            _ => self.back = Some(Back { slot, menu: false, done: None }),
        }
        Poll::Pending
    }

    /// The one that is running keeps what it was at first. False: there is no such file.
    fn go_on_from(&mut self, n: u8, file: Option<Arc<Vec<u8>>>) -> bool {
        let Some(file) = file else { return false };
        (self.memory.restore, self.memory.keep) = (Some((n, file)), Some(Keep::Undo));
        true
    }

    /// Reads the state that somebody wants to go back to. An event if the menu does and it can't be.
    fn read_back(&mut self, shelf: &mut Shelf) -> Option<Event> {
        let Back { slot, menu, done } = self.back.as_ref()?;
        let (slot, menu, mut done) = (*slot, *menu, *done);
        if done.is_none() {
            let Poll::Ready(file) = self.state_file(self.memory.folder, slot, self.memory.game, shelf) else { return None };
            done = Some(self.go_on_from(number(slot), file));
        }
        self.back = (!menu).then_some(Back { slot, menu, done });
        (menu && done == Some(false)).then_some(Event::NotLoaded(number(slot)))
    }

    /// A state of a game from the card, if it is whole. The same has to be asked again until there is an answer.
    fn state_file(&mut self, folder: &'static str, slot: Slot, game: u64, shelf: &mut Shelf) -> Poll<Option<Arc<Vec<u8>>>> {
        let name = slot.file_name(game);
        if self.reading.as_ref().is_none_or(|r| r.0 != folder || r.1 != name) {
            self.reading = Some((folder, name.clone(), Reading::new(folder, [name], true)));
        }
        let Some((.., reading)) = &mut self.reading else { return Poll::Pending };
        let file = ready!(reading.poll(shelf)).pop().flatten();
        self.reading = None;
        Poll::Ready(file.filter(|f| head(f).is_some_and(|h| h.game == game)).map(Arc::new))
    }

    /// Of the running game, and whether it has a disk.
    pub fn states(&self) -> (&States, bool) {
        (&self.memory.states, self.memory.disk)
    }

    /// The state on the card isn't what was to be there.
    pub fn not_saved(&mut self, n: u8) {
        if let Some(state) = self.memory.states.get_mut(n as usize) {
            *state = None;
        }
    }

    /// The game in front, and not those behind it.
    pub fn end(&mut self) {
        self.parks = false;
        self.wind_up();
    }

    fn wind_up(&mut self) {
        if !matches!(self.stage, Stage::Idle) {
            if !matches!(self.stage, Stage::Ending) {
                self.left = Some(time::micros());
            }
            self.rush.forget();
            (self.ahead, self.was_ahead) = (Ahead::default(), (0, false));
            (self.stage, self.back) = (Stage::Ending, None);
        }
    }

    /// Fast forward and back, for the menu and for what is said about them.
    pub fn rush(&mut self) -> &mut Rush {
        &mut self.rush
    }

    /// Whether it goes on faster than time without a key. `None`: it can't. Songs and pictures have keys of their own for it, and one that draws with
    /// the graphics chip has no time to spare.
    pub fn hurries(&self) -> Option<bool> {
        (!self.system.is_for_files() && !self.system.about().draws).then(|| self.rush.is_kept())
    }

    /// Something that a person should know, once.
    pub fn take_told(&mut self) -> Option<String> {
        self.told.take()
    }

    /// Nothing runs, not even its end.
    pub fn is_over(&self) -> bool {
        matches!(self.stage, Stage::Idle)
    }

    pub fn swap_ports(&mut self) {
        self.hands.swapped ^= true;
    }

    pub fn swapped(&self) -> bool {
        self.hands.swapped
    }

    /// The name of the game that has the TV set.
    pub fn title(&self) -> Option<&str> {
        self.before.map(|_| self.title.as_str())
    }

    /// Of the same one.
    pub fn system_shown(&self) -> System {
        self.system
    }

    /// The path of the file that this app is at, if it is open.
    pub fn file_of(&self, app: System) -> Option<String> {
        let bench = if self.runs() && self.system == app { (&self.bench, &self.game) } else { self.parked.iter().find(|p| p.system == app && !p.closing).map(|p| (&p.bench, &p.choice))? };
        let Some(Choice::File(path)) = bench.1 else { return None };
        Some(at_file(path, bench.0.as_ref().and_then(|b| b.now.file.as_deref())))
    }

    /// Nothing runs, and nothing is about to.
    fn is_shell_in_front(&self) -> bool {
        matches!(self.stage, Stage::Idle) && self.wanted.is_none()
    }

    fn runs(&self) -> bool {
        matches!(self.stage, Stage::Running)
    }

    /// Stops the running game between two pictures and gives the TV set back, until `go_on`.
    pub fn freeze(&mut self) {
        self.frozen = self.runs();
    }

    /// The state that is made by itself, now: `slow` never becomes a file before `on`. Otherwise only whether there is one that isn't a file yet.
    /// `None`: core 1 is busy.
    #[cfg(feature = "test-keys")]
    pub fn keep_now(&mut self, how: &str) -> Option<bool> {
        let later = &mut self.bench.as_mut()?.later;
        if let "" | "slow" | "on" = how {
            later.stands = how == "slow";
        }
        if let "" | "slow" = how {
            self.memory.keep = Some(Keep::Auto);
        }
        Some(later.is_packing())
    }

    /// False: nothing runs.
    pub fn go_on(&mut self) -> bool {
        self.frozen &= !self.runs();
        self.runs()
    }

    /// Title, whether it is frozen, and the number of the last picture.
    pub fn guest(&self) -> Option<(&str, bool, u32)> {
        self.runs().then_some((self.title.as_str(), self.frozen, self.frame))
    }

    /// The number of the program that has the screen: none while the shell is before it.
    pub fn front(&self) -> Option<u32> {
        (self.runs() && !self.frozen).then_some(self.id)
    }

    /// See `System::has_super`.
    pub fn has_super(&self) -> bool {
        self.system().is_some_and(System::has_super)
    }

    pub fn system(&self) -> Option<System> {
        self.runs().then_some(self.system)
    }

    /// Sum of the running game's file.
    pub fn sum(&self) -> Option<u64> {
        self.runs().then_some(self.memory.game)
    }

    /// Between two games, or after the last one.
    pub fn is_changing(&self) -> bool {
        self.wanted.is_some() || !matches!(self.stage, Stage::Idle | Stage::Running)
    }

    /// The last picture there was, also of one that has ended.
    pub fn shown(&self) -> Option<Arc<flyback_home::Picture>> {
        let (width, height) = self.size;
        if let Shot::Kept(picture) = &self.picture {
            return Some(picture.clone());
        }
        let pixels = self.picture.pixels();
        if pixels.len() != width * height || pixels.is_empty() {
            return None;
        }
        let mut copy = self.copy.borrow_mut();
        if copy.as_ref().is_none_or(|(frame, _)| *frame != self.frame) {
            *copy = Some((self.frame, Arc::new(flyback_home::Picture { width, height, pixels: pixels.to_vec() })));
        }
        copy.as_ref().map(|(_, picture)| picture.clone())
    }

    /// Looks into the machine, or changes something there, between two pictures. `what` tells this question from all others of this user: the same has
    /// to be asked again until there is an answer. `T` is what `Look` says of it.
    pub fn inside<T: Answered + 'static>(&mut self, user: User, id: u32, what: &str, look: ask::Look) -> Answer<T> {
        // By its path the next one may be meant now, which nobody has asked.
        self.fetch_answer();
        if let Some(at) = self.questions.iter().position(|q| q.user == user && q.what == what && matches!(q.reply, Reply::Crashed)) {
            self.questions.swap_remove(at);
            return Poll::Ready(Err(Fault::NoGuest));
        }
        let answer = match self.reply(user, id, what) {
            Some(reply) => ready!(reply),
            None => {
                let room = ready!(self.room_of(id))?;
                if !self.may_ask() {
                    return Poll::Pending;
                }
                let mut told = Vec::new();
                Ask::Look(look).put(&mut told);
                self.put(user, id, room, what, move || heap::tell(told.len(), |out| out.extend_from_slice(&told)), |answer| answer.whole::<Option<Answer<T>>>());
                ready!(self.reply(user, id, what).unwrap_or(Poll::Pending))
            }
        };
        answer.flatten().unwrap_or(Poll::Ready(Err(Fault::NoGuest)))
    }

    /// Where the machine of an open game is, once core 1 doesn't compute a picture of it.
    fn room_of(&mut self, id: u32) -> Answer<usize> {
        if !self.runs() || id != self.id {
            let Some(parked) = self.parked.iter().find(|p| p.id == id && !p.closing) else { return Poll::Ready(Err(Fault::NoGuest)) };
            return Poll::Ready(parked.bench.as_ref().map(|b| b.room).ok_or_else(|| Fault::Other(format!("{} is on the card: open it first", parked.title))));
        }
        // An answer of core 1 may be in it that isn't looked at yet.
        if self.bench.is_none() {
            self.bench = take();
        }
        match &self.bench {
            Some(bench) => Poll::Ready(if bench.whole { Ok(bench.room) } else { Err(Fault::NoGuest) }),
            None => {
                self.asked = true;
                Poll::Pending
            }
        }
    }

    /// Why the last game crashed, once.
    pub fn take_crash(&mut self) -> Option<String> {
        self.crash.take()
    }

    /// Core 0 has stopped it. Its picture and the TV set are given back as at every end, only without a last state.
    fn crashed(&mut self, why: String, audio: &mut Audio) -> Event {
        let used = heap::guest_used(self.room);
        self.keep_shown();
        clear_away(self.room, self.bench.take());
        self.parks = false;
        let what = if self.killed == Some(self.id) { "was stopped to end it" } else { "crashed" };
        println!("game: {} {what}: {why}; {} KB of memory wiped, {} KB are the kernel's", self.title, used >> 10, heap::kernel_used() >> 10);
        audio.silence();
        (self.memory.keep, self.memory.restore, self.memory.loading, self.insert, self.asking) = (None, None, None, None, None);
        self.memory.last = true;
        if matches!(self.stage, Stage::Building) {
            self.result = Some(Err(format!("crashed: {why}")));
        } else {
            self.crash = Some(why.clone());
        }
        (self.stage, self.back) = (Stage::Ending, None);
        Event::Crashed(why)
    }

    /// The drives of the running game; `None` if there is nothing to change.
    pub fn drives(&self) -> Option<Drives> {
        let mut drives = self.drives;
        if let Some((drive, disk)) = self.insert {
            // It is taken out of any other one.
            drives.inside.iter_mut().filter(|d| disk.is_some() && **d == disk).for_each(|d| *d = None);
            drives.inside[drive] = disk;
        }
        Some(drives).filter(|d| self.runs() && d.count > 0 && (d.disks > 1 || d.count > 1 || d.disks > 0 && self.memory.own.is_some()))
    }

    /// Another disk, or none, also into a frozen game. False: there is no such one.
    pub fn insert(&mut self, drive: usize, disk: Option<usize>) -> bool {
        let there = self.drives().is_some_and(|d| drive < d.count && disk.is_none_or(|n| n < d.disks) && (disk.is_some() || d.count > 1));
        if there {
            self.insert = Some((drive, disk));
        }
        there
    }

    /// What can be set for the running game, and which value holds from the next start on.
    pub fn options(&self) -> impl Iterator<Item = (&'static emu::Choice, usize)> {
        let all = if self.runs() { self.system.options() } else { &[] };
        all.iter().zip(&self.memory.options).map(|(c, now)| (c, *now))
    }

    /// False: there is no such one.
    pub fn set_option(&mut self, i: usize, value: usize) -> bool {
        let there = self.options().nth(i).is_some_and(|(c, _)| value < c.values.len());
        if there {
            self.memory.options[i] = value;
            if self.system.run_ahead() == Some(i) {
                // Tried anew, also if there was no time for it.
                self.ahead = Ahead::default();
            }
            self.note_settings();
        }
        there
    }

    /// The same for all that make it one of its system's machines.
    pub fn set_machine(&mut self, machine: usize) {
        let Some(machine) = self.system.machines().get(machine) else { return };
        for (i, value) in machine.places(self.system.options().iter()) {
            self.set_option(i, value);
        }
    }

    /// Everything that is set for the game in front.
    fn note_settings(&mut self) {
        let mut text = String::new();
        // Also those that are as usual: that may change some day.
        self.options().for_each(|(c, now)| text += &format!("{} {}\n", c.name, c.values[now]));
        // Never fails.
        _ = self.memory.buttons.write(self.system, &mut text);
        text += &self.memory.strange;
        self.note(options_file(self.system, self.memory.settings()), text);
    }

    fn note(&mut self, path: String, text: String) {
        self.notes.retain(|(p, _)| *p != path);
        self.notes.push((path, text));
    }

    /// What the buttons of the controllers do in the running game; `None`: that can't be changed.
    pub fn layout(&self) -> Option<Layout> {
        (self.runs() && !self.system.about().functions.is_empty()).then(|| self.buttons())
    }

    fn buttons(&self) -> Layout {
        let all = self.common().map_or(Layer::default(), |c| c.buttons);
        Layout { all, game: self.memory.buttons }
    }

    /// In this game, or in all of its system. It holds at once.
    pub fn set_button(&mut self, all: bool, button: usize, bind: Bind) {
        let Some(mut layout) = self.layout().filter(|_| button < BUTTONS.len()) else { return };
        layout.set(self.system, all, button, bind);
        if bind.auto > 0 {
            self.memory.rates[button] = bind.auto;
        }
        self.lay_out(all, layout);
    }

    /// All buttons as if nobody had said anything: in this game what holds in all of them, or in those as it was from the beginning.
    pub fn reset_buttons(&mut self, all: bool) {
        let Some(mut layout) = self.layout() else { return };
        if all { layout.all = Layer::default() } else { layout.game = Layer::default() }
        self.lay_out(all, layout);
    }

    fn lay_out(&mut self, all: bool, layout: Layout) {
        let system = self.system;
        if !all {
            self.memory.buttons = layout.game;
            self.memory.strange = without(&self.memory.strange, &layout.game);
            return self.note_settings();
        }
        // It was made when the game was loaded.
        let Some(common) = self.layouts.iter_mut().find(|c| c.system == system) else { return };
        common.buttons = layout.all;
        common.strange = without(&common.strange, &layout.all);
        self.note_common();
    }

    fn common(&self) -> Option<&Common> {
        self.layouts.iter().find(|c| c.system == self.system)
    }

    fn note_common(&mut self) {
        let Some(common) = self.common() else { return };
        let mut text = String::new();
        for (choice, value) in emu::FOR_ALL.iter().zip(common.set).filter(|(_, value)| *value > 0) {
            text += &format!("{} {}\n", choice.name, choice.values[1 + value]);
        }
        _ = common.buttons.write(self.system, &mut text);
        text += &common.strange;
        self.note(layout_file(self.system), text);
    }

    /// What holds of each of `FOR_ALL` in all games of the system in front that don't say something else. `None`: that can't be.
    pub fn for_all(&self) -> [Option<usize>; emu::FOR_ALL.len()] {
        core::array::from_fn(|which| self.system.for_all(which).filter(|_| self.runs()).and(self.common()).map(|c| c.set[which]))
    }

    /// It holds at once.
    pub fn set_for_all(&mut self, which: usize, value: usize) {
        let system = self.system;
        if self.for_all()[which].is_some() && let Some(common) = self.layouts.iter_mut().find(|c| c.system == system) {
            common.set[which] = value.min(emu::FOR_ALL[which].values.len() - 2);
            if emu::FOR_ALL[which].name == emu::RUN_AHEAD.name {
                self.ahead = Ahead::default();
            }
            self.note_common();
        }
    }

    /// Which of its words holds in this game, but for the first one. `None`: the system doesn't have this option.
    fn holds(&self, choice: &emu::Choice) -> Option<usize> {
        let which = emu::FOR_ALL.iter().position(|c| c.name == choice.name)?;
        let own = self.memory.options.get(self.system.for_all(which)?).copied().unwrap_or(0);
        Some(own.checked_sub(1).unwrap_or_else(|| self.common().map_or(0, |c| c.set[which])))
    }

    /// What is wanted for the next picture, and whether it isn't done only for a recording: that gets the pictures that belong to its sound.
    fn pictures_ahead(&self) -> (u32, bool) {
        let Some(set) = self.holds(&emu::RUN_AHEAD) else { return (0, false) };
        let wanted = self.ahead.wanted(set);
        if record::taken().is_some() { (0, wanted > 0) } else { (wanted, false) }
    }

    /// Select and one of the buttons: its autofire on or off, as it was last.
    fn switch_turbo(&mut self, pressed: u32) {
        let Some(layout) = self.layout() else { return };
        for button in (0..BUTTONS.len()).filter(|b| pressed >> b & 1 != 0) {
            let now = layout.get(self.system, false, button);
            if now.does != buttons::Does::Nothing {
                self.memory.rates[button] = if now.auto > 0 { now.auto } else { self.memory.rates[button] };
                let auto = match (now.auto, self.memory.rates[button]) { (1.., _) => 0, (0, 0) => buttons::RATE, (0, last) => last };
                self.set_button(false, button, Bind { auto, ..now });
            }
            self.turbo = Some((button, self.buttons().get(self.system, false, button)));
        }
    }

    pub fn take_turbo(&mut self) -> Option<(usize, Bind)> {
        self.turbo.take()
    }

    /// Writes settings of games to the card.
    fn write_notes(&mut self, shelf: &mut Shelf) {
        let Some((path, text)) = self.notes.first() else { return };
        if self.notes_folder == NotesFolder::Unknown && time::micros() < self.noted + NOTES_US {
            return;
        }
        let (folder, name) = path.rsplit_once('/').unwrap_or_default();
        if self.notes_folder == NotesFolder::Missing {
            // Before the first state there is none. The file is made with it, empty.
            let place = format!("{}/{name}", card::saves_folder(folder.rsplit('/').next().unwrap_or("")));
            let made = match shelf.home().is_disk() {
                true => shelf.make_saves(User::Notes, folder.rsplit('/').next().unwrap_or("")).is_ready(),
                false => shelf.tree(User::Notes, |t| t.reserve(&place, 0)).is_ready(),
            };
            if made {
                self.notes_folder = NotesFolder::Made;
                shelf.changed(folder);
            }
            return;
        }
        match shelf.at(User::Notes, path, |t, p| t.write(p, 0, text.as_bytes())) {
            Poll::Pending => return,
            Poll::Ready(Err(Fault::NotFound)) if self.notes_folder == NotesFolder::Unknown => {
                self.notes_folder = NotesFolder::Missing;
                return;
            }
            Poll::Ready(Err(why)) => println!("settings of a game not written to {folder}: {why}"),
            Poll::Ready(Ok(())) => shelf.settle_later(),
        }
        (self.notes_folder, self.noted) = (NotesFolder::Unknown, time::micros());
        self.notes.remove(0);
    }

    /// `None`: not known yet.
    fn read_notes(&self, path: &str, shelf: &mut Shelf) -> Option<String> {
        if let Some((_, text)) = self.notes.iter().find(|(p, _)| p == path) {
            return Some(text.clone());
        }
        let mut data = vec![0; NOTES];
        let Poll::Ready(read) = shelf.at(User::Notes, path, |t, p| t.read(p, 0, &mut data)) else { return None };
        data.truncate(read.unwrap_or(0));
        Some(String::from_utf8(data).unwrap_or_default())
    }

    /// `None`: not known yet. Its options, what is on its buttons, and the lines that nobody understands.
    fn read_options(&self, system: System, game: u64, shelf: &mut Shelf) -> Option<(Vec<usize>, Layer, String)> {
        let mut all: Vec<usize> = system.standard().collect();
        if all.is_empty() && system.about().functions.is_empty() {
            return Some((all, Layer::default(), String::new()));
        }
        let text = self.read_notes(&options_file(system, game), shelf)?;
        let is_option = |line: &str| {
            let (name, value) = line.split_once(' ').unwrap_or((line, ""));
            let Some(i) = system.options().iter().position(|o| o.name == name) else { return false };
            if let Some(value) = system.options()[i].values.iter().position(|v| *v == value) {
                all[i] = value;
            }
            true
        };
        let (layer, strange) = read_layer(system, &text, is_option);
        Some((all, layer, strange))
    }

    /// The network for the app in front, with an answer at once. Call in every turn.
    pub fn network(&mut self, net: &mut dyn Net, door: &mut Door) {
        let now = time::micros();
        self.calls.notes.drain(..).for_each(|n| println!("{n}"));
        if !self.runs() || self.frozen && !self.plays_on() {
            return self.calls.end(net, door);
        }
        self.calls.poll(net, door, &self.memory.caller, now);
        Pass::poll(self.asking.as_mut().map(|a| &mut a.pass), door, now);
        let Some(bench) = self.bench.as_mut().filter(|b| b.told.is_none()) else { return };
        let Some(wish) = bench.wish.take_if(|w| w.is_call()) else { return };
        let calls = &mut self.calls;
        let told = match wish {
            _ if !self.system.may_call() && !self.system.has_modem() => Told::Failed("it has no use for the network".to_string()),
            Wish::Call { .. } | Wish::Secure { .. } if !self.system.may_call() => Told::Failed("it has no use for the network".to_string()),
            Wish::Call { host, port } => calls.call(&host, port, false, now).map_or_else(Told::Failed, Told::Call),
            Wish::Secure { host, port } => calls.call(&host, port, true, now).map_or_else(Told::Failed, Told::Call),
            Wish::Say { call, data } => Told::Said(calls.send(net, call, &data, now)),
            Wish::Take { call, len } => {
                let (data, state) = calls.take(net, call, len, now);
                Told::Taken(data, state)
            }
            Wish::HangUp(call) => {
                calls.hang_up(net, call);
                Told::HungUp
            }
            _ => return,
        };
        self.idle += (matches!(&told, Told::Said(0)) || matches!(&told, Told::Taken(data, _) if data.is_empty())) as u32;
        bench.told = Some(told);
    }

    /// What an app has noted.
    fn own_notes(&self, shelf: &mut Shelf) -> Poll<Told> {
        let path = notes_file(self.system, &self.memory.caller);
        // The last ones may still be on their way.
        if let Some((_, text)) = self.notes.iter().find(|(p, _)| *p == path) {
            return Poll::Ready(Told::Notes(text.clone()));
        }
        let mut data = vec![0; emu::PIECE];
        Poll::Ready(match ready!(shelf.tree(User::Guest, |t| t.read(&path, 0, &mut data))) {
            Ok(n) => Told::Notes(String::from_utf8_lossy(&data[..n]).into_owned()),
            Err(Fault::NotFound) => Told::Notes(String::new()),
            Err(why) => Told::Failed(why.to_string()),
        })
    }

    /// The modem of a machine has dialled: who that is stands in the list of `dial`, or it is an address.
    fn dial(&mut self, number: &str, shelf: &mut Shelf) -> Poll<Told> {
        if !self.system.has_modem() {
            return Poll::Ready(Told::Failed("it has no modem".to_string()));
        }
        let mut list = vec![0; emu::PIECE];
        let read = ready!(shelf.tree(User::Guest, |t| t.read(places::DIAL, 0, &mut list)));
        // Without a list there are still addresses.
        let list = String::from_utf8_lossy(&list[..read.unwrap_or(0)]);
        let (to, listed) = match Book::read(&list).find(number) {
            Dialled::Listed(to) => (to, true),
            Dialled::Typed(to) => (to, false),
            Dialled::Wrong => return Poll::Ready(Told::Failed(emu::WRONG_NUMBER.to_string())),
        };
        Poll::Ready(self.calls.dial(&to.host, to.port, listed, time::micros()).map_or_else(Told::Failed, Told::Call))
    }

    /// The card for the game itself, a piece in every turn.
    fn serve(&mut self, shelf: &mut Shelf) {
        // The card is asked while core 1 computes, and the answer goes in between two pictures.
        if let Some(bench) = &mut self.bench
            && self.asking.is_none()
            && bench.told.is_none()
            && let Some(wish) = bench.wish.take_if(|w| !w.is_call())
        {
            let sweep = (wish == Wish::Journal).then(|| (Sweep::default(), self.parked.iter().filter_map(|p| Some(p.memory.own.as_ref()?.journal.clone())).collect()));
            let pass = Pass::of(&wish, self.system, &self.memory.caller);
            self.asking = Some(Asking { wish, data: Vec::new(), done: 0, answer: None, same: false, sweep, ticket: None, pass, steps: Steps::default() });
        }
        let of_app = match self.asking.as_mut().filter(|a| a.answer.is_none()).map(|a| &mut a.wish) {
            Some(Wish::Time) => Some(Poll::Ready(Told::Time { now: date::now(), zone: date::zone().offset(date::now()) as i32 })),
            Some(Wish::Layout) => Some(Poll::Ready(Told::Layout(self.keyboard))),
            Some(Wish::Noise) => {
                let mut noise = [0; emu::NOISE];
                Some(Poll::Ready(if crate::rng::fill(&mut noise) { Told::Noise(noise) } else { Told::Failed("the chip gives no random numbers".to_string()) }))
            }
            Some(Wish::Notes) => Some(self.own_notes(shelf)),
            Some(Wish::Give { .. }) => Some(self.hand_over(shelf)),
            Some(Wish::Colours) => Some(Poll::Ready(match self.system.other() {
                Some(o) if o.uses.colours => {
                    let of = flyback_term::colour;
                    Told::Colours { back: flyback_term::GROUND, text: of(Ink::Normal), dim: of(Ink::Dim), link: of(Ink::Bright), accent: of(Ink::Normal) }
                }
                _ => Told::Failed("app.txt doesn't say \"uses: colours\"".to_string()),
            })),
            Some(Wish::Knows) => Some(Poll::Ready(match self.system.other() {
                Some(o) if o.uses.give => Told::Knows(System::sure_endings()),
                _ => Told::Failed("app.txt doesn't say \"uses: give\"".to_string()),
            })),
            Some(Wish::Dial(number)) => {
                let number = core::mem::take(number);
                let answer = self.dial(&number, shelf);
                if answer.is_pending()
                    && let Some(Asking { wish: Wish::Dial(n), .. }) = &mut self.asking
                {
                    *n = number;
                }
                Some(answer)
            }
            Some(Wish::Note(text)) => {
                let (path, text) = (notes_file(self.system, &self.memory.caller), core::mem::take(text));
                self.notes.retain(|(p, _)| *p != path);
                self.notes.push((path, text));
                Some(Poll::Ready(Told::Written))
            }
            _ => None,
        };
        let Some(asking) = &mut self.asking else { return };
        let answer = match &self.game {
            _ if asking.answer.is_some() => Poll::Pending,
            _ if let Some(answer) = of_app => answer,
            _ if matches!(&asking.wish, Wish::Read { file, .. } if file == emu::DATA) => asking.own_data(self.memory.data.as_ref(), shelf),
            // Its place on the card is being looked for.
            Some(Choice::Listed(_)) if self.last.finder.is_some() => return,
            // Somebody is just asked about what is there.
            _ if self.gifts.holds(self.system) && asking.wish.changes() && asking.wish.file().is_some_and(|f| matches!(flyback_app::reach::Reach::of(f), Some(flyback_app::reach::Reach::Own(_)))) => Poll::Ready(Told::Failed("a file is still being handed over".to_string())),
            Some(choice) if self.system.about().app => {
                let given = if let Choice::File(path) = choice { path.rsplit_once('/') } else { None };
                asking.app_file(given, self.system, &self.memory.caller, shelf)
            }
            Some(Choice::File(path)) => asking.poll(path.rsplit_once('/').unwrap_or(("", path)).0, self.system, &self.memory, shelf),
            _ => Poll::Ready(Told::Failed("it has no folder".to_string())),
        };
        if let Poll::Ready(told) = answer {
            asking.answer = Some(told);
        }
        if let Some(bench) = &mut self.bench
            && bench.told.is_none()
            && let Some(told) = asking.answer.take()
        {
            (bench.told, self.asking) = (Some(told), None);
        }
    }

    /// Whether the game in front has its file on the card and writes to it.
    pub fn has_own(&self) -> bool {
        self.memory.own.is_some() && !self.is_over()
    }

    /// Without pictures: what it wants of the card goes on until it wants nothing. True: there is more to do.
    fn settle(&mut self, shelf: &mut Shelf) -> bool {
        if cores::has_failed() {
            return false;
        }
        self.serve(shelf);
        // Its state is to be fetched first.
        if self.bench.as_ref().is_some_and(|b| b.kept.is_some()) {
            return false;
        }
        if !cores::is_free() {
            return true;
        }
        let Some(mut bench) = self.bench.take_if(|b| b.whole) else { return false };
        if bench.content || self.asking.is_some() || bench.wish.is_some() {
            let more = !bench.content;
            self.bench = Some(bench);
            return more;
        }
        if self.yields() {
            self.bench = Some(bench);
            return true;
        }
        bench.order = Order::Serve;
        self.give(bench, cores::PATIENCE_US);
        true
    }

    fn change_disk(&mut self) {
        let Some(room) = self.bench.as_ref().filter(|b| b.whole).map(|b| b.room) else { return };
        if let Some((drive, disk)) = self.insert {
            let what = format!("insert {drive} {disk:?}");
            let reply = self.reply(User::Play, self.id, &what).or_else(|| {
                if !cores::is_free() {
                    return None;
                }
                self.put(User::Play, self.id, room, &what, move || tell(&Ask::Insert { drive, disk }), |answer| answer.whole::<Option<(bool, [Option<usize>; DRIVES])>>());
                self.reply(User::Play, self.id, &what)
            });
            // It goes in before the next picture.
            let Some(Poll::Ready(reply)) = reply else { return };
            self.insert = None;
            let Some(Some((done, now))) = reply else { return };
            if let Some(bench) = &mut self.bench {
                bench.now.drives.inside = known(now, bench.now.drives.disks);
            }
            match disk {
                Some(disk) => println!("disk {} of {} {} {}", disk + 1, self.drives.disks, if done { "is in drive" } else { "doesn't go into drive" }, drive + 1),
                None => println!("drive {} is empty", drive + 1),
            }
        }
        if let Some(bench) = &self.bench {
            self.drives = bench.now.drives;
        }
    }

    /// The game that was played last. It may be read from the card first: ask again.
    pub fn last(&self) -> Option<&Last> {
        self.last.asked.set(true);
        self.last.known.as_ref()
    }

    /// Whether that is still to be read from the card.
    pub fn looks_for_last(&self) -> bool {
        self.last.asked.set(true);
        !self.last.read && self.last.known.is_none()
    }

    /// The path of a game that runs, and notes on the card which one was the last. In the background: nobody waits for it.
    fn remember_last(&mut self, shelf: &mut Shelf) {
        let last = &mut self.last;
        if !last.read && (last.new || last.asked.get()) {
            let mut data = [0; 1024];
            let Poll::Ready(read) = shelf.at(User::Play, LAST, |t, p| t.read(p, 0, &mut data)) else { return };
            last.read = true;
            let there = read.ok().and_then(|n| Last::read(&data[..n]));
            if last.known.is_some() {
                last.new &= last.known != there;
            } else {
                last.known = there;
            }
            return;
        }
        if let Some(finder) = &mut last.finder {
            let stored = finder.stored;
            let Poll::Ready(path) = finder.poll(shelf) else { return };
            last.finder = None;
            // From now on also when the list is read again.
            if let Some(path) = path.filter(|_| stored == self.stored && self.runs()).map(|p| self.whole_path(p)) {
                self.game = Some(Choice::File(path.clone()));
                self.note_last(path);
            }
            return;
        }
        let Some(known) = last.known.as_ref().filter(|_| last.new) else { return };
        if last.no_folder {
            if shelf.at(User::Play, "/saves", |t, p| t.make_folder(p)).is_ready() {
                shelf.changed("/saves");
                last.no_folder = false;
            }
            return;
        }
        let text = format!("{}\n{}\n{:016x}\n", known.title, known.path, known.game);
        match shelf.at(User::Play, LAST, |t, p| t.write(p, 0, text.as_bytes())) {
            Poll::Pending => {}
            Poll::Ready(Err(Fault::NotFound)) if !last.no_folder => last.no_folder = true,
            Poll::Ready(done) => {
                last.new = false;
                match done {
                    Ok(()) => shelf.settle_later(),
                    Err(e) => println!("last game not noted: {e}"),
                }
            }
        }
    }

    /// A .zip may lie in the folder of another system than it is for.
    fn finder(&self, shelf: &Shelf) -> Finder {
        let folder = if self.inside.is_some() { String::new() } else { format!("/{}", self.system.folder()) };
        Finder { folders: vec![format!("{}/games{folder}", shelf.root(self.stored.volume).unwrap_or_default())], stored: self.stored }
    }

    /// Of a game in the .zip at `path`: with its name there, by which it is found and its system known.
    fn whole_path(&self, path: String) -> String {
        match &self.inside {
            Some(inside) if in_zip(&path).is_none() => format!("{path}/{}", inside.name),
            _ => path,
        }
    }

    fn note_last(&mut self, path: String) {
        // Whatever is still being looked for was another one.
        self.last.finder = None;
        let new = Last { title: self.title.clone(), path, game: self.memory.game };
        self.last.new |= self.last.known.as_ref() != Some(&new);
        self.last.known = Some(new);
    }

    /// The game's picture on the TV set.
    fn take_tv(&mut self, keys: &Keys, display: &mut Display, picture: &mut Picture, audio: &mut Audio) {
        self.before.get_or_insert(display.mode());
        picture.playing = true;
        audio.music(false);
        if let Some(mode) = self.own_mode().filter(|m| *m != display.mode()) {
            picture.hold(mode, display);
        }
        keys.forget_typed();
        self.hands.begin(keys);
        self.drawing = Drawing::None;
        self.pace.start(display.count());
        if !core::mem::take(&mut self.song.heard) {
            audio.begin();
        }
    }

    /// Call in every turn of the main loop. `paused`: somebody is in the menu.
    #[expect(clippy::too_many_arguments, reason = "all of them belong to the main loop")]
    pub fn poll(
        &mut self, paused: bool, tv: bool, look: Look, keys: &Keys, gpu: &mut Gpu, shelf: &mut Shelf, display: &mut Display, picture: &mut Picture, audio: &mut Audio,
    ) -> Option<Event> {
        if self.bench.is_none() {
            self.bench = take();
        }
        self.fetch_answer();
        let now = time::micros();
        self.questions.retain(|q| matches!(q.reply, Reply::Waits) || now < q.last + LEFT_US);
        (self.spent, self.paused, self.on_display) = (0, paused, display.has_hardware());
        self.sweep_closed();
        self.poll_gifts();
        if self.frozen || self.is_shell_in_front() {
            self.parked.iter_mut().for_each(|p| p.sunk = false);
        }
        audio.is_taken = self.plays_on();
        shelf.careful = self.runs() && (!self.frozen || audio.is_taken);
        crate::sd::be_careful(shelf.careful);
        // First, so that nothing below meets a machine that has just crashed.
        if cores::has_failed() {
            gpu.after_crash();
        }
        if let Some(why) = cores::take_failure()
            && let Some(event) = self.guest_crashed(why, audio)
        {
            return Some(event);
        }
        self.change_disk();
        if let Some(bench) = &mut self.bench
            && bench.now.set != 0
        {
            let (set, options) = (core::mem::take(&mut bench.now.set), bench.now.options);
            options.into_iter().enumerate().filter(|(i, _)| set >> i & 1 != 0).for_each(|(i, value)| _ = value.map(|v| self.set_option(i, v)));
        }
        match &mut self.stage {
            Stage::Idle => {
                self.frozen = false;
                self.keep_parked(self.wanted.is_none(), shelf);
                if self.wanted.is_none() {
                    self.remember_last(shelf);
                    self.write_notes(shelf);
                    return None;
                }
                // Its title and its other disks are known when the whole list is.
                match shelf.library().state() {
                    State::New => shelf.read(),
                    State::Reading => {}
                    _ => {
                        if self.read_from(shelf).is_pending() {
                            return None;
                        }
                        return match self.open_wanted(shelf) {
                            Found::Nothing => None,
                            Found::Parked(at) => {
                                self.wanted = None;
                                self.unpark(at, shelf, keys, display, picture, audio)
                            }
                            Found::Not(why) => self.fail(why, display, picture),
                        };
                    }
                }
                None
            }
            Stage::Files(files) => match files.poll(shelf) {
                Ok(false) => None,
                Ok(true) => {
                    let state = match self.look_back(shelf) {
                        Poll::Pending => return None,
                        Poll::Ready(Ok(state)) => state,
                        Poll::Ready(Err(why)) => return self.fail(why, display, picture),
                    };
                    if !cores::is_free() {
                        return None;
                    }
                    let Stage::Files(files) = &self.stage else { return None };
                    let rooms = rooms(files.system, &files.program);
                    let room = self.find_room(rooms, shelf)?;
                    // It may just have been asked for the state of one that made room.
                    if !cores::is_free() {
                        return None;
                    }
                    let Stage::Files(files) = core::mem::replace(&mut self.stage, Stage::Building) else { return None };
                    let Files { system, name, disks, first, roms, program, .. } = *files;
                    let mut caller = Caller { app: caller_name(system, &self.title), title: system.about().title.to_string(), by: None };
                    let (program, own_data) = if let Program::There(Some(there)) = program {
                        caller.by = there.by;
                        (Some(there.program), Some(there.own))
                    } else {
                        (None, None)
                    };
                    if caller.by.is_some() && !system.is_other() {
                        let why = format!("{}.app came neither with this Flyback nor with an update: it counts as by others", system.folder());
                        println!("{why}");
                        self.told = Some(why);
                    }
                    (self.memory.data, self.memory.caller) = (own_data, caller);
                    // One that is reset keeps its disk, or not, and doesn't go on from a state.
                    let changes = self.memory.reset.take().flatten().filter(|_| state.is_none());
                    let data = disks.get(first).map_or(&[][..], |d| &d[..]);
                    let ms = (time::micros() - self.began) / 1000;
                    #[cfg(feature = "test-keys")]
                    println!("{} bytes from the card, sum {:08x}, after {ms} ms", data.len(), self::sum(data));
                    #[cfg(not(feature = "test-keys"))]
                    println!("{} bytes from the card after {ms} ms", data.len());
                    self.room = room;
                    self.has_past = state.is_some();
                    let options = self.memory.options.clone();
                    let words = self.words.take().filter(|(app, _)| *app == system && system.takes_words()).map(|w| w.1).unwrap_or_default();
                    gpu.leaves(room);
                    crate::spent::begins(room);
                    self.give(Box::new(Bench {
                        room, version: None, order: Order::Load(Box::new(Start { system, name, disks, first, options, roms, changes, program, words }), state), whole: false, now: Now::default(), input: Input::default(), rate: SAMPLE_RATE, drive_sound: 0, error: None, sound: Vec::new(),
                        side: 0, video: None, count: 0, took: 0, fetched: 0, kept: None, later: Later::default(), resumed: false, changed: false, wish: None, told: None, content: false, ran: None,
                    }), cores::PATIENCE_US);
                    None
                }
                Err(why) => self.fail(why, display, picture),
            },
            Stage::Building => {
                let bench = self.bench.as_mut()?;
                if let Some(e) = bench.error.take() {
                    self.bench = None;
                    return self.fail(e.to_string(), display, picture);
                }
                let (resumed, changed) = (bench.resumed, bench.changed);
                if let Some(version) = &bench.version {
                    println!("{} comes from a file, {version}", self.system.about().title);
                }
                let video = bench.video?;
                self.memory.disk = bench.now.has_disk;
                self.follow(video);
                // There is none of this size yet.
                (self.picture, self.loads) = (Shot::None, true);
                self.screen = self.bench.as_ref().and_then(|b| b.now.screen);
                self.mode = self.mode_for(video, tv);
                self.take_tv(keys, display, picture, audio);
                (self.fresh, self.failed, self.stats) = (false, false, Stats::default());
                (self.frozen, self.result) = (false, Some(Ok(())));
                (self.silent, self.slow) = (false, Slow::default());
                // One player is enough: the one before makes way, now that this one runs. What it was at stays on the card.
                while let Some(at) = self.parked.iter().position(|p| p.system.is_for_files() && p.system == self.system && !p.closing) {
                    println!("{} makes way", self.parked[at].title);
                    self.shut(at);
                }
                match &self.game {
                    Some(Choice::File(path)) => self.note_last(path.clone()),
                    Some(Choice::App(system)) => self.note_last(format!("/apps/{}", system.folder())),
                    _ => self.last.finder = Some(self.finder(shelf)),
                }
                self.stage = Stage::Running;
                (self.memory.since, self.memory.paused) = (time::micros(), false);
                println!("game in {} of {}x{}, {} ms after its choice{}", display.mode(), video.width, video.height, (time::micros() - self.began) / 1000, if resumed { ", goes on" } else if changed { ", with changes on its disk" } else { "" });
                let at = display.place();
                println!("place {} {:+} {:+}", display.mode_name().unwrap_or("game"), at.x, at.y);
                if self.has_past && !resumed {
                    // It is whole and of this game, or it wouldn't have been given.
                    self.told = Some("Begins anew: the state was saved by another version of Flyback".to_string());
                }
                Some(Event::Started(resumed))
            }
            Stage::Running => {
                let event = self.answers(audio, shelf).or_else(|| self.read_back(shelf));
                self.keep_parked(paused, shelf);
                self.say_words();
                self.say_given();
                self.serve(shelf);
                if self.bench.as_ref().is_some_and(|b| b.now.over) {
                    self.end();
                    return event;
                }
                // ... it is reset from outside.
                if self.chord && self.bench.as_ref().is_some_and(|b| b.now.stuck) {
                    println!("{}: reset, as Ctrl+Alt+Del didn't start it again", self.title);
                    self.reset(false);
                    return event;
                }
                // Another mode, by its own wish.
                let now = time::micros();
                if let Some(bench) = &self.bench
                    && bench.now.screen != self.screen
                    && let Some(video) = bench.video
                    && self.screens < now + SCREENS * SCREEN_US
                    && !self.frozen && self.before.is_some() && !matches!(self.drawing, Drawing::Chip(..))
                {
                    self.screen = bench.now.screen;
                    self.mode = self.mode_for(video, tv);
                    if let Some(mode) = self.mode.filter(|m| *m != display.mode()) {
                        println!("{} wants {mode}", self.title);
                        self.screens = self.screens.max(now) + SCREEN_US;
                        self.drawing = Drawing::None;
                        picture.hold(mode, display);
                        self.pace.start(display.count());
                        self.fresh = true;
                    }
                }
                if !paused && !self.frozen {
                    self.follow_fields(display, picture);
                }
                if self.frozen && event.is_none() && self.before.is_some() && !matches!(self.drawing, Drawing::Chip(..)) {
                    self.drawing = Drawing::None;
                    return self.leave(display, picture);
                }
                if !self.frozen && self.before.is_none() {
                    self.take_tv(keys, display, picture, audio);
                    // The last picture is there at once.
                    self.fresh = !self.picture.pixels().is_empty();
                }
                // Then the keys belong to somebody else.
                if !self.frozen {
                    self.hands.read(keys, paused);
                    #[cfg(feature = "test-keys")]
                    self.lag.pressed(self.hands.down[0], display.count());
                }
                self.follow_song();
                let paused = if self.frozen { self.rests() } else { paused };
                let passed = self.pace.follow(clock(display), paused);
                self.stats.late += passed.is_late as u32;
                self.watch(passed, paused);
                // A hard disk needn't wait for the next picture, nor for somebody who comes back from the menu. An app hears of its calls and files as
                // often as there is time, or a page out of the network would take a picture for each piece; only not right before its next one.
                let has_time = |us| !self.pace.begins_within(us, time::micros()) && self.bench.as_ref().is_some_and(|b| b.told.is_some());
                let settles = if self.memory.own.is_some() { paused || has_time(0) } else { self.system.about().app && !paused && self.idle < MOST_IDLE && has_time(SERVES_US) };
                if self.memory.is_content() && settles {
                    self.settle(shelf);
                }
                // One that draws with the graphics chip has to have it before its next picture.
                if !paused
                    && let Some((room, open)) = self.bench.as_ref().and_then(|b| Some((b.room, cores::seen_by_chip(b.room)?)))
                    && !gpu.lend(room, open)
                {
                    if gpu.poll() == Drawn::Failed {
                        println!("game: {} can't have the graphics chip", self.title);
                        self.told = Some(format!("{} needs the graphics chip, which doesn't answer", self.title));
                        self.end();
                    }
                    return event;
                }
                if !paused
                    && self.pace.due
                    // Nobody waits when it goes faster than time.
                    && (self.pace.begins_within(0, time::micros()) || !self.is_even())
                    && !self.memory.is_urgent()
                    && self.bench.as_ref().is_some_and(|b| !self.is_drawn(b))
                    && cores::is_free()
                    // If every picture is late, core 1 gets the next one at once: whoever asks would never have a turn, nor would the network.
                    && !self.lets_call()
                    && !self.yields()
                    && let Some(mut bench) = self.bench.take()
                {
                    self.pace.begin(self.is_even());
                    self.idle = 0;
                    let binds = self.buttons().now(self.system);
                    // Behind the shell the keys are somebody else's.
                    let (input, turbo, together) = if self.frozen { Default::default() } else { self.hands.input(self.system, &binds) };
                    (bench.input, bench.rate) = (input, self.pace.rate(SAMPLE_RATE));
                    #[cfg(feature = "test-keys")]
                    self.lag.given(self.frame);
                    if self.hurries().is_some() && !bench.now.starting {
                        let mut run = self.rush.next(keys.take_rush(), together, self.pace.machine.min(self.pace.display), self.pace.hz());
                        run.weave = self.weaves(look, display.mode());
                        if run.fast {
                            // The first one is begun as late as those before: a whole period from there on would take what is left of the sound.
                            run.time = run.time.saturating_sub(display.since_vsync() as u32);
                        }
                        if !self.on_display {
                            // QEMU may be too slow for more than one picture at a time. There only the pictures count, not when they come.
                            run.time = if run.fast { run.time.max(4 * self.rush.ran().loud_us) } else { u32::MAX };
                        }
                        if run.fast {
                            run.later = self.hands.later(self.system, &binds);
                        }
                        if run.back > 0 {
                            // What was held then nobody holds now.
                            bench.input = Input::default();
                            self.calls.let_go();
                            (self.asking, bench.told) = (None, None);
                        }
                        if !self.rush.is_on() {
                            let ahead = self.pictures_ahead();
                            if core::mem::replace(&mut self.was_ahead, ahead) != ahead {
                                // They take longer from now on, or not so long.
                                self.pace.changes();
                                println!("run-ahead: {} pictures{}", ahead.0, if ahead.1 { ", as somebody records" } else { "" });
                            }
                            run.ahead = ahead.0;
                        }
                        bench.order = Order::Run(run);
                    }
                    if turbo != 0 {
                        self.switch_turbo(turbo);
                    }
                    // The only option that doesn't wait for a reset.
                    let drive_sound = self.system.drive_sound().map_or(0, |i| emu::drive_sound(self.memory.options.get(i).copied().unwrap_or(0), self.drive_sound));
                    if core::mem::replace(&mut bench.drive_sound, drive_sound) != drive_sound {
                        println!("drives: {}", emu::DRIVE_SOUNDS[drive_sound]);
                    }
                    self.give(bench, cores::PATIENCE_US);
                }
                self.remember(paused);
                if self.before.is_some() {
                    timed(Part::Draw, || self.draw(paused, look, gpu, display, picture));
                }
                self.remember_last(shelf);
                self.write_notes(shelf);
                event
            }
            Stage::Ending => {
                if let Some(left) = self.left
                    && time::micros() > left + LEAVES_US
                {
                    self.left = None;
                    self.told = Some(format!("Waiting for {} ...", self.title));
                }
                if cores::busy() || matches!(self.drawing, Drawing::Chip(..)) && gpu.poll() == Drawn::Busy {
                    // Somebody wants to be elsewhere: what it had begun may be late, but not for long.
                    if self.ending.is_none() {
                        cores::hurry(HURRY_US);
                    }
                    return None;
                }
                // Core 1 may have been at work when this turn began, and be done now.
                if self.bench.is_none() {
                    self.bench = take();
                }
                if !self.memory.last {
                    self.take_done(shelf);
                }
                if time::micros() < *self.ending.get_or_insert(time::micros() + SETTLE_US) && self.memory.own.is_some() && self.settle(shelf) {
                    return None;
                }
                if !self.memory.last && self.memory.own.is_some() && self.bench.as_ref().is_some_and(|b| !b.content) {
                    println!("the hard disk isn't as the game left it: not all is written");
                }
                // The state follows as soon as nobody plays, or when it has to make room.
                let quick = self.quick && self.bench.as_ref().is_some_and(|b| b.kept.is_none() && !b.now.starting) && self.memory.is_content();
                if !quick && self.last_state(shelf) {
                    return None;
                }
                gpu.leaves(self.room);
                if core::mem::take(&mut self.parks) {
                    self.park(quick);
                } else {
                    // What is in its room is gone when the next one comes.
                    self.keep_shown();
                    self.bench = None;
                }
                if self.asking.take().is_some() && self.memory.own.is_some() {
                    println!("the hard disk isn't as the game left it: the card took too long");
                }
                (self.drawing, self.stage, self.ending, self.left) = (Drawing::None, Stage::Idle, None, None);
                self.drawn.0 = Shot::None;
                // The next one takes over the TV set.
                if self.wanted.is_some() { None } else { self.leave(display, picture) }
            }
        }
    }

    /// Tells a person if the game in front hangs, or stays too slow.
    fn watch(&mut self, passed: Passed, paused: bool) {
        if paused {
            return self.slow.pause();
        }
        if self.bench.is_none() && cores::busy() {
            if !self.silent && time::micros() > self.given + SILENT_US {
                println!("game: {} doesn't answer", self.title);
                (self.silent, self.told) = (true, Some(format!("{} doesn't answer", self.title)));
            }
        } else {
            self.silent = false;
        }
        // Loading is as fast as it can be, and somebody who looks into the machine takes time from it.
        if self.rush.is_on() || self.loads || self.bench.as_ref().is_some_and(|b| b.now.starting) || !self.questions.is_empty() {
            return self.slow.pause();
        }
        if passed.lost > 0 && self.was_ahead.0 > 0 && self.on_display {
            self.ahead.is_late();
        }
        if self.slow.passed(passed.all, passed.lost) {
            println!("game: {} is too slow", self.title);
            // QEMU says nothing about how fast a machine is, and is slow on a busy computer.
            if self.on_display {
                self.told = Some(format!("{} is too slow for full speed", self.title));
            }
        }
    }

    /// The state that somebody has chosen for a game that is open, before it comes to the front.
    fn read_from(&mut self, shelf: &mut Shelf) -> Poll<()> {
        if let (Some(Choice::Open(id)), Some(slot)) = (&self.wanted, self.from)
            && let Some(parked) = self.parked.iter().find(|p| p.id == *id && p.bench.is_some())
        {
            let file = ready!(self.state_file(parked.memory.folder, slot, parked.memory.game, shelf));
            (self.from, self.from_file) = (None, Some((number(slot), file)));
        }
        Poll::Ready(())
    }

    /// What there is on the card of the game that starts: its options, its states, and the one that it goes on from.
    fn look_back(&mut self, shelf: &mut Shelf) -> Poll<Result<Option<Arc<Vec<u8>>>, String>> {
        loop {
            let Stage::Files(files) = &mut self.stage else { return Poll::Pending };
            let next = match &mut files.past {
                Past::Buttons => {
                    let system = files.system;
                    if !system.about().functions.is_empty() {
                        let Some(text) = self.read_notes(&layout_file(system), shelf) else { return Poll::Pending };
                        let mut set = [0; emu::FOR_ALL.len()];
                        let (buttons, strange) = read_layer(system, &text, |line| {
                            let Some((name, value)) = line.split_once(' ') else { return false };
                            let Some(which) = (0..set.len()).find(|i| system.for_all(*i).is_some() && emu::FOR_ALL[*i].name == name) else { return false };
                            set[which] = emu::FOR_ALL[which].values[1..].iter().position(|v| *v == value).unwrap_or(set[which]);
                            true
                        });
                        self.layouts.retain(|c| c.system != system);
                        self.layouts.push(Common { system, buttons, set, strange });
                    }
                    Past::Options
                }
                Past::Options => {
                    let system = files.system;
                    // One without a file is known by its name.
                    let sum = *files.sum.get_or_insert_with(|| emu::sum(files.disks.get(files.first).map_or(system.folder().as_bytes(), |d| d)));
                    let settings = files.own.as_ref().map_or(sum, Own::name);
                    let (own, inside) = (files.own.clone(), files.inside.clone());
                    let Some((options, buttons, strange)) = self.read_options(system, settings, shelf) else { return Poll::Pending };
                    if let Some(own) = &own {
                        self.game = Some(Choice::File(own.path.clone()));
                    }
                    if let Some(inside) = inside {
                        if !inside.only {
                            self.title = title_in(system, &inside.name);
                        }
                        self.inside = Some(inside);
                        if let Some(Choice::File(path)) = &self.game {
                            self.game = Some(Choice::File(self.whole_path(path.clone())));
                        }
                    }
                    (self.drives, self.screen, self.insert, self.asking) = (Drives::default(), None, None, None);
                    (self.memory.options, self.system) = (options, system);
                    (self.memory.buttons, self.memory.strange, self.memory.rates) = (buttons, strange, Default::default());
                    // Ports are swapped for one game: it stays so after a reset and in a state, and the next game begins as usual.
                    let (reset, m) = (self.memory.reset.is_some() || self.memory.new_disk.is_some(), &self.memory);
                    self.hands.swapped &= self.goes_on || m.game == sum && (reset || self.from.is_some());
                    Past::Heads(self.memory.begin(system, sum, own))
                }
                Past::Heads(reading) => {
                    let autos = self.memory.look(ready!(reading.poll(shelf)));
                    match (self.from.take(), autos) {
                        (Some(slot), _) => Past::Chosen(Reading::new(self.memory.folder, [self.memory.file_name(slot)], true)),
                        // A reset, or an app that begins with the file it was given.
                        _ if self.memory.reset.is_some() || self.anew && self.system.is_for_files() => Past::There(None),
                        (None, [Some(n), other]) => Past::Auto(n, self.memory.read_auto(n), other),
                        (None, [None, _]) => Past::There(None),
                    }
                }
                Past::Auto(n, reading, other) => match (ready!(reading.poll(shelf)).pop().flatten(), *other) {
                    (Some(file), _) => {
                        self.memory.auto = *n;
                        Past::There(Some(Arc::new(file)))
                    }
                    // The power went while the newer one was written.
                    (None, Some(other)) => Past::Auto(other, self.memory.read_auto(other), None),
                    (None, None) => Past::There(None),
                },
                Past::Chosen(reading) => match ready!(reading.poll(shelf)).pop().flatten().filter(|f| head(f).is_some_and(|h| h.game == self.memory.game)) {
                    Some(file) => Past::There(Some(Arc::new(file))),
                    None => return Poll::Ready(Err("the state can't be read, or is of another game".to_string())),
                },
                Past::There(state) => return Poll::Ready(Ok(state.clone())),
            };
            let Stage::Files(files) = &mut self.stage else { return Poll::Pending };
            files.past = next;
        }
    }

    /// The best mode for its pictures, or that of its choice.
    fn mode_for(&self, video: Video, tv: bool) -> Option<Mode> {
        #[cfg(feature = "bench")]
        if let Some(mode) = crate::bench::mode() {
            return Some(mode);
        }
        // One that goes on with the shorter field of a picture has the same mode as always.
        let usual = self.system.about().pictures.iter().find(|p| {
            let period = p.ticks as u64 * 1_000_000_000 / p.clock as u64;
            (p.width as usize, p.height as usize) == (video.width, video.height) && period.abs_diff(self.pace.machine) * 200 < period
        });
        let period = usual.map_or(self.pace.machine, |p| p.ticks as u64 * 1_000_000_000 / p.clock as u64);
        match tv {
            true => self.screen.and_then(Mode::from_name).filter(|m| m.is_scart()).or_else(|| made_for(video.width, video.height, period)),
            false => [Mode::Hdmi720p50, Mode::Hdmi720p60].into_iter().min_by_key(|m| m.period_ns().abs_diff(self.pace.machine)),
        }
    }

    /// Size and pace are those of the last picture. The display's mode stays as it is.
    fn follow(&mut self, video: Video) {
        self.size = (video.width, video.height);
        let period = self.memory.fields.period(video);
        if self.pace.machine != period {
            // Compared with the display's anew.
            (self.pace.machine, self.pace.display) = (period, 0);
        }
    }

    /// Lets core 1 make or load a state between two pictures.
    fn remember(&mut self, paused: bool) {
        let m = &mut self.memory;
        let opened = paused && !core::mem::replace(&mut m.paused, paused);
        m.paused = paused;
        let starting = self.bench.as_ref().is_some_and(|b| b.now.starting);
        if m.keep.is_none() && m.restore.is_none() && (opened || !paused && (time::micros() > m.since + KEEP_US || self.bench.as_mut().is_some_and(|b| core::mem::take(&mut b.later.again)))) {
            // Nobody wants to go on from there. And one that draws with the graphics chip has no time to spare: a state would cost it a picture and its sound
            // every minute. It gets one when the menu opens and at its end.
            // (Core 1 has the bench most of the time.)
            let draws = cores::seen_by_chip(self.room).is_some();
            if starting || (self.rush.goes_back() || draws) && !opened {
                m.since = time::micros();
            } else {
                m.keep = Some(Keep::Auto);
            }
        }
        if m.is_content() {
            return;
        }
        // The next picture is more important than a state that nobody waits for, unless every picture is late.
        if self.pace.due && !paused && !m.is_urgent() {
            return;
        }
        if !cores::is_free() || self.bench.as_ref().is_some_and(|b| self.is_drawn(b)) {
            return;
        }
        let m = &mut self.memory;
        let Some(mut bench) = self.bench.take() else { return };
        let wanted = if m.keep.is_none() && m.restore.is_none() { m.take_wanted() } else { None };
        bench.order = match m.keep.take().or(wanted) {
            Some(keep) => {
                if keep == Keep::Auto {
                    m.since = time::micros();
                }
                // Standing still nobody waits for a picture.
                Order::Keep(keep, m.head(&self.title), keep == Keep::Auto && !paused && !bench.later.no_room)
            }
            None => m.restore.take().map_or(Order::Picture, |(n, state)| {
                m.loading = Some(n);
                // Whoever goes on from there knows nothing of them.
                self.calls.let_go();
                Order::Restore(state)
            }),
        };
        self.pace.is_away();
        self.give(bench, cores::PATIENCE_US);
    }

    /// What core 1 had begun when the end came. A state in the way would keep the hard disk from being written.
    fn take_done(&mut self, shelf: &mut Shelf) {
        let Some(bench) = &mut self.bench else { return };
        // What the machine had asked for before it was given another state isn't for this one.
        if self.memory.loading.take().is_some() && bench.error.take().is_none() {
            self.asking = None;
        }
        if let Some((keep, file)) = bench.kept.take() {
            self.memory.kept(keep, file, shelf);
        }
    }

    /// The state for the next start, before the machine goes. True: core 1 makes it, or has something else to do before.
    fn last_state(&mut self, shelf: &mut Shelf) -> bool {
        const WHAT: &str = "changes";
        let Some(bench) = self.bench.as_mut().filter(|b| b.whole) else { return false };
        if !cores::is_free() {
            return true;
        }
        // Nobody wants to go on from there.
        let (starting, room) = (bench.now.starting, bench.room);
        if let Some((keep, file)) = bench.kept.clone() {
            if self.memory.last
                && let Some(new_disk) = self.memory.new_disk
            {
                let Some(reply) = self.reply::<Option<Vec<u8>>>(User::Play, self.id, WHAT) else {
                    let (system, state) = (self.system, file);
                    // Without a state in the file there is nothing in it.
                    self.put(User::Play, self.id, room, WHAT, move || tell(&Ask::Changes { system, state: &unpacked(&state).unwrap_or_default() }), |answer| answer.whole::<Option<Vec<u8>>>());
                    return true;
                };
                let Poll::Ready(changes) = reply else { return true };
                self.memory.new_disk = None;
                self.memory.reset = Some(changes.flatten().filter(|_| !new_disk));
                if starting {
                    return false;
                }
                // Whoever didn't mean it can go back.
                self.memory.kept(Keep::Undo, file.clone(), shelf);
            }
            self.memory.kept(keep, file, shelf);
        }
        let Some(mut bench) = self.bench.take() else { return false };
        bench.kept = None;
        let done = core::mem::replace(&mut self.memory.last, true);
        if done || starting && self.memory.new_disk.is_none() {
            self.bench = Some(bench);
            return false;
        }
        bench.order = Order::Keep(Keep::Auto, self.memory.head(&self.title), false);
        self.give(bench, LAST_US);
        true
    }

    fn fail(&mut self, why: String, display: &mut Display, picture: &mut Picture) -> Option<Event> {
        println!("game not started: {why}");
        (self.result, self.from) = (Some(Err(why.clone())), None);
        self.stage = Stage::Idle;
        self.leave(display, picture);
        Some(Event::Failed(why))
    }

    /// Gives the TV set back.
    fn leave(&mut self, display: &mut Display, picture: &mut Picture) -> Option<Event> {
        let before = self.before.take()?;
        picture.playing = false;
        picture.hold(before, display);
        Some(Event::Ended)
    }

    /// The next stage for what is wanted, once it is found.
    fn open_wanted(&mut self, shelf: &mut Shelf) -> Found {
        // It may be the same file, whose state isn't on the card yet.
        if self.parked.iter().any(|p| p.closing) {
            return Found::Nothing;
        }
        // One whose machine had to make room starts like any other, and goes on from its state.
        if let Some(Choice::Open(id)) = self.wanted {
            let Some(at) = self.parked.iter().position(|p| p.id == id) else {
                self.wanted = None;
                return Found::Not("it isn't open any more".to_string());
            };
            if self.parked[at].keeping.is_some() {
                return Found::Nothing;
            }
            if self.parked[at].bench.is_some() {
                let own = self.parked[at].memory.own.as_ref();
                let found = match own.map(|own| (own, shelf.find(User::Play, &own.path))) {
                    Some((_, Poll::Pending)) => return Found::Nothing,
                    Some((own, Poll::Ready(Ok(found)))) if shelf.volume(&own.path) != own.volume || shelf.whose(&found, &own.path) != own.whose => Err(Fault::NotFound),
                    Some((_, Poll::Ready(found))) => found.map(|_| ()),
                    None => Ok(()),
                };
                match found {
                    Ok(()) => return Found::Parked(at),
                    // Its machine still has the disk of before in mind.
                    Err(Fault::NotFound) => {
                        let parked = self.parked.remove(at);
                        println!("{} begins anew: another file has taken the place of its hard disk", parked.title);
                        self.wanted = parked.memory.own.map(|own| Choice::File(own.path));
                        return Found::Nothing;
                    }
                    Err(why) => {
                        self.wanted = None;
                        return Found::Not(why.to_string());
                    }
                }
            }
            self.wanted = self.parked[at].choice.clone();
        }
        if self.held {
            self.wanted = None;
            return Found::Not("Flyback's home is just being copied: the command home in the shell ends that".to_string());
        }
        let Some(wanted) = &self.wanted.clone() else { return Found::Nothing };
        let found = match wanted {
            Choice::Open(_) => return Found::Nothing,
            Choice::Listed(id) => self.listed(*id, shelf),
            // A place that no file has: the number of the system.
            Choice::App(system) => Ok(Chosen { title: system.about().title.to_string(), system: *system, name: String::new(), stored: Stored::new(u32::MAX - *system as u32, 0), disks: Vec::new(), zip: None }),
            Choice::File(path) => match self.stored_file(path, shelf) {
                Poll::Pending => return Found::Nothing,
                Poll::Ready(found) => found,
            },
        };
        let app = found.as_ref().ok().map(|f| f.system).filter(|s| s.is_for_files() && self.anew);
        // The same file again: that one is open. After a reset it isn't, it was in front. An app may have gone on to another file.
        let is_it = |p: &Parked| match (app, wanted, &p.choice) {
            (Some(app), Choice::File(path), Some(Choice::File(first))) => p.system == app && path.eq_ignore_ascii_case(&at_file(first, p.bench.as_ref().and_then(|b| b.now.file.as_deref()))),
            (Some(_), ..) => false,
            _ => found.as_ref().is_ok_and(|f| p.stored == f.stored && p.inside.as_ref().is_none_or(|i| i.is(f.zip.as_ref().and_then(|z| z.1.as_deref())))),
        };
        if let Some(at) = self.parked.iter().position(is_it) {
            if self.parked[at].bench.is_some() {
                // Then it is looked at whether its file is still the same.
                self.wanted = Some(Choice::Open(self.parked[at].id));
                return Found::Nothing;
            }
            // Loaded again it is still the same one for whoever knows its number.
            let before = self.parked.remove(at);
            self.id = before.id;
            (self.hands.swapped, self.goes_on) = (before.swapped, true);
        } else {
            self.goes_on = false;
            self.ids += 1;
            self.id = self.ids;
        }
        self.game = self.wanted.take();
        match found.and_then(|f| {
            self.title.clone_from(&f.title);
            self.open(f, shelf)
        }) {
            Ok(files) => {
                (self.stored, self.inside, self.stage, self.began) = (files.stored, None, Stage::Files(files), time::micros());
                Found::Nothing
            }
            Err(why) => Found::Not(why),
        }
    }

    fn listed(&self, id: GameId, shelf: &Shelf) -> Result<Chosen, String> {
        let library = shelf.library();
        let game = library.game(id).ok_or("the list of games is a new one")?;
        let disks: Vec<Stored> = library.disks(id).map(|d| d.stored).collect();
        let stored = *disks.first().ok_or("no file")?;
        println!("play {:?} ({}, {} files, {} bytes)", game.title, game.system.name(), game.disks, disks.iter().map(|d| d.size).sum::<u32>());
        let name = format!("game.{}", game.kind.name());
        // Nobody knows its path yet, but its folder.
        let zip = game.system.unpacks(&name).then(|| (format!("/games/{}/{}.zip", game.system.folder(), game.title.replace('/', " ")), None));
        Ok(Chosen { title: game.title.to_string(), system: game.system, name, stored, disks, zip })
    }

    fn stored_file(&mut self, path: &str, shelf: &mut Shelf) -> Poll<Result<Chosen, String>> {
        let (whole, zipped) = (path, in_zip(path));
        let fault = |why: Fault| format!("{whole}: {why}");
        // A folder may be called like a .zip, so the file itself is looked for first.
        let (path, wanted) = match zipped {
            Some((zip, name)) if self.no_file.as_deref() == Some(whole) => (zip, Some(name)),
            _ => (whole, None),
        };
        if self.beside.as_ref().is_none_or(|b| b.0 != path) {
            match ready!(shelf.find(User::Play, path)) {
                Ok(found) => self.beside = Some((path.to_string(), found)),
                Err(Fault::NotFound | Fault::NotAFolder) if zipped.is_some() && wanted.is_none() => {
                    self.no_file = Some(whole.to_string());
                    return Poll::Pending;
                }
                Err(why) => {
                    self.no_file = None;
                    return Poll::Ready(Err(fault(why)));
                }
            }
        }
        let name = self.beside.as_ref().map_or("", |b| &b.1.entry.name);
        // Which system is the same for all .zips.
        let one = if System::of_path(path).is_none() && is_zip(name) { Some(System::ALL[0]) } else { System::of_path(path) }.and_then(|s| Some((s, OneOf::new(s, name)?)));
        // The list of games may not have the others yet: they may have come just now.
        let (mut disks, volume) = (Vec::new(), shelf.volume(path));
        if let Some((system, one)) = one {
            let folder = path.rsplit_once('/').map_or("/", |(folder, _)| if folder.is_empty() { "/" } else { folder });
            match ready!(shelf.list(User::Play, folder)) {
                Ok(all) => {
                    let files = all.iter().filter(|f| f.entry.size > 0);
                    disks.extend(files.filter_map(|f| Some((OneOf::new(system, &f.entry.name).filter(|o| o.is_with(&one))?.number, Stored::new(f.cluster, f.size()).on(volume)))));
                    disks.sort_by_key(|d| d.0);
                }
                Err(why) => {
                    self.beside = None;
                    return Poll::Ready(Err(fault(why)));
                }
            }
        }
        let Some((_, found)) = self.beside.take() else { return Poll::Pending };
        self.no_file = None;
        let title = one.as_ref().map(|o| o.1.title()).filter(|t| !t.is_empty());
        Poll::Ready(Self::file(path, wanted, found, title, disks.into_iter().map(|d| d.1).collect(), shelf))
    }

    /// `title`: if its name says more than that.
    fn file(path: &str, wanted: Option<&str>, found: flyback_files::Found, title: Option<&str>, disks: Vec<Stored>, shelf: &Shelf) -> Result<Chosen, String> {
        let library = shelf.library();
        let (stored, name) = (Stored::new(found.cluster, found.size()).on(shelf.volume(path)), found.entry.name);
        let listed = (0..library.len()).filter_map(|i| library.get(i)).find(|g| library.disks(g.id).any(|d| d.stored == stored));
        let stem = title.unwrap_or_else(|| name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem));
        println!("play {path}, {} bytes", stored.size);
        let zip = (is_zip(&name) && System::of_path(path).is_none()).then(|| (path.to_string(), wanted.map(str::to_string)));
        // That of a .zip is known once it is open.
        let system = listed.map(|g| g.system).or_else(|| System::of_path(path)).or(zip.as_ref().map(|_| System::ALL[0])).ok_or("no emulator for it")?;
        Ok(Chosen { title: listed.map_or(stem, |g| g.title).to_string(), system, name, stored, disks, zip })
    }

    fn open(&self, chosen: Chosen, shelf: &Shelf) -> Result<Box<Files>, String> {
        let Chosen { system, name, stored, disks: mut set, zip, .. } = chosen;
        if !cores::works() {
            return Err("the second core doesn't work".to_string());
        }
        if system.is_text() {
            return Err("text adventures are played in the shell: run and its name".to_string());
        }
        let finder = |name: &str| Some(roms::Finder::new(system, system.roms().iter().filter(|r| r.needed_by(name))));
        if name.is_empty() {
            // A machine starts with what is in its ROM.
            return Ok(Box::new(Files { system, stored, finder: finder(&name), ..Files::nothing() }));
        }
        if let Some((path, wanted)) = zip {
            if !set.contains(&stored) {
                set = vec![stored];
            }
            let (size, most) = (set.iter().map(|d| d.size as usize).max().unwrap_or(0), most_heard());
            if size > most {
                return Err(format!("the .zip has {} MB, at most {} MB can be unpacked here", size.div_ceil(1 << 20), most >> 20));
            }
            let packed = Packed::new(path, wanted, &set, set.iter().position(|d| *d == stored).unwrap_or(0));
            return Ok(Box::new(Files { system, name, stored, packed: Some(packed), ..Files::nothing() }));
        }
        if system.endings().iter().any(|e| !e.whole && emu::has_ending(&name, e.name)) {
            let hard = match &self.game {
                Some(Choice::File(path)) => Hard { finder: None, path: path.clone() },
                _ => Hard { finder: Some(Finder::new(system, stored, shelf)), path: String::new() },
            };
            return Ok(Box::new(Files { system, finder: finder(&name), name, stored, hard: Some(hard), ..Files::nothing() }));
        }
        if !set.contains(&stored) {
            set = vec![stored];
        }
        let first = set.iter().position(|d| *d == stored).unwrap_or(0);
        let loads = set.iter().rev().map(|d| Load::new(*d)).collect();
        let size: usize = set.iter().map(|d| d.size as usize).sum();
        let most = most(&name);
        if size > most {
            return Err(format!("{} MB are too much, at most {} MB: all disks of a game count", size.div_ceil(1 << 20), most >> 20));
        }
        Ok(Box::new(Files { system, finder: finder(&name), name, stored, loads, data: Vec::new(), disks: Vec::new(), first, ..Files::nothing() }))
    }

    /// What core 1 has done.
    fn answers(&mut self, audio: &mut Audio, shelf: &mut Shelf) -> Option<Event> {
        let bench = self.bench.as_mut()?;
        if let Some((keep, file)) = bench.kept.take() {
            println!("state {keep:?}: {} KB in {} us, beside a picture {} at most", file.len() >> 10, bench.later.waited, bench.later.longest);
            self.memory.kept(keep, file, shelf);
        }
        if let Some(n) = self.memory.loading.take() {
            if let Some(e) = bench.error.take() {
                println!("state {n} not loaded: {e}");
                self.told = matches!(e, emu::Error::OlderState | emu::Error::NewerState).then(|| format!("State {n}: {e}"));
                return Some(Event::NotLoaded(n));
            }
            self.asking = None;
        }
        if bench.count == 0 {
            return None;
        }
        // As long as it goes fast the guest gives 10 ms more, and takes them back afterwards. They are no surplus: played in the meantime they would
        // be missing then, and the sound would have a gap.
        let more = if self.rush.goes_fast() { LEAD } else { 0 };
        audio.play(&bench.sound, more + if self.pace.locked { LEAD } else { LEAD_UNLOCKED });
        let video = bench.video;
        if matches!(self.picture, Shot::None) {
            println!("first picture {} ms after its choice", (time::micros() - self.began) / 1000);
        }
        if self.loads && !bench.now.starting {
            self.loads = false;
            println!("it has begun {} ms after its choice", (time::micros() - self.began) / 1000);
        }
        self.picture = Shot::Of { room: bench.room, side: bench.side, size: video.map_or((0, 0), |v| (v.width, v.height)) };
        // One that is followed by another for the same vsync isn't drawn.
        self.fresh |= !self.pace.is_passed();
        self.frame = self.frame.wrapping_add(1);
        #[cfg(feature = "test-keys")]
        self.lag.came(self.frame);
        let (count, ran) = (core::mem::take(&mut bench.count), bench.ran.take());
        self.hands.went_on(count);
        if let Some(ran) = ran.filter(|_| !self.rush.is_on() && self.was_ahead.0 > 0) && let Some(why) = self.ahead.done(&ran) {
            let why = match why {
                Off::NoTime => "this game leaves no time for it",
                Off::NoRoom => "no memory left for it",
                Off::Never => "this game can't go back",
            };
            println!("run-ahead: off, {why}; {} us for {} pictures, {} us without", ran.ahead_us, ran.ahead, ran.loud_us);
            self.told = Some(format!("Run-ahead is off: {why}"));
        }
        self.rush.done(count, bench.took, ran, &self.title, self.pace.hz());
        // How long one picture takes is said of those that are made one by one.
        if self.rush.is_on() {
            (self.stats.late, self.stats.missed) = (0, 0);
        } else {
            let s = &mut self.stats;
            s.pictures += 1;
            s.took += bench.took;
            s.fetched += bench.fetched;
            s.longest = s.longest.max(bench.took);
            #[cfg(feature = "bench")]
            crate::bench::guest(bench.room, bench.took, bench.fetched);
        }
        if let Some(c) = &mut self.counts {
            c.made(count, bench.took);
        }
        if self.stats.pictures == 500 || self.stats.pictures == 3000 {
            let Stats { pictures, took, fetched, longest, late, missed } = core::mem::take(&mut self.stats);
            println!("game: {pictures} pictures, {} us each, {} of them to fetch it, longest {longest} us, {late} late, {missed} not at their vsync, begun {} us after it, {} samples in reserve, {} gaps, card {} us at most in a turn", took / pictures as u64, fetched / pictures as u64, self.pace.wait(), audio.reserve(), audio.gaps(), shelf.longest_turn());
            let ran = self.rush.ran();
            if ran.marks > 0 {
                println!("rewind: {} marks, {} KB, {} pictures back, {} us for the last one", ran.marks, ran.bytes >> 10, ran.pictures, ran.mark_us);
            }
            if self.was_ahead.0 > 0 {
                println!("run-ahead: {} pictures, {} us of it, {} us for the mark and {} us for the way back", ran.ahead, ran.ahead_us, ran.mark_us, ran.back_us);
            }
            // Now and then from here on.
            self.stats.pictures = if pictures == 500 { 0 } else { 501 };
        }
        let failed = bench.now.failed.take().filter(|_| !self.failed);
        self.note_field(count, ran.as_ref(), video);
        if let Some(video) = video {
            self.follow(video);
        }
        failed.map(|why| {
            self.failed = true;
            println!("game: {why}");
            Event::Failed(why)
        })
    }

    /// All pictures are made one by one, for one vsync each.
    fn is_even(&self) -> bool {
        !self.rush.is_on() && !self.loads && self.bench.as_ref().is_none_or(|b| !b.now.starting)
    }

    /// The picture is drawn: from the next vsync on it is on the TV set.
    fn seen(&mut self, page: usize, display: &mut Display, picture: &mut Picture) {
        #[cfg(feature = "test-keys")]
        {
            use core::sync::atomic::Ordering::Relaxed;
            let [is_on, drawn, mixed] = &crate::world::COLOURS;
            if is_on.load(Relaxed) != 0 {
                drawn.fetch_add(1, Relaxed);
                mixed.fetch_add(display.fb.is_mixed(page) as u32, Relaxed);
            }
        }
        picture.forget(page);
        display.present(page);
        let came = self.pace.drawn(clock(display));
        self.stats.missed += (came != Came::InTime) as u32;
        if let Some(c) = self.counts.as_mut().filter(|_| !self.rush.is_on()) {
            c.late(came != Came::InTime);
        }
        if let Came::TooLate(took, wait) = came {
            println!("late: a picture was ready {took} us after its beginning, {wait} us after the vsync: the next ones begin at once");
        }
    }

    /// Whether the TV set still gets the picture that this machine would draw its next one over. Its last one has two sides, and that only happens when one
    /// has come while the one before is drawn.
    fn is_drawn(&self, bench: &Bench) -> bool {
        self.before.is_some() && !matches!(self.drawing, Drawing::None) && matches!(self.drawn.0, Shot::Of { room, side, .. } if room == bench.room && side != bench.side)
    }

    fn draw(&mut self, paused: bool, look: Look, gpu: &mut Gpu, display: &mut Display, picture: &mut Picture) {
        let (mode, size) = (display.mode(), (display.fb.width, display.fb.height));
        match self.drawing {
            Drawing::Lines(.., m) if m != mode => self.drawing = Drawing::None,
            Drawing::Chip(page, m) => match gpu.poll() {
                Drawn::Busy => return self.compare(),
                _ if m != mode => self.drawing = Drawing::None,
                Drawn::Done => {
                    self.drawing = Drawing::None;
                    #[cfg(feature = "bench")]
                    crate::bench::look(&mut display.fb, page);
                    self.seen(page, display, picture);
                    self.compare();
                    #[cfg(feature = "test-keys")]
                    self.lag.shown(self.drawn.0.pixels(), display.count(), display.period_ns() / 1000 - display.since_vsync().min(display.period_ns() / 1000));
                }
                Drawn::Failed => self.drawing = Drawing::Lines(page, 0, mode),
            },
            _ => {}
        }
        // The menu needs the chip for itself, and after it the last picture is still there.
        if matches!(self.drawing, Drawing::None) && self.fresh && !paused {
            // The chip may be drawing a page of the menu.
            if gpu.poll() == Drawn::Busy {
                return;
            }
            let Some(page) = display.free_page() else { return };
            self.fresh = false;
            self.drawn = (self.picture.clone(), self.size);
            self.compares_anew();
            #[cfg(feature = "test-keys")]
            self.lag.draws(self.frame);
            let target = (display.fb.page_address(page), display.fb.pitch);
            // One that draws with the chip itself keeps it.
            let chip = display.has_hardware() && !mode.is_scart() && cores::seen_by_chip(self.room).is_none() && {
                timed(Part::CleanBefore, || display.fb.give_to_chip(page));
                gpu.start(look, self.size, size, target, self.drawn.0.pixels())
            };
            self.drawing = if chip { Drawing::Chip(page, mode) } else { Drawing::Lines(page, 0, mode) };
        }
        let Drawing::Lines(page, first, _) = self.drawing else { return };
        let last = (first + LINES).min(size.1);
        let (pixels, from, interlaced) = (self.drawn.0.pixels(), self.drawn.1, mode.timing().interlaced);
        if !self.fit.is_for(from, size, !mode.is_scart()) {
            self.fit = if self.memory.fields.is_whole() && mode.is_scart() && !interlaced { Fit::field(from, size) } else if mode.is_scart() { Fit::lines(from, size) } else { Fit::wide(from, size) };
        }
        for y in first..last {
            if y > first && self.fit.repeats(y) && (!mode.is_scart() || dithers_alike(y, y - 1, interlaced)) {
                timed(Part::Lines, || display.fb.repeat_line(page, y));
                continue;
            }
            let out = display.fb.line(page, y);
            timed(Part::Lines, || self.fit.line(pixels, y, out));
            // The SCART output only has the upper 6 bits per colour.
            if mode.is_scart() {
                timed(Part::Dither, || dither(out, y, interlaced));
            }
        }
        timed(Part::Show, || display.fb.show_lines(page, first, last - first));
        self.drawing = if last < size.1 { Drawing::Lines(page, last, mode) } else { Drawing::None };
        if last == size.1 {
            self.seen(page, display, picture);
            #[cfg(feature = "test-keys")]
            self.lag.shown(self.drawn.0.pixels(), display.count(), display.period_ns() / 1000 - display.since_vsync().min(display.period_ns() / 1000));
        } else {
            rest::not_for(rest::STEP_US);
        }
        self.compare();
    }
}

impl Parked {
    /// Nothing is left to be brought to the card.
    fn is_kept(&self) -> bool {
        !self.altered && self.keeping.is_none() && !self.memory.is_wanted()
    }
}

/// Of a state in the menu, which knows those for going on only as 0.
fn number(slot: Slot) -> u8 {
    match slot {
        Slot::Own(n) => n,
        Slot::Auto(_) => 0,
    }
}

impl Last {
    fn read(data: &[u8]) -> Option<Self> {
        let mut lines = core::str::from_utf8(data).ok()?.lines();
        let (title, path, game) = (lines.next()?, lines.next()?, lines.next()?);
        Some(Self { title: title.to_string(), path: path.to_string(), game: u64::from_str_radix(game, 16).ok()? }).filter(|l| l.path.starts_with('/'))
    }
}

/// Of one of several games in a .zip.
fn title_in(system: System, name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    OneOf::new(system, name).as_ref().map(OneOf::title).filter(|t| !t.is_empty()).unwrap_or(stem).to_string()
}

/// The path of `file` in the folder of the one that an app was started with.
fn at_file(path: &str, file: Option<&str>) -> String {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    file.map_or_else(|| path.to_string(), |name| format!("{folder}/{name}"))
}

/// Beside the states of the game. An app has one for all its files.
fn options_file(system: System, game: u64) -> String {
    if system.is_for_files() {
        return format!("/saves/{0}/{0}.CFG", system.name());
    }
    format!("/saves/{}/{:08X}.CFG", system.name(), game as u32 ^ (game >> 32) as u32)
}

/// What the buttons do in all games of a system.
fn layout_file(system: System) -> String {
    format!("/saves/{0}/{0}.CFG", system.name())
}

/// The buttons that `text` is about, and all other lines but for those that are `known`.
fn read_layer(system: System, text: &str, mut known: impl FnMut(&str) -> bool) -> (Layer, String) {
    let (mut layer, mut strange) = (Layer::default(), String::new());
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if !known(line) && !layer.read(system, line) {
            strange += line;
            strange.push('\n');
        }
    }
    (layer, strange)
}

/// The lines that are still true when the buttons do this.
fn without(strange: &str, layer: &Layer) -> String {
    strange.lines().filter(|l| !layer.replaces(l)).flat_map(|l| [l, "\n"]).collect()
}

/// Whoever wants to use the network, as it is asked about and noted: an app, or a game for whose machine the modem dials. In one word.
fn caller_name(system: System, title: &str) -> String {
    if !system.has_modem() {
        return system.folder().to_string();
    }
    let mut name = format!("{}/", system.folder());
    for c in title.chars() {
        if name.len() >= system.folder().len() + 24 {
            break;
        }
        if c.is_alphanumeric() {
            name.extend(c.to_lowercase());
        } else if !name.ends_with(['-', '/']) {
            name.push('-');
        }
    }
    name.truncate(name.trim_end_matches('-').len());
    name
}

/// What an app notes for itself: a text that people may look at.
fn notes_file(system: System, who: &Caller) -> String {
    // Whoever is only called like one of Flyback's gets to see nothing of what that one has noted.
    let is_strange = who.by.is_some() && !system.is_other();
    format!("/saves/{0}/{1}.TXT", system.name(), if is_strange { "OTHERS" } else { system.name() })
}

impl Own {
    fn name(&self) -> u64 {
        emu::sum(self.path.rsplit('/').next().unwrap_or_default().to_lowercase().as_bytes())
    }
}

impl Asking {
    /// Of an emulator, with the folder of its file. Apps have `app_file`.
    fn poll(&mut self, folder: &str, system: System, memory: &Memory, shelf: &mut Shelf) -> Poll<Told> {
        if let Some(own) = &memory.own {
            if shelf.volume(&own.path) != own.volume {
                return Poll::Ready(Told::Failed("the storage with its hard disk isn't there any more".to_string()));
            }
            if let Some(told) = self.journal(memory.folder, own, shelf) {
                return told;
            }
            if let Wish::Write { .. } = self.wish
                && !self.same
            {
                let found = core::task::ready!(shelf.find(User::Guest, &own.path));
                match found {
                    Ok(found) if shelf.whose(&found, &own.path) == own.whose => self.same = true,
                    Ok(_) => return Poll::Ready(Told::Failed("another file has taken its place".to_string())),
                    Err(why) => return Poll::Ready(Told::Failed(why.to_string())),
                }
            }
        }
        // Only names, no ways to other folders, and nothing that isn't its business.
        let is_seen = |file: &str| system.can_load(file);
        let path = |file: &str| match () {
            _ if system.about().shared.contains(&file) && matches!(self.wish, Wish::Read { .. }) => Some(file.to_string()),
            _ => (!file.contains('/') && is_seen(file)).then(|| format!("{folder}/{file}")),
        };
        let bad = || Poll::Ready(Told::Failed("no such file".to_string()));
        let failed = |why: Fault| Poll::Ready(Told::Failed(why.to_string()));
        match &self.wish {
            Wish::Time | Wish::Notes | Wish::Note(_) | Wish::Call { .. } | Wish::Secure { .. } | Wish::Say { .. } | Wish::Take { .. } | Wish::HangUp(_) | Wish::Noise | Wish::Dial(_) | Wish::Layout | Wish::Words | Wish::Give { .. } | Wish::Knows | Wish::Colours => bad(),
            Wish::Journal => Poll::Ready(Told::Failed("no journal".to_string())),
            // Only apps have a folder of their own.
            Wish::List(_) | Wish::Save { .. } | Wish::Append { .. } | Wish::Remove(_) => failed(Fault::ReadOnly),
            Wish::Names => match core::task::ready!(shelf.list(User::Guest, if folder.is_empty() { "/" } else { folder })) {
                Ok(list) => {
                    let ours = list.into_iter().filter(|f| f.entry.kind == flyback_home::Kind::File && is_seen(&f.entry.name));
                    Poll::Ready(Told::Names(ours.map(|f| (f.entry.name, f.entry.size)).collect()))
                }
                Err(why) => failed(why),
            },
            Wish::Read { file, from, len } => {
                let (Some(path), len) = (path(file), (*len).min(emu::MOST)) else { return bad() };
                let mut piece = [0; PIECE];
                let n = PIECE.min(len - self.data.len());
                let got = match n {
                    0 => 0,
                    _ => match core::task::ready!(shelf.at(User::Guest, &path, |t, p| t.read(p, from + self.data.len() as u64, &mut piece[..n]))) {
                        Ok(got) => got,
                        Err(why) => return failed(why),
                    },
                };
                self.data.extend_from_slice(&piece[..got]);
                if got == 0 || self.data.len() == len { Poll::Ready(Told::Read(core::mem::take(&mut self.data))) } else { Poll::Pending }
            }
            Wish::Write { file, from, data } => {
                let Some(path) = path(file) else { return bad() };
                // The machine takes its word for it, and so does the journal, which is on the card.
                if self.done > 0 && self.done == data.len() {
                    return match core::task::ready!(shelf.settled(User::Guest, &path)) {
                        Ok(()) => Poll::Ready(Told::Written),
                        Err(why) => failed(why),
                    };
                }
                let piece = &data[self.done..data.len().min(self.done + PIECE)];
                if let Err(why) = core::task::ready!(shelf.at(User::Guest, &path, |t, p| t.patch(p, from + self.done as u64, piece))) {
                    return failed(why);
                }
                self.done += piece.len();
                // Others may write before the next piece.
                self.same = false;
                if data.is_empty() { Poll::Ready(Told::Written) } else { Poll::Pending }
            }
        }
    }
}

impl Asking {
    /// A piece of the data in the app's file. That is still the one it was started from.
    fn own_data(&mut self, own: Option<&OwnData>, shelf: &mut Shelf) -> Poll<Told> {
        let failed = |why: &str| Poll::Ready(Told::Failed(why.to_string()));
        let (Some(own), Wish::Read { from, len, .. }) = (own.filter(|o| o.len > 0), &self.wish) else { return failed("it has no data of its own") };
        if shelf.volume(&own.path) != own.volume {
            return failed("the storage with the app isn't there any more");
        }
        if !self.same {
            match core::task::ready!(shelf.find(User::Guest, &own.path)) {
                Ok(found) if shelf.whose(&found, &own.path) == own.whose => self.same = true,
                Ok(_) => return failed("another file has taken the place of the app's"),
                Err(why) => return failed(&why.to_string()),
            }
        }
        // `from` is what a guest says.
        let len = own.len.saturating_sub(*from).min((*len).min(emu::MOST) as u64) as usize;
        let mut piece = [0; PIECE];
        while self.data.len() < len {
            let n = PIECE.min(len - self.data.len());
            match core::task::ready!(shelf.at(User::Guest, &own.path, |t, p| t.read(p, own.at + from + self.data.len() as u64, &mut piece[..n]))) {
                Ok(0) => break,
                Ok(got) => self.data.extend_from_slice(&piece[..got]),
                Err(why) => return failed(&why.to_string()),
            }
        }
        Poll::Ready(Told::Read(core::mem::take(&mut self.data)))
    }

    /// If it is about the journal, which lies beside the states and whose place is known: not a file like others.
    fn journal(&mut self, folder: &'static str, own: &Own, shelf: &mut Shelf) -> Option<Poll<Told>> {
        let failed = || Some(Poll::Ready(Told::Failed("the journal can't be used".to_string())));
        if !self.wish.is_in_blocks() {
            return failed();
        }
        match &self.wish {
            Wish::Journal => {
                if let Some((sweep, open)) = &mut self.sweep {
                    if sweep.poll(folder, &own.journal, open, shelf).is_pending() {
                        return Some(Poll::Pending);
                    }
                    self.sweep = None;
                }
                // The first time it takes some hundred turns, in which the machine stands still.
                let Poll::Ready(room) = shelf.room(folder, &own.journal, JOURNAL_BLOCKS) else { return Some(Poll::Pending) };
                let seed = emu::sum(format!("{} {} {}", own.whose, date::now(), time::micros()).as_bytes());
                Some(Poll::Ready(match room {
                    Ok(blocks) => Told::Journal { size: (blocks.min(JOURNAL_BLOCKS) * BLOCK) as u64, whose: own.whose, seed, note: own.note.clone() },
                    Err(why) => {
                        println!("no room for the journal of the hard disk: {why}");
                        Told::Failed(why.to_string())
                    }
                }))
            }
            Wish::Read { file, from, len } if file == JOURNAL => {
                let at = *from as usize / BLOCK + self.done;
                self.data.resize(*len, 0);
                match shelf.read_part(folder, &own.journal, JOURNAL_BLOCKS, at, &mut self.data[self.done * BLOCK..]) {
                    Poll::Pending => return Some(Poll::Pending),
                    Poll::Ready(Err(_)) => return failed(),
                    Poll::Ready(Ok(n)) => self.done += n,
                }
                Some(if self.done * BLOCK >= *len { Poll::Ready(Told::Read(core::mem::take(&mut self.data))) } else { Poll::Pending })
            }
            Wish::Write { file, from, data } if file == JOURNAL => {
                let ticket = *self.ticket.get_or_insert_with(|| shelf.write_part(folder, &own.journal, JOURNAL_BLOCKS, *from as usize / BLOCK, data.clone()));
                match shelf.is_written(ticket) {
                    Poll::Pending => Some(Poll::Pending),
                    Poll::Ready(true) => Some(Poll::Ready(Told::Written)),
                    Poll::Ready(false) => failed(),
                }
            }
            _ => None,
        }
    }
}

/// Of the card in one request for a game.
const PIECE: usize = 16 << 10;

/// Adler-32, to see that a file arrives as it is.
#[cfg(feature = "test-keys")]
fn sum(data: &[u8]) -> u32 {
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), &x| ((a + x as u32) % 65521, (b + a + x as u32) % 65521));
    b << 16 | a
}

fn clock(display: &Display) -> Clock {
    let now = time::micros();
    Clock { count: display.count(), period_ns: display.period_ns(), now, vsync: now - display.since_vsync() }
}

/// What is set for all games of a system: what the buttons do, how many pictures ahead is one shown, and the lines that nobody understands.
struct Common {
    system: System,
    buttons: Layer,
    /// Of `FOR_ALL`, 0 as long as nobody has said anything.
    set: [usize; emu::FOR_ALL.len()],
    strange: String,
}

/// Samples kept in reserve for the picture that takes longest, 10 ms; without a common pace a picture may stay for two vsyncs.
const LEAD: u16 = 480;
const LEAD_UNLOCKED: u16 = 1200;

impl Files {
    fn nothing() -> Self {
        Self { system: System::ALL[0], name: String::new(), stored: Stored::default(), packed: None, inside: None, program: Program::New, finder: None, loads: Vec::new(), data: Vec::new(), disks: Vec::new(), first: 0, roms: Roms::default(), sum: None, hard: None, own: None, past: Past::Buttons }
    }

    /// True: all are there.
    fn poll(&mut self, shelf: &mut Shelf) -> Result<bool, String> {
        if let Some(packed) = &mut self.packed {
            if let Some(out) = packed.poll(shelf)? {
                self.finder = Some(roms::Finder::new(out.system, out.system.roms().iter().filter(|r| r.needed_by(&out.name))));
                (self.system, self.name, self.disks, self.first, self.inside, self.packed) = (out.system, out.name, out.disks, out.first, Some(out.inside), None);
            }
            return Ok(false);
        }
        match self.program.poll(self.system, shelf) {
            Poll::Pending => return Ok(false),
            Poll::Ready(done) => done?,
        }
        if let Some(finder) = &mut self.finder {
            if finder.poll(User::Play, shelf)?.is_pending() {
                return Ok(false);
            }
            self.roms = self.finder.take().map_or(Ok(Roms::default()), roms::Finder::finish)?;
        }
        if let Some(hard) = &mut self.hard {
            let Poll::Ready(found) = hard.poll(self.system, shelf) else { return Ok(false) };
            let (disks, own) = found?;
            self.name = own.path.rsplit('/').next().unwrap_or_default().to_string();
            self.loads = disks.into_iter().rev().map(Load::new).collect();
            (self.sum, self.own, self.hard) = (Some(own.whose), Some(own), None);
        }
        let Some(load) = self.loads.last_mut() else { return Ok(true) };
        if !fetch(load, &mut self.data, shelf)? {
            return Ok(false);
        }
        let data = core::mem::take(&mut self.data);
        self.disks.push(data);
        self.loads.pop();
        Ok(self.loads.is_empty())
    }
}

/// What the players hold.
#[derive(Default)]
struct Hands {
    /// Also one let go before the next picture counts for one, and one pressed twice for two.
    keys: Presses,
    /// Buttons of the controllers that are held, and those that went down since the last picture: bits as in `BUTTONS`.
    down: [u32; 2],
    pressed: [u32; 2],
    held: [Held; 2],
    /// Of the last input, for those that may follow it at once, and how `held` is after each of them.
    was: ([u32; 2], u8),
    ahead: Vec<[Held; 2]>,
    /// An Alt that went together with another key is nobody else's until it is let go.
    alt: bool,
    /// Buttons that were held already when the game got them: until they are let go they aren't its own. The keys have that from `Typed::forget`, the
    /// mouse from `Clicks`.
    stale: [u32; 2],
    sticks: [flyback_usb::Buttons; 2],
    /// Since the last picture, in 1/256 of a step, and what is still to come.
    mouse: (i32, i32),
    clicks: Clicks,
    /// The left sticks as far as they are pushed, to the right and up, for a system that hears that.
    pushed: [[i8; 2]; 2],
    /// The right sticks, tilted now.
    tilt: [flyback_usb::Stick; 2],
    swapped: bool,
}

/// The left button of a mouse and the OK of a remote among the keys: no keyboard has it.
pub const FIRE: u8 = 0xE8;

/// Steps of the mouse per picture, in 1/256, with a stick at its end.
const STICK: i64 = 12 * 256;

const ALT: [u8; 2] = [0xE2, 0xE6];
/// Inputs for so many pictures that are made at once. Whatever makes more has the last one for the rest.
const AHEAD: usize = 8;

/// Keys that are the first player's joystick, too: the arrows with the right control key, the keypad, and a remote's.
const JOYSTICK: [(u8, emu::Pad); 16] = {
    use emu::Pad;
    [
        (0x52, Pad::UP), (0x51, Pad::DOWN), (0x50, Pad::LEFT), (0x4F, Pad::RIGHT), (0xE4, Pad::FIRE), (FIRE, Pad::FIRE),
        (0x60, Pad::UP), (0x5A, Pad::DOWN), (0x5C, Pad::LEFT), (0x5E, Pad::RIGHT), (0x62, Pad::FIRE), (0x5D, Pad::DOWN),
        (0x5F, Pad::UP_LEFT), (0x61, Pad::UP_RIGHT), (0x59, Pad::DOWN_LEFT), (0x5B, Pad::DOWN_RIGHT),
    ]
};

/// Those of a USB pad with the bits of `BUTTONS`.
pub fn by_place(held: flyback_usb::Buttons) -> u32 {
    // Between them is the one that opens the menu.
    held.0 & 0x3FFF | held.0 >> 1 & 0xC000
}

impl Hands {
    /// A game starts, or stands still: whatever is held now doesn't count until it is let go.
    fn begin(&mut self, keys: &Keys) {
        *self = Self { swapped: self.swapped, sticks: self.sticks, ..Self::default() };
        for i in 0..2 {
            let pad = keys.pad(i).map_or(flyback_usb::Pad::default(), |look| look.pad);
            self.sticks[i] = pad.left.directions(self.sticks[i]);
            self.stale[i] = by_place(pad.buttons | self.sticks[i]);
        }
        keys.clicks();
        keys.forget_rush();
    }

    fn read(&mut self, keys: &Keys, paused: bool) {
        if paused {
            // What is held for the menu isn't meant for the game, nor what is typed for the bar over it.
            keys.forget_game();
            return self.begin(keys);
        }
        keys.typed(|usage, down| self.keys.push(usage, down));
        self.alt = ALT.iter().any(|&k| self.keys.has(k)) && (self.alt || keys.rush() != 0) && !keys.is_reset();
        // A button that was pressed in the menu doesn't count until it is let go.
        self.clicks.push(keys.clicks());
        for i in 0..2 {
            let Some(look) = keys.pad(i) else {
                (self.down[i], self.pressed[i], self.stale[i], self.sticks[i], self.tilt[i], self.pushed[i]) = Default::default();
                continue;
            };
            self.tilt[i] = look.pad.right.without_dead_zone();
            self.sticks[i] = look.pad.left.directions(self.sticks[i]);
            let left = look.pad.left.without_dead_zone();
            // From -127 to 127, both ways. Whoever uses the cross means that, however worn the stick is.
            let cross = { use flyback_usb::Buttons as B; B::UP | B::DOWN | B::LEFT | B::RIGHT };
            let is_cross = look.pad.buttons & cross != flyback_usb::Buttons::NONE;
            let down = by_place(look.pad.buttons | self.sticks[i]);
            // One that was let go and pressed again since the last look is a new one.
            self.stale[i] &= down & !by_place(look.pressed);
            self.pushed[i] = if is_cross || self.stale[i] & by_place(cross) != 0 { [0; 2] } else { [left.x, left.y.saturating_neg()].map(|v| (v / 258) as i8) };
            // A press counts for the next picture, however short it was. Whoever lets go is seen at once.
            let down = down & !self.stale[i];
            self.pressed[i] |= down & !self.down[i];
            self.down[i] = down;
        }
    }

    /// For the next picture, the buttons whose autofire is to be switched, and those that are held together with Select.
    fn input(&mut self, system: System, binds: &[Bind; BUTTONS.len()]) -> (Input, u32, u32) {
        // Slow near the middle, to hit something, and fast at the end.
        let (way, clicked) = self.clicks.picture();
        let wheel = way.wheel;
        self.mouse = (self.mouse.0.saturating_add(way.x.saturating_mul(256)), self.mouse.1.saturating_add(way.y.saturating_mul(256)));
        let speed = |v: i16| (v as i64 * v.unsigned_abs() as i64 * STICK >> 30) as i32;
        for stick in self.tilt {
            self.mouse = (self.mouse.0.saturating_add(speed(stick.x)), self.mouse.1.saturating_add(speed(stick.y)));
        }
        // What isn't a whole step yet stays for the next picture.
        let whole = |v: &mut i32| {
            let steps = (*v / 256).clamp(i16::MIN.into(), i16::MAX.into());
            *v -= steps * 256;
            steps as i16
        };
        let pressed = core::mem::take(&mut self.pressed);
        self.was = (core::array::from_fn(|i| self.down[i] | pressed[i]), clicked);
        let seen: [_; 2] = core::array::from_fn(|i| self.held[i].picture(self.was.0[i], binds));
        let keys = emu::Keys::of_words(self.keys.picture(system.about().app));
        let way = [whole(&mut self.mouse.0), whole(&mut self.mouse.1)];
        let mut input = self.seen(system, &seen, keys, clicked, way);
        input.mouse.wheel = wheel.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        (input, seen[0].turbo | seen[1].turbo, seen[0].together | seen[1].together)
    }

    /// If more than one picture is made at once: what follows the last input. Autofire goes on from one to the next.
    fn later(&mut self, system: System, binds: &[Bind; BUTTONS.len()]) -> Vec<Input> {
        let mut held = self.held;
        self.ahead = vec![held];
        (1..AHEAD).map(|_| {
            let seen = core::array::from_fn(|i| held[i].picture(self.was.0[i], binds));
            self.ahead.push(held);
            self.seen(system, &seen, emu::Keys::of_words(self.keys.told()), self.was.1, [0; 2])
        }).collect()
    }

    /// So many pictures were made of it.
    fn went_on(&mut self, pictures: u32) {
        if let Some(held) = self.ahead.get((pictures as usize).clamp(1, AHEAD) - 1) {
            self.held = *held;
        }
        self.ahead.clear();
    }

    fn seen(&self, system: System, seen: &[Seen; 2], keys: emu::Keys, clicked: u8, [x, y]: [i16; 2]) -> Input {
        let buttons = clicked | seen[0].mouse | seen[1].mouse;
        let mouse = emu::Mouse { x, y, wheel: 0, left: buttons & 1 != 0, right: buttons & 2 != 0, middle: buttons & 4 != 0 };
        let mut input = Input { pads: seen.map(|s| emu::Pad(s.pad)), keys, mouse, sticks: if system.has_sticks() { self.pushed } else { [[0; 2]; 2] } };
        if self.alt {
            ALT.iter().for_each(|&k| input.keys.set(k, false));
        }
        if !buttons::has_joystick(system) {
            input.keys.set(FIRE, false);
        }
        for (usage, pad) in JOYSTICK {
            if input.keys.has(usage) && buttons::has_joystick(system) {
                input.pads[0] = input.pads[0] | pad;
                input.keys.set(usage, false);
            }
        }
        // Not before: arrows that lie on a button are keys.
        (0..=u8::MAX).filter(|&u| seen.iter().any(|s| s.keys[u as usize / 32] >> (u % 32) & 1 != 0)).for_each(|u| input.keys.set(u, true));
        if self.swapped {
            input.pads.swap(0, 1);
            input.sticks.swap(0, 1);
        }
        input
    }
}
