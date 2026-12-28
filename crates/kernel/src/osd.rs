//! The menu on the screen: keys in, settings to the card, the pages of `luneo-beam-menu` over the picture.

use crate::{audio::Audio, card, display::Display, picture::Picture, println, restart, scart, time};
use core::cell::Cell;
use core::fmt::Write;
use luneo_beam_menu::{Action, Button, Facts, Menu, Settings, Text, View};
use luneo_beam_proto::{Desk, KeptNames, Mode, Remote, dither};
use luneo_beam_usb::Key;

/// Drawn per turn of the main loop, as in status.rs.
const LINES: usize = 32;
/// How often what is shown is looked at again without a key: a second counts down.
const REFRESH_US: u64 = 200_000;
/// Longer in the SD card's way than the sound can wait: only in silence.
const QUIET_US: u64 = 1_000_000;

/// Keys on their way from USB to the menu.
pub struct Keys {
    waiting: Cell<[Option<(Button, bool)>; 8]>,
    device: Cell<Option<(u16, u16)>>,
}

impl Keys {
    pub const fn new() -> Self {
        Self { waiting: Cell::new([None; 8]), device: Cell::new(None) }
    }

    pub fn push(&self, key: Key, down: bool) {
        let Some(button) = Button::from_key(key) else {
            if down {
                println!("no use for the key {key}");
            }
            return;
        };
        self.press(button, down);
    }

    pub fn press(&self, button: Button, down: bool) {
        let mut waiting = self.waiting.get();
        if let Some(place) = waiting.iter_mut().find(|k| k.is_none()) {
            *place = Some((button, down));
        }
        self.waiting.set(waiting);
    }

    fn take(&self) -> [Option<(Button, bool)>; 8] {
        self.waiting.replace([None; 8])
    }

    /// Vendor and product of the remote or keyboard.
    pub fn set_device(&self, id: Option<(u16, u16)>) {
        self.device.set(id);
    }

    pub fn device(&self) -> Option<(u16, u16)> {
        self.device.get()
    }
}

/// What only the main loop knows, as text.
#[derive(Default)]
pub struct Report {
    pub status: Text<32>,
    pub details: Text<512>,
}

pub struct Osd {
    menu: Menu,
    /// The page being drawn: which, the next line, what.
    drawing: Option<(usize, usize, View)>,
    /// The page on the screen, if any.
    shown: Option<usize>,
    refresh: u64,
    /// The mode before the one on trial.
    before: Option<Mode>,
    /// When somebody last sent sound.
    heard: u64,
    #[cfg(feature = "test-keys")]
    watch: scart::Watch,
    /// Whether modes over SCART are possible. Asking the hardware takes too long for every turn.
    tv: bool,
    /// Names of the sender's scenes, and whether it is locked.
    scenes: KeptNames,
    locked: bool,
}

impl Osd {
    pub fn new(settings: Settings, audio: &mut Audio, display: &mut Display) -> Self {
        audio.set_volume(settings.volume);
        display.set_places(settings);
        let tv = scart::present() || !display.has_hardware();
        Self {
            menu: Menu::new(settings), drawing: None, shown: None, refresh: 0, before: None, heard: 0, tv, scenes: KeptNames::NONE, locked: false,
            #[cfg(feature = "test-keys")]
            watch: scart::Watch::new(),
        }
    }

    /// While the menu is open a mode chosen in it stays, whatever the sender asks for.
    pub fn is_open(&self) -> bool {
        self.menu.is_open()
    }

