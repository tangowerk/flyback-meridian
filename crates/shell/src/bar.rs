//! The bar at the upper edge: what is in its menus, and what keys and the mouse do with it. Most of what can be chosen is a line that
//! somebody could have typed. A menu is made in the next `turn`, as only then the `World` is there; keys wait for it.

use crate::{
    Shell,
    actions::{self, Act},
    aside::Seat,
    keys::Key,
    parse::quote,
    path, text,
};
use alloc::{format, string::String, vec::Vec};
use flyback_home::bar::{BarSpot, Entry, Hanging, Kind, Section as Menu, Sheet, Sign, Wish};
use flyback_home::{Guest, Part, Place, World, Zone};

/// Without a key for so long the menu goes, in microseconds.
const IDLE: u64 = 60_000_000;
/// Letters of the name of a thing above what can be done with it.
const NAME: usize = 24;

const MENUS: [(Menu, &str); 5] = Menu::ALL;

/// Pages that had a digit in the menu before there was a bar: remotes with digits still have them.
const DIGITS: [Sheet; 10] = [Sheet::Games, Sheet::Mode, Sheet::Position, Sheet::Shape, Sheet::Images, Sheet::Sound, Sheet::Lag, Sheet::Details, Sheet::System, Sheet::Effects];
/// What the digits from 1 on do in the menu of a program: always the same, wherever it is in the list, and whatever is missing.
const OF_PROGRAM: [Sign; 9] = [Sign::GoOn, Sign::Page(Sheet::SaveState), Sign::Page(Sheet::LoadState), Sign::Port, Sign::Page(Sheet::Reset), Sign::End, Sign::Hurry, Sign::Rewind, Sign::Page(Sheet::Disks)];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Does {
    Nothing,
    Line(String),
    /// What Enter does with the thing.
    Choose,
    /// Into the line.
    Insert(String),
    Key(Key),
    Copy,
    Paste,
    /// The frozen program goes on, or the bar over it goes.
    GoOn,
    Wish(Wish),
    /// Leaves the text, or asks what to do with the call.
    Leave,
    /// To a program that stands still, or to the prompt.
    Go(Seat),
}

/// Where the mark is when a menu opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    First,
    /// The mouse has opened it.
    None,
    At(usize),
    /// On what leads to this page.
    On(Sheet),
}

#[derive(Default)]
pub(crate) struct State {
    which: Option<Menu>,
    does: Vec<Does>,
    /// It was made when no line could be run.
    busy: bool,
    /// It has to be made, with this mark.
    make: Option<Mark>,
    /// Keys since then.
    keys: Vec<Key>,
    /// The thing that File is about, if it isn't the one with the focus: its block and where it is.
    of: Option<(u32, Place)>,
    /// What was chosen last.
    last: Option<(Menu, Mark)>,
    /// Whoever pressed the key for it last had a controller.
    wants_column: bool,
    /// It is to stand at the left edge, and doesn't hang from the bar; and there the arrows go from menu to menu.
    column: bool,
    on_edge: bool,
    /// The bar is over something that isn't the shell's.
    over: bool,
    /// Somebody at a terminal has opened it.
    far: bool,
    /// The left button went down on a title.
    pulls: bool,
    /// When somebody last did something with it.
    used: u64,
    /// Minutes, and where: what the clock shows.
    clock: Option<(u64, Zone)>,
    guest: Option<(u32, String)>,
    wishes: Vec<Wish>,
    /// A page of the device was chosen at the device: what is pressed from then on is meant for it.
    page: Option<Vec<Key>>,
    /// The same, once the wish is told.
    for_page: Option<Vec<Key>>,
    /// A line was chosen, or something of the shell's.
    ran: bool,
    /// The picture in front can be pulled down.
    pulls_down: bool,
}

struct List {
    entries: Vec<Entry>,
    does: Vec<Does>,
    /// No line can be run now.
    busy: bool,
    far: bool,
}

// Not inline: that would be 5 KB more.
impl List {
    #[inline(never)]
    fn push(&mut self, sign: Sign, name: String, note: &str, does: Does) -> &mut Entry {
        let kind = match does {
            Does::Nothing => Kind::Dim,
            _ => Kind::Choice,
        };
        self.entries.push(Entry { name, note: note.into(), kind, is_on: false, sign });
        self.does.push(does);
        self.entries.last_mut().unwrap_or_else(|| unreachable!())
    }

    #[inline(never)]
    fn rule(&mut self) {
        // None at the ends, and never two.
        if self.entries.last().is_some_and(|e| e.kind != Kind::Rule) {
            self.push(Sign::None, String::new(), "", Does::Nothing).kind = Kind::Rule;
        }
    }

