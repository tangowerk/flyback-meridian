//! The shell on the screen and at the keys, whenever neither a game nor a sender has them. Before it comes the start screen, until
//! somebody presses a key, and after a long time without one again: a tube doesn't like the same letters for hours.

use crate::{audio::Audio, card::{Shelf, User}, display::Display, far::Eye, home::{Home, OwnLetters}, osd::{Did, Keys, Osd}, picture::Picture, post::{Facts, Post}, println, status::Status, time};
use luneo_beam_home::World;
use luneo_beam_menu::{Button, Pace};
use luneo_beam_remote::{Remote, Scene, Stage};
use luneo_beam_usb::Way;
use luneo_beam_shell::{Button as shell, Layout, MouseAct, MouseButton, NOTCH, Shell};

/// So long without a key, and the start screen comes back.
const IDLE_US: u64 = 600_000_000;
/// The pointer of a mouse goes when it isn't moved.
const POINTER_US: u64 = 4_000_000;

pub struct Front {
    shell: Shell,
    home: Home,
    letters: OwnLetters,
    post: Post,
    /// Somebody pressed a key in the shell: no need to tell about the start any longer.
    hurry: bool,
    /// The shell instead of the start screen.
    awake: bool,
    /// It was there once.
    started: bool,
    /// The start screen was asked for: only a key that goes down ends it, as the one that asked is still held.
    intro: bool,
    /// Pictures from the network are on.
    receiving: bool,
    /// The last key.
    used: u64,
    /// It had the screen in the last turn.
    shown: bool,
    keys: bool,
    back: usize,
    large: bool,
    moved: u64,
    /// Whether the mouse holds a slider.
    drag: Option<luneo_beam_home::Place>,
    /// The text that is being marked with the button held.
    marks: Option<luneo_beam_home::Place>,
    /// Where the pointer was last, also while it is hidden.
    tip: Option<(i32, i32)>,
    pace: Pace,
    /// Held on the screen of another computer.
    there: Option<MouseButton>,
    pub remote: Remote,
    longest: u64,
    logged: u64,
}

impl Front {
    pub fn new(display: &Display, osd: &Osd) -> Self {
        let mut shell = Shell::new(Layout::German, "/");
        shell.wait();
        Self {
            shell, post: Post::default(), hurry: false, home: Home::new(display.mode(), false), letters: OwnLetters::default(), awake: false, started: false, intro: false, receiving: osd.beam.receiving, used: time::micros(), shown: false, keys: false, back: 0, large: false, moved: 0, drag: None, marks: None, tip: None, pace: Pace::default(), there: None,
            remote: Remote::default(), longest: 0, logged: time::micros(),
        }
    }