    /// Whether the texts are on the screen; writing them costs time.
    pub fn wants_report(&self) -> bool {
        self.shown.is_some()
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

    pub fn sound(&mut self) {
        self.heard = time::micros();
    }

    /// Call in every turn of the main loop.
    pub fn poll(&mut self, keys: &Keys, report: &Report, sender: bool, display: &mut Display, picture: &mut Picture, audio: &mut Audio) {
        let now = time::micros();
        #[cfg(feature = "test-keys")]
        if display.has_hardware() {
            self.watch.poll(display.period_ns() * 2 / 1000, display.count());
        }
        let text = |t| core::str::from_utf8(t).unwrap_or("");
        let scenes = self.scenes;
        let mut facts = Facts {
            mode: display.mode(),
            tv: self.tv,
            sender,
            status: text(report.status.bytes()),
            details: text(report.details.bytes()),
            scenes: scenes.names(),
            locked: self.locked,
        };
        let was_open = self.menu.is_open();
        for (button, down) in keys.take().into_iter().flatten() {
            let action = self.menu.key(button, down, now, &facts);
            self.refresh = 0;
            self.act(action, display, picture, audio);
            facts.mode = display.mode();
        }
        let action = self.menu.tick(now, &facts);
        if action.is_some() {
            self.refresh = 0;
        }
        self.act(action, display, picture, audio);
        facts.mode = display.mode();
        if was_open && !self.menu.is_open() && sender {
            picture.release(display, audio);
            facts.mode = display.mode();
        }
        if now > self.heard + QUIET_US
            && let Some(settings) = self.menu.unsaved(now)
        {
            match card::save(&settings) {
                Ok(()) => println!("settings {} saved in {} us", settings.number, time::micros() - now),
                Err(e) => println!("settings not saved: {e:?}"),
            }
        }
        self.draw(display, &facts);
    }

    fn act(&mut self, action: Option<Action>, display: &mut Display, picture: &mut Picture, audio: &mut Audio) {
        let Some(action) = action else { return };
        match action {
            Action::Try(mode) => {
                let before = display.mode();
                if picture.hold(mode, display, audio) {
                    self.before = Some(before);
                } else {
                    self.menu.failed(time::micros());
                }
                self.gone();
            }
            Action::Revert => {
                if let Some(mode) = self.before.take() {
                    picture.hold(mode, display, audio);
                    self.gone();
                }
            }
            Action::Place => {
                if picture.place(self.menu.settings, display, audio) {
                    self.gone();
                    if display.refused() {
                        self.menu.failed(time::micros());
                    }
                }
            }
            Action::Volume => audio.set_volume(if self.menu.muted { 0 } else { self.menu.settings.volume }),
            Action::Sound(tone) => audio.tone(tone),
            Action::Restart => restart::restart(),
            Action::PreviousKernel => match card::previous().and_then(|()| restart::request_trial().map_err(card::Error::Restart)) {
                Ok(()) => restart::restart(),
                Err(e) => {
                    println!("no previous kernel: {e:?}");
                    self.menu.failed(time::micros());
                }
            },
        }
    }

    /// A new mode has nothing over its picture yet.
    fn gone(&mut self) {
        (self.drawing, self.shown, self.refresh) = (None, None, 0);
    }

    fn draw(&mut self, display: &mut Display, facts: &Facts) {
        let size = (display.fb.width, display.fb.height);
        if display.overlay().is_none() && self.shown.is_some() {
            self.gone(); // another mode came from the sender
        }
        let now = time::micros();
        if self.drawing.is_none() && display.overlay_is_shown() && (now >= self.refresh || self.menu.moves()) {
            self.refresh = now + REFRESH_US;
            // On the screen from the next vsync on, and in its middle half a frame later.
            let view = self.menu.view(size, now + facts.mode.period_ns() * 3 / 2000, display.count(), facts);
            if view.is_empty() {
                if self.shown.take().is_some() {
                    display.show_overlay(None);
                }
                return;
            }
            self.drawing = Some((1 - self.shown.unwrap_or(1), 0, view));
        }
        self.drawing.take_if(|(_, _, view)| !view.fits(size));
        let Some((page, first, view)) = &mut self.drawing else { return };
        let last = (*first + LINES).min(size.1);
        let six_bits = facts.mode.is_scart();
        for y in *first..last {
            let line = display.overlay_line(*page, y);
            view.draw(y, line);
            if six_bits {
                dither(line, y, facts.mode.timing().interlaced);
            }
        }
        *first = last;
        if last == size.1 {
            let page = *page;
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
        b's' => Button::Status,
        b'+' => Button::VolumeUp,
        b'-' => Button::VolumeDown,
        b'x' => Button::Mute,
        b'0'..=b'9' => Button::Digit(letter - b'0'),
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
