//! The shell on the screen and at the keys, whenever neither a game nor a sender has them. Before it comes the start screen, until
//! somebody presses a key, and after a long time without one again: a tube doesn't like the same letters for hours.

use crate::{audio::{self, Audio}, autoexec::Autoexec, card::{Shelf, User}, display::Display, far::Eye, home::{Home, OwnLetters}, osd::{Did, Keys, Osd}, over::{POINTER_US, is_column}, picture::Picture, post::{About, Facts, Post}, println, pull::{self, Behind, Pull, Source}, restart::Origin, status::Status, time};
use alloc::boxed::Box;
use flyback_home::{BarSpot, Event, Tick};
use flyback_menu::{Along, Button, Pace, Push};
use flyback_remote::{Remote, Scene, Stage};
use flyback_usb::{Key, Way};
use flyback_saver::Saver;
use flyback_shell::{Button as shell, Key as Typed, Layout, MouseAct, MouseButton, NOTCH, Seat, Shell, next_seat};

/// Once on each card, as text that comes in slowly isn't for everybody.
const SLOW: &str = "Text comes in at 300 baud, as on a terminal of the 70s. Any key shows the rest at once, baud off ends it for good.";
/// How often it is looked whether a text that is open was saved, in microseconds.
const LOOK_US: u64 = 250_000;
/// How far the pointer is pushed on at the upper edge until the bar comes, in pictures: over a game, whose own pointer often goes there, and
/// elsewhere.
const FAR: i32 = 3;
const NEAR: i32 = 1;

pub struct Front {
    shell: Shell,
    home: Home,
    letters: OwnLetters,
    post: Post,
    auto: Autoexec,
    /// Somebody pressed a key in the shell: no need to tell about the start any longer.
    hurry: bool,
    /// The shell instead of the start screen.
    awake: bool,
    /// It was there once.
    started: bool,
    /// That has been heard.
    greeted: bool,
    /// The start screen or a saver was asked for: only a key that goes down ends it, as the one that asked is still held.
    intro: bool,
    /// Which one it was.
    asked: Saver,
    /// A saver has the screen, and not the start screen: the first key does nothing but end it.
    saves: bool,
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
    drag: Option<flyback_home::Place>,
    /// The text that is being marked with the button held.
    marks: Option<flyback_home::Place>,
    /// Where the left button went down on the shell's text, as long as the pointer has hardly moved since.
    pressed: Option<(i32, i32)>,
    /// Where the pointer was last, also while it is hidden.
    tip: Option<(i32, i32)>,
    /// Of the picture that this is in.
    size: (i32, i32),
    along: Along,
    /// It was on the bar when the mode changed, and hasn't moved since.
    on_bar: bool,
    /// Buttons of the mouse that went down when they couldn't hit anything: left, right, middle.
    lost: u8,
    /// Left and right, as long as they are held since they went down here. One that has closed a page is let go over the menu that comes back.
    held: u8,
    pace: Pace,
    push: Push,
    /// Something else than the shell has the screen, a program or a sender: then only the bar is here for keys.
    over: bool,
    /// The mouse is moved from afar, where a push into the corner is how a program finds out where the pointer is.
    afar: bool,
    pull: Pull,
    /// Where Super+Escape came from to the prompt, and leads again.
    from: Option<Seat>,
    /// The program of the shell that was behind a game when Super+Escape stopped it: from there it leads to the game again.
    below: Option<Seat>,
    /// When the texts were looked at that are open.
    looked: u64,
    /// Held on the screen of another computer.
    there: Option<MouseButton>,
    pub remote: Remote,
    longest: u64,
    logged: u64,
}