    /// Whether the start screen has nothing to draw.
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Call in every turn of the main loop, after the menu.
    #[expect(clippy::too_many_arguments, reason = "all of them belong to the main loop")]
    pub fn poll(&mut self, facts: Facts, keys: &Keys, sender: bool, osd: &mut Osd, status: &mut Status, display: &mut Display, picture: &mut Picture, audio: &mut Audio, shelf: &mut Shelf) {
        let now = time::micros();
        let free = !sender && !picture.playing;
        self.shell.time(now);
        if picture.playing {
            self.post.skip(&mut self.shell);
            (self.used, self.intro) = (now, false);
        }
        // A program that has the screen is as good as a person when it is recorded: what the device says about itself belongs to that.
        let is_recorded = osd.beam.door.records.is_some();
        if self.remote.is_apart() || self.remote.is_here() && !is_recorded {
            // Nobody has to press a key here for somebody elsewhere.
            self.post.skip(&mut self.shell);
        }
        if self.remote.take_used() {
            (self.started, self.used, self.intro) = (true, now, false);
        }
        self.keys(keys, free, osd, now);
        if let Some(command) = osd.take_command() {
            self.post.skip(&mut self.shell);
            (self.started, self.used, self.intro) = (true, now, false);
            if !self.shell.run(&command) {
                osd.tell(format_args!("Close what is open in the shell first"));
            }
        }
        if self.shown {
            self.post.poll(self.hurry, now, facts, keys, display, status, shelf, &mut self.shell);
        } else {
            self.post.prepare(free, shelf);
        }
        if core::mem::replace(&mut self.receiving, osd.beam.receiving) != osd.beam.receiving {
            // Whoever switches it wants to see what the shell says about it.
            (self.started, self.used, self.intro) = (true, now, false);
            if !self.receiving {
                status.forget_sender();
            }
        }
        let idle = now - self.used;
        self.started |= picture.playing;
        self.intro |= osd.take_intro();
        self.awake = self.started && !self.intro && (idle < IDLE_US || self.shell.is_busy());

        // Also while it isn't seen: it may be at work, and has to notice what the game does.
        let (letters, keyboard) = osd.typing();
        if self.large != letters {
            self.large = letters;
            self.home.set_large(letters);
        }
        self.shell.set_layout(if keyboard { Layout::Us } else { Layout::German });
        let (columns, rows) = (self.home.columns(), self.home.rows());
        if facts.address.is_some() {
            // Not earlier: nobody can come, and the start has better things to do.
            self.remote.poll(&mut self.shell, &mut osd.world(User::Remote, shelf, audio), columns, now);
            self.remote.files(&mut osd.world(User::Files, shelf, audio));
            self.remote.log.drain(..).for_each(|l| println!("{l}"));
        }
        self.shell.set_screen(columns);
        let (columns, rows) = self.remote.size().map_or((columns, rows), |s| (columns.min(s.0), rows.min(s.1)));
        self.shell.set_rows(rows);
        let mut world = osd.world(User::Shell, shelf, audio);
        self.shell.turn(&mut world, columns);
        // A game that was started needs a moment for its picture; until then this is still there.
        let shown = self.awake && free && !(status.waits(now, self.used));
        // A copy, which takes a millisecond: only for whoever shows it.
        let live = if shown { world.guest().zip(world.guest_picture()).map(|(guest, still)| (still, guest.frame)) } else { None };
        if shown != self.shown || osd.take_replaced() {
            self.home.gone();
            if shown {
                audio.music(false);
                status.stop();
            }
        }
        self.shown = shown;
        let scene = match () {
            _ if picture.playing => Scene::Game,
            _ if shown => Scene::Shell,
            _ if sender => Scene::Sender,
            _ => Scene::Start,
        };
        let mut eye = Eye { display, keys, scene, menu: osd.is_open(), us: keyboard };
        self.remote.control(&mut osd.world(User::Remote, shelf, audio), &mut eye, &time::micros);
        osd.sign(self.remote.controls(), eye.paused().is_some());
        if shown {
            self.home.pointer = self.home.pointer.filter(|_| now < self.moved + POINTER_US);
            let under = self.home.pointer.and_then(|(x, y)| self.home.hit(x, y));
            self.home.hover = under.map(|h| h.place).filter(|p| self.shell.does(*p));
            self.letters.poll(self.shell.transcript(), shelf, &mut self.home);
            self.home.poll(self.shell.transcript(), live.as_ref().map(|(still, frame)| (still, *frame)), now, display, picture);
            let back = self.shell.transcript().back;
            if core::mem::replace(&mut self.back, back) < back {
                let most = self.home.most_back(self.shell.transcript());
                if back > most {
                    self.shell.scrolled(most);
                }
            }
        }
        self.longest = self.longest.max(time::micros() - now);
        if now > self.logged + 60_000_000 {
            println!("shell: longest turn {} us, {} lines drawn", core::mem::take(&mut self.longest), self.home.take_lines());
            self.logged = now;
        }
    }

    /// What was pressed since the last turn.
    fn keys(&mut self, keys: &Keys, free: bool, osd: &mut Osd, now: u64) {
        let mine = free && !osd.is_open();
        keys.give_to_shell(mine, self.shell.is_calling());
        let (events, rest) = osd.take_events();
        if !mine || !self.keys {
            // What was typed before, or is held, isn't meant for it.
            if core::mem::replace(&mut self.keys, mine) != mine {
                self.shell.release();
                (self.drag, self.marks, self.there) = (None, None, None);
                keys.forget_typed();
            }
            if osd.is_open() {
                self.used = now;
            }
            return;
        }
        let mut used = !events.is_empty() || rest != Way::NONE;
        // The first key only ends the start screen.
        let awake = self.awake;
        let mut pressed = false;
        for (way, did) in events {
            if awake {
                self.mouse(way, now);
            }
            match did {
                Did::Key => keys.typed_one(|usage, down| {
                    pressed |= down;
                    self.typed(usage, down);
                }),
                Did::Button(button, down) => {
                    pressed |= down;
                    if awake {
                        self.hurry |= down;
                        self.button(button, down, now);
                    }
                }
            }
        }
        // For which there was no place among the events.
        keys.typed(|usage, down| {
            used = true;
            pressed |= down;
            self.typed(usage, down);
        });
        if awake {
            self.mouse(rest, now);
        }
        self.intro &= !pressed;
        if used {
            (self.started, self.used) = (true, now);
        }
    }

