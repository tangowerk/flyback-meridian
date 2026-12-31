//! `gopher`: menus, texts, pictures and files of the web's older brother, on the whole screen; or only the words, for a pipe.
//!
//! A menu may name any computer and any port. One out there can't lead to a device at home: that one would be asked in the name of whoever sits here.

use crate::{
    board::{AT_ONCE, BLUE, BRIGHT, Board, CYAN, DIM, GREEN, Hand, NORMAL, PINK, Row, View, YELLOW, flowed, is_escape},
    cable::{Cable, is_away},
    call,
    commands::{Done, May, launch, may_replace, none, piece},
    gemini,
    net::find,
    notes,
    parse::Word,
    path,
    safe::Pen,
    streams::{Batch, Input, Tap, Work},
    table::Flags,
    text,
    work::{Ctx, Res, pause},
};
use alloc::{boxed::Box, format, string::{String, ToString}, vec, vec::Vec};
use luneo_beam_classic::{flow, gemini::page, gopher::{Address, Item, Kind, menu, plain}, mime, text::{clean, line as shown}};
use luneo_beam_home::{SocketAddrV4, Way, places};
use luneo_beam_tty::Key;

/// Places to begin with, until somebody changes the list.
const FILE: &str = places::GOPHER;
const PLACES: &str = "# Places for gopher, a line for each. Name: gopher://address\n\
    Floodgap, a good start: gopher://gopher.floodgap.com/\n\
    Search with Veronica-2: gopher://gopher.floodgap.com/7/v2/vs\n\
    SDF, homes of many people: gopher://sdf.org/\n\
    Quux, news and a lot more: gopher://gopher.quux.org/\n\
    Gopherpedia, all of Wikipedia: gopher://gopherpedia.com/\n\
    Gemini, gopher's younger brother: gemini://geminiprotocol.net/\n\
    Search in Gemini: gemini://kennedy.gemi.dev/search\n";
/// Of a menu or a text.
const LARGEST: usize = 512 << 10;
/// Pages that are kept to go back to, and bytes of them.
const MOST_PAGES: usize = 30;
const MOST_BYTES: usize = 3 << 20;
const MARK: [(u8, &str); 3] = [(BRIGHT, " █▀▀ █▀█ █▀█ █ █ █▀▀ █▀█"), (NORMAL, " █ █ █ █ █▀▀ █▀█ █▀▀ █▀▄"), (DIM, " ▀▀▀ ▀▀▀ ▀   ▀ ▀ ▀▀▀ ▀ ▀")];

fn sign(kind: Kind) -> (u8, char) {
    match kind {
        Kind::Menu | Kind::Gemini => (CYAN, '►'),
        Kind::Text => (BRIGHT, '≡'),
        Kind::Search => (GREEN, '?'),
        Kind::Picture => (PINK, '☼'),
        Kind::Sound => (YELLOW, '♫'),
        Kind::File => (BLUE, '▼'),
        Kind::Page => (BLUE, '@'),
        Kind::Telnet => (GREEN, '♦'),
        Kind::Fault => (PINK, '!'),
        Kind::Heading => (BRIGHT, ' '),
        Kind::Quote => (GREEN, ' '),
        Kind::Words | Kind::Line | Kind::Drawn => (NORMAL, ' '),
    }
}

/// Where the server of an address is, and whether that is out there. `from`: whether the one that has led there is.
pub async fn reach(ctx: &Ctx, a: &Address, from: Option<bool>) -> Res<(SocketAddrV4, bool)> {
    let host = find(ctx, &a.host).await.map_err(|why| if why.starts_with(&a.host) { why } else { format!("{}: {why}", a.host) })?;
    let to = SocketAddrV4::new(host, a.port);
    let outside = is_away(ctx, to).await;
    if from == Some(true) && !outside {
        return Err(format!("a server out there leads to {}, into the network at home. If you want to go there, type it", a.place()));
    }
    Ok((to, outside))
}

/// A line to it, that was asked for this.
async fn call(ctx: &Ctx, a: &Address, from: Option<bool>) -> Res<(Cable, bool)> {
    let (to, outside) = reach(ctx, a, from).await?;
    let mut cable = Cable::on(ctx, &a.place(), to, Way::Tcp(to)).await?;
    cable.send(&a.request().ok_or("that is no address")?);
    Ok((cable, outside))
}