    #[inline(never)]
    fn caption(&mut self, name: &str) {
        let mut name: String = name.into();
        if name.chars().count() > NAME {
            name = name.chars().take(NAME - 1).chain(['…']).collect();
        }
        self.push(Sign::None, name, "", Does::Nothing);
    }

    #[inline(never)]
    fn line(&mut self, sign: Sign, name: &str, line: String) -> &mut Entry {
        let does = if self.busy { Does::Nothing } else { Does::Line(line) };
        self.push(sign, name.into(), "", does)
    }

    #[inline(never)]
    fn wish(&mut self, sign: Sign, name: &str, wish: Wish) -> &mut Entry {
        let does = if self.far { Does::Nothing } else { Does::Wish(wish) };
        self.push(sign, name.into(), "", does)
    }

    #[inline(never)]
    fn sheet(&mut self, sheet: Sheet) -> &mut Entry {
        self.wish(Sign::Page(sheet), &format!("{}...", sheet.title()), Wish::Show(sheet))
    }

    /// Those of a menu that are there, in their order.
    #[inline(never)]
    fn sheets(&mut self, menu: Menu, is_there: impl Fn(Sheet) -> bool) {
        Sheet::ALL.iter().filter(|s| s.3 == menu && is_there(s.0)).for_each(|s| _ = self.sheet(s.0));
    }

    /// Dim if nothing is behind.
    #[inline(never)]
    fn pull(&mut self, can: bool) {
        let does = if can && !self.far { Does::Wish(Wish::Pull) } else { Does::Nothing };
        self.push(Sign::Pull, "Pull down".into(), "", does);
    }

    #[inline(never)]
    fn key(&mut self, name: &str, note: &str, key: Key) {
        self.push(Sign::None, name.into(), note, Does::Key(key));
    }

    /// `ctrl`: how the keys for them begin.
    #[inline(never)]
    fn clipboard(&mut self, ctrl: &str, shell: &Shell) {
        for (name, key, does, can) in [("Copy", "C", Does::Copy, shell.is_marked()), ("Paste", "V", Does::Paste, shell.has_clipboard())] {
            self.push(Sign::None, name.into(), &format!("{ctrl}{key}"), if can { does } else { Does::Nothing });
        }
    }
}

/// The next one that can be chosen from there on, all around.
fn next(entries: &[Entry], from: Option<usize>, down: bool, is: impl Fn(&Entry) -> bool) -> Option<usize> {
    let n = entries.len();
    let from = from.filter(|f| *f < n).unwrap_or(if down { n.wrapping_sub(1) } else { 0 });
    (1..=n).map(|i| if down { (from + i) % n } else { (from + n - i) % n }).find(|i| entries[*i].kind == Kind::Choice && is(&entries[*i]))
}

impl Shell {
    fn hanging(&self) -> Option<&Hanging> {
        self.answers.transcript.bar.open.as_ref()
    }

    /// A menu is open, or the bar was called: it has the keys.
    pub fn is_bar_open(&self) -> bool {
        self.bar.which.is_some() || self.answers.transcript.bar.called
    }

    /// The same, but not if it is only for somebody at a terminal: whoever is at the device sees nothing of that over a game.
    pub fn is_bar_here(&self) -> bool {
        self.is_bar_open() && !self.bar.far
    }

    /// Whether something else than the shell is on the screen: call it before keys and the mouse.
    pub fn set_over(&mut self, over: bool) {
        if core::mem::replace(&mut self.bar.over, over) != over {
            self.close_bar();
        }
    }

    /// Whether the picture in front can be pulled down, as there is something behind it.
    pub fn set_pull(&mut self, can: bool) {
        self.bar.pulls_down = can;
    }

    /// Something of the shell's was chosen over something else: it wants the screen.
    pub fn take_ran(&mut self) -> bool {
        core::mem::take(&mut self.bar.ran)
    }

    /// The last thing that a command has complained about on the screen, once.
    pub fn take_complaint(&mut self) -> Option<String> {
        self.port.borrow_mut().complaint.take()
    }

    /// A page was chosen, and the keys go on to it.
    pub fn waits_for_page(&self) -> bool {
        self.bar.page.is_some()
    }

    /// After a turn. Some: a page was asked for in it, and this was pressed since.
    pub fn take_page_keys(&mut self) -> Option<Vec<Key>> {
        self.bar.for_page.take()
    }

    /// Whether the key was kept for the page.
    pub(crate) fn keep_for_page(&mut self, key: Key) -> bool {
        self.bar.page.as_mut().map(|keys| keys.push(key)).is_some()
    }

    /// Somebody at a terminal goes on with the line meanwhile.
    pub(crate) fn beside_page(&mut self, act: impl FnOnce(&mut Self)) {
        let page = self.bar.page.take();
        act(self);
        self.bar.page = self.bar.page.take().or(page);
    }

