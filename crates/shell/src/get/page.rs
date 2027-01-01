//! The page of `get`: where to look, what was found, and all about one of it.

use super::{FILE, FIRST, Front, Loader, Named, Source, Told, about, best, detail, hint, named, only, rank, search, sources, systems};
use crate::{
    board::{BLUE, BRIGHT, Board, CYAN, DIM, GREEN, Hand, NORMAL, PINK, Row, View, WHITE, flowed, is_escape},
    commands::none,
    errand::{Favour, favour},
    notes,
    streams::Input,
    text,
    work::{Ctx, Res, idle},
};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use luneo_beam_catalog::{Detail, Found, List, Place, archive, csdb, own};
use luneo_beam_classic::flow;
use luneo_beam_tty::Key;

/// CSDb gets so long between two questions, however quick somebody is.
const CALM_US: u64 = 3_000_000;

struct Page {
    ctx: Ctx,
    board: Board,
    told: Told,
    sources: Vec<Source>,
    /// What is wrong in the file with them.
    bad: Vec<String>,
    at: usize,
    words: String,
    number: usize,
    /// `None`: where to look is still the question.
    list: Option<(List, View)>,
    detail: Option<(Detail, View)>,
    start: View,
    note: String,
    /// When CSDb was asked last.
    asked: Option<u64>,
}

fn line(spans: impl IntoIterator<Item = (u8, String)>, pick: usize) -> Row {
    Row { spans: spans.into_iter().collect(), pick: Some(pick) }
}

/// So many letters, with spaces or without its end.
fn wide(text: &str, columns: usize) -> String {
    let n = text.chars().count();
    if n > columns { text.chars().take(columns.saturating_sub(1)).chain(['…']).collect() } else { format!("{text}{}", " ".repeat(columns - n)) }
}

fn start(sources: &[Source], bad: &[String], at: usize, columns: usize) -> View {
    let mut all = vec![Row::default(), Row::new(BRIGHT, " Where to look for programs"), Row::default()];
    for (i, s) in sources.iter().enumerate() {
        let place = match s {
            Source::Archive => "all systems".into(),
            Source::Csdb => "the C64 scene".into(),
            Source::Own(own) => own.place(),
        };
        let room = columns.saturating_sub(24);
        all.push(line([(CYAN, " ► ".into()), (BRIGHT, wide(s.title(), 18)), (DIM, format!("  {}", wide(&place, room)))], i));
    }
    all.push(Row::default());
    let mut put = |ink, words: &str| {
        flow::wrap(words, columns - 2, |l| all.push(Row::new(ink, format!(" {l}"))));
        all.push(Row::default());
    };
    for why in bad {
        put(PINK, &format!("sources.txt, {why}"));
    }
    put(NORMAL, "Sources of your own are lines in a text: E opens it.");
    put(DIM, FIRST);
    let mut view = View::new(all);
    view.at = Some(at);
    view
}

fn listed(list: &List, columns: usize) -> Vec<Row> {
    let mut all = Vec::new();
    if columns < 60 {
        for (i, f) in list.found.iter().enumerate() {
            all.push(line([(BRIGHT, format!(" {}", wide(&f.title, columns - 2)))], i));
            all.push(line([(DIM, format!("   {}", wide(&about(f), columns - 4)))], i));
        }
        return all;
    }
    let size = |f: &Found| f.size.map(text::size).unwrap_or_default();
    // A column only is there if somebody has something for it.
    let width = |of: &dyn Fn(&Found) -> usize, most: usize| list.found.iter().map(of).max().unwrap_or(0).min(most);
    let len = |t: &str| t.chars().count();
    let by = width(&|f| len(&f.by), columns / 5);
    let kind = width(&|f| len(&f.kind), 12);
    let (year, bytes, licence) = (width(&|f| len(&f.year), 4), width(&|f| len(&size(f)), 6), width(&|f| len(&f.licence), 14));
    let gaps = [by, kind, year, bytes, licence].iter().filter(|w| **w > 0).map(|w| w + 2).sum::<usize>();
    let title = columns.saturating_sub(gaps + 2);
    for (i, f) in list.found.iter().enumerate() {
        let mut spans = vec![(BRIGHT, format!(" {}", wide(&f.title, title)))];
        for (ink, words, width) in [(NORMAL, &f.by, by), (CYAN, &f.kind, kind), (DIM, &f.year, year)] {
            if width > 0 {
                spans.push((ink, format!("  {}", wide(words, width))));
            }
        }
        if bytes > 0 {
            spans.push((NORMAL, format!("  {:>bytes$}", size(f))));
        }
        if licence > 0 {
            spans.push((GREEN, format!("  {}", wide(&f.licence, licence))));
        }
        all.push(line(spans, i));
    }
    all
}

