//! The menu on the screen: keys in, settings to the card, the pages of `flyback-menu` over the picture.

mod off;

pub use off::Off;

use crate::browse::{Browse, Wish};
use crate::far::Hand;
use crate::over::{Over, is_column};
use crate::pull::Behind;
use crate::play::{self, Event, FIRE, Finder, Play, by_place};
use crate::world::{Flyback, Turn};
use crate::{audio::{self, Audio}, card::{self, Shelf}, date, display::Display, picture::Picture, println, restart, time};
#[cfg(feature = "test-keys")]
use crate::scart;
use crate::v3d::{Gpu, Progress};
use alloc::{format, string::{String, ToString}, sync::Arc, vec::Vec};
use core::cell::{Cell, RefCell};
use core::task::Poll;
use core::fmt::Write;
use flyback_games::{System, buttons::{BUTTONS, Does}};
use flyback_gpu::{demo, plain};
use flyback_home::{Bar, Ipv4Addr, Net, Passes, Use, Wants, Where, Wish as Asked, World, Zone};
use flyback_shell::Standing;
use flyback_menu::{filing::Filing, Action, Around, BAUD_STANDARD, Chip, Clock, Button, Count, Cover, Device, Facts, Helper, Menu, Meter, Near, Opened, Running, Settings, Share, Sign, SoundOut, Tally, Text, Usb, View, letters_a_second};
use flyback_saver::Saver;
use flyback_proto::{Desk, KeptNames, Mode, Remote, dither};
use flyback_signal::output::{Chosen, Output};
use flyback_synth::Level;
use flyback_usb::{Events, Hotkeys, Key, Link, Look, Pad, Players, Seats, Swap, Typed, Way, Who, Whose};

/// So long a restart waits at most for the goodbye to those who work here over the network.
const TOLD_US: u64 = 300_000;
/// Until a restart by the shell, for its words to get to whoever is connected.
const SAID_US: u64 = 700_000;
/// So long a restart that would lose a text can be asked for once more.
const WARNED_US: u64 = 30_000_000;
/// How long a restart by the keyboard waits for the game.
const RESET_US: u64 = 1_500_000;
/// Longest wait for a stick that is still storing.
const STICKS_US: u64 = 5_000_000;
/// The same with a hard disk that has still to be written.
const HARD_US: u64 = 10_000_000;
/// Drawn per turn of the main loop, as in status.rs.
const LINES: usize = 32;
/// How often what is shown is looked at again without a key: a second counts down.
const REFRESH_US: u64 = 200_000;

/// What is pressed for the menu and the shell.
#[derive(Clone, Copy, Debug)]
pub enum Did {
    Button(Button, bool),
    /// The next one in `Keys::typed`, for the shell: here is only its place in the order.
    Key,
}

/// Keys and controllers on their way from USB to the menu, and to a game.
pub struct Keys {
    events: RefCell<Events<Did>>,
    players: Cell<Players>,
    typed: Cell<Typed>,
    device: Cell<Option<(u16, u16)>>,
    types: Cell<bool>,
    radio: Cell<Option<bool>>,
    /// The keys belong to a game, but for a few.
    game: Cell<bool>,
    /// It is a US keyboard, by the settings.
    pub us: Cell<bool>,
    /// The keys belong to the shell, but for a few.
    shell: Cell<bool>,
    /// And the shell gives them to a computer it called.
    called: Cell<bool>,
    /// The mouse alone, for a game: its buttons by their number.
    clicks: RefCell<Events<(u8, bool)>>,
    /// And its wheel, for an app.
    wheel: Cell<i32>,
    /// Those from afar, and whether a person goes first (far.rs).
    pub hand: Hand,
    /// What they are called and send, for the page that shows it.
    pub seats: RefCell<Seats>,
    /// Went down on any controller since the menu last asked: bits by their place.
    fresh: Cell<u32>,
    /// The next key of a keyboard goes nowhere but here.
    catches: Cell<bool>,
    caught: Cell<Option<u8>>,
    /// Held to go forward or back in a game: bits as in play/rewind.rs. And those that went down since somebody asked.
    rush: Cell<u8>,
    rushed: Cell<u8>,
    /// Flyback's own, which all begin with the key with the window, and whether what is in front has such a key itself.
    hotkeys: Cell<Hotkeys>,
    passes: Cell<bool>,
    /// Shift was held or pressed, ever since the start.
    shift: Cell<bool>,
    /// Ctrl+Alt+Del was pressed, once however long it is held.
    reset: Cell<bool>,
    /// The pointer is beside the picture of the game, or on the bar: the buttons of the mouse aren't the game's. As bits those that went down then.
    beside: Cell<bool>,
    aside: Cell<u8>,
    #[cfg(feature = "test-keys")]
    points: Cell<bool>,
    /// Buttons of its mouse.
    #[cfg(feature = "test-keys")]
    pressed: Cell<u8>,
    #[cfg(feature = "test-keys")]
    asked: Cell<Option<alloc::string::String>>,
}

/// Page Up and Down with the key with the window go through the time of a game, and End stays fast. Remotes have keys for it.
fn rushes(key: Key, hot: bool) -> Option<u8> {
    match key {
        Key::Consumer(0xB3) => Some(play::FORWARD),
        Key::Consumer(0xB4) => Some(play::BACK),
        Key::Keyboard(0x4E) if hot => Some(play::FORWARD),
        Key::Keyboard(0x4B) if hot => Some(play::BACK),
        Key::Keyboard(0x4D) if hot => Some(play::KEEP),
        _ => None,
    }
}

impl Keys {
    pub const fn new() -> Self {
        Self {
            events: RefCell::new(Events::NONE), players: Cell::new(Players::NONE), typed: Cell::new(Typed::NONE), hotkeys: Cell::new(Hotkeys::NONE), passes: Cell::new(false), device: Cell::new(None), types: Cell::new(false), radio: Cell::new(None), game: Cell::new(false), us: Cell::new(false), shell: Cell::new(false), called: Cell::new(false), clicks: RefCell::new(Events::NONE), wheel: Cell::new(0), hand: Hand::NONE, seats: RefCell::new(Seats::NONE), fresh: Cell::new(0), catches: Cell::new(false), caught: Cell::new(None), rush: Cell::new(0), rushed: Cell::new(0), shift: Cell::new(false), reset: Cell::new(false), beside: Cell::new(false), aside: Cell::new(0),
            #[cfg(feature = "test-keys")]
            points: Cell::new(false),
            #[cfg(feature = "test-keys")]
            pressed: Cell::new(0),
            #[cfg(feature = "test-keys")]
            asked: Cell::new(None),
        }
    }

    /// From a keyboard that may name two keys the wrong way round.
    pub fn push_of(&self, swap: Swap, key: Key, down: bool) {
        self.push(swap.turn(key, !self.us.get()), down);
    }

    pub fn push(&self, key: Key, down: bool) {
        self.person_presses(down);
        if down && matches!(key, Key::Keyboard(0xE1 | 0xE5)) {
            self.shift.set(true);
        }
        if let (Key::Keyboard(usage), true, true) = (key, down, self.catches.get()) {
            self.catches.set(false);
            return self.caught.set(Some(usage));
        }
        if let Key::Button(n @ 0..8) = key {
            let (bit, aside) = (1 << n, self.aside.get());
            if if down { self.beside.get() } else { aside & bit != 0 } {
                self.aside.set(if down { aside | bit } else { aside & !bit });
                return Button::from_key(key).into_iter().for_each(|b| self.press(b, down));
            }
            self.clicks.borrow_mut().push((n, down), !down);
        }
        // A remote's OK is the fire button next to its arrows, which are a keyboard's.
        let typed = match key {
            Key::Keyboard(usage) => Some(usage),
            Key::Consumer(0x41) | Key::Button(0) => Some(FIRE),
            _ => None,
        };
        // With the key with the window, wherever one is.
        let whose = match key {
            Key::Keyboard(usage) => change(&self.hotkeys, |keys| keys.whose(usage, down, self.passes.get() && self.game.get())),
            _ => Whose::Theirs,
        };
        if let (Whose::Flybacks, Key::Keyboard(usage)) = (whose, key)
            && let Some(button) = Button::with_super(usage)
        {
            return self.press(button, down);
        }
        if let Some(bit) = rushes(key, whose == Whose::Flybacks) {
            // Only for what is in front, and until it is let go.
            let held = self.rush.get();
            if if down { self.game.get() } else { held & bit != 0 } {
                self.rushed.set(self.rushed.get() | if down { bit } else { 0 });
                return self.rush.set(if down { held | bit } else { held & !bit });
            }
        }
        if whose != Whose::Theirs {
            return;
        }
        if let Some(usage) = typed {
            change(&self.typed, |typed| typed.push(usage, down));
            if self.shell.get() {
                self.events.borrow_mut().push(Did::Key, !down);
            }
            if change(&self.typed, Typed::resets) {
                self.reset.set(true);
            }
        }
        // The menu key as the right Amiga key, which many keyboards don't have: with Ctrl and the left one it restarts the machine.
        if key == Key::Keyboard(0x65) && down && self.game.get() && change(&self.typed, |typed| typed.is_amiga()) {
            return;
        }
        // What the menu has seen going down it must see going up.
        let game = self.game.get() && down;
        let shell = self.shell.get() && down;
        let Some(button) = (if game { Button::in_game(key) } else if shell { Button::in_shell(key, self.called.get()) } else { Button::from_key(key) }) else {
            if down && !game && !matches!(key, Key::Keyboard(_)) {
                println!("no use for the key {key}");
            }
            return;
        };
        self.press(button, down);
    }