    /// The key for the menu: it opens and closes. `column`: somebody with a controller pressed it, who has it at the left edge wherever that is.
    /// Over something else everybody has it there.
    pub fn menu_key(&mut self, column: bool) {
        self.bar.wants_column = column;
        // After those before it that still wait for the menu to be made.
        if self.bar.make.is_some() && !self.bar.keys.is_empty() {
            return self.bar.keys.push(Key::F(2));
        }
        self.toggle_bar(false);
    }

    pub(crate) fn toggle_bar(&mut self, far: bool) {
        let wants_column = core::mem::take(&mut self.bar.wants_column);
        if self.bar.which.is_some() {
            return self.close_bar();
        }
        self.held = None;
        self.bar.far = far;
        self.bar.column = !far && (wants_column || self.is_over());
        let has_thing = !self.transcript().starting && !self.is_writing() && self.transcript().focus.is_some_and(|p| !self.actions(p).is_empty());
        let menu = match () {
            _ if self.is_over() && self.bar.guest.is_some() => Menu::Program,
            _ if has_thing && !self.is_over() => self.menu_of(self.transcript().focus),
            _ => Menu::Flyback,
        };
        self.open_menu(menu, Mark::First);
    }

    fn is_over(&self) -> bool {
        self.bar.over && !self.bar.far
    }

    /// The bar alone over something else, or over a text that has the whole screen, as the pointer is at the upper edge.
    pub fn call_bar(&mut self) {
        self.bar.used = self.port.borrow().now;
        if !self.is_bar_open() {
            // From that edge the picture is pulled down: the bar hangs there.
            (self.bar.far, self.bar.column) = (false, false);
            self.answers.change().bar.called = true;
        }
    }

    /// The pointer has left it.
    pub fn leave_bar(&mut self) {
        if self.bar.which.is_none() {
            self.close_bar();
        }
    }

    pub fn close_bar(&mut self) {
        if self.is_bar_open() {
            let bar = &mut self.answers.change().bar;
            (bar.open, bar.called, bar.column, bar.on_edge) = (None, false, false, false);
        }
        let b = &mut self.bar;
        (b.which, b.make, b.of, b.pulls, b.far, b.on_edge) = (None, None, None, false, false, false);
        b.does.clear();
        b.keys.clear();
    }

    /// Back from a page that was chosen in it.
    pub fn reopen_bar(&mut self) {
        let (menu, at) = self.bar.last.unwrap_or((Menu::Flyback, Mark::First));
        self.open_menu(menu, at);
    }

    fn open_menu(&mut self, menu: Menu, mark: Mark) {
        self.keyboard.release();
        (self.bar.which, self.bar.make) = (Some(menu), Some(mark));
        self.bar.used = self.port.borrow().now;
        let (column, on_edge) = (self.bar.column, self.bar.on_edge);
        let bar = &mut self.answers.change().bar;
        (bar.called, bar.column, bar.on_edge) = (true, column, on_edge);
    }

    /// The arrows go to the menus at the edge, or back into the open one.
    fn go_to_edge(&mut self, on_edge: bool) {
        self.bar.on_edge = on_edge;
        self.answers.change().bar.on_edge = on_edge;
        let first = self.hanging().and_then(|h| next(&h.entries, None, true, |_| true));
        self.set_mark(first.filter(|_| !on_edge));
    }

    /// The menu after this one or before it, all around.
    fn turn_menu(&mut self, which: Menu, back: bool) {
        let n = MENUS.len() + self.bar.guest.is_some() as usize;
        let at = (0..n).find(|i| self.menu_at(*i) == Some(which)).unwrap_or(0);
        self.bar.of = None;
        self.open_menu(self.menu_at(if back { at + n - 1 } else { at + 1 } % n).unwrap_or(Menu::Flyback), Mark::First);
    }

    /// What the right button asks for: the menu for this thing, or for the folder.
    pub fn context(&mut self, place: Option<Place>) {
        self.touched();
        if self.bar.which.is_some() {
            return self.close_bar();
        }
        (self.bar.far, self.bar.column) = (false, false);
        let place = place.filter(|p| !self.transcript().starting && !self.is_writing() && !self.answers.is_question() && self.answers.is_there(*p));
        if let Some(place) = place {
            self.answers.set_focus(Some(place));
            self.bar.of = self.answers.id(place.block).map(|id| (id, place));
        }
        self.open_menu(self.menu_of(place), Mark::None);
        self.sync();
    }

    /// Marks the first thing in it, for whoever has no mouse.
    pub(crate) fn bar_first(&mut self) {
        self.bar.make = self.bar.make.map(|_| Mark::First);
    }