async fn told(detail: &Detail, place: &str, columns: usize) -> Vec<Row> {
    let mut all = vec![Row::default()];
    let mut put = |ink: u8, name: &str, words: &str| {
        if !words.is_empty() {
            flow::wrap(&format!("{name}{words}"), columns - 2, |l| all.push(Row::new(ink, format!(" {l}"))));
        }
    };
    let f = &detail.about;
    // All of a long one: the bar has only its beginning.
    put(WHITE, "", if f.title.chars().count() + 8 > columns { &f.title } else { "" });
    put(NORMAL, "", &[&f.by, &f.year, &f.kind].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", "));
    put(GREEN, "Licence: ", if f.licence.is_empty() { "nothing is said about one" } else { &f.licence });
    put(GREEN, "Rights: ", &detail.rights);
    all.push(Row::default());
    for (i, file) in detail.files.iter().enumerate() {
        let size = file.size.map(text::size).unwrap_or_default();
        let is_known = rank(&file.name) < 3;
        // Some endings are for two.
        let of = if rank(&file.name) == 1 { Vec::new() } else { systems(&file.name) };
        let system = of.iter().map(|s| s.name()).collect::<Vec<_>>().join(" ");
        let room = columns.saturating_sub(3 + 8 + 11);
        all.push(line([(BLUE, " ▼ ".into()), (if is_known { BRIGHT } else { NORMAL }, wide(&file.name, room)), (NORMAL, format!("{size:>8}")), (CYAN, format!("  {}", wide(&system, 9)))], i));
    }
    if detail.shut > 0 {
        all.push(Row::new(DIM, format!(" {} can't be loaded", text::count(detail.shut, "file"))));
    } else if detail.files.is_empty() {
        all.push(Row::new(DIM, " There are no files"));
    }
    if !detail.text.is_empty() {
        all.push(Row::default());
        all.extend(flowed(&detail.text, columns - 2, |_| NORMAL).await.into_iter().map(|mut r| {
            r.spans.insert(0, (NORMAL, " ".into()));
            r
        }));
    }
    if !place.is_empty() {
        all.push(Row::default());
        all.push(Row::new(DIM, format!(" {place}")));
    }
    all
}

impl Page {
    fn source(&self) -> &Source {
        &self.sources[self.at.min(self.sources.len() - 1)]
    }

    fn view(&mut self) -> &mut View {
        match (&mut self.detail, &mut self.list) {
            (Some((_, view)), _) | (None, Some((_, view))) => view,
            _ => &mut self.start,
        }
    }

    fn draw(&mut self) {
        let (rows, columns) = (self.board.rows, self.board.columns);
        self.board.clear();
        let view = match (&mut self.detail, &mut self.list) {
            (Some((_, view)), _) | (None, Some((_, view))) => view,
            _ => &mut self.start,
        };
        view.draw(&mut self.board, 2, rows - 3);
        let source = &self.sources[self.at.min(self.sources.len() - 1)];
        let (title, right, second, keys): (_, _, _, &[(&str, &str)]) = match (&self.detail, &self.list) {
            (Some((detail, view)), _) => (detail.about.title.clone(), view.part(), source.title().into(), &[("Enter", "load"), ("Esc", "back"), ("F1", "more"), ("Q", "leave")]),
            (None, Some((list, _))) => {
                let from = (self.number - 1) * archive::ROWS;
                let to = from + list.found.len();
                let right = match list.all {
                    Some(all) => format!("{}-{to} of {all}", from + 1),
                    None => format!("{}", list.found.len()),
                };
                let second = if self.told.free { format!("{}, only what names a licence", source.title()) } else { source.title().into() };
                (self.words.clone(), right, second, if list.all.is_some_and(|all| all > to as u64) { &[("Enter", "about"), ("L", "load"), ("F1", "more"), ("N", "next"), ("W", "words"), ("S", "sources"), ("Q", "leave")] } else { &[("Enter", "about"), ("L", "load"), ("F1", "more"), ("W", "words"), ("S", "sources"), ("Q", "leave")] })
            }
            _ => ("Programs".into(), String::new(), String::new(), &[("Enter", "look"), ("E", "own"), ("F1", "more"), ("Q", "leave")]),
        };
        self.board.title(&title, &right);
        self.board.short(1, 1, columns, &second, DIM, 0);
        if self.note.is_empty() { self.board.keys(keys) } else { self.board.note(&self.note) }
        self.board.show();
    }