impl Front {
    pub fn new(display: &Display, osd: &Osd, origin: Origin) -> Self {
        let mut shell = Shell::new(Layout::German, "/");
        shell.wait();
        Self {
            shell, post: Post::default(), auto: Autoexec::new(origin), hurry: false, home: Home::new(display.mode(), false), letters: OwnLetters::default(), awake: false, started: false, greeted: false, intro: false, asked: Saver::Intro, saves: false, receiving: osd.flyback.receiving, used: time::micros(), shown: false, keys: false, back: 0, large: false, moved: 0, drag: None, marks: None, pressed: None, tip: None, size: (0, 0), along: Along::default(), on_bar: false, lost: 0, held: 0, pace: Pace::default(), push: Push::default(), over: false, afar: false,
            pull: Pull::new(),
            from: None,
            below: None,
            looked: 0,
            there: None,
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
        let has_status = !self.shell.transcript().status.folder.is_empty();
        self.shell.time(now);
        self.shell.set_pull(self.pull.can());
        if picture.playing {
            self.post.skip(&mut self.shell);
            (self.used, self.intro) = (now, false);
        }
        // A program that has the screen is as good as a person when it is recorded: what the device says about itself belongs to that.
        let is_recorded = osd.flyback.door.records.is_some();
        if self.remote.is_apart() || self.remote.is_here() && !is_recorded {
            // Nobody has to press a key here for somebody elsewhere.
            self.post.skip(&mut self.shell);
        }
        if self.remote.take_used() {
            (self.started, self.used, self.intro) = (true, now, false);
        }
        self.keys(keys, free, sender, osd, now);
        if let Some(button) = osd.take_lead() {
            self.lead(button, osd, now);
        }
        if self.shell.is_grabbing() {
            self.mark();
        }
        if let Some(command) = osd.take_command() {
            self.post.skip(&mut self.shell);
            (self.started, self.used, self.intro) = (true, now, false);
            if !self.shell.run(&command) {
                osd.tell(format_args!("Close what is open in the shell first"));
            }
        }
        self.gifts(osd, now);
        for letter in osd.take_letters() {
            (self.started, self.used, self.intro) = (true, now, false);
            let usage = match letter {
                '\n' => 0x28,
                '\x08' => 0x2A,
                _ => {
                    self.shell.text(letter.encode_utf8(&mut [0; 4]));
                    continue;
                }
            };
            [true, false].into_iter().for_each(|down| self.shell.key(usage, down));
        }
        // The shell comes by itself then: nobody has to press a key first.
        if self.auto.poll(now, osd.starts_file(), self.post.is_over(), osd.is_filed(), picture.playing, keys.had_shift(), shelf, &mut self.shell) && !self.started {
            (self.started, self.used, self.intro) = (true, now, false);
        }
        if core::mem::take(&mut self.auto.renews) {
            osd.renew_file();
        }
        // Nobody may be there to say it, and the file would wait for that.
        let facts = Facts { is_new: facts.is_new && !self.auto.is_coming(), ..facts };
        if self.shown {
            self.post.look_at_chip(|| osd.chip());
            let about = About { keyboard: osd.typing().1, paired: if osd.bluetooth() { &osd.flyback.door.air.paired } else { &[] }, columns: self.home.columns(), rows: self.home.rows(has_status).0 };
            self.post.poll(self.hurry, now, facts, &about, keys, display, status, shelf, &mut self.shell);
        } else {
            self.post.prepare(free, now, shelf);
        }
        if core::mem::replace(&mut self.receiving, osd.flyback.receiving) != osd.flyback.receiving {
            // Whoever switches it wants to see what the shell says about it.
            (self.started, self.used, self.intro) = (true, now, false);
            if !self.receiving {
                status.forget_sender();
            }
        }
        let looks = self.remote.take_looked();
        if self.awake && (looks || is_recorded) {
            // It would come over what they see.
            self.used = now;
        }
        self.started |= picture.playing;
        if let Some(asked) = osd.take_intro() {
            (self.intro, self.asked) = (true, asked);
        }
        let (saver, after) = osd.saver();
        let comes = saver != Saver::Off && now - self.used >= after && !self.shell.is_busy();
        self.awake = self.started && !self.intro && !comes;
        let saver = match () {
            // Until the first key.
            _ if !self.started => Saver::Intro,
            _ if self.intro => self.asked,
            _ => saver,
        };
        self.saves = !self.awake && free && saver != Saver::Intro;
        if !self.awake {
            status.show(saver, audio);
        }

        // Also while it isn't seen: it may be at work, and has to notice what the game does.
        let (letters, keyboard) = osd.typing();
        if self.large != letters {
            self.large = letters;
            self.home.set_large(letters);
        }
        keys.us.set(keyboard == Layout::Us);
        self.shell.set_layout(keyboard);
        let (columns, rows) = (self.home.columns(), self.home.rows(has_status));
        if facts.address.is_some() {
            // Not earlier: nobody can come, and the start has better things to do.
            self.remote.poll(&mut self.shell, &mut osd.world(User::Remote, shelf, audio), columns, now);
            self.remote.files(&mut osd.world(User::Files, shelf, audio));
        } else if osd.bluetooth() || osd.wifi() || osd.flyback.door.air.changed || osd.flyback.door.wifi.changed {
            self.remote.keep(&mut osd.world(User::Remote, shelf, audio), now);
        }
        self.remote.log.drain(..).for_each(|l| println!("{l}"));
        self.shell.set_screen(columns);
        let (columns, rows) = self.remote.size().map_or((columns, rows), |s| (columns.min(s.0), (rows.0.min(s.1), rows.1.min(s.1))));
        self.shell.set_rows(rows.0, rows.1);
        let starts = self.shell.is_in_startup();
        if starts {
            osd.by_file(true);
        }
        self.shell.turn(&mut osd.world(User::Shell, shelf, audio), columns);
        if starts {
            osd.by_file(false);
        }
        osd.edits_start = self.shell.edits_start();
        if let Some(news) = self.shell.take_news() {
            osd.tell(format_args!("{news}"));
        }
        if osd.is_open() && now > self.looked + LOOK_US {
            // Only the pages of the menu want to know.
            (osd.programs, osd.flyback.unsaved, self.looked) = (self.shell.standing(), self.shell.unsaved(), now);
        }
        // What a person reads on the screen, a test has only here. Not in other kernels: names of files are in it.
        if cfg!(feature = "test-keys") && let Some(why) = self.shell.take_complaint() {
            println!("shell: no: {why}");
        }
        if cfg!(feature = "test-keys") {
            osd.flyback.question = self.shell.question().filter(|_| free);
        }
        if self.shell.take_ran() {
            (self.started, self.awake, self.used, self.intro) = (true, true, now, false);
        }
        // A game that was started needs a moment for its picture; until then this is still there.
        let shown = self.awake && free && !(status.waits(now, self.used));
        if let Some(rest) = self.shell.take_page_keys() {
            // It opens in the next turn: until then its keys are nobody else's.
            osd.press_first(rest.into_iter().filter_map(for_page));
            self.hand_over(false, keys);
        }
        if shown != self.shown || osd.take_replaced() {
            self.home.gone();
            if shown {
                audio.music(false);
                status.stop();
                if !core::mem::replace(&mut self.greeted, true) {
                    audio::tell(Event::Start);
                }
            }
        }
        self.shown = shown;
        if shown && self.post.is_over() && osd.take_slow_news(now) {
            self.shell.tell(SLOW);
        }
        // Nobody is held up from afar by what the TV set looks like.
        let speed = if shown && self.remote.controls().is_none() { osd.letters_a_second() } else { 0 };
        self.home.limit = self.shell.slowly(speed);
        if let Some(tick) = self.shell.take_tick().filter(|t| speed > 0 || shown && matches!(t, Tick::Bell(_))) {
            audio.desk.tick(tick);
        }
        let has_bar = self.shell.is_bar_here();
        self.pull(free, shown, osd, display, now);
        let is_pulled = self.pull.is_there();
        let column = is_column(&self.shell.transcript().bar);
        let tip = if free { self.home.pointer.filter(|_| now < self.moved + POINTER_US).and(self.tip) } else { osd.over.pointer(now) };
        osd.show_bar(has_bar || self.pull.way.has_keys(), (column || (has_bar || is_pulled) && !free).then_some(&self.shell.transcript().bar), tip, now);
        let scene = match () {
            _ if picture.playing => Scene::Game,
            _ if shown => Scene::Shell,
            _ if sender => Scene::Sender,
            _ => Scene::Start,
        };
        let for_people = if osd.is_open() { osd.is_for_people() } else { !picture.playing || column || has_bar || is_pulled };
        let mut eye = Eye { display, keys, scene, menu: osd.is_open() || column || (has_bar || is_pulled) && !free, over: osd.has_overlay(), keyboard, for_people, private: osd.private().1.clone() };
        self.remote.control(&mut osd.world(User::Remote, shelf, audio), &mut eye, &time::micros);
        let waits = eye.paused().is_some();
        let beside = self.remote.controls().and_then(|_| {
            let bar = &self.shell.transcript().bar;
            if free && !column { self.home.menu_place(bar).filter(|_| shown) } else { osd.over.menu_place(bar).filter(|_| has_bar || is_pulled) }
        });
        osd.sign(self.remote.controls(), waits, beside);
        if shown {
            self.home.pointer = self.home.pointer.filter(|_| now < self.moved + POINTER_US);
            let under = self.home.pointer.and_then(|(x, y)| self.home.hit(x, y));
            self.home.hover = under.map(|h| h.place).filter(|p| self.shell.does(*p));
            self.letters.poll(self.shell.transcript(), shelf, &mut self.home);
            self.home.poll(self.shell.transcript(), self.shell.coming(), now, display, picture);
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
            println!("shell: longest turn {} us, {} lines drawn; pull: {} us", core::mem::take(&mut self.longest), self.home.take_lines(), self.pull.take_longest());
            self.logged = now;
        }
    }

    /// An app hands a file over: the shell comes to the front and asks. Afterwards the app is there again, unless the file was started or somebody went elsewhere.
    fn gifts(&mut self, osd: &mut Osd, now: u64) {
        if let Some(gift) = osd.take_gift() {
            self.post.skip(&mut self.shell);
            let path = gift.path.clone();
            osd.flyback.door.gift = Some(gift);
            if self.shell.take_gift(&path) {
                (self.started, self.used, self.intro) = (true, now, false);
                osd.jump(None);
            } else {
                osd.flyback.door.gift = None;
                osd.tell(format_args!("Close what is open in the shell first"));
            }
        } else if osd.flyback.door.gift.is_some() && !self.shell.is_at_work() {
            // The line that was to ask is gone.
            osd.flyback.door.gift = None;
        }
        // Not before the last words of the command.
        if !self.shell.is_at_work()
            && let Some(id) = osd.take_giver()
        {
            osd.jump(Some(id));
        }
    }

    /// Super+Tab goes round all that is open: games, programs of the shell and the prompt. Super+Escape goes to the prompt and back.
    fn lead(&mut self, button: Button, osd: &mut Osd, now: u64) {
        let Some(games) = osd.games() else { return };
        let programs = self.shell.programs();
        let at = osd.front().map_or_else(|| self.shell.seat(), Seat::Game);
        let is_there = |s: &Seat| match s {
            Seat::Game(id) => games.contains(id),
            Seat::Program(n) => programs.contains(n),
            Seat::Prompt => false,
        };
        let (from, below) = (self.from.take().filter(is_there), self.below.take());
        let to = match (button, at) {
            (Button::Next, _) => next_seat(&games, &programs, at),
            // The shell is as somebody left it: they may have started the game from the files there.
            (_, Seat::Game(_)) => {
                self.below = Some(self.shell.seat()).filter(|s| *s != Seat::Prompt);
                self.below.unwrap_or(Seat::Prompt)
            }
            (_, Seat::Program(_)) => from.filter(|_| below == Some(at)).unwrap_or(Seat::Prompt),
            (_, Seat::Prompt) => from.or(osd.frozen().map(Seat::Game)).or(self.shell.standing().last().map(|s| Seat::Program(s.1.number))).unwrap_or(Seat::Prompt),
        };
        if to == Seat::Prompt || self.below.is_some() {
            self.from = Some(at).filter(|s| *s != Seat::Prompt);
        }
        if let Seat::Game(id) = to {
            return osd.jump(Some(id));
        }
        osd.jump(None);
        self.shell.go_to(to);
        if to != at {
            (self.started, self.used, self.intro) = (true, now, false);
        }
    }

    /// The picture in front goes down or up, and what is behind it is drawn.
    fn pull(&mut self, free: bool, shown: bool, osd: &mut Osd, display: &mut Display, now: u64) {
        if osd.take_pull() && self.pull.can() {
            self.pull.way.take_keys(now);
        }
        let front = match () {
            _ if osd.is_changing() => pull::Front::Changes,
            _ if !free => osd.front().map_or(pull::Front::Other, pull::Front::Program),
            _ if shown => pull::Front::Shell,
            _ => pull::Front::Other,
        };
        let size = (display.mode().width() as i32, display.mode().height() as i32);
        let before = core::mem::replace(&mut self.size, size);
        if before != size {
            // Where it is of the picture, and also if the lines don't come out even: on the bar.
            let bar = self.pull.at()..self.pull.at() + self.pull.room().bar;
            let y = if free { self.tip } else { osd.over.pointer(now) }.map(|(_, y)| y);
            self.on_bar |= self.pull.is_there() && y.is_some_and(|y| bar.contains(&y));
            self.tip = self.tip.map(|tip| self.along.go(tip, before, size));
            osd.over.go_along(display.mode());
        }
        let bar = &self.shell.transcript().bar;
        let tip = if !free { osd.over.pointer(now) } else { self.tip.filter(|_| now < self.moved + POINTER_US) };
        let state = pull::Now {
            front,
            behind: osd.behind(!free),
            large: self.large,
            menu: (bar.open.is_some() && !is_column(bar)).then(|| if free { self.home.depth(bar) } else { osd.over.depth(bar) }),
            page: osd.is_open() || is_column(bar),
            tip,
        };
        let (home, shell, at) = (&self.home, &self.shell, self.pull.at());
        let mode = display.mode();
        let source = |behind| match behind {
            Behind::Shell => Some(Source::Shell(Box::new(home.still(mode, shell.transcript(), shell.coming(), now)))),
            Behind::Program(id) => osd.picture_of(id).map(Source::Program),
        };
        let up = self.pull.poll(&state, source, display);
        if up != 0 {
            osd.over.shift(-up);
            self.tip = self.tip.map(|(x, y)| (x, (y - up).max(0)));
        }
        // Not before the picture is there: until then the bar is somewhere else.
        if self.on_bar && !self.pull.is_there() {
            self.on_bar = false;
        }
        if self.on_bar && self.pull.is_placed() {
            self.on_bar = false;
            let lines = (self.pull.at(), self.pull.at() + self.pull.room().bar - 1);
            match free {
                true => self.tip = self.tip.map(|(x, y)| (x, y.clamp(lines.0, lines.1))),
                false => osd.over.keep_within(lines),
            }
        }
        let is_there = self.pull.is_there();
        let at_now = self.pull.at();
        osd.over.set_pulled(is_there.then_some(at_now));
        if at != at_now || is_there != self.home.pulled {
            self.home.pulled = is_there;
            self.point();
            if !display.has_hardware() {
                // It is drawn into the pages there.
                self.home.gone();
            }
        }
    }

    /// Where the pointer is in the shell's picture: nowhere, if it is above it.
    fn point(&mut self) {
        let at = self.pull.at();
        self.home.pointer = self.home.pointer.and(self.tip).filter(|(_, y)| *y >= at).map(|(x, y)| (x, y - at));
    }

    /// Gives the keys to the shell, or takes them away.
    fn hand_over(&mut self, mine: bool, keys: &Keys) {
        keys.give_to_shell(mine, self.shell.is_calling() && !self.shell.is_bar_here());
        // What was typed before, or is held, isn't meant for it.
        if core::mem::replace(&mut self.keys, mine) != mine {
            self.shell.release();
            (self.drag, self.marks, self.there) = (None, None, None);
            keys.forget_typed();
        }
    }

    /// What was pressed since the last turn.
    fn keys(&mut self, keys: &Keys, free: bool, sender: bool, osd: &mut Osd, now: u64) {
        self.over = !free;
        self.afar = keys.hand.take_moved();
        self.shell.set_over(self.over);
        if self.over {
            self.home.pointer = None;
        }
        if osd.is_open() && self.pull.way.is_held() {
            self.pull.way.let_go(self.pull.room());
        }
        if osd.is_open() {
            // Also a page that came by itself.
            self.shell.close_bar();
            self.used = now;
        } else if osd.take_return() {
            self.shell.reopen_bar();
        }
        let is_mine = |front: &Self, osd: &Osd| (free || front.shell.is_bar_here() || front.pull.way.has_keys()) && !osd.is_open();
        let mine = is_mine(self, osd);
        let had = self.keys;
        self.hand_over(mine, keys);
        let (events, rest) = osd.take_events();
        let mut used = mine && had && (!events.is_empty() || rest != Way::NONE);
        // The first key only ends the start screen.
        let awake = self.awake;
        let mut pressed = false;
        for (way, did) in events {
            // The key for the menu comes from everywhere, and the others are the bar's from then on.
            let is_for_it = mine && had || self.shell.is_bar_here() || self.shell.waits_for_page() || self.pull.is_there();
            self.go(way, (awake || self.over) && is_for_it, sender, osd, now);
            match did {
                Did::Key => keys.typed_one(|usage, down| {
                    pressed |= down;
                    self.typed(usage, down, osd, now);
                }),
                Did::Button(button @ (Button::Main | Button::Guide), down) => {
                    if down && !osd.is_open() {
                        (used, pressed) = (true, true);
                        if self.saves {
                            continue;
                        }
                        self.hurry |= free;
                        self.home.pointer = None;
                        osd.over.hide();
                        if self.pull.way.has_keys() {
                            self.let_go(osd);
                        } else {
                            self.shell.menu_key(button == Button::Guide);
                        }
                    }
                }
                Did::Button(button, down) if is_for_it => {
                    pressed |= down;
                    if awake || self.shell.is_bar_here() || self.shell.waits_for_page() {
                        self.hurry |= down && free;
                        self.button(button, down, osd, now);
                    }
                }
                Did::Button(..) => (),
            }
        }
        if mine && had {
            // For which there was no place among the events.
            keys.typed(|usage, down| {
                used = true;
                pressed |= down;
                self.typed(usage, down, osd, now);
            });
        }
        self.go(rest, (awake || self.over) && mine && had, sender, osd, now);
        self.intro &= !pressed;
        if used {
            (self.started, self.used) = (true, now);
        }
        // The bar alone goes with the pointer.
        let is_seen = if self.over { osd.over.is_seen(now) } else { now < self.moved + POINTER_US };
        if !is_seen {
            self.shell.leave_bar();
        }
        let mine = is_mine(self, osd);
        self.hand_over(mine, keys);
        // The buttons are the game's only within its picture.
        let y = osd.over.pointer(now).map(|(_, y)| y);
        let is_beside = y.is_some_and(|y| y < self.pull.at()) || osd.over.hit().is_some();
        keys.set_beside(self.over && self.pull.is_there() && (is_beside && osd.over.is_seen(now) || self.pull.way.has_mouse() || self.pull.swallows(y)));
    }

    /// The picture stays there, or what is behind it comes.
    fn let_go(&mut self, osd: &mut Osd) {
        if self.pull.way.let_go(self.pull.room()) {
            self.bring(osd);
        }
    }

    fn bring(&mut self, osd: &mut Osd) {
        if let Some(behind) = self.pull.leave() {
            osd.bring(behind);
        }
    }

    /// A key or button while the arrows pull. False: they don't.
    fn pulls(&mut self, button: Option<Button>, down: bool, osd: &mut Osd, now: u64) -> bool {
        if !self.pull.way.has_keys() {
            return false;
        }
        let room = self.pull.room();
        match button {
            Some(b @ (Button::Up | Button::Down)) => self.pull.way.arrow(b == Button::Down, down, now, room),
            Some(Button::Ok | Button::Click) if down => self.let_go(osd),
            Some(Button::Back | Button::Context) if down => self.pull.way.give_up(),
            _ => (),
        }
        true
    }

    fn typed(&mut self, usage: u8, down: bool, osd: &mut Osd, now: u64) {
        if self.pulls(Button::from_key(Key::Keyboard(usage)), down, osd, now) {
            return;
        }
        if self.awake || self.shell.is_bar_here() || self.shell.waits_for_page() {
            self.hurry |= down && !self.over;
            self.shell.key(usage, down);
        }
    }

    /// The mouse went this way. `mine`: the shell may have it, or the bar.
    fn go(&mut self, way: Way, mine: bool, sender: bool, osd: &mut Osd, now: u64) {
        if !self.over {
            if mine {
                self.mouse(way, osd, now);
            }
            return;
        }
        let far = if sender { NEAR } else { FAR };
        self.on_bar &= (way.x, way.y) == (0, 0);
        if osd.over.go(way, far, now) && !self.afar && !self.pull.is_there() {
            self.shell.call_bar();
        }
        if let Some((_, y)) = osd.over.pointer(now).filter(|_| self.drags(way)) {
            self.pull.way.drag(y, self.pull.room());
            return;
        }
        if mine && (way.x, way.y) != (0, 0) {
            let spot = osd.over.hit();
            // Below it the bar alone goes.
            if !self.shell.bar_move(spot) && spot.is_none() && osd.over.is_low() {
                self.shell.leave_bar();
            }
        }
    }

    /// The mouse holds the bar. From its first step on that isn't somebody who only called the bar: what is in front goes on.
    fn drags(&mut self, way: Way) -> bool {
        let drags = self.pull.way.has_mouse() && (way.x, way.y) != (0, 0);
        if drags {
            self.shell.close_bar();
        }
        drags
    }

    /// The left button on the bar between the titles, or on what is behind. True: it is for nobody else.
    fn grips(&mut self, button: Button, down: bool, spot: Option<Option<BarSpot>>, tip: Option<(i32, i32)>, osd: &mut Osd) -> bool {
        let is_left = matches!(button, Button::Ok | Button::Click);
        // What a test wants to know when something else happens than it wanted.
        #[cfg(feature = "test-keys")]
        if is_left && self.pull.is_there() {
            println!("press: down {down}, over {}, pointer {tip:?} on {spot:?}, picture at {}, settles {}", self.over, self.pull.at(), self.pull.swallows(tip.map(|(_, y)| y)));
        }
        if self.pull.way.has_mouse() {
            if is_left && !down {
                self.let_go(osd);
            }
            return true;
        }
        // It would hit what is there for a moment only, or what is behind. Nobody hears that it is let go, either.
        let bit = match button {
            Button::Ok | Button::Click => 1,
            Button::Context => 2,
            Button::Middle => 4,
            _ => 0,
        };
        if down {
            self.lost = if self.pull.swallows(tip.map(|(_, y)| y)) { self.lost | bit } else { self.lost & !bit };
        }
        if self.lost & bit != 0 {
            if !down {
                self.lost &= !bit;
            }
            return true;
        }
        let Some((_, y)) = tip.filter(|_| !self.shell.bar_covers()) else { return false };
        if y < self.pull.at() {
            if is_left && down {
                self.bring(osd);
            }
            return matches!(button, Button::Ok | Button::Click | Button::Context | Button::Middle);
        }
        let grips = is_left && down && spot == Some(Some(BarSpot::Ground)) && self.pull.can();
        if grips {
            self.pull.way.grab(y);
        }
        grips
    }

    /// The buttons that are the bar's. `spot`: what of it is under the pointer, if there is one. False: they are for what is below.
    fn bar(&mut self, button: Button, down: bool, spot: Option<Option<BarSpot>>) -> bool {
        match (button, spot) {
            (Button::Ok | Button::Click, Some(spot)) => {
                if down { self.shell.bar_down(spot) } else { self.shell.bar_up(spot) }
            }
            // Held, as on the Amiga, and let go on what one wants.
            (Button::Context, Some(spot)) if !down => self.shell.bar_up(spot),
            (Button::Context, _) if self.shell.is_bar_here() => {
                if down {
                    self.shell.close_bar();
                }
                true
            }
            (Button::Middle, _) => self.shell.is_bar_here(),
            (Button::Digit(n), _) => {
                if down {
                    self.shell.text(char::from(b'0' + n % 10).encode_utf8(&mut [0; 4]));
                }
                true
            }
            (Button::Letter(c), _) => {
                if down {
                    self.shell.text(char::from(c.to_ascii_lowercase()).encode_utf8(&mut [0; 4]));
                }
                true
            }
            _ => false,
        }
    }

    fn button(&mut self, button: Button, down: bool, osd: &mut Osd, now: u64) {
        let bit = match button {
            Button::Ok | Button::Click => 1,
            Button::Context => 2,
            _ => 0,
        };
        let began_here = bit == 0 || down || self.held & bit != 0;
        self.held = if down { self.held | bit } else { self.held & !bit };
        if self.pulls(Some(button), down, osd, now) {
            return;
        }
        let is_way = matches!(button, Button::Up | Button::Down | Button::Left | Button::Right | Button::PageUp | Button::PageDown);
        if is_way && self.shell.is_bar_here() {
            // Now OK is for what these mark.
            self.home.pointer = None;
            osd.over.hide();
        }
        // Wherever the pointer is by now.
        if !down && matches!(button, Button::Ok | Button::Click) && self.shell.is_grabbing() {
            self.mark();
            return self.shell.let_go();
        }
        let spot = match self.over {
            true => osd.over.is_seen(now).then(|| osd.over.hit()),
            false => self.home.pointer.map(|at| self.spot(at, osd)),
        };
        let tip = if self.over { osd.over.pointer(now) } else { self.tip.filter(|_| now < self.moved + POINTER_US && self.pull.is_there() || self.home.pointer.is_some()) };
        if self.grips(button, down, spot, tip, osd) {
            return;
        }
        let was_open = self.shell.is_bar_here() || self.shell.waits_for_page();
        if !began_here && self.shell.bar_covers() {
            return;
        }
        if (was_open || spot.flatten().is_some()) && self.bar(button, down, spot) {
            return;
        }
        if self.over && !was_open {
            return;
        }
        let of_mouse = match button {
            Button::Ok | Button::Click => Some(MouseButton::Left),
            Button::Context => Some(MouseButton::Right),
            Button::Middle => Some(MouseButton::Middle),
            _ => None,
        };
        if matches!(button, Button::Context | Button::Middle) && self.home.pointer.is_none() {
            // Only a mouse has these: it is where it was.
            let (width, height) = self.home.size();
            (self.tip, self.moved) = (Some(self.tip.unwrap_or((width / 2, height / 2))), now);
            self.home.pointer = self.tip;
            self.point();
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
                Button::Middle if down => self.shell.middle(hit),
                _ => (),
            }
            return;
        }
        if let (Some(MouseButton::Left), Some(spot)) = (of_mouse, self.home.pointer.and_then(|(x, y)| self.home.status(x, y))) {
            if down {
                self.shell.status_down(spot);
            }
            return;
        }
        // A remote's OK is the button of its mouse, too.
        if let (Button::Ok | Button::Click, Some((x, y))) = (button, self.home.pointer) {
            (self.drag, self.marks) = (None, None);
            if !down {
                return;
            }
            let hit = self.home.hit(x, y);
            if let Some(hit) = hit.as_ref().filter(|h| h.value.is_some() || h.letter.is_some()) {
                match (hit.value, hit.letter) {
                    (Some(value), _) => {
                        self.shell.drag(hit.place, value);
                        self.drag = Some(hit.place);
                    }
                    (None, Some((row, column))) => {
                        self.shell.click_text(hit.place, row, column);
                        self.marks = Some(hit.place);
                    }
                    (None, None) => (),
                }
            } else {
                self.shell.grab(self.home.touch(x, y).0, hit.map(|h| h.place), self.home.letter(x, y));
                self.pressed = Some((x, y));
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
            Button::Mark => shell::Mark,
            Button::More => shell::More,
            _ => return,
        };
        self.shell.button(button, down);
    }

    /// Marks up to the pointer, once it has gone a little.
    fn mark(&mut self) {
        // Also above the picture, if that is pulled down, and when the pointer isn't seen any more.
        let Some((x, on_screen)) = self.tip else { return };
        let (y, (width, height)) = (on_screen - self.pull.at(), self.home.size());
        if self.pressed.is_some_and(|(from_x, from_y)| (x - from_x).abs() < width / 160 && (y - from_y).abs() < height / 72) {
            return;
        }
        self.pressed = None;
        let (touch, beyond) = self.home.touch(x, y);
        // The lower edge is that of the screen.
        let beyond = if beyond < 0 { beyond } else { self.home.touch(x, on_screen).1.max(0) };
        self.shell.pull(touch, self.home.hit(x, y).map(|h| h.place), beyond);
    }

    /// What of the bar and its menu is under the pointer in the shell.
    fn spot(&self, (x, y): (i32, i32), osd: &Osd) -> Option<BarSpot> {
        let bar = &self.shell.transcript().bar;
        if is_column(bar) { osd.over.column_at(bar, self.tip.unwrap_or((x, y))) } else { self.home.bar(x, y) }
    }

    fn mouse(&mut self, mouse: Way, osd: &Osd, now: u64) {
        if mouse.wheel != 0 && !self.shell.is_bar_here() {
            self.shell.wheel(mouse.wheel.saturating_mul(NOTCH as i32));
        }
        if (mouse.x, mouse.y) == (0, 0) {
            return;
        }
        let (width, height) = self.home.size();
        // The mode may be another one since.
        let (x, y) = self.tip.unwrap_or((width / 2, height / 2));
        (self.moved, self.on_bar) = (now, false);
        let step = self.pace.down(mouse.y, (width as usize, height as usize));
        self.tip = Some((x.saturating_add(mouse.x).clamp(0, width - 1), y.saturating_add(step).clamp(0, height - 1)));
        self.home.pointer = self.tip;
        self.point();
        if let Some((_, y)) = self.tip.filter(|_| self.drags(mouse)) {
            self.pull.way.drag(y, self.pull.room());
            return;
        }
        // Where a text has the whole screen the bar comes as it does over a game.
        let beyond = if self.shell.transcript().is_whole() && !self.pull.is_there() { -y.saturating_add(mouse.y) } else { 0 };
        if self.push.go(beyond, NEAR * height, now) && !self.afar {
            self.shell.call_bar();
        }
        let spot = self.home.pointer.and_then(|at| self.spot(at, osd));
        if self.drag.is_none() && self.marks.is_none() && !self.shell.is_grabbing() && (self.shell.bar_move(spot) || spot.is_some()) {
            return;
        }
        if spot.is_none() {
            self.shell.leave_bar();
        }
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

/// What was typed for a page of the menu before it was there.
fn for_page(key: Typed) -> Option<Button> {
    Some(match key {
        Typed::Char(c @ '0'..='9') => Button::Digit(c as u8 - b'0'),
        Typed::Char(c) if c.is_ascii_alphabetic() => Button::Letter(c.to_ascii_uppercase() as u8),
        Typed::Enter => Button::Ok,
        Typed::Escape | Typed::Backspace { .. } => Button::Back,
        Typed::Up { .. } => Button::Up,
        Typed::Down { .. } => Button::Down,
        Typed::Left { .. } => Button::Left,
        Typed::Right { .. } => Button::Right,
        Typed::Home => Button::Home,
        Typed::PageUp => Button::PageUp,
        Typed::PageDown => Button::PageDown,
        _ => return None,
    })
}