    /// A menu is open: nothing below it can be chosen.
    pub fn bar_covers(&self) -> bool {
        self.bar.which.is_some()
    }

    /// The picture of the program in front stands for it.
    fn menu_of(&self, place: Option<Place>) -> Menu {
        let is_front = place.and_then(|p| self.answers.means(p)).is_some_and(actions::is_front);
        if is_front && self.bar.guest.is_some() { Menu::Program } else { Menu::File }
    }

    /// The left button went down there; `None`: beside the bar. False: it isn't for the bar.
    pub fn bar_down(&mut self, spot: Option<BarSpot>) -> bool {
        if spot.is_none() && !self.is_bar_open() {
            return false;
        }
        self.bar.used = self.port.borrow().now;
        match spot {
            Some(BarSpot::Title(i)) => {
                self.bar.column &= self.is_bar_open();
                self.bar.on_edge = false;
                let menu = self.menu_at(i);
                if self.bar.column && menu == self.bar.which {
                    // The pointer was on it already, and that has opened it.
                    self.go_to_edge(false);
                    self.set_mark(None);
                } else if menu.is_none() || menu == self.bar.which {
                    self.close_bar();
                } else if let Some(menu) = menu {
                    self.bar.of = None;
                    self.open_menu(menu, Mark::None);
                    self.bar.pulls = true;
                }
            }
            Some(BarSpot::Entry(i)) => self.point_at(i),
            Some(BarSpot::Ground) => (),
            None => self.close_bar(),
        }
        true
    }

    /// The pointer moved there, with or without a button. True: a menu is open, and nobody else has to know.
    pub fn bar_move(&mut self, spot: Option<BarSpot>) -> bool {
        let Some(which) = self.bar.which else { return false };
        self.bar.used = self.port.borrow().now;
        match spot {
            Some(BarSpot::Title(i)) => {
                if let Some(menu) = self.menu_at(i).filter(|m| *m != which) {
                    self.bar.of = None;
                    self.open_menu(menu, Mark::None);
                }
            }
            Some(BarSpot::Entry(i)) => self.point_at(i),
            _ => self.set_mark(None),
        }
        true
    }

    /// A button of the mouse went up: that chooses, if it is on something.
    pub fn bar_up(&mut self, spot: Option<BarSpot>) -> bool {
        if self.bar.which.is_none() {
            return false;
        }
        let pulled = core::mem::take(&mut self.bar.pulls);
        match spot {
            Some(BarSpot::Entry(i)) => {
                if let Some(i) = self.choice(i) {
                    self.choose_entry(i);
                }
            }
            None if pulled => self.close_bar(),
            _ => (),
        }
        true
    }

    fn menu_at(&self, title: usize) -> Option<Menu> {
        MENUS.get(title).map(|m| m.0).or((title == MENUS.len() && self.bar.guest.is_some()).then_some(Menu::Program))
    }

    fn choice(&self, i: usize) -> Option<usize> {
        self.hanging()?.entries.get(i).filter(|e| e.kind == Kind::Choice).map(|_| i)
    }

    /// With the mouse.
    fn point_at(&mut self, i: usize) {
        if self.bar.on_edge {
            self.go_to_edge(false);
        }
        self.set_mark(self.choice(i));
    }

    fn set_mark(&mut self, mark: Option<usize>) {
        if self.hanging().is_some_and(|h| h.mark != mark)
            && let Some(open) = &mut self.answers.change().bar.open
        {
            open.mark = mark;
        }
    }

    /// The keys while it is open.
    pub(crate) fn bar_key(&mut self, key: Key) {
        self.bar.used = self.port.borrow().now;
        if self.bar.make.is_some() {
            self.bar.keys.push(key);
            return;
        }
        let Some(which) = self.bar.which else {
            // Only the bar is there.
            return match key {
                Key::Escape => self.close_bar(),
                Key::Up { .. } | Key::Char(_) => (),
                Key::F(_) => self.toggle_bar(false),
                _ => self.open_menu(if self.bar.guest.is_some() { Menu::Program } else { Menu::Flyback }, Mark::First),
            };
        };
        if self.bar.column {
            let on_edge = self.bar.on_edge;
            match key {
                Key::PageUp | Key::PageDown => return self.turn_menu(which, key == Key::PageUp),
                Key::Up { .. } | Key::Down { .. } if on_edge => return self.turn_menu(which, matches!(key, Key::Up { .. })),
                Key::Left { .. } if !on_edge => return self.go_to_edge(true),
                Key::Right { .. } | Key::Enter if on_edge => return self.go_to_edge(false),
                Key::Left { .. } | Key::Right { .. } => return,
                Key::Home | Key::End if on_edge => self.go_to_edge(false),
                Key::Char(c) if on_edge && !c.is_ascii_digit() => self.go_to_edge(false),
                _ => (),
            }
        }
        let Some(open) = self.hanging() else { return };
        let (entries, mark) = (&open.entries, open.mark);
        let to = match key {
            Key::Escape | Key::F(_) => return self.close_bar(),
            Key::Left { .. } | Key::Right { .. } | Key::Tab { .. } => return self.turn_menu(which, matches!(key, Key::Left { .. } | Key::Tab { back: true })),
            Key::Enter => return mark.into_iter().for_each(|i| self.choose_entry(i)),
            Key::Up { .. } => next(entries, mark, false, |_| true),
            Key::Down { .. } => next(entries, mark, true, |_| true),
            Key::Home | Key::PageUp => next(entries, None, true, |_| true),
            Key::End | Key::PageDown => next(entries, None, false, |_| true).or(mark),
            Key::Char(c @ '0'..='9') => return self.digit(which, c as usize - '0' as usize),
            Key::Char(c) => next(entries, mark, true, |e| e.name.chars().next().is_some_and(|n| n.to_lowercase().eq(c.to_lowercase()))).or(mark),
            _ => return,
        };
        self.set_mark(to);
    }