    /// Everything as wide as the screen is now.
    async fn lay(&mut self) {
        let columns = self.board.columns;
        let at = self.start.at.unwrap_or(self.at);
        self.start = start(&self.sources, &self.bad, at, columns);
        if let Some((list, view)) = &mut self.list {
            view.renew(listed(list, columns));
        }
        let place = self.place();
        if let Some((detail, view)) = &mut self.detail {
            view.renew(told(detail, &place, columns).await);
        }
    }

    /// Where people read more about what is on the page.
    fn place(&self) -> String {
        match (self.detail.as_ref().map(|d| &d.0.about.place), self.source()) {
            (Some(Place::Item(id)), Source::Csdb) => csdb::page(id),
            (Some(Place::Item(id)), _) => archive::page(id),
            (Some(Place::File(address)), _) => address.clone(),
            _ => String::new(),
        }
    }

    /// CSDb isn't asked twice in a moment. False: somebody didn't want to wait.
    async fn calm(&mut self, is_csdb: bool) -> bool {
        if !is_csdb {
            return true;
        }
        if let Some(until) = self.asked.map(|a| a + CALM_US) {
            let port = self.ctx.port.clone();
            let work = async {
                while port.borrow().now < until {
                    idle().await;
                }
            };
            if Front::Page(&mut self.board).watch(&|| "CSDb gets a moment".into(), work).await.is_none() {
                return false;
            }
        }
        self.asked = Some(self.board.now());
        true
    }

    async fn look(&mut self, number: usize) -> Res<()> {
        let is_csdb = matches!(self.source(), Source::Csdb);
        if !self.calm(is_csdb).await {
            return Ok(());
        }
        let source = &self.sources[self.at];
        let tells = || format!("asks {}", source.title());
        let Some(list) = Front::Page(&mut self.board).watch(&tells, search(&self.ctx, source, &self.words, number, self.told.free)).await else { return Ok(()) };
        let list = list?;
        if list.found.is_empty() {
            return Err(if number > 1 { "that was all".into() } else { format!("{} has nothing for {}", source.title(), self.words) });
        }
        let view = View::new(listed(&list, self.board.columns));
        (self.list, self.detail, self.number) = (Some((list, view)), None, number);
        Ok(())
    }

    /// Asks for words, and looks for them.
    async fn ask(&mut self) -> Res<()> {
        let before = self.words.clone();
        let title = format!("{}:", self.source().title());
        let Some(words) = self.board.ask(&title, &before, false).await else { return Ok(()) };
        self.words = words;
        match named(&self.words).transpose()? {
            None => self.look(1).await,
            Some(Named::Csdb(id)) => {
                self.at = 1;
                self.open(Found { place: Place::Item(id), ..Found::default() }).await
            }
            Some(Named::Archive(id, _)) => {
                self.at = 0;
                self.open(Found { place: Place::Item(id), ..Found::default() }).await
            }
            Some(Named::File(address)) => self.open(Found { place: Place::File(address), ..Found::default() }).await,
        }
    }

    /// All about one of them.
    async fn open(&mut self, found: Found) -> Res<()> {
        let all = if let Place::File(address) = &found.place {
            only(found.clone(), address.clone())
        } else {
            let is_csdb = matches!(self.source(), Source::Csdb);
            if !self.calm(is_csdb).await {
                return Ok(());
            }
            let source = &self.sources[self.at];
            let tells = || format!("asks {}", source.title());
            let Some(all) = Front::Page(&mut self.board).watch(&tells, detail(&self.ctx, source, &found)).await else { return Ok(()) };
            all?
        };
        self.detail = Some((all, View::default()));
        self.lay().await;
        if let Some((_, view)) = &mut self.detail {
            (view.top, view.at) = (0, view.rows.iter().find_map(|r| r.pick));
        }
        Ok(())
    }