enum Body {
    /// The own one, with what is kept.
    Start(Vec<Item>),
    Menu(Vec<Item>),
    Text(String),
}

struct Page {
    /// Where it came from; the start page came from nowhere.
    address: Option<Address>,
    title: String,
    body: Body,
    bytes: usize,
    outside: Option<bool>,
    view: View,
}

async fn rows(body: &Body, columns: usize) -> Vec<Row> {
    let mut all = Vec::new();
    let items = match body {
        Body::Text(text) => return flowed(text, columns, |_| NORMAL).await,
        Body::Start(items) => {
            all.push(Row::default());
            all.extend(MARK.iter().map(|(ink, line)| Row::new(*ink, *line)));
            all.push(Row::default());
            items
        }
        Body::Menu(items) => items,
    };
    let (mut at, mut paused) = (0, 0);
    while let Some(item) = items.get(at) {
        if at >= paused + AT_ONCE {
            paused = at;
            pause().await;
        }
        if item.kind == Kind::Words {
            let n = items[at..].iter().take(4 * AT_ONCE).take_while(|i| i.kind == Kind::Words).count();
            all.extend(flow::flow(items[at..at + n].iter().map(|i| i.name.as_str()), columns).into_iter().map(|l| Row::new(NORMAL, l)));
            at += n;
            continue;
        }
        let (ink, sign) = sign(item.kind);
        if matches!(item.kind, Kind::Heading | Kind::Quote | Kind::Line | Kind::Drawn) {
            let mut put = |line: String| all.push(Row::new(ink, line));
            if item.kind == Kind::Drawn { put(item.name.chars().take(columns).collect()) } else { flow::wrap(&item.name, columns, put) }
            at += 1;
            continue;
        }
        let mut first = true;
        let name = if item.name.trim().is_empty() { "(no name)" } else { item.name.trim() };
        flow::wrap(name, columns.saturating_sub(4), |line| {
            let front = if core::mem::take(&mut first) { format!(" {sign} ") } else { "   ".into() };
            all.push(Row { spans: vec![(ink, front), (if item.to.is_some() { BRIGHT } else { DIM }, line)], pick: Some(at) });
        });
        at += 1;
    }
    all
}

/// What came, or all of it that is kept.
struct Got {
    data: Vec<u8>,
    bytes: usize,
    outside: bool,
    at: Address,
    /// What its server calls it, in Gemini.
    kind: String,
}

struct App {
    ctx: Ctx,
    board: Board,
    /// The last one is on the screen; behind it those that somebody came back from.
    pages: Vec<Page>,
    ahead: Vec<Page>,
    /// Instead of the keys, until the next one.
    note: String,
    wanted: String,
    /// The list of places, as the file has it.
    places: String,
}

impl App {
    fn page(&mut self) -> &mut Page {
        if self.pages.is_empty() {
            self.pages.push(Page { address: None, title: "Gopher".into(), body: Body::Text(String::new()), bytes: 0, outside: None, view: View::new(Vec::new()) });
        }
        let last = self.pages.len() - 1;
        &mut self.pages[last]
    }

    fn draw(&mut self) {
        let note = core::mem::take(&mut self.note);
        self.page();
        let (board, Some(page)) = (&mut self.board, self.pages.last_mut()) else { return };
        board.clear();
        let (rows, columns) = (board.rows, board.columns);
        page.view.draw(board, 2, rows - 3);
        board.title(&page.title, &page.view.part());
        let place = page.address.as_ref().map_or("where to?".into(), Address::to_string);
        board.short(1, 1, columns, &clean(&place), DIM, 0);
        if note.is_empty() {
            let is_text = matches!(page.body, Body::Text(_));
            board.keys(&[if is_text { ("Space", "on") } else { ("Enter", "open") }, ("←", "back"), ("F1", "more"), ("/", "find"), ("G", "address"), ("S", "save"), ("Q", "leave")]);
        } else {
            board.note(&note);
        }
        self.note = note;
        board.show();
    }

    fn put(&mut self, page: Page) {
        self.ahead.clear();
        self.pages.push(page);
        while self.pages.len() > 1 && (self.pages.len() > MOST_PAGES || self.pages.iter().map(|p| p.bytes).sum::<usize>() > MOST_BYTES) {
            self.pages.remove(0);
        }
    }