    /// Of a program: what can be done with it. Elsewhere the pages of the device.
    fn digit(&mut self, which: Menu, n: usize) {
        if which == Menu::Program {
            let sign = n.checked_sub(1).and_then(|n| OF_PROGRAM.get(n));
            if let Some(i) = self.hanging().and_then(|o| o.entries.iter().position(|e| Some(&e.sign) == sign && e.kind == Kind::Choice)) {
                self.choose_entry(i);
            }
        } else if !self.bar.far {
            self.close_bar();
            // Back from it leads to where it is.
            let sheet = DIGITS[n];
            self.bar.last = Some((sheet.section(), Mark::On(sheet)));
            self.bar.page = Some(Vec::new());
            self.bar.wishes.push(Wish::Show(sheet));
        }
    }

    fn choose_entry(&mut self, i: usize) {
        let (Some(which), Some(does)) = (self.bar.which, self.bar.does.get(i).cloned()) else { return };
        if does == Does::Nothing {
            return;
        }
        let (over, of, far) = (self.is_over(), self.bar.of, self.bar.far);
        self.bar.last = Some((which, Mark::At(i)));
        if does == Does::Wish(Wish::SwapPorts) {
            // Nothing is over by that: one wants to see where it is now.
            self.bar.wishes.push(Wish::SwapPorts);
            self.bar.make = Some(Mark::At(i));
            return;
        }
        self.close_bar();
        self.touched();
        let place = of.and_then(|(id, p)| Some(Place { block: self.answers.index(id)?, ..p })).or(self.answers.transcript.focus);
        // Letters are for the line of the shell.
        let shell = !matches!(does, Does::GoOn | Does::Wish(_)) || does == Does::Wish(Wish::Show(Sheet::Letters));
        if over && shell {
            self.bar.wishes.push(Wish::ToShell);
            self.bar.ran = true;
        }
        match does {
            Does::Nothing => (),
            Does::GoOn if over => self.bar.wishes.push(Wish::GoOn),
            Does::GoOn => self.wants.push(crate::Want::Go),
            Does::Line(line) => match place.filter(|_| which == Menu::File && !over) {
                Some(place) => self.submit_from(line, place),
                None => _ = self.run(&line),
            },
            Does::Choose => {
                if let Some(place) = place.filter(|p| self.answers.choose(*p)) {
                    self.ok(place);
                }
            }
            Does::Insert(name) => self.insert_name(&name),
            Does::Key(key) => self.press(key),
            Does::Copy => self.copy(),
            Does::Paste => self.paste(),
            Does::Wish(wish) => {
                if matches!(wish, Wish::Show(_)) && !far {
                    self.bar.page = Some(Vec::new());
                }
                self.bar.wishes.push(wish);
            }
            Does::Leave => self.leave_writing(),
            Does::Go(to) => self.go_to(to),
        }
        self.sync();
    }

    /// Out of a text, or a question about a call.
    fn leave_writing(&mut self) {
        let mut port = self.port.borrow_mut();
        if let Some(stage) = &mut port.stage {
            stage.leave();
        } else if let Some(pager) = &mut port.pager {
            pager.leave();
        } else if let Some(page) = &mut port.page {
            page.leave();
        } else if let Some(call) = &mut port.call {
            call.leave();
        }
    }

    pub(crate) fn bar_wish(&mut self, wish: Wish) {
        self.bar.wishes.push(wish);
    }