    fn chosen(&mut self) -> Option<Found> {
        let (list, view) = self.list.as_ref()?;
        list.found.get(view.at?).cloned()
    }

    /// The file that is chosen, or the only one that there is of something in the list.
    async fn load(&mut self) -> Res<()> {
        let mut n = self.detail.as_ref().and_then(|d| d.1.at);
        if self.detail.is_none() {
            let Some(found) = self.chosen() else { return Ok(()) };
            self.open(found).await?;
            let Some((detail, _)) = &self.detail else { return Ok(()) };
            n = best(&detail.files).and_then(|b| detail.files.iter().position(|f| f == b));
            if n.is_none() && !detail.files.is_empty() {
                self.note = "It has several files: choose one".into();
                return Ok(());
            }
            self.draw();
        }
        let Some((detail, _)) = &self.detail else { return Ok(()) };
        let Some(file) = n.and_then(|n| detail.files.get(n)).cloned() else { return Err("there is no file that can be loaded".into()) };
        let hint = hint(self.source(), &detail.about.kind);
        let is_csdb = matches!(self.source(), Source::Csdb) && !file.address.starts_with("ftp://");
        if !self.calm(is_csdb).await {
            return Ok(());
        }
        let ctx = self.ctx.clone();
        let stored = Loader { ctx: &ctx, front: &mut Front::Page(&mut self.board), told: &self.told, hint, from: super::SCRATCH }.load(&file).await?;
        if is_csdb {
            self.asked = Some(self.board.now());
        }
        let Some(stored) = stored else {
            self.note = "Nothing was loaded".into();
            return Ok(());
        };
        self.note = stored.says();
        if !stored.more.is_empty() {
            self.board.choose("Loaded", &format!("{}. {}", stored.says(), stored.more), &["OK"]).await;
        }
        if let Some(starts) = stored.starts {
            // The shell asks before it does that.
            self.draw();
            self.board.leave();
            let done = favour(&self.ctx, Favour::Launch(starts)).await;
            self.board.take();
            done?;
        }
        Ok(())
    }

    async fn edit(&mut self) -> Res<()> {
        self.board.leave();
        let done = favour(&self.ctx, Favour::Edit(FILE.into())).await;
        self.board.take();
        done?;
        let (all, bad, _) = sources(&self.ctx).await?;
        (self.sources, self.bad) = (all, bad);
        self.at = self.at.min(self.sources.len() - 1);
        self.start.at = Some(self.at);
        Ok(())
    }

    /// One step back. False: there is none.
    fn back(&mut self) -> bool {
        self.detail.take().is_some() && self.list.is_some() || self.list.take().is_some() || self.start.at.is_none()
    }

    async fn more(&mut self) -> Res<bool> {
        let is_start = self.detail.is_none() && self.list.is_none();
        let mut all = vec![];
        all.extend((!is_start).then_some("Back"));
        all.push("Words...");
        if !is_start {
            all.push("Load");
        }
        if self.detail.is_none() && self.list.is_some() {
            all.extend(["Next page", "Previous page"]);
        }
        all.push(if self.told.free { "With or without a licence" } else { "Only with a licence" });
        all.extend(["Sources", "Own sources..."]);
        all.push(if self.board.columns < 60 { "Small letters" } else { "Large letters" });
        all.push("Leave");
        let Some(chosen) = self.board.choose("Programs", "", &all).await else { return Ok(true) };
        let key = match all[chosen] {
            "Back" => 'b',
            "Words..." => 'w',
            "Load" => 'l',
            "Next page" => 'n',
            "Previous page" => 'p',
            "Sources" => 's',
            "Own sources..." => 'e',
            "Leave" => 'q',
            "Small letters" | "Large letters" => {
                self.board.turn_letters();
                return Ok(true);
            }
            _ => 'c',
        };
        self.letter(key).await
    }