    /// All that comes from there, into a file if there is a pen. `None`: somebody didn't want to wait.
    async fn load(&mut self, a: &Address, from: Option<bool>, mut pen: Option<&mut Pen>) -> Res<Option<Got>> {
        self.board.note(&format!("calling {}   Esc stops", a.place()));
        self.board.show();
        let mut got = Got { data: Vec::new(), bytes: 0, outside: false, at: a.clone(), kind: String::new() };
        let (mut cable, mut next);
        if a.gemini {
            let Some(came) = gemini::travel(&self.ctx, a.clone(), from, Some(&mut self.board)).await? else { return Ok(None) };
            if came.is_new {
                self.note = "Never seen before: its certificate is kept, and has to be the same from now on".into();
            }
            (cable, next) = (came.cable, Some(came.first));
            (got.outside, got.at, got.kind) = (came.outside, came.at, came.kind);
            if pen.is_none() && !got.kind.starts_with("text/") {
                return Ok(Some(got));
            }
        } else {
            let Some(line) = self.board.until(call(&self.ctx, a, from)).await else { return Ok(None) };
            ((cable, got.outside), next) = (line?, None);
        }
        loop {
            let came = match next.take() {
                Some(first) => first,
                None if cable.over => break,
                None => match cable.turn().await {
                    Ok(came) => came,
                    // Some hang up like this.
                    Err(_) if pen.is_none() && got.bytes > 0 => break,
                    Err(why) => return Err(why),
                },
            };
            got.bytes += came.len();
            match &mut pen {
                Some(pen) => pen.add(&came).await?,
                None => got.data.extend(came),
            }
            if self.board.is_stopped() {
                return Ok(None);
            }
            if pen.is_none() && got.bytes > LARGEST {
                got.data.truncate(LARGEST);
                self.note = format!("That goes on for ever: only the first {} are here. S saves all of it", text::size(LARGEST as u64));
                break;
            }
            if self.board.is_due() {
                self.board.note(&format!("{}   Esc stops", text::size(got.bytes as u64)));
                self.board.show();
            }
        }
        Ok(Some(got))
    }

    /// To a menu or a text.
    async fn go(&mut self, a: Address, title: &str, from: Option<bool>) -> Res<()> {
        let Some(got) = self.load(&a, from, None).await? else { return Ok(()) };
        // Only its server knew what it is.
        if a.gemini && !got.kind.starts_with("text/") {
            // It may be somewhere else by now, and somebody out there has led to it.
            let from = Some(got.outside);
            return if got.kind.starts_with("image/") { self.look(&got.at, from).await } else { self.save(&got.at, from).await };
        }
        let (a, data) = (got.at, got.data);
        if data.is_empty() {
            return Err("there is nothing".into());
        }
        let body = match a.kind() {
            Kind::Menu | Kind::Search => Body::Menu(menu(&data)),
            Kind::Gemini if got.kind == "text/gemini" => Body::Menu(page(&data, &a)),
            Kind::Page | Kind::Gemini if a.kind() == Kind::Page || got.kind == "text/html" => Body::Text(mime::strip(&luneo_beam_classic::text::decode(&data))),
            _ => Body::Text(plain(&data)),
        };
        let heading = match &body {
            Body::Menu(items) => items.iter().find(|i| i.kind == Kind::Heading && !i.name.is_empty()).map(|i| i.name.clone()),
            _ => None,
        };
        let title = match (&a.search, title.is_empty()) {
            _ if heading.is_some() => heading.unwrap_or_default(),
            (Some(word), _) => format!("{title}: {word}"),
            (None, true) => a.place(),
            (None, false) => title.into(),
        };
        let view = View::new(rows(&body, self.board.columns).await);
        self.put(Page { address: Some(a), title: clean(&title), body, bytes: got.bytes, outside: Some(got.outside), view });
        Ok(())
    }

    /// What is chosen on the page, and what the page knows of its server.
    fn chosen(&mut self) -> Option<(Item, Option<bool>)> {
        let page = self.page();
        let (Body::Start(items) | Body::Menu(items)) = &page.body else { return None };
        Some((items.get(page.view.at?)?.clone(), page.outside))
    }