    /// Once a turn, also while the start is told: the titles, the clock, and the menu that was opened.
    pub(crate) fn tend_bar(&mut self, world: &mut dyn World) {
        core::mem::take(&mut self.bar.wishes).into_iter().for_each(|w| world.wish(w));
        let guest = world.guest().filter(|_| !world.is_changing()).map(|g| (g.id, g.title));
        if guest != self.bar.guest || self.answers.transcript.bar.titles.is_empty() {
            let titles = MENUS.iter().map(|m| m.1).chain(guest.as_ref().map(|g| &*g.1)).map(String::from).collect();
            let bar = &mut self.answers.change().bar;
            (bar.titles, bar.program) = (titles, guest.is_some());
            self.bar.guest = guest;
            if self.bar.which == Some(Menu::Program) {
                self.close_bar();
            }
        }
        // The status line has it, wherever that is there.
        let has_clock = self.transcript().status.folder.is_empty() || self.transcript().is_whole() || self.bar.over;
        let now = if has_clock { world.now() } else { 0 };
        let shown = Some((now / 60, world.zone()));
        if self.bar.clock != shown {
            self.bar.clock = shown;
            self.answers.change().bar.clock = if now == 0 { String::new() } else { text::clock(world.zone().local(now)) };
        }
        if self.is_bar_open() && self.port.borrow().now > self.bar.used + IDLE {
            self.close_bar();
        }
        if self.bar.which.is_some() && self.bar.make.is_none() && self.bar.busy != self.is_shut() {
            // The start was told, or a text was closed from elsewhere: more can be done now, or less.
            self.bar.make = Some(self.hanging().and_then(|h| h.mark).map_or(Mark::None, Mark::At));
        }
        while let (Some(which), Some(mark)) = (self.bar.which, self.bar.make.take()) {
            let list = self.fill(which, world);
            let mark = match mark {
                _ if self.bar.on_edge => None,
                Mark::First => next(&list.entries, None, true, |_| true),
                Mark::None => None,
                Mark::At(i) => next(&list.entries, i.checked_sub(1), true, |_| true),
                Mark::On(sheet) => next(&list.entries, None, true, |e| e.sign == Sign::Page(sheet)).or(next(&list.entries, None, true, |_| true)),
            };
            let title = (0..=MENUS.len()).find(|i| self.menu_at(*i) == Some(which)).unwrap_or(0);
            (self.bar.does, self.bar.busy) = (list.does, list.busy);
            self.answers.change().bar.open = Some(Hanging { title, entries: list.entries, mark });
            for key in core::mem::take(&mut self.bar.keys) {
                // Any of them may close it, open the next one, or a page that has the others.
                if key == Key::F(2) { self.toggle_bar(false) } else { self.press(key) }
            }
        }
        core::mem::take(&mut self.bar.wishes).into_iter().for_each(|w| world.wish(w));
        self.bar.for_page = self.bar.page.take();
    }

    /// No line can be run now.
    fn is_shut(&self) -> bool {
        self.transcript().starting || self.is_writing() || self.is_reading()
    }