    /// Whether Shift went down since the start.
    pub fn had_shift(&self) -> bool {
        self.shift.get()
    }

    /// What is held of these.
    pub fn rush(&self) -> u8 {
        self.rush.get()
    }

    /// The same with what was held for a moment since the last call.
    pub fn take_rush(&self) -> u8 {
        self.rush.get() | self.rushed.take()
    }

    /// Whatever of them is held goes on for nobody.
    pub fn forget_rush(&self) {
        self.rush.set(0);
        self.rushed.set(0);
    }

    pub fn press(&self, button: Button, down: bool) {
        self.events.borrow_mut().push(Did::Button(button, down), !down);
    }

    pub fn move_mouse(&self, x: i16, y: i16, wheel: i16) {
        self.person_moves(x, y, wheel);
        let way = Way { x: x.into(), y: y.into(), wheel: wheel.into() };
        self.events.borrow_mut().go(way);
        self.clicks.borrow_mut().go(way);
        self.wheel.set(self.wheel.get().saturating_add(way.wheel));
    }

    /// A key for the app in front, pressed and let go.
    fn tap(&self, usage: u8) {
        change(&self.typed, |typed| [true, false].into_iter().for_each(|down| typed.push(usage, down)));
    }

    /// What the mouse did since the last call, for a game: its buttons are 0 left, 1 right, 2 middle.
    pub fn clicks(&self) -> (Vec<(Way, (u8, bool))>, Way) {
        self.clicks.borrow_mut().take()
    }

    /// See `beside`.
    pub fn set_beside(&self, beside: bool) {
        self.beside.set(beside);
    }

    pub fn give_to_shell(&self, shell: bool, called: bool) {
        self.shell.set(shell);
        self.called.set(called);
    }

    fn take(&self) -> (Vec<(Way, Did)>, Way) {
        self.events.borrow_mut().take()
    }

    /// Like `typed`, for the place of one key among the events.
    pub fn typed_one(&self, tell: impl FnMut(u8, bool)) {
        change(&self.typed, |typed| typed.take_one(tell));
    }

    /// The same for a game that stands still: what is typed meanwhile may be the shell's.
    pub fn forget_game(&self) {
        if !self.shell.get() {
            self.forget_typed();
        }
    }

    /// Calls `tell` for every key of the keyboards that went down (true) or up since the last call, by its usage in the HID tables.
    /// The menu gets its keys all the same.
    pub fn typed(&self, tell: impl FnMut(u8, bool)) {
        change(&self.typed, |typed| typed.take(tell));
    }

    /// Ctrl+Alt+Del is held.
    pub fn is_reset(&self) -> bool {
        self.typed.get().is_reset()
    }

    /// Call before the first `typed`: what was typed before is not meant for it.
    pub fn forget_typed(&self) {
        change(&self.typed, Typed::forget);
    }

    /// What controller 0 or 1 is doing, with every button pressed since the last call. None: not plugged in. Only one may ask.
    pub fn pad(&self, player: usize) -> Option<Look> {
        self.hand.pad(player, change(&self.players, |players| players.look(player)))
    }

    /// A number for a new controller, if there is one left.
    pub fn plug_pad(&self, who: Who) -> Option<usize> {
        let player = change(&self.players, |players| players.plug(who, time::micros()))?;
        self.seats.borrow_mut().plug(player, who.id, time::micros());
        audio::tell(flyback_synth::Event::ControllerIn);
        Some(player)
    }

    /// What it calls itself, if it does.
    pub fn name_pad(&self, player: usize, link: Link, name: &str) {
        self.seats.borrow_mut().name(player, link, name);
    }

    /// Whether the page with all controllers is open.
    fn watch_pads(&self, yes: bool) {
        // A copy: whoever plays asks for what was pressed, too.
        self.seats.borrow_mut().look(yes, |player| self.players.get().look(player).map_or(Pad::default(), |l| l.pad));
    }

    pub fn update_pad(&self, player: usize, pad: Pad) {
        self.person_plays(player, &pad);
        let before = self.players.get().held(player);
        let watched = {
            let mut seats = self.seats.borrow_mut();
            seats.report(player, pad, time::micros());
            seats.is_looked_at()
        };
        if !watched {
            self.fresh.set(self.fresh.get() | by_place(pad.buttons) & !by_place(before));
        }
        // What is pressed for that page isn't for the menu, but what was held before it can be let go.
        change(&self.players, |players| players.update(player, pad, |key, down| if !watched || !down { self.push(key, down) }));
    }

    pub fn unplug_pad(&self, player: usize) {
        self.person_plays(player, &Pad::default());
        audio::tell(flyback_synth::Event::ControllerOut);
        self.seats.borrow_mut().unplug(player, time::micros());
        change(&self.players, |players| players.unplug(player, time::micros(), |key, down| self.push(key, down)));
    }

    /// A keyboard by radio is known, and whether it is here.
    pub fn set_radio(&self, keyboard: Option<bool>) {
        self.radio.set(keyboard);
    }

    pub fn radio(&self) -> Option<bool> {
        self.radio.get()
    }

    /// Vendor and product of the remote or keyboard.
    pub fn set_device(&self, device: Option<(u16, u16)>, types: bool) {
        self.types.set(types);
        self.device.set(device);
    }

    /// A keyboard is there, or a remote that says that it is one.
    pub fn types(&self) -> bool {
        #[cfg(feature = "test-keys")]
        if MADE_UP.load(core::sync::atomic::Ordering::Relaxed) {
            return true;
        }
        self.types.get()
    }

    pub fn device(&self) -> Option<(u16, u16)> {
        self.device.get()
    }
}

/// For tests: as if a keyboard was plugged in.
#[cfg(feature = "test-keys")]
pub static MADE_UP: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub fn change<T: Copy, R>(cell: &Cell<T>, f: impl FnOnce(&mut T) -> R) -> R {
    let mut value = cell.get();
    let result = f(&mut value);
    cell.set(value);
    result
}

/// What only the main loop knows, as text.
#[derive(Default)]
pub struct Report {
    pub details: Text<512>,
}

/// What is under the page's own texts and lines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Below {
    Nothing,
    /// The graphics chip draws there.
    Waiting,
    /// It has drawn.
    There,
    /// The CPU draws it, without an effect.
    Plain,
}

/// The sign that somebody controls, and what is under it.
pub type Private = Option<Arc<Cover>>;

struct Drawing {
    page: usize,
    /// The next one.
    line: usize,
    view: View,
    below: Below,
    cover: Option<Cover>,
}