    async fn enter(&mut self) -> Res<()> {
        match self.chosen() {
            Some((item, from)) => self.open(item, from).await,
            None => Ok(()),
        }
    }

    async fn open(&mut self, item: Item, from: Option<bool>) -> Res<()> {
        let Some(mut a) = item.to else { return Err("this leads nowhere".into()) };
        if let Some(place) = a.elsewhere() {
            self.board.choose("Another protocol", &format!("This is somewhere else: {place}"), &["OK"]).await;
            return Ok(());
        }
        match item.kind {
            Kind::Search if a.search.is_none() => {
                let Some(word) = self.board.ask("Search for:", "", false).await else { return Ok(()) };
                a.search = Some(word);
                self.go(a, &item.name, from).await
            }
            Kind::Menu | Kind::Text | Kind::Search | Kind::Page | Kind::Gemini => self.go(a, &item.name, from).await,
            Kind::Picture => self.look(&a, from).await,
            Kind::Telnet => self.telnet(&a, from).await,
            Kind::File | Kind::Sound => self.save(&a, from).await,
            Kind::Words | Kind::Fault | Kind::Heading | Kind::Quote | Kind::Line | Kind::Drawn => Ok(()),
        }
    }

    /// Beam's own app shows it, and this here waits behind it.
    async fn look(&mut self, a: &Address, from: Option<bool>) -> Res<()> {
        const PLACE: &str = "/tmp/gopher";
        let mut pen = Pen::on(&self.ctx, PLACE, self.ctx.look(PLACE).await?.is_some(), piece(PLACE)).await;
        if !self.fill(a, from, &mut pen).await? {
            return Ok(());
        }
        let head = self.ctx.read(PLACE, 0, 12).await?;
        let kinds: [(&[u8], &str); 5] = [(b"GIF8", "gif"), (b"\x89PNG", "png"), (b"\xFF\xD8", "jpg"), (b"BM", "bmp"), (b"FORM", "iff")];
        let ending = kinds.iter().find(|k| head.starts_with(k.0)).ok_or("that is no picture that can be shown. S saves it")?.1;
        let to = format!("{PLACE}.{ending}");
        self.ctx.replace(PLACE, &to).await?;
        let found = self.ctx.find(&to).await?;
        self.board.leave();
        let shown = launch(&self.ctx, found).await;
        self.ctx.port.borrow_mut().leaving = false;
        // From here on this only goes on once the picture isn't in front any more.
        crate::work::pause().await;
        self.board.take();
        shown.map(|_| ())
    }

    async fn telnet(&mut self, a: &Address, from: Option<bool>) -> Res<()> {
        let to = SocketAddrV4::new(find(&self.ctx, &a.host).await?, a.port);
        if from == Some(true) && !is_away(&self.ctx, to).await {
            return Err(format!("a server out there leads to {}, into the network at home", a.place()));
        }
        let name = shown(&a.selector);
        let words = if name.is_empty() { "It is left with F9.".into() } else { format!("Log in there as {name}. It is left with F9.") };
        if self.board.choose("Another computer", &format!("Call {} with telnet? {words}", a.place()), &["Call", "No"]).await != Some(0) {
            return Ok(());
        }
        self.board.leave();
        // Some say the port of gopher for it.
        let port = if a.port == luneo_beam_classic::gopher::PORT { 23 } else { a.port };
        let words = [to.ip().to_string(), port.to_string()].map(|text| Word { text, quoted: true }).into();
        let done = call::telnet(&self.ctx, Vec::new(), words, Some(&a.host)).await;
        self.board.take();
        done
    }

    /// False: somebody didn't want to wait, and nothing of it is here.
    async fn fill(&mut self, a: &Address, from: Option<bool>, pen: &mut Pen) -> Res<bool> {
        let mut done = self.load(a, from, Some(pen)).await.map(|d| d.is_some());
        if matches!(done, Ok(true)) {
            done = pen.finish().await.map(|()| true);
        }
        if !matches!(done, Ok(true)) {
            pen.give_up().await;
        }
        done
    }

    async fn save(&mut self, a: &Address, from: Option<bool>) -> Res<()> {
        let Some((to, over)) = self.board.place(&a.name(), "gopher.txt").await? else { return Ok(()) };
        let mut pen = Pen::on(&self.ctx, &to, over, piece(&to)).await;
        if self.fill(a, from, &mut pen).await? {
            self.saved(&to).await?;
        }
        Ok(())
    }