    async fn letter(&mut self, key: char) -> Res<bool> {
        match key.to_ascii_lowercase() {
            'q' => return Ok(false),
            'b' => _ = self.back(),
            'w' | '/' => {
                if self.list.is_none() && self.detail.is_none() {
                    self.at = self.start.at.unwrap_or(0);
                }
                self.ask().await?;
            }
            's' => (self.list, self.detail) = (None, None),
            'e' => self.edit().await?,
            'l' if self.list.is_some() || self.detail.is_some() => self.load().await?,
            'n' if self.detail.is_none() && let Some((list, _)) = &self.list => {
                if list.all.is_none_or(|all| all <= (self.number * archive::ROWS) as u64) {
                    return Err("that was all".into());
                }
                self.look(self.number + 1).await?;
            }
            'p' if self.detail.is_none() && self.list.is_some() && self.number > 1 => self.look(self.number - 1).await?,
            'c' => {
                self.told.free = !self.told.free;
                self.note = if self.told.free { "Only what names a licence is shown" } else { "All is shown, with a licence or without" }.into();
                if self.detail.is_none() && self.list.is_some() {
                    self.look(1).await?;
                }
            }
            '?' => return Box::pin(self.more()).await,
            _ => (),
        }
        Ok(true)
    }

    async fn enter(&mut self) -> Res<()> {
        if self.detail.is_some() {
            return self.load().await;
        }
        if self.list.is_some() {
            return match self.chosen() {
                Some(found) => self.open(found).await,
                None => Ok(()),
            };
        }
        self.at = self.start.at.unwrap_or(0);
        self.ask().await
    }

    /// False: somebody has enough.
    async fn does(&mut self, hand: Hand) -> Res<bool> {
        match hand {
            Hand::Size => (),
            Hand::Back | Hand::Key(Key::F(1 | 9), _) => return self.more().await,
            Hand::Key(Key::Enter | Key::Right, _) => self.enter().await?,
            Hand::Key(Key::Left | Key::Backspace, _) => _ = self.back(),
            Hand::Key(Key::Char('c'), held) if held.ctrl => return Ok(false),
            hand if is_escape(hand) => return Ok(self.back()),
            Hand::Key(key, held) => {
                if !self.view().key(key) && let (Key::Char(c), false) = (key, held.ctrl) {
                    return self.letter(c).await;
                }
            }
            Hand::Wheel { up } => self.view().wheel(up),
            Hand::At { row, click, .. } => {
                if click && row == self.board.rows - 1 {
                    return self.more().await;
                }
                if click && row < 2 {
                    self.back();
                } else if self.view().hit(row).is_some() && click {
                    self.enter().await?;
                }
            }
        }
        Ok(true)
    }

    async fn run(&mut self) {
        let mut columns = 0;
        loop {
            if self.board.columns != columns {
                columns = self.board.columns;
                self.lay().await;
            }
            self.draw();
            let hand = loop {
                match self.board.wait().await {
                    Hand::At { click: false, row, .. } => {
                        let before = self.view().at;
                        if self.view().hit(row).is_some() && self.view().at != before {
                            self.draw();
                        }
                    }
                    hand => break hand,
                }
            };
            self.note.clear();
            match self.does(hand).await {
                Ok(true) => (),
                Ok(false) => return,
                Err(why) => self.board.tell(&why).await,
            }
        }
    }
}

pub(super) async fn page(ctx: &Ctx, told: Told, (sources, bad): (Vec<Source>, Vec<String>), is_first: bool, at: usize, words: String) -> Res<Input> {
    let board = Board::open(ctx, "get")?;
    let start = start(&sources, &bad, at, board.columns);
    let mut page = Page { ctx: ctx.clone(), board, told, sources, bad, at, words, number: 1, list: None, detail: None, start, note: String::new(), asked: None };
    page.draw();
    let mut goes_on = true;
    if is_first {
        goes_on = page.board.choose("Before you begin", FIRST, &["I know that", "Leave"]).await == Some(0);
        if goes_on {
            // If it can't be kept it is said again.
            let _ = notes::save(ctx, FILE, own::NEW.into()).await;
        }
    }
    if goes_on {
        if !page.words.is_empty() {
            page.draw();
            // CSDb waits for a key of whoever is there.
            let done = if matches!(page.source(), Source::Csdb) { page.ask().await } else { page.look(1).await };
            if let Err(why) = done {
                page.board.tell(&why).await;
            }
        }
        page.run().await;
    }
    page.board.leave();
    Ok(none())
}