pub struct Osd {
    menu: Menu,
    play: Play,
    gpu: Gpu,
    /// The page being drawn.
    drawing: Option<Drawing>,
    /// The page on the screen, if any.
    shown: Option<usize>,
    refresh: u64,
    /// There is nothing but this sign of somebody's control: it needs no new page.
    signed: Option<Sign>,
    /// The firmware's last answer.
    pub chip: Option<Chip>,
    /// There is nothing but the overlay with this look at the counters, and perhaps a sign.
    looked: Option<(u32, Option<Sign>)>,
    /// Of each page over the picture: where it names somebody.
    private: [Private; 2],
    /// The mode before the one on trial.
    before: Option<Mode>,
    /// The picture was moved or stretched, and the signal starts anew for it.
    places: bool,
    #[cfg(feature = "test-keys")]
    watch: scart::Watch,
    /// The display's.
    output: Option<Chosen>,
    /// Names of the sender's scenes, and whether it is locked.
    scenes: KeptNames,
    locked: bool,
    /// Ctrl+Alt+Del: the restart comes when the game has its state on the card, but not later than this.
    reset: bool,
    /// By the shell: then.
    restart_at: Option<u64>,
    /// Those who work here over the network were told that it is over, or had their time for it: until then no restart.
    pub told: bool,
    told_by: Option<u64>,
    /// When somebody was told that a restart loses a text.
    warned: u64,
    /// What can be chosen for the processor.
    pub clock: Option<Clock>,
    /// The game has to be over by then, because of a restart.
    leaving: Option<u64>,
    /// On their way to the card, since when, and whether they are written.
    saving: Option<(Settings, u64, card::Written)>,
    /// The same for autoexec.sh, and whether that is open in an editor.
    filing: Filing,
    pub edits_start: bool,
    /// Why they couldn't be written when there was no more time.
    unwritten: Option<String>,
    /// To be done in the next turn.
    later: Option<Action>,
    /// Files for an app, and what the menu wants there next.
    browse: Browse,
    wish: Option<Wish>,
    /// Notches of the wheel that an app hasn't got yet, and when it gets the next one.
    notches: (i32, u64),
    /// What a remote or a controller has for the shell.
    for_shell: Events<Did>,
    /// Pressed after a page was chosen, before it was open.
    first: Vec<Button>,
    /// The bar has the keys: in the shell, or over something else.
    bar: bool,
    pub over: Over,
    /// `is_used` in the last turn.
    used: bool,
    /// The menu was open in the last turn already.
    pads_seen: bool,
    /// The picture is to be pulled down with keys.
    pull: bool,
    /// Super+Tab or Super+Escape: where that leads depends on the shell, too.
    lead: Option<Button>,
    /// The shell's own programs that stand still, for the page of what is open: what `go` calls them, and what is known of them.
    pub programs: Vec<(String, Standing)>,
    /// A command for the shell.
    type_in: Option<String>,
    /// Letters for its line.
    letters: Vec<char>,
    /// Looks for the text adventure that was chosen in the list of games: the shell wants its path.
    story: Option<Finder>,
    /// A stick that is to be ejected.
    eject: Option<String>,
    /// The pages were given up: a new mode, or the signal began anew.
    replaced: bool,
    pub flyback: Flyback,
    #[cfg(feature = "test-keys")]
    test: crate::world::Test,
}

impl Osd {
    pub fn new(settings: Settings, audio: &mut Audio, display: &mut Display) -> Self {
        audio.set_volume(settings.volume);
        display.set_places(settings);
        Self {
            menu: Menu::new(settings), play: Play::new(), gpu: Gpu::new(), drawing: None, shown: None, refresh: 0, signed: None, chip: None, looked: None, private: [const { None }; 2], before: None, output: display.output(), scenes: KeptNames::NONE, locked: false, reset: false, restart_at: None, told: false, told_by: None, warned: 0, clock: None, leaving: None, saving: None, filing: Filing::default(), edits_start: false, unwritten: None, later: None, browse: Browse::default(), wish: None, notches: (0, 0), for_shell: Events::NONE, first: Vec::new(), bar: false, over: Over::new(display.mode()), used: false, pads_seen: false, pull: false, lead: None, programs: Vec::new(), type_in: None, letters: Vec::new(), story: None, eject: None, replaced: false, flyback: Flyback::default(),
            #[cfg(feature = "test-keys")]
            test: Default::default(),
            places: false,
            #[cfg(feature = "test-keys")]
            watch: scart::Watch::new(),
        }
    }

    /// Nothing was ever set on this card, also not which keyboard it is.
    pub fn is_new(&self) -> bool {
        self.menu.settings.is_new
    }

    /// See `Gpu::about`.
    pub fn chip(&mut self) -> Option<([u32; 2], u32)> {
        self.gpu.about()
    }

    pub fn zone(&self) -> Zone {
        self.menu.settings.zone
    }