    async fn saved(&mut self, to: &str) -> Res<()> {
        self.ctx.settle(to).await?;
        let size = self.ctx.find(to).await?.entry.size;
        self.note = format!("saved: {}, {}", path::shown(to), text::size(size));
        Ok(())
    }

    /// The text that is on the screen, or what is chosen in a menu.
    async fn save_this(&mut self) -> Res<()> {
        if let Some((item, from)) = self.chosen() {
            return match item.to {
                Some(a) if a.elsewhere().is_none() && !matches!(item.kind, Kind::Search | Kind::Telnet) => self.save(&a, from).await,
                _ => Err("nothing that can be saved is chosen".into()),
            };
        }
        let page = self.page();
        let (Some(a), outside) = (page.address.clone(), page.outside) else { return Ok(()) };
        // All of it, also if only a part of it is on the screen.
        self.save(&a, outside.map(|_| false)).await
    }

    async fn keep(&mut self) -> Res<()> {
        let page = self.page();
        let (mut title, mut address) = (page.title.clone(), page.address.clone());
        if matches!(page.body, Body::Start(_)) {
            let typed = self.board.ask("Address to keep:", "", false).await;
            let Some(typed) = typed else { return Ok(()) };
            let a = Address::parse(&typed)?;
            (title, address) = (a.place(), Some(a));
        }
        let Some(address) = address else { return Ok(()) };
        let Some(name) = self.board.ask("Name for it:", &title.replace(':', " "), false).await else { return Ok(()) };
        let name = name.replace(':', " ");
        let mut places = self.places.clone();
        if !places.ends_with('\n') {
            places.push('\n');
        }
        places += &format!("{}: {address}\n", name.trim_start_matches('#').trim());
        self.renew(places).await?;
        self.note = "it is on the start page now".into();
        Ok(())
    }

    /// Takes the chosen one from the start page.
    async fn forget(&mut self) -> Res<()> {
        let page = self.page();
        let (Body::Start(items), Some(at)) = (&page.body, page.view.at) else { return Ok(()) };
        let name = items[at].name.clone();
        if self.board.choose("Start page", &format!("Take \"{name}\" away?"), &["Keep", "Take away"]).await == Some(1) {
            let mut n = 0;
            let kept: Vec<&str> = self.places.lines().filter(|l| entry(l).is_none() || { n += 1; n - 1 != at }).collect();
            self.renew(kept.join("\n") + "\n").await?;
        }
        Ok(())
    }

    async fn renew(&mut self, places: String) -> Res<()> {
        notes::save(&self.ctx, FILE, places.clone()).await?;
        self.places = places;
        let new = start(&self.places, self.board.columns).await;
        self.pages.iter_mut().chain(&mut self.ahead).filter(|p| p.address.is_none()).for_each(|p| {
            let at = p.view.at;
            (p.body, p.view) = match &new.body {
                Body::Start(items) => (Body::Start(items.clone()), new.view.clone()),
                _ => return,
            };
            if let Some(at) = at.filter(|a| new.view.rows.iter().any(|r| r.pick == Some(*a))) {
                p.view.choose(at);
            }
        });
        Ok(())
    }

    fn back(&mut self) -> bool {
        if self.pages.len() < 2 {
            return false;
        }
        self.ahead.extend(self.pages.pop());
        true
    }

    /// Everything that can be done, for whoever has only a few buttons. False: that was it.
    async fn more(&mut self) -> Res<bool> {
        let letters = if self.board.columns < 60 { "Small letters" } else { "Large letters" };
        let is_start = matches!(self.page().body, Body::Start(_));
        let mut all = vec![if self.pages.len() > 1 { "Back" } else { "Go on" }];
        all.extend((!self.ahead.is_empty()).then_some("Forward"));
        all.extend(["Address...", "Find..."]);
        all.push(if is_start { "Keep a place..." } else { "Keep this place" });
        all.push(if is_start { "Take away" } else { "Start page" });
        all.extend((!is_start).then_some("Save..."));
        all.extend([letters, "Leave"]);
        let Some(chosen) = self.board.choose("Gopher", "", &all).await else { return Ok(true) };
        let key = match all[chosen] {
            "Back" => 'b',
            "Forward" => 'f',
            "Address..." => 'g',
            "Find..." => '/',
            "Keep a place..." | "Keep this place" => 'a',
            "Take away" => 'd',
            "Start page" => 'h',
            "Save..." => 's',
            "Leave" => 'q',
            "Go on" => return Ok(true),
            _ => 'l',
        };
        self.letter(key).await
    }