    fn fill(&mut self, which: Menu, world: &mut dyn World) -> List {
        let mut l = List { entries: Vec::new(), does: Vec::new(), busy: self.is_shut(), far: self.bar.far };
        match which {
            Menu::Flyback => {
                l.line(Sign::About, "About Flyback", "about".into());
                l.line(Sign::Help, "Help", "help".into());
                l.line(Sign::Help, "Ask Stan", "ask".into());
                l.rule();
                let ends = |s| matches!(s, Sheet::Restart | Sheet::PowerOff);
                l.sheets(which, |s| !ends(s));
                if let Some(s) = world.setting("autoexec") {
                    let entry = l.line(Sign::Line, "Run autoexec.sh", format!("set autoexec {}", if s.value == 0 { "on" } else { "off" }));
                    (entry.note, entry.is_on) = ("at the start".into(), s.value != 0);
                }
                l.rule();
                l.sheets(which, ends);
            }
            Menu::File => self.fill_file(&mut l),
            Menu::Edit => self.fill_edit(&mut l),
            Menu::View => {
                let large = world.setting("letters").is_some_and(|s| s.value > 1);
                for (name, line, is_on) in [("40 columns", "columns 40", large), ("80 columns", "columns 80", !large)] {
                    l.line(Sign::Line, name, line.into()).is_on = is_on;
                }
                l.rule();
                if !self.is_over() {
                    l.pull(self.bar.pulls_down);
                    l.rule();
                }
                let (crt, hdmi) = world.outputs();
                l.sheets(which, |s| match s {
                    Sheet::Position => crt,
                    Sheet::Shape => crt && world.shows_pc(),
                    Sheet::Effects => hdmi,
                    _ => true,
                });
                let entry = l.wish(Sign::Line, "Overlay", Wish::Overlay);
                (entry.note, entry.is_on) = ("Super+F1".into(), world.overlay());
                if let Some(s) = world.setting("show-mode") {
                    let entry = l.line(Sign::Line, "Tell a new mode", format!("set show-mode {}", if s.value == 0 { "on" } else { "off" }));
                    (entry.note, entry.is_on) = ("3 s".into(), s.value != 0);
                }
                if let Some(s) = world.setting("status") {
                    l.line(Sign::Line, "Status line", format!("set status {}", if s.value == 0 { "on" } else { "off" })).is_on = s.value != 0;
                }
            }
            Menu::Apps => {
                let menus = world.menus();
                l.sheet(Sheet::Games);
                l.line(Sign::Folder, "Files", "mc".into());
                l.line(Sign::Page(Sheet::Usb), "Partitions", "part screen".into());
                l.rule();
                for app in &menus.apps {
                    let start = format!("/apps/{}", app.folder);
                    match () {
                        _ if app.for_files => l.wish(Sign::Folder, &format!("{}...", app.title), Wish::Show(Sheet::Files(app.folder))),
                        // Over a game the shell needn't come between.
                        _ if self.is_over() => l.wish(Sign::App, app.title, Wish::Start(start)),
                        _ => l.line(Sign::App, app.title, format!("run {start}")),
                    };
                }
                l.rule();
                l.line(Sign::Find, "Find programs", "get".into());
                l.line(Sign::Call, "Call a BBS", "dial".into());
                l.line(Sign::Gopher, "Gopher", "gopher".into());
                l.line(Sign::News, "News", "news".into());
                let receives = world.receiving().is_some();
                let entry = l.line(Sign::Receive, "Receive a PC", "receive".into());
                (entry.note, entry.is_on) = ("Super+F10".into(), receives);
                l.sheet(Sheet::Passes);
                l.rule();
                l.sheet(Sheet::Open);
                for o in world.opened().into_iter().filter(|o| !o.front) {
                    l.line(Sign::GoOn, &o.title, format!("go {}", quote(path::name(&o.folder), false)));
                }
                for (_, one) in self.standing().into_iter().rev() {
                    l.push(Sign::GoOn, one.title, "", Does::Go(Seat::Program(one.number)));
                }
                if !self.is_over() && self.can_stand() {
                    l.push(Sign::ToShell, "To the prompt".into(), "Super+Esc", Does::Go(Seat::Prompt));
                }
            }
            Menu::Program => {
                if let Some(guest) = world.guest() {
                    self.fill_program(&mut l, &guest, world);
                }
            }
        }
        if l.entries.last().is_some_and(|e| e.kind == Kind::Rule) {
            l.entries.pop();
            l.does.pop();
        }
        l
    }

    /// The digits have places of their own: `OF_PROGRAM`.
    fn fill_program(&self, l: &mut List, guest: &Guest, world: &mut dyn World) {
        let (over, menus) = (self.is_over(), world.menus());
        l.push(Sign::GoOn, "Go on".into(), "Enter", Does::GoOn);
        if over {
            l.wish(Sign::ToShell, "To the shell", Wish::ToShell).note = "Super+Esc".into();
        }
        l.rule();
        if menus.states {
            l.sheet(Sheet::SaveState);
            l.sheet(Sheet::LoadState);
        }
        if let Some(on) = menus.hurry {
            l.wish(Sign::Rewind, "Back 10 seconds", Wish::Rewind).note = "Super+PgUp".into();
            let entry = l.wish(Sign::Hurry, "Fast forward", Wish::Hurry);
            (entry.note, entry.is_on) = ("Super+End".into(), on);
        }
        l.rule();
        if menus.disks {
            let inside = world.disks().and_then(|d| Some(format!("{} of {}", (*d.drives.first()?)? + 1, d.count)));
            l.sheet(Sheet::Disks).note = inside.unwrap_or_default();
        }
        l.sheets(Menu::Program, |s| match s {
            Sheet::Options => menus.options,
            Sheet::Buttons => menus.buttons,
            _ => false,
        });
        if let Some(port) = menus.port {
            let where_it_is = if menus.players { "You are player" } else { "Joystick in port" };
            l.wish(Sign::Port, &format!("{where_it_is} {port}"), Wish::SwapPorts);
        }
        if let Some(app) = menus.app.filter(|a| a.for_files) {
            l.wish(Sign::Folder, "Other file...", Wish::Show(Sheet::Files(app.folder)));
        }
        if menus.states {
            l.line(Sign::Line, "List states", format!("ls {}", quote(&format!("/{}/states", guest.folder.trim_start_matches('/')), false)));
        }
        if over {
            l.pull(self.bar.pulls_down);
        }
        l.rule();
        if menus.states {
            l.sheet(Sheet::Reset);
        }
        let end = if menus.app.is_some() { "End app" } else { "End game" };
        if over { l.wish(Sign::End, end, Wish::End) } else { l.line(Sign::End, end, "stop".into()) };
    }