    /// Files, the game and settings, for the shell: for this turn of the main loop.
    pub fn world<'a>(&'a mut self, user: crate::card::User, shelf: &'a mut Shelf, audio: &'a mut Audio) -> Turn<'a> {
        Turn { flyback: &mut self.flyback, shelf, play: &mut self.play, menu: &mut self.menu, output: self.output, clock: self.clock, audio, user }
    }

    /// It goes off or starts anew.
    pub fn is_leaving(&self) -> bool {
        self.reset || self.flyback.off.is_leaving()
    }

    /// Large letters, and the keyboard.
    pub fn typing(&self) -> (bool, flyback_app::Layout) {
        (self.menu.settings.large, self.menu.settings.keyboard)
    }

    /// Who controls this device from afar, for the TV set, and whether they have to wait for a person here.
    /// `beside`: where the menu of the bar is.
    pub fn sign(&mut self, name: Option<&str>, waits: bool, beside: Option<(i32, i32, i32, i32)>) {
        if self.menu.sign.as_ref().map(|s| (&s.name[..], s.waits, s.beside)) != name.map(|n| (n, waits, beside)) {
            self.menu.sign = name.map(|n| Sign { name: n.to_string(), waits, beside });
            self.refresh = 0;
        }
    }

    /// What isn't for a video: whether nothing else is over the picture, and where it is on each page.
    pub fn private(&self) -> (bool, &[Private; 2]) {
        (self.signed.is_some(), &self.private)
    }

    pub fn take_replaced(&mut self) -> bool {
        core::mem::take(&mut self.replaced)
    }

    pub fn take_events(&mut self) -> (Vec<(Way, Did)>, Way) {
        self.for_shell.take()
    }

    /// The page that was just asked for gets these as soon as it is open.
    pub fn press_first(&mut self, buttons: impl Iterator<Item = Button>) {
        self.first.extend(buttons);
    }

    pub fn take_intro(&mut self) -> Option<Saver> {
        self.flyback.intro.take()
    }

    /// What comes without a key, and after how many microseconds.
    pub fn saver(&self) -> (Saver, u64) {
        (self.menu.settings.saver, self.menu.settings.saver_after as u64 * 60_000_000)
    }

    pub fn take_pull(&mut self) -> bool {
        core::mem::take(&mut self.pull)
    }

    pub fn take_lead(&mut self) -> Option<Button> {
        self.lead.take()
    }

    /// The games one can go to at once. `None`: one is on its way already.
    pub fn games(&self) -> Option<Vec<u32>> {
        (!self.play.is_choosing()).then(|| self.play.at_hand())
    }

    /// The one that stands still right behind the shell.
    pub fn frozen(&self) -> Option<u32> {
        self.play.opened().next().map(|o| o.id).filter(|_| self.play.guest().is_some_and(|(_, frozen, _)| frozen))
    }

    /// What an app hands over.
    pub fn take_gift(&mut self) -> Option<flyback_home::Gift> {
        self.play.take_gift()
    }

    pub fn take_giver(&mut self) -> Option<u32> {
        self.play.take_giver()
    }

    /// To one of the games, or to the shell.
    pub fn jump(&mut self, game: Option<u32>) {
        match game {
            Some(id) => self.play.jump(id),
            None => self.play.freeze(),
        }
    }

    /// What is right behind the shell, or behind the game in front.
    pub fn behind(&self, game: bool) -> Option<Behind> {
        self.play.behind().map(Behind::Program).or(game.then_some(Behind::Shell))
    }

    /// Which program goes on, and has the screen.
    pub fn front(&self) -> Option<u32> {
        self.play.opened().next().map(|o| o.id).filter(|_| self.play.guest().is_some_and(|(_, frozen, _)| !frozen))
    }

    pub fn is_changing(&self) -> bool {
        self.play.is_changing()
    }

    #[cfg(feature = "test-keys")]
    pub fn look_at_fields(&mut self, vsync: &crate::display::Vsync, display: &mut Display) {
        self.play.seen.look(vsync, display);
    }

    pub fn picture_of(&self, id: u32) -> Option<Arc<flyback_home::Picture>> {
        self.play.picture_of(id)
    }

    /// The one in front was pulled away.
    pub fn bring(&mut self, behind: Behind) {
        match behind {
            Behind::Shell => self.play.freeze(),
            Behind::Program(id) => self.play.come(id),
        }
    }

    /// From the page of letters, for the line of the shell.
    pub fn take_letters(&mut self) -> Vec<char> {
        core::mem::take(&mut self.letters)
    }

    /// For the pages of what is open, near and in the network.
    #[inline(never)]
    fn around(&mut self, shelf: &mut Shelf, audio: &mut Audio) -> Around {
        let programs: Vec<Opened> = self.programs.iter().rev().map(|(name, o)| Opened { id: o.number, name: name.clone(), title: o.title.clone(), state: o.state() }).collect();
        let world = self.world(crate::card::User::Shell, shelf, audio);
        let open = world.opened().into_iter().map(|o| Opened { id: o.id, name: o.folder.rsplit('/').next().unwrap_or("").into(), title: o.title, state: if o.front { "in front" } else if o.whole { "" } else { "on the card" } });
        let open = open.chain(programs).collect();
        let shares = world.mounts().into_iter().map(|m| Share { name: m.name, kept: m.kept }).collect();
        let home = match world.home() {
            Where::Disk(name) => name,
            _ => String::new(),
        };
        let door = &self.flyback.door;
        let devices = door.air.paired.iter().map(|p| Device { name: p.name.clone(), here: p.here, battery: p.battery.clone() }).collect();
        let link = self.flyback.lines.link();
        let first = |a: Option<&Ipv4Addr>| a.map(|a| format!("{a}")).unwrap_or_default();
        let place = Near {
            has_cable: door.wired.cable.is_some(),
            is_fixed: door.wired.fixed.is_some(),
            address: link.as_ref().map(|l| format!("{}/{}", l.address, l.prefix)).unwrap_or_default(),
            gateway: first(link.as_ref().and_then(|l| l.router.as_ref())),
            names: first(link.as_ref().and_then(|l| l.names.first())),
            left: door.wired.trial.as_ref().map(|t| t.until.saturating_sub(time::micros()).div_ceil(1_000_000)),
        };
        let stan = Helper { is_on: !door.stan.off, place: flyback_shell::place_of(&door.stan.address), model: door.stan.model.clone(), has_key: !door.stan.key.is_empty() };
        Around { open, devices, place, name: door.name.clone(), address: door.address.clone().unwrap_or_default(), lets_in: !door.off, shares, home, stan }
    }

    pub fn take_command(&mut self) -> Option<String> {
        self.type_in.take()
    }

    /// A line over the picture, for a moment.
    pub fn tell(&mut self, message: core::fmt::Arguments) {
        self.menu.tell(message, time::micros());
    }

    /// A page of the menu is open.
    pub fn is_open(&self) -> bool {
        self.menu.is_open()
    }

    /// What is on it is no business of Stan's.
    pub fn is_for_people(&self) -> bool {
        self.menu.is_for_people()
    }

    /// Or the bar, or it is about to be: a mode chosen there stays as long, whatever the sender asks for, and a game stands still.
    pub fn is_used(&self) -> bool {
        self.menu.is_open() || self.menu.is_returning() || self.bar || !self.flyback.wishes.is_empty()
    }

    /// A page is over that was chosen in the bar.
    pub fn take_return(&mut self) -> bool {
        self.menu.take_return()
    }

    /// Whether the bar has the keys now, and what of it is to be seen over the picture that isn't the shell's.
    /// `tip`: the pointer, if somebody sees it.
    pub fn show_bar(&mut self, has_keys: bool, over: Option<&Bar>, tip: Option<(i32, i32)>, now: u64) {
        self.bar = has_keys;
        if over.is_some_and(is_column) && !self.menu.is_open() && self.menu.set_pointer(tip, now) {
            self.refresh = 0;
        }
        if self.over.show(over, now) {
            self.refresh = 0;
        }
    }

    /// Whether the texts are on the screen; writing them costs time.
    pub fn wants_report(&self) -> bool {
        self.shown.is_some() && self.menu.is_open()
    }

    /// Whether somebody wants to know about the picture, be it that a page is over that at the moment.
    pub fn has_overlay(&self) -> bool {
        self.menu.overlay
    }

    /// Looks at the counters for it, now and then.
    fn count(&mut self, sender: bool, display: &Display, picture: &Picture, audio: &Audio, now: u64) {
        self.play.count(self.menu.overlay);
        if !self.menu.overlay {
            if self.menu.meter.number != 0 {
                self.menu.meter = Meter::default();
            }
            return;
        }
        let (who, mut count) = match self.play.counted(self.is_used()) {
            Some((who, count)) => (who, Count { gaps: audio.all_gaps, ..count }),
            None if sender => (flyback_menu::Who::Sender, picture.count),
            None => (flyback_menu::Who::Flyback, Count::default()),
        };
        if self.menu.meter.is_due(who, display.signals(), now) {
            count.vsyncs = Tally { count: display.count(), last: now - display.since_vsync() };
            self.menu.meter.look(who, display.signals(), now, count);
            (self.menu.meter.line_ns, self.menu.meter.chip) = (display.line_ns(), self.chip);
            self.play.counts_anew();
            self.refresh = 0;
        }
    }

    /// What the sender says of itself.
    pub fn desk(&mut self, desk: &Desk, mode: Option<Mode>, now: u64) {
        self.scenes.keep(&desk.scenes);
        self.locked = desk.locked;
        if let (Some(mode), Some(shape)) = (mode, desk.shape) {
            self.menu.adopt(mode, shape, now);
        }
    }

    /// What the sender should know of the menu.
    pub fn remote(&mut self, mode: Mode) -> Remote {
        self.menu.remote(time::micros(), mode)
    }

    /// Whether the radio is to be on.
    pub fn bluetooth(&self) -> bool {
        self.menu.settings.bluetooth && !self.flyback.off.is_leaving()
    }

    /// Whether the network without a cable is to be on. Until the very end: the goodbye to whoever is connected goes over it.
    pub fn wifi(&self) -> bool {
        self.menu.settings.wifi
    }

    /// Whether the file of the start runs.
    pub fn starts_file(&self) -> bool {
        self.menu.settings.autoexec
    }

    /// How loud Flyback itself is.
    pub fn system_sound(&self) -> Level {
        self.menu.settings.system_sound
    }

    /// What the letters on its screen sound like.
    pub fn manner(&self) -> flyback_synth::Manner {
        self.menu.settings.manner
    }

    /// Letters in a second on the shell's screen, 0: all at once.
    pub fn letters_a_second(&self) -> u32 {
        letters_a_second(self.flyback.baud(&self.menu.settings))
    }

    /// True once: the shell's screen is a slow one, and nobody has been told how to change that.
    pub fn take_slow_news(&mut self, now: u64) -> bool {
        let is_new = !self.flyback.tested && self.menu.settings.baud.is_none();
        if is_new {
            self.menu.change(now, |s| s.baud = Some(BAUD_STANDARD));
        }
        is_new
    }

    /// Where it is to come out.
    pub fn sound_out(&self) -> SoundOut {
        self.menu.settings.sound_out
    }

    /// Call in every turn of the main loop.
    #[expect(clippy::too_many_arguments, reason = "all of them belong to the main loop")]
    pub fn poll(&mut self, keys: &Keys, report: &Report, sender: bool, display: &mut Display, picture: &mut Picture, audio: &mut Audio, shelf: &mut Shelf) {
        let saved = shelf.poll();
        let now = time::micros();
        match saved {
            Some((n, Ok(()))) => self.menu.tell(format_args!("State {n} saved"), now),
            Some((n, Err(_))) => {
                self.play.not_saved(n);
                self.menu.tell(format_args!("State {n} not saved: card full or locked?"), now);
            }
            None => {}
        }
        // With an imitated machine in front it is meant for that one. The bar and the pages are Flyback's, also over a game: from there a restart is
        // always possible.
        if keys.reset.take() && !self.reset && !(keys.game.get() && !self.is_used() && self.play.chord()) {
            println!("restart by Ctrl+Alt+Del");
            self.reset = true;
        }
        if core::mem::take(&mut self.flyback.restart) {
            self.restart_at.get_or_insert(now + SAID_US);
        }
        self.reset |= self.restart_at.is_some_and(|at| now >= at);
        if self.reset {
            self.told |= now > *self.told_by.get_or_insert(now + TOLD_US);
        }
        if self.reset && self.told && self.leave(shelf, true) {
            self.later = Some(Action::Restart);
        }
        self.act_later(audio, shelf);
        self.switch_off(display, audio, shelf);
        self.browse(shelf);
        if let Some(Poll::Ready(found)) = self.story.as_mut().map(|s| s.poll(shelf)) {
            self.story = None;
            match found {
                Some(path) => self.open_story(&path),
                None => self.menu.tell(format_args!("It isn't on the card any more"), now),
            }
        }
        if let Some(name) = &self.eject
            && let Poll::Ready(done) = shelf.sticks.eject(name, now)
        {
            match done {
                Ok(names) => self.menu.tell(format_args!("{} can be pulled out", names.join(" and ")), now),
                Err(why) => self.menu.tell(format_args!("{name}: {why}"), now),
            }
            self.eject = None;
        }
        if !keys.game.get() {
            // The click that starts a game isn't meant for it.
            keys.clicks();
        }
        self.wheel(keys, now);
        // Only a test changes it.
        self.output = display.output();
        self.play(keys, sender, display, picture, audio, shelf);
        self.count(sender, display, picture, audio, now);
        self.play.keyboard = self.typing().1;
        self.play.network(&mut self.flyback.lines, &mut self.flyback.door);
        if core::mem::replace(&mut self.flyback.apps_read, shelf.apps.times) != shelf.apps.times {
            self.flyback.door.passes.apps = wants(shelf);
        }
        // Most of the time there is nothing to show.
        let passes = if self.menu.is_open() || !self.flyback.wishes.is_empty() || self.flyback.door.passes.asks.is_some() { self.flyback.door.passes.clone() } else { Passes::new() };
        let around = if self.menu.is_open() || !self.flyback.wishes.is_empty() { self.around(shelf, audio) } else { Around::default() };
        // A copy, as a key may change them; the pictures in it are shared.
        let (states, disk) = self.play.states();
        let column = self.over.column().filter(|_| !self.menu.is_open()).cloned();
        let opens = self.menu.is_open() || column.is_some() || !self.flyback.wishes.is_empty();
        (self.flyback.mode, self.flyback.shows_pc) = (Some(display.mode()), sender && !picture.playing);
        let states = if opens { states.clone() } else { Default::default() };
        let options = if opens { self.play.options().collect::<Vec<_>>() } else { Vec::new() };
        let system = self.play.system_shown();
        let frozen = self.play.title().is_none();
        let game = (!frozen || self.play.guest().is_some()).then(|| Running { system, frozen, drives: self.play.drives(), options: &options, for_all: self.play.for_all(), layout: self.play.layout().filter(|_| opens), disk, states: &states, now: date::now() });
        #[cfg(feature = "test-keys")]
        if display.has_hardware() {
            self.watch.poll(display.period_ns() * 2 / 1000, display.count());
        }
        let text = |t| core::str::from_utf8(t).unwrap_or("");
        let scenes = self.scenes;
        let usb = if opens { plugged(shelf) } else { Vec::new() };
        // Keys only change it from the next turn on.
        let browse = core::mem::take(&mut self.browse);
        let seats = keys.seats.borrow();
        let mut facts = Facts {
            mode: display.mode(),
            output: self.output,
            sender,
            details: text(report.details.bytes()),
            scenes: scenes.names(),
            locked: self.locked,
            passes: &passes,
            games: shelf.library(),
            files: browse.folder(),
            usb: &usb,
            pads: seats.all(),
            clock: self.clock,
            game,
            around: &around,
            bar: column.as_ref(),
        };
        for wish in core::mem::take(&mut self.flyback.wishes) {
            self.refresh = 0;
            let action = match wish {
                Asked::Show(sheet) => self.menu.open_sheet(sheet, now, &facts),
                Asked::Page(sheet) => self.menu.show_page(sheet, now, &facts),
                Asked::Try(mode) => self.menu.try_mode(mode, now, &facts),
                Asked::Place => Some(Action::Place),
                Asked::Away => {
                    // Out of a page that lies on another one, too.
                    for _ in 0..4 {
                        if self.menu.is_open() {
                            let action = self.menu.key(Button::Back, true, now, &facts);
                            self.menu.key(Button::Back, false, now, &facts);
                            self.act(action, display, picture, audio, shelf);
                        }
                    }
                    self.menu.take_return();
                    None
                }
                Asked::Output(name) => Some(Action::Output(Output::from_name(name))),
                Asked::Clock(mhz) => Some(Action::Clock { fast: mhz == flyback_home::CLOCKS[1] }),
                Asked::Previous => Some(Action::PreviousKernel),
                other => {
                    self.asked(other, sender, picture);
                    None
                }
            };
            self.act(action, display, picture, audio, shelf);
            facts.mode = display.mode();
        }
        let was_open = self.menu.is_open();
        // What went down before this page was there has opened it, or was the game's.
        let (pressed, caught) = (keys.fresh.take(), keys.caught.take());
        if self.pads_seen && pressed != 0 {
            self.menu.pressed(pressed, now, &facts);
            self.refresh = 0;
        }
        self.pads_seen = was_open;
        if let Some(usage) = caught {
            let action = self.menu.take_key(usage, now, &facts);
            self.act(action, display, picture, audio, shelf);
            self.refresh = 0;
        }
        for button in core::mem::take(&mut self.first) {
            // Any of them may have closed it.
            if self.menu.is_open() {
                let action = self.menu.key(button, true, now, &facts);
                self.menu.key(button, false, now, &facts);
                self.act(action, display, picture, audio, shelf);
                facts.mode = display.mode();
            }
        }
        let (events, rest) = keys.take();
        for (way, did) in events.into_iter().map(|(way, did)| (way, Some(did))).chain([(rest, None)]) {
            let action = self.mouse(way, now, &facts);
            if action.is_some() {
                self.act(action, display, picture, audio, shelf);
                facts.mode = display.mode();
            }
            let (button, down) = match did {
                Some(Did::Button(button, down)) => (button, down),
                Some(Did::Key) => {
                    self.for_shell.push(Did::Key, false);
                    continue;
                }
                None => continue,
            };
            if matches!(button, Button::Main | Button::Guide) && !self.menu.is_open() {
                self.for_shell.push(Did::Button(button, down), !down);
                self.bar |= down;
                continue;
            }
            if button == Button::Receive {
                if down && !self.menu.is_open() {
                    self.flyback.receive(!self.flyback.receiving);
                    if self.flyback.receiving {
                        self.play.freeze();
                    }
                }
                continue;
            }
            if button == Button::Play {
                if down {
                    self.play.pause_song();
                }
                continue;
            }
            if button == Button::Next {
                if down && !self.menu.is_open() && (!sender || picture.playing) {
                    self.lead = Some(button);
                }
                continue;
            }
            if button == Button::Shell && sender && !picture.playing {
                if down && !self.menu.is_open() {
                    self.flyback.receive(false);
                }
                continue;
            }
            if button == Button::Shell {
                if down && !self.menu.is_open() {
                    self.lead = Some(button);
                }
                continue;
            }
            use Button::*;
            // Of a game's there are none, but those beside its picture.
            // A page that has ended in this turn, by the key before, has the bar behind it: it comes in the shell's part of the turn.
            let bar = self.bar || self.menu.is_returning();
            let is_shells = picture.playing && matches!(button, Click | Context | Middle) || (keys.shell.get() || bar) && matches!(button, Up | Down | Left | Right | Ok | Click | Back | PageUp | PageDown | Context | Middle | Mark | More) || bar && matches!(button, Digit(_) | Letter(_));
            if is_shells && !self.menu.is_open() {
                self.for_shell.push(Did::Button(button, down), !down);
                continue;
            }
            let action = match button {
                Click if down => self.menu.click((facts.mode.width(), facts.mode.height()), now, &facts),
                _ => self.menu.key(button, down, now, &facts),
            };
            self.refresh = 0;
            self.act(action, display, picture, audio, shelf);
            facts.mode = display.mode();
        }
        let action = self.menu.tick(now, &facts);
        if action.is_some() {
            self.refresh = 0;
        }
        self.act(action, display, picture, audio, shelf);
        facts.mode = display.mode();
        keys.catches.set(self.menu.wants_key());
        let used = self.is_used();
        if core::mem::replace(&mut self.used, used) && !used && sender && !picture.playing {
            picture.release(display);
            facts.mode = display.mode();
        }
        if self.menu.follow_mode(display.mode(), self.play.front(), !display.is_changing(), self.is_used(), now) {
            self.refresh = 0;
            if let Some(mode) = self.menu.told_mode() {
                let [size, signal] = flyback_menu::mode_words(mode).map(|t| String::from_utf8_lossy(t.bytes()).into_owned());
                println!("told: {size}, {signal}");
            }
        }
        self.draw(display, &facts);
        self.save(shelf, audio);
        drop(seats);
        // From the next turn on what they send is for the page, or for the menu again.
        keys.watch_pads(self.menu.watches());
        self.browse = browse;
        #[cfg(feature = "test-keys")]
        {
            #[cfg(feature = "bench")]
            {
                let menu = &mut self.menu;
                let line = crate::bench::poll(keys.asked.take(), &mut |effect| menu.change(now, |s| s.effect = effect), &mut self.gpu, shelf.sticks);
                keys.asked.set(line);
            }
            let mut test = core::mem::take(&mut self.test);
            let asked = keys.asked.take();
            test.poll(asked, &mut self.world(crate::card::User::Test, shelf, audio));
            self.test = test;
        }
        #[cfg(feature = "test-keys")]
        if keys.points.take() {
            self.log_page(display);
        }
    }

    fn act(&mut self, action: Option<Action>, display: &mut Display, picture: &mut Picture, audio: &mut Audio, shelf: &Shelf) {
        let Some(action) = action else { return };
        match action {
            Action::Try(mode) => {
                self.before = Some(display.mode());
                picture.hold(mode, display);
                self.gone();
            }
            Action::Revert => {
                if let Some(mode) = self.before.take() {
                    picture.hold(mode, display);
                    self.gone();
                }
            }
            Action::Place => {
                if picture.place(self.menu.settings, display) {
                    self.gone();
                    self.places = true;
                }
            }
            Action::Volume => audio.set_volume(if self.menu.muted { 0 } else { self.menu.settings.volume }),
            Action::Sound(tone) => audio.tone(tone),
            Action::Event(event) => {
                audio.desk.level = self.system_sound();
                audio.desk.try_out(event);
            }
            Action::Terminal => {
                audio.desk.manner = self.manner();
                audio.desk.try_terminal();
            }
            Action::Saver(_) if picture.playing => self.menu.tell(format_args!("Not over a program: go to the shell first"), time::micros()),
            Action::Saver(saver) => self.flyback.intro = Some(saver),
            Action::Restart => match &self.flyback.unsaved {
                Some(file) if self.warned == 0 || time::micros() > self.warned + WARNED_US => {
                    self.menu.tell(format_args!("{file} isn't saved. Restart again: it is lost"), time::micros());
                    self.warned = time::micros();
                }
                _ => self.reset = true,
            },
            Action::PowerOff { anyway } if matches!(self.flyback.off, Off::Idle | Off::Refused(..)) => self.flyback.off = Off::Wanted { anyway, by_shell: false },
            Action::PowerOff { .. } => {}
            Action::ReadGames => shelf.read(),
            Action::Play(game) => {
                self.menu.tell(format_args!("Loading ..."), time::micros());
                let library = shelf.library();
                let text = library.game(game).filter(|g| g.system.is_text()).and_then(|g| Some(Finder::new(g.system, library.disks(g.id).next()?.stored, shelf)));
                if text.is_some() { self.story = text } else { self.play.start(game) }
            }
            Action::Answer(may) => self.flyback.door.passes.told = Some(may),
            Action::Pass { row, may } => {
                let passes = &mut self.flyback.door.passes;
                let said = passes.rows().nth(row).map(|r| (String::from(r.0), r.1));
                if let Some((app, what)) = said
                    && passes.say(&app, what, may).is_err()
                {
                    self.menu.tell(format_args!("Start {app} once: then it asks"), time::micros());
                }
            }
            Action::Files(app) => self.wish = Some(Wish::Files(app)),
            Action::OpenItem(i) => self.wish = Some(Wish::Into(i)),
            Action::FolderUp => self.wish = Some(Wish::Up),
            Action::ReadFolder => self.wish = Some(Wish::Again),
            Action::ResetGame { new_disk } => self.play.reset(new_disk),
            Action::SaveState(n) => self.play.save(n),
            Action::LoadState(_) => self.later = Some(action),
            Action::Eject(number) => {
                let name = shelf.sticks.media().into_iter().find(|m| m.number == number).and_then(|m| m.volumes.into_iter().map(|v| v.name).find(|n| !n.is_empty()));
                if self.play.has_any() && name.as_ref().is_some_and(|n| shelf.home().is_on(n)) {
                    return self.menu.tell(format_args!("Flyback's home: end the open games first"), time::micros());
                }
                if name.is_some() {
                    self.menu.tell(format_args!("Storing everything ..."), time::micros());
                }
                self.eject = name;
            }
            Action::Format { number, exfat } => {
                self.play.freeze();
                self.flyback.receive(false);
                self.type_in = Some(format!("format -t {} {number}", if exfat { "exfat" } else { "fat32" }));
            }
            Action::Line(line) => {
                self.play.freeze();
                self.flyback.receive(false);
                self.type_in = Some(String::from_utf8_lossy(line.bytes()).into_owned());
            }
            Action::LetIn(on) => (self.flyback.door.off, self.flyback.door.changed) = (!on, true),
            Action::Type(letter) => self.letters.push(letter),
            Action::InsertDisk { drive, disk } => _ = self.play.insert(drive.into(), disk.map(usize::from)),
            Action::Bind { all, button, bind } => self.play.set_button(all, button, bind),
            Action::ResetButtons { all } => self.play.reset_buttons(all),
            Action::SetMachine(machine) => self.play.set_machine(machine.into()),
            Action::SetOption { option, value } => _ = self.play.set_option(option.into(), value.into()),
            Action::SetForAll { which, value } => self.play.set_for_all(which.into(), value.into()),
            // What is on trial would become permanent under another name.
            Action::PreviousKernel | Action::Clock { .. } | Action::Output(_) if self.clock.is_some_and(|c| c.trial) => self.menu.tell(format_args!("On trial: it is decided in a minute"), time::micros()),
            Action::Clock { fast } => {
                let faster = fast.then(|| self.clock.is_some_and(|c| c.over) as usize);
                match card::set_clock(faster).and_then(|()| restart::request_trial().map_err(card::Error::Restart)) {
                    Ok(()) => self.reset = true,
                    Err(e) => {
                        println!("no other clock: {e:?}");
                        self.menu.failed(time::micros());
                    }
                }
            }
            Action::Output(output) => match card::set_output(output) {
                Ok(()) => self.reset = true,
                Err(e) => {
                    println!("no other output: {e:?}");
                    self.menu.failed(time::micros());
                }
            },
            Action::PreviousKernel => match card::previous().and_then(|()| restart::request_trial().map_err(card::Error::Restart)) {
                Ok(()) => self.reset = true,
                Err(e) => {
                    println!("no previous kernel: {e:?}");
                    self.menu.failed(time::micros());
                }
            },
        }
    }

    /// What no page of the menu does.
    fn asked(&mut self, wish: Asked, sender: bool, picture: &Picture) {
        match wish {
            Asked::Show(_) | Asked::Page(_) | Asked::Away | Asked::Try(_) | Asked::Place | Asked::SwapPorts | Asked::Output(_) | Asked::Clock(_) | Asked::Previous | Asked::Pause => {}
            Asked::Pull => self.pull = true,
            Asked::Overlay => self.menu.overlay ^= true,
            Asked::GoOn => _ = self.play.go_on(),
            Asked::ToShell if picture.playing => self.play.freeze(),
            Asked::ToShell => {
                if sender {
                    self.flyback.receive(false);
                }
            }
            Asked::Hurry | Asked::Rewind => {
                if wish == Asked::Hurry { self.play.rush().toggle() } else { self.play.rush().jump() }
                _ = self.play.go_on();
            }
            Asked::End => self.play.end(),
            Asked::Start(path) => self.open_file(&path),
        }
    }

    /// A text adventure isn't played here: the shell has it, and what is in front waits.
    fn open_story(&mut self, path: &str) {
        self.play.freeze();
        self.flyback.receive(false);
        self.menu.hush();
        self.type_in = Some(flyback_shell::line_to_run(path));
    }

    fn open_file(&mut self, path: &str) {
        if System::of_path(path).is_some_and(System::is_text) {
            return self.open_story(path);
        }
        self.menu.tell(format_args!("Loading ..."), time::micros());
        self.play.start_file(path, None);
    }

    /// The folder that the menu shows.
    fn browse(&mut self, shelf: &mut Shelf) {
        if let Some(wish) = self.wish.take() {
            let open = match wish {
                Wish::Files(app) => self.play.file_of(app),
                _ => None,
            };
            if let Some(path) = self.browse.wish(wish, open.as_deref()) {
                self.open_file(&path);
            }
            self.refresh = 0;
        }
        if self.browse.poll(self.menu.is_open(), shelf) {
            self.refresh = 0;
        }
    }

    /// The settings are written once more, as they are.
    pub fn change_nothing(&mut self) {
        self.menu.change(time::micros(), |_| {});
    }

    /// The settings, piece by piece, beside whatever runs.
    fn save(&mut self, shelf: &mut Shelf, audio: &mut Audio) {
        if cfg!(feature = "bench") {
            return;
        }
        let now = time::micros();
        // What is set while the last ones are written comes after them.
        if self.saving.is_none() {
            self.saving = if self.leaving.is_some() { self.menu.unsaved_now() } else { self.menu.unsaved(now) }.map(|s| (s, now, Default::default()));
            if let Some((settings, ..)) = self.saving {
                self.filing.want(settings, self.menu.take_changed());
            }
        }
        let Some((settings, since, written)) = &mut self.saving else { return self.file(shelf, audio) };
        match shelf.save_settings(settings, written) {
            Poll::Pending => return,
            Poll::Ready(Ok(())) => println!("settings {} saved in {} us", settings.number, now - *since),
            Poll::Ready(Err(why)) => {
                println!("settings not saved: {why}");
                self.menu.not_saved();
            }
        }
        self.saving = None;
    }

    /// What a person has set goes into autoexec.sh, too, when it is on the card.
    fn file(&mut self, shelf: &mut Shelf, audio: &mut Audio) {
        if self.filing.is_done() {
            return;
        }
        let (mut filing, waits, leaves) = (core::mem::take(&mut self.filing), self.edits_start, self.leaving.is_some());
        let said = filing.poll(&mut self.world(card::User::Filing, shelf, audio), waits, leaves);
        self.filing = filing;
        let Some(said) = said else { return };
        match said.fault {
            Some(why) => println!("autoexec: not written: {why}"),
            None => println!("autoexec: {}", if said.written { "the settings are in it" } else { "it says the same already" }),
        }
        if let Some(words) = said.words {
            self.menu.tell(format_args!("{words}"), time::micros());
        }
    }

    /// The menu's part of autoexec.sh is from an older Flyback, and comes before it runs.
    pub fn renew_file(&mut self) {
        self.filing.renew(self.menu.settings);
    }

    /// Nothing is on its way into autoexec.sh.
    pub fn is_filed(&self) -> bool {
        self.filing.is_done()
    }

    /// Call before and after each turn of the shell while autoexec.sh runs.
    pub fn by_file(&mut self, begins: bool) {
        self.menu.by_file(begins);
    }

    /// Before a restart or another kernel: the game in front ends, and what it has reached goes to the card. True: nothing is left to wait for.
    /// `cut`: the sticks lose their power for a moment, as with every restart.
    pub fn leave(&mut self, shelf: &mut Shelf, cut: bool) -> bool {
        let now = time::micros();
        let end = *self.leaving.get_or_insert_with(|| {
            let wait = if self.play.has_own() { HARD_US } else { RESET_US };
            self.play.finish();
            now + wait
        });
        // Sticks get a little longer: one that stores 120 KB at a time may be slow.
        let quiet = self.play.is_done() && shelf.sticks.is_quiet() && !(shelf.home().is_disk() && shelf.is_writing()) && (cfg!(feature = "bench") || self.saving.is_none() && !self.menu.is_unsaved() && self.filing.is_done() && shelf.system_rests());
        let done = quiet && (!cut || shelf.is_tidy() && shelf.sticks.park()) || now > end + if shelf.sticks.is_quiet() && !cut { 0 } else { STICKS_US };
        if done {
            println!("usb: {}", if shelf.sticks.is_quiet() { "everything stored" } else { "NOT everything stored" });
            self.leaving = None;
            if !self.filing.is_done() {
                println!("autoexec: not written: there is no more time");
            }
            // Something else has kept the card busy for all that time.
            let begun = self.saving.take().map(|s| s.0);
            if !cfg!(feature = "bench")
                && let Some(settings) = self.menu.unsaved_now().or(begun)
            {
                let written = card::save(&settings);
                println!("settings {}, all at once: {written:?}", settings.number);
                self.unwritten = written.err().map(|e| format!("{e:?}"));
            }
        }
        done
    }

    /// What needs the card for itself.
    fn act_later(&mut self, audio: &mut Audio, shelf: &mut Shelf) {
        match self.later.take() {
            Some(Action::Restart) => {
                audio.silence();
                shelf.sync();
                crate::uart::flush();
                restart::restart()
            }
            Some(Action::LoadState(n)) => {
                self.play.load(n);
                // Chosen in the shell: one wants to play from there.
                self.play.go_on();
            }
            _ => {}
        }
    }

    /// Select and a button: that is seen at once, and heard, but not which of them it was.
    fn say_turbo(&mut self) {
        let Some((button, bind)) = self.play.take_turbo() else { return };
        let (name, now) = (BUTTONS[button].1, time::micros());
        match (bind.does, bind.auto) {
            (Does::Nothing, _) => self.menu.tell(format_args!("{name} does nothing here"), now),
            (_, 0) => self.menu.tell(format_args!("{name}: autofire off"), now),
            (_, auto) => self.menu.tell(format_args!("{name}: autofire every {auto} pictures"), now),
        }
        self.refresh = 0;
    }

    fn not_loaded(&mut self, n: u8) {
        self.menu.tell(format_args!("State {n} can't be loaded"), time::micros());
    }

    /// The mouse went this way: over the menu, or it is the shell's.
    fn mouse(&mut self, way: Way, now: u64, facts: &Facts) -> Option<Action> {
        if way == Way::NONE {
            return None;
        }
        if !self.menu.is_open() {
            // Also over a game: at the upper edge is the bar.
            self.for_shell.go(way);
            return None;
        }
        self.refresh = 0;
        let size = (facts.mode.width(), facts.mode.height());
        if (way.x, way.y) != (0, 0) {
            self.menu.point((way.x, way.y), size, now);
        }
        if way.wheel != 0 { self.menu.wheel(way.wheel, size, now, facts) } else { None }
    }

    /// A machine's mouse has no wheel: for our own apps with a list it is keys.
    fn wheel(&mut self, keys: &Keys, now: u64) {
        /// Pressed and let go, an app has to see both in its pictures.
        const PACE_US: u64 = 50_000;
        const MOST: i32 = 8;
        let turned = keys.wheel.take();
        let (up, down) = match self.play.system_shown() {
            flyback_games::System::Viewer => (0x4B, 0x4E),
            flyback_games::System::Player => (0x52, 0x51),
            _ => return self.notches = (0, 0),
        };
        if !keys.game.get() || self.menu.is_open() {
            return self.notches = (0, 0);
        }
        let (steps, next) = &mut self.notches;
        *steps = steps.saturating_add(turned).clamp(-MOST, MOST);
        if *steps != 0 && now >= *next {
            keys.tap(if *steps > 0 { up } else { down });
            (*steps, *next) = (*steps - steps.signum(), now + PACE_US);
        }
    }

    fn play(&mut self, keys: &Keys, sender: bool, display: &mut Display, picture: &mut Picture, audio: &mut Audio, shelf: &mut Shelf) {
        let (paused, look) = (self.is_used(), self.menu.settings.look());
        if sender && !picture.playing {
            // The sound of a PC goes the same way.
            self.play.hush();
        }
        // What has become of a change that was begun some turns ago.
        if display.take_failed() {
            self.before = None;
            picture.fell_back(display);
            self.menu.failed(time::micros());
            self.gone();
        }
        if !display.is_changing() {
            let refused = display.take_refused();
            if core::mem::take(&mut self.places) && refused {
                self.menu.failed(time::micros());
            }
        }
        let mode = display.mode();
        self.play.drive_sound = self.menu.settings.drive_sound;
        let event = self.play.poll(paused, display.has(Output::Crt), look, keys, &mut self.gpu, shelf, display, picture, audio);
        if display.mode() != mode {
            self.gone();
        }
        match event {
            Some(Event::Failed(why)) => self.menu.tell(format_args!("{why}"), time::micros()),
            Some(Event::Crashed(why)) => {
                audio::tell(flyback_synth::Event::Crash);
                self.menu.tell(format_args!("Crashed: {why}"), time::micros());
            }
            Some(Event::Started(true)) => self.menu.tell(format_args!("Goes on where you stopped"), time::micros()),
            Some(Event::Started(false)) => self.menu.hush(),
            Some(Event::NotLoaded(n)) => self.not_loaded(n),
            Some(Event::Ended) if sender => picture.release(display),
            _ => {}
        }
        if let Some(told) = self.play.take_told() {
            self.menu.tell(format_args!("{told}"), time::micros());
        }
        self.say_turbo();
        match self.play.rush().take_say() {
            Some(play::Say::This(text)) => self.menu.tell(format_args!("{text}"), time::micros()),
            Some(play::Say::Nothing) => self.menu.hush(),
            None => {}
        }
        keys.game.set(picture.playing && !paused);
        keys.passes.set(self.play.has_super());
    }

    /// A new mode has nothing over its picture yet.
    fn gone(&mut self) {
        (self.drawing, self.shown, self.refresh, self.replaced) = (None, None, 0, true);
    }

    /// Points of the page over the picture, for comparing with what a PC draws, and how long the chip took.
    #[cfg(feature = "test-keys")]
    pub fn log_page(&self, display: &mut Display) {
        let (Some(page), (w, h)) = (self.shown, (display.fb.width, display.fb.height)) else { return };
        println!("page {w}x{h}, the graphics chip took {} us", self.gpu.took());
        for j in 0..36 {
            crate::uart::print(format_args!("POINTS {j} "));
            let y = j * h / 36 + j % 5;
            for i in 0..64 {
                let p = display.overlay_line(page, y)[i * w / 64 + i % 7] & 0xFF_FFFF;
                crate::uart::print(format_args!("{p:06x}"));
            }
            println!();
        }
    }

    fn draw(&mut self, display: &mut Display, facts: &Facts) {
        let size = (display.fb.width, display.fb.height);
        if display.overlay().is_none() && self.shown.is_some() {
            self.gone(); // another mode came from the sender
        }
        // It may still be drawing to a page nobody wants any more.
        let progress = self.gpu.poll();
        if progress == Progress::Busy {
            return;
        }
        let now = time::micros();
        if self.drawing.is_none() && display.overlay_is_shown() && (now >= self.refresh || self.menu.moves()) {
            self.refresh = now + REFRESH_US;
            let bar = self.over.begin(facts.mode, self.menu.settings.large, now);
            let sign = self.menu.only_sign().filter(|_| !bar && facts.bar.is_none()).cloned();
            if self.shown.is_some() && sign.is_some() && sign == self.signed {
                return;
            }
            let looked = (self.menu.overlay && self.menu.is_still() && !bar && facts.bar.is_none()).then(|| (self.menu.meter.number, self.menu.sign.clone()));
            if self.shown.is_some() && looked.is_some() && looked == self.looked {
                return;
            }
            (self.signed, self.looked) = (sign, looked);
            // On the screen from the next vsync on, and in its middle half a frame later.
            let view = self.menu.view(size, now + facts.mode.period_ns() * 3 / 2000, display.count(), facts);
            if view.is_empty() && !bar {
                if self.shown.take().is_some() {
                    display.show_overlay(None);
                }
                return;
            }
            let page = 1 - self.shown.unwrap_or(1);
            let below = match view.look {
                None => Below::Nothing,
                // Without the display's hardware there is no such chip either: QEMU.
                Some(look) if display.has_hardware() && {
                    display.clean_overlay(page);
                    self.gpu.start(look, (demo::WIDTH, demo::HEIGHT), size, display.overlay_page(page), &demo::picture())
                } => Below::Waiting,
                Some(_) => Below::Plain,
            };
            let cover = view.cover();
            self.drawing = Some(Drawing { page, line: 0, view, below, cover });
            if below == Below::Waiting {
                return;
            }
        }
        self.drawing.take_if(|d| !d.view.fits(size));
        let Some(Drawing { page, line: first, view, below, cover }) = &mut self.drawing else { return };
        if *below == Below::Waiting {
            // What the CPU read ahead meanwhile is old.
            display.clean_overlay(*page);
            *below = if progress == Progress::Done { Below::There } else { Below::Plain };
        }
        let last = (*first + LINES).min(size.1);
        let six_bits = facts.mode.is_scart();
        for y in *first..last {
            let line = display.overlay_line(*page, y);
            if *below == Below::Plain {
                plain((demo::WIDTH, demo::HEIGHT), size, y, line, &mut [0; demo::WIDTH], demo::line);
            }
            view.draw(y, line);
            self.over.draw(y, line);
            if let Some(cover) = cover {
                view.draw_sign(y, line, cover);
            }
            if six_bits {
                dither(line, y, facts.mode.timing().interlaced);
            }
        }
        *first = last;
        if last == size.1 {
            let page = *page;
            self.private[page] = cover.take().map(Arc::new);
            self.drawing = None;
            self.shown = Some(page);
            display.show_overlay(Some(page));
        }
    }
}