    async fn letter(&mut self, key: char) -> Res<bool> {
        match key.to_ascii_lowercase() {
            'q' => return Ok(false),
            'b' => _ = self.back(),
            'f' => {
                if let Some(page) = self.ahead.pop() {
                    self.pages.push(page);
                }
            }
            'g' => {
                if let Some(typed) = self.board.ask("Address:", "", false).await {
                    // Whoever is in Gemini means a place there.
                    let is_gemini = self.page().address.as_ref().is_some_and(|a| a.gemini);
                    self.open(item(typed_address(&typed, is_gemini)?), None).await?;
                }
            }
            'h' => {
                let page = start(&self.places, self.board.columns).await;
                self.put(page);
            }
            'a' => self.keep().await?,
            'd' => self.forget().await?,
            's' => self.save_this().await?,
            'l' => self.board.turn_letters(),
            'r' => {
                let page = self.page();
                if let (Some(a), title) = (page.address.clone(), page.title.clone()) {
                    self.go(a, &title, None).await?;
                    // In its place.
                    if self.pages.len() > 1 {
                        self.pages.remove(self.pages.len() - 2);
                    }
                }
            }
            '/' => {
                let before = self.wanted.clone();
                if let Some(wanted) = self.board.ask("Find:", &before, false).await {
                    self.wanted = wanted;
                    return Box::pin(self.letter('n')).await;
                }
            }
            'n' if !self.wanted.is_empty() => {
                let wanted = self.wanted.clone();
                if !self.page().view.find(&wanted) {
                    return Err(format!("{wanted} isn't on this page"));
                }
            }
            '?' => return Box::pin(self.more()).await,
            _ => (),
        }
        Ok(true)
    }

    /// False: somebody has enough.
    async fn does(&mut self, hand: Hand) -> Res<bool> {
        match hand {
            Hand::Size => {
                let columns = self.board.columns;
                for p in self.pages.iter_mut().chain(&mut self.ahead) {
                    p.view.renew(rows(&p.body, columns).await);
                }
            }
            Hand::Back | Hand::Key(Key::F(1 | 9), _) => return self.more().await,
            Hand::Key(Key::Enter | Key::Right, _) => self.enter().await?,
            Hand::Key(Key::Left | Key::Backspace, _) => _ = self.back(),
            Hand::Key(Key::Delete, _) => return self.letter('d').await,
            Hand::Key(Key::Char('c'), held) if held.ctrl => return Ok(false),
            hand if is_escape(hand) => return Ok(self.back()),
            Hand::Key(key, held) => {
                if !self.page().view.key(key) && let (Key::Char(c), false) = (key, held.ctrl) {
                    return self.letter(c).await;
                }
            }
            Hand::Wheel { up } => self.page().view.wheel(up),
            Hand::At { row, click, .. } => {
                let last = self.board.rows - 1;
                if click && row == last {
                    return self.more().await;
                }
                if click && row < 2 {
                    self.back();
                } else if self.page().view.hit(row).is_some() && click {
                    self.enter().await?;
                }
            }
        }
        Ok(true)
    }