    fn fill_file(&self, l: &mut List) {
        let port = self.port.borrow();
        if let Some(page) = &port.page {
            l.caption(path::name(&page.path));
            if !page.is_vi() {
                l.key("Save", "Ctrl+S", Key::Ctrl('s'));
                l.key("Save as", "Ctrl+O", Key::Ctrl('o'));
            }
            l.push(Sign::None, "Close".into(), if page.is_vi() { "" } else { "Esc" }, Does::Leave);
            return;
        }
        if port.stage.is_some() {
            l.push(Sign::None, "Close".into(), "Esc", Does::Leave);
            return;
        }
        if port.pager.is_some() {
            l.push(Sign::None, "Close".into(), "q", Does::Leave);
            return;
        }
        if let Some(call) = &port.call {
            let (name, note) = match () {
                _ if call.is_files => ("Leave the files", "F10"),
                _ if call.is_story => ("Leave the story", "Esc"),
                _ if call.own => ("What it can do...", "F1"),
                _ if call.is_plain => ("End it", ""),
                _ => ("End or transfer...", ""),
            };
            l.push(Sign::None, name.into(), note, Does::Leave);
            return;
        }
        let place = self.bar.of.and_then(|(id, p)| Some(Place { block: self.answers.index(id)?, ..p })).or(self.transcript().focus);
        if let Some(place) = place.filter(|_| !self.is_over()) {
            let acts = self.actions(place);
            if !acts.is_empty() {
                l.caption(&self.title(place));
            }
            for (name, act) in acts {
                match act {
                    Act::Choose => _ = l.push(Sign::None, name.into(), "Enter", if l.busy { Does::Nothing } else { Does::Choose }),
                    Act::Line(line) => _ = l.line(Sign::Line, name, line),
                    Act::Take => {
                        if let Some(taken) = self.name_of(place).filter(|_| !port.secret) {
                            l.push(Sign::None, name.into(), "", Does::Insert(taken));
                        }
                    }
                }
            }
            l.rule();
        }
        l.line(Sign::Folder, "List folder", "ls".into());
        l.line(Sign::Folder, "Up one folder", "cd ..".into());
        l.line(Sign::Folder, "Home folder", "cd".into());
    }

    fn title(&self, place: Place) -> String {
        match self.answers.part(place) {
            Some(Part::Items(items)) => items.get(place.choice).map(|i| i.name.clone()),
            Some(Part::Guest { title, .. }) => Some(title.clone()),
            _ => None,
        }.or(self.name_of(place)).unwrap_or_default()
    }

    fn fill_edit(&self, l: &mut List) {
        let port = self.port.borrow();
        match &port.page {
            Some(page) if page.is_vi() => {
                l.caption("vi has keys of its own");
                l.clipboard("Ctrl+Shift+", self);
            }
            Some(_) => {
                l.key("Undo", "Ctrl+Z", Key::Ctrl('z'));
                l.key("Redo", "Ctrl+Y", Key::Ctrl('y'));
                l.rule();
                l.push(Sign::None, "Cut".into(), "Ctrl+X", if self.is_marked() { Does::Key(Key::Ctrl('x')) } else { Does::Nothing });
                l.clipboard("Ctrl+", self);
                l.key("Select all", "Ctrl+A", Key::Ctrl('a'));
                l.rule();
                l.key("Find", "Ctrl+F", Key::Ctrl('f'));
            }
            None if port.stage.is_some() => l.caption("It has the keys"),
            None if port.pager.is_some() => {
                l.key("Find", "/", Key::Char('/'));
                l.key("Find next", "n", Key::Char('n'));
            }
            None if port.call.as_ref().is_some_and(|c| c.is_files) => l.caption("The keys are the commander's"),
            None if port.call.as_ref().is_some_and(|c| c.is_story) => l.caption("The keys are the story's"),
            None if port.call.as_ref().is_some_and(|c| c.is_plain) => l.caption("The keys are the program's"),
            None if port.call.as_ref().is_some_and(|c| c.own) => l.caption("It has the keys"),
            None if port.call.is_some() => l.caption("The keys are the other computer's"),
            None => {
                l.clipboard("Ctrl+Shift+", self);
                l.rule();
                l.key(if self.job.is_some() { "Stop" } else { "Clear line" }, "Ctrl+C", Key::Ctrl('c'));
                l.key("Clear screen", "Ctrl+L", Key::Ctrl('l'));
            }
        }
        l.rule();
        l.sheet(Sheet::Letters);
    }
}