/// A page for the diagnostics, line by line.
pub fn line(report: &mut Report, name: &str, value: core::fmt::Arguments) {
    // Never fails: what doesn't fit is cut off.
    let _ = writeln!(report.details, "{name}\t{value}");
}

/// Takes "LB-KEY" and a letter as a key pressed and let go. True if it was one.
#[cfg(feature = "test-keys")]
pub fn test_key(keys: &Keys, data: &[u8]) -> bool {
    // A key of the keyboard, by its usage, and perhaps one that is held meanwhile
    if let Some(&[usage, ref held @ ..]) = data.strip_prefix(b"LB-KEY=") {
        held.iter().for_each(|&k| keys.push(Key::Keyboard(k), true));
        keys.push(Key::Keyboard(usage), true);
        keys.push(Key::Keyboard(usage), false);
        held.iter().for_each(|&k| keys.push(Key::Keyboard(k), false));
        return true;
    }
    // One goes down, or up
    if let Some(&[usage, down]) = data.strip_prefix(b"LB-KEY_") {
        keys.push(Key::Keyboard(usage), down != 0);
        return true;
    }
    // A key that stays down, or goes up
    if let Some(&[how @ (b'[' | b']'), ref usages @ ..]) = data.strip_prefix(b"LB-KEY").filter(|d| d.len() > 1) {
        usages.iter().for_each(|&k| keys.push(Key::Keyboard(k), how == b'['));
        return true;
    }
    // Reports of a mouse, all of them in one turn: how far, its buttons, its wheel
    if let Some(reports) = data.strip_prefix(b"LB-KEY~") {
        for &[x, y, buttons, wheel] in reports.as_chunks().0 {
            keys.move_mouse((x as i8).into(), (y as i8).into(), (wheel as i8).into());
            let held = keys.pressed.replace(buttons);
            (0..3).filter(|n| (held ^ buttons) >> n & 1 != 0).for_each(|n| keys.push(Key::Button(n), buttons >> n & 1 != 0));
        }
        return true;
    }
    // All that is held on a controller, which is plugged in with the first of these.
    // Behind them a second one's number: 1; and behind that x and y of both sticks and the triggers. Only two bytes, a minus and the number: it is pulled out.
    if let Some(&[b'-', number]) = data.strip_prefix(b"LB-KEY^") {
        keys.unplug_pad(number as usize % 2);
        return true;
    }
    if data == b"LB-KEY^?" {
        for (i, seat) in keys.seats.borrow().all().iter().enumerate() {
            let Some(seat) = seat else { continue };
            let (g, now) = (&seat.gauge, time::micros());
            println!("pads: {i} {:?} {:?}, {}, presses {:?}, holds {:#x}, counts as {:#x}, gap {:?} quiet {:?}, came back {}, {}", seat.name, seat.link, if seat.gone(now).is_some() { "gone" } else { "there" }, g.presses, g.pad.buttons.0, g.stick.0, g.gap(now), g.quiet(now), seat.returns, if keys.seats.borrow().is_looked_at() { "watched" } else { "not watched" });
        }
        return true;
    }
    if let Some((held, number)) = data.strip_prefix(b"LB-KEY^").and_then(<[u8]>::split_first_chunk) {
        let player = number.first().map_or(0, |n| *n as usize % 2);
        for socket in 0..=player {
            if keys.players.get().look(socket).is_none() {
                _ = keys.plug_pad(Who { socket: socket as u32, ..Who::default() });
            }
        }
        let mut pad = Pad { buttons: flyback_usb::Buttons(u32::from_le_bytes(*held)), ..Pad::default() };
        if let Some(&[a, b, c, d, e, f, g, h, left, right]) = number.get(1..) {
            let stick = |x, y| flyback_usb::Stick { x: i16::from_le_bytes(x), y: i16::from_le_bytes(y) };
            pad = Pad::new(pad.buttons, stick([a, b], [c, d]), stick([e, f], [g, h]), [left, right]);
        }
        keys.update_pad(player, pad);
        return true;
    }
    // A question for the world.
    if let Some(line) = data.strip_prefix(b"LB-ASK ") {
        keys.asked.set(Some(alloc::string::String::from_utf8_lossy(line).into_owned()));
        return true;
    }
    let Some(&[letter]) = data.strip_prefix(b"LB-KEY") else { return false };
    let button = match letter {
        b'u' => Button::Up,
        b'd' => Button::Down,
        b'l' => Button::Left,
        b'r' => Button::Right,
        b'o' => Button::Ok,
        b'b' => Button::Back,
        b'm' => Button::Main,
        b'h' => Button::Home,
        b's' => Button::Overlay,
        b'+' => Button::VolumeUp,
        b'-' => Button::VolumeDown,
        b'x' => Button::Mute,
        b'<' => Button::PageUp,
        b'>' => Button::PageDown,
        b'A'..=b'Z' => Button::Letter(letter),
        b'0'..=b'9' => Button::Digit(letter - b'0'),
        b'p' => {
            keys.points.set(true);
            return true;
        }
        b'?' => {
            scart::log_colours();
            return true;
        }
        _ => return true,
    };
    keys.press(button, true);
    keys.press(button, false);
    true
}

/// The apps on the card that want something of a person.
fn wants(shelf: &Shelf) -> Vec<Wants> {
    let has = |s: System, what| if what == Use::Internet { s.may_call() } else { s.other().is_some_and(|o| o.uses.files) };
    let uses = |s| Use::ALL.into_iter().filter(|u| has(s, *u)).collect();
    System::every().filter(|s| shelf.has_app(*s)).map(|s| Wants { app: s.folder().to_string(), uses: uses(s), is_other: s.is_other() }).filter(|w| !w.uses.is_empty()).collect()
}

/// For the menu. What a person knows it by goes first: the name of its first volume.
fn plugged(shelf: &Shelf) -> Vec<Usb> {
    let of = |m: flyback_storage::Media| {
        let first = m.volumes.iter().find(|v| !v.name.is_empty());
        let kind = first.or(m.volumes.first()).map_or("", |v| &v.kind);
        let name = first.map_or(&m.name, |v| &v.name);
        Usb { number: m.number, name: if name.is_empty() { "USB disk".into() } else { name.clone() }, about: format!("{} {kind}", flyback_shell::size(m.bytes)).trim_end().into(), ejects: first.is_some() }
    };
    shelf.sticks.media().into_iter().map(of).collect()
}