    async fn run(&mut self) {
        loop {
            self.draw();
            // The mouse on its way may not take the words away.
            let hand = loop {
                match self.board.wait().await {
                    Hand::At { click: false, row, .. } => {
                        let page = self.page();
                        let before = page.view.at;
                        if page.view.hit(row).is_some() && self.page().view.at != before {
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

fn typed_address(typed: &str, is_gemini: bool) -> Result<Address, &'static str> {
    if is_gemini && !typed.contains("://") { Address::parse(&format!("gemini://{}", typed.trim())) } else { Address::parse(typed) }
}

/// For an address that somebody has typed.
fn item(a: Address) -> Item {
    let name = if a.kind() == Kind::Search { "search".into() } else { String::new() };
    Item { kind: a.kind(), name, to: Some(a) }
}

fn entry(line: &str) -> Option<Item> {
    let (name, address) = line.split_once(':').filter(|l| !l.0.trim_start().starts_with('#'))?;
    let to = Address::parse(address.trim()).ok()?;
    Some(Item { kind: to.kind(), name: clean(name.trim()), to: Some(to) })
}

async fn start(places: &str, columns: usize) -> Page {
    let body = Body::Start(places.lines().filter_map(entry).collect());
    let view = View::new(rows(&body, columns).await);
    Page { address: None, title: "Gopher".into(), body, bytes: 0, outside: None, view }
}

/// Only the words, or all of it into a file.
async fn words(ctx: &Ctx, a: Address, to: Option<String>) -> Res<Input> {
    let own = ctx.clone();
    Ok(Work::on(async move |tap: Tap| {
        let ctx = &own;
        let mut file = None;
        if let Some(to) = to {
            let over = match may_replace(ctx, &to, false, &mut Done { all: ctx.sure, ..Done::default() }).await? {
                May::Keep => return Ok(()),
                may => matches!(may, May::Replace(_)),
            };
            file = Some((Pen::on(ctx, &to, over, piece(&to)).await, to));
        }
        let (mut cable, mut next) = if a.gemini {
            let Some(came) = gemini::travel(ctx, a.clone(), None, None).await? else { return Ok(()) };
            (came.cable, Some(came.first))
        } else {
            (call(ctx, &a, None).await?.0, None)
        };
        let is_menu = file.is_none() && matches!(a.kind(), Kind::Menu | Kind::Search);
        let mut data = Vec::new();
        let done = loop {
            let came = match next.take() {
                Some(first) => first,
                None => match cable.turn().await {
                    Ok(came) => came,
                    Err(why) => break Err(why),
                },
            };
            match &mut file {
                Some((pen, _)) => {
                    if let Err(why) = pen.add(&came).await {
                        break Err(why);
                    }
                }
                None if is_menu && data.len() < LARGEST => data.extend(came),
                None if is_menu => break Err("that goes on for ever".into()),
                None => tap.give(Batch::Bytes(came)).await,
            }
            if cable.over {
                break Ok(());
            }
        };
        if let Some((mut pen, to)) = file {
            let done = match done {
                Ok(()) => pen.finish().await,
                wrong => wrong,
            };
            if done.is_err() {
                pen.give_up().await;
                return done;
            }
            return ctx.settle(&to).await;
        }
        done?;
        if is_menu {
            let row = |i: Item| match i.to {
                Some(to) => format!("{}  {to}", i.name),
                None => i.name,
            };
            tap.rows(menu(&data).into_iter().map(row).collect()).await;
        }
        Ok(())
    }))
}

/// `command`: gopher, or gemini, which only differ in what an address without a protocol means.
pub async fn gopher(ctx: &Ctx, command: &str, flags: Flags, words_: Vec<Word>) -> Res<Input> {
    let first = words_.first().map(|w| typed_address(&w.text, command == "gemini").map_err(|why| format!("{}: {why}", w.text))).transpose()?;
    if words_.len() > 1 {
        return Err(format!("too many words. {}", crate::table::how_to(command)));
    }
    let to = flags.iter().rfind(|f| f.0 == 'o').map(|f| ctx.whole(&f.1));
    if to.is_some() || !flags.is_empty() || !ctx.screen || ctx.sure {
        let a = first.ok_or_else(|| format!("which address? {}", crate::table::how_to(command)))?;
        let is_file = to.is_some();
        let work = words(ctx, a, to).await?;
        return if is_file { crate::pack::at_once(work).await } else { Ok(work) };
    }
    let places = notes::load(ctx, FILE).await?.unwrap_or_else(|| PLACES.into());
    let board = Board::open(ctx, command)?;
    let mut app = App { ctx: ctx.clone(), pages: vec![start(&places, board.columns).await], board, ahead: Vec::new(), note: String::new(), wanted: String::new(), places };
    if let Some(a) = first
        && let Err(why) = app.open(item(a), None).await
    {
        app.draw();
        app.board.tell(&why).await;
    }
    app.run().await;
    app.board.leave();
    Ok(none())
}