    fn typed(&mut self, usage: u8, down: bool) {
        // F11 and F12 are never the shell's, also when it gives the other F keys to somebody it called.
        if self.awake && !(down && matches!(usage, 0x44 | 0x45)) {
            self.hurry |= down;
            self.shell.key(usage, down);
        }
    }

    fn button(&mut self, button: Button, down: bool, now: u64) {
        let of_mouse = match button {
            Button::Ok | Button::Click => Some(MouseButton::Left),
            Button::Context => Some(MouseButton::Right),
            Button::Middle => Some(MouseButton::Middle),
            _ => None,
        };
        if matches!(button, Button::Context | Button::Middle) && self.home.pointer.is_none() {
            // Only a mouse has these: it is where it was.
            let (width, height) = self.home.size();
            (self.home.pointer, self.moved) = (Some(self.tip.unwrap_or((width / 2, height / 2))), now);
        }
        if let (Some(b), Some((x, y))) = (of_mouse, self.home.pointer)
            && let Some(hit) = self.home.hit(x, y)
            && let Some(at) = hit.letter
            && self.shell.mouse_there(hit.place, at, if down { MouseAct::Down(b) } else { MouseAct::Up(b) })
        {
            self.there = down.then_some(b);
            return;
        }
        if let (Button::Context | Button::Middle, Some((x, y))) = (button, self.home.pointer) {
            let hit = self.home.hit(x, y).filter(|_| down).map(|h| h.place);
            match button {
                Button::Context if down => self.shell.context(hit),
                Button::Middle => hit.into_iter().for_each(|p| self.shell.take_name(p)),
                _ => (),
            }
            return;
        }
        // A remote's OK is the button of its mouse, too.
        if let (Button::Ok | Button::Click, Some((x, y))) = (button, self.home.pointer) {
            (self.drag, self.marks) = (None, None);
            if let Some(cursor) = self.home.letter(x, y).filter(|_| down) {
                self.shell.click_line(cursor);
            } else if let Some(hit) = self.home.hit(x, y).filter(|_| down) {
                match (hit.value, hit.letter) {
                    (Some(value), _) => {
                        self.shell.drag(hit.place, value);
                        self.drag = Some(hit.place);
                    }
                    (None, Some((row, column))) => {
                        self.shell.click_text(hit.place, row, column);
                        self.marks = Some(hit.place);
                    }
                    (None, None) => self.shell.click(hit.place),
                }
            } else if down {
                // Beside everything: away with a row of actions.
                self.shell.context(None);
            }
            return;
        }
        let button = match button {
            Button::Up => shell::Up,
            Button::Down => shell::Down,
            Button::Left => shell::Left,
            Button::Right => shell::Right,
            Button::Ok | Button::Click => shell::Ok,
            Button::Back => shell::Back,
            Button::PageUp => shell::PageUp,
            Button::PageDown => shell::PageDown,
            _ => return,
        };
        self.shell.button(button, down);
    }

    fn mouse(&mut self, mouse: Way, now: u64) {
        if mouse.wheel != 0 {
            self.shell.wheel(mouse.wheel.saturating_mul(NOTCH as i32));
        }
        if (mouse.x, mouse.y) == (0, 0) {
            return;
        }
        let (width, height) = self.home.size();
        // The mode may be another one since.
        let (x, y) = self.home.pointer.or(self.tip).unwrap_or((width / 2, height / 2));
        self.moved = now;
        self.home.pointer = Some((x.saturating_add(mouse.x).clamp(0, width - 1), y.saturating_add(self.pace.down(mouse.y, (width as usize, height as usize))).clamp(0, height - 1)));
        self.tip = self.home.pointer;
        if let (Some(place), Some((x, _))) = (self.drag, self.home.pointer)
            && let Some(value) = self.home.slide(place, x)
        {
            self.shell.drag(place, value);
        }
        if let Some((x, y)) = self.home.pointer
            && let Some(hit) = self.home.hit(x, y)
            && let Some(at) = hit.letter
        {
            self.shell.mouse_there(hit.place, at, MouseAct::Move(self.there));
        }
        if let (Some(place), Some((x, y))) = (self.marks, self.home.pointer)
            && let Some(hit) = self.home.hit(x, y).filter(|h| h.place == place)
            && let Some((row, column)) = hit.letter
        {
            self.shell.drag_text(place, row, column);
        }
    }
}
