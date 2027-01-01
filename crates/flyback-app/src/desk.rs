//! An app at work: understands what Flyback asks (`ask.rs`), lets the app do it and says what came of it (`answer.rs`).

use alloc::{boxed::Box, collections::VecDeque, format, string::{String, ToString}, vec::Vec};
use core::task::Poll;

use crate::answer::{Answer, DRIVES, Facts, LARGEST_PICTURE, OPTIONS, Report, put_slice};
use crate::ask::{self, Ask, CanGoBack, Look, Ran};
use crate::{App, Flyback, Crew, Entry, Error, Fault, Input, Kind, Sample, Start, Told, Video, Wish, state};

/// The frame of every app's state; whose it is says the folder that it lies in.
const STATE: &[u8; 4] = b"APP1";
/// Wishes that wait. More than that is an app that asks again and again without a look at the answers.
const MOST_WISHES: usize = 1024;

/// What an app has beside its memory.
pub trait Host {
    /// One of its two pictures.
    fn canvas(&self, side: usize, pixels: usize) -> &'static mut [u32];
    fn micros(&self) -> u64;
    /// Bytes of memory that are in use.
    fn used(&self) -> usize;
    /// How many there are, with those.
    fn all(&self) -> usize;
    /// Who helps with a picture.
    fn crew(&self) -> &dyn Crew;
}

pub struct Desk<A> {
    /// Not in here: a program would begin with all of it as zeros or worse.
    app: Option<Box<A>>,
    /// The sum of the file it was started with: its states go by that.
    whose: u64,
    sound: Vec<Sample>,
    /// Pictures computed for the last question.
    count: u32,
    /// The first one is with Flyback if `waits`.
    wishes: VecDeque<Wish>,
    waits: bool,
    /// For this answer.
    wish: Option<Wish>,
    left: bool,
    failed: Option<String>,
}

impl<A: App> Default for Desk<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A: App> Desk<A> {
    pub const fn new() -> Self {
        Self { app: None, whose: 0, sound: Vec::new(), count: 0, wishes: VecDeque::new(), waits: false, wish: None, left: false, failed: None }
    }

    /// `out` is empty, and has the answer then.
    pub fn answer(&mut self, asked: &[u8], host: &dyn Host, out: &mut Vec<u8>) {
        match &Ask::whole(asked).expect("a question that it doesn't know") {
            Ask::State => self.keep().put(out),
            Ask::Look(look) => match &mut self.app {
                Some(app) => {
                    true.put(out);
                    inside(&mut **app, look, out);
                }
                None => false.put(out),
            },
            // There are no drives, and nothing in them.
            Ask::Insert { .. } => self.app.is_some().then_some((false, [None::<usize>; DRIVES])).put(out),
            Ask::Changes { .. } => None::<Vec<u8>>.put(out),
            ask => self.report(ask, host, out),
        }
    }

    fn report(&mut self, ask: &Ask, host: &dyn Host, out: &mut Vec<u8>) {
        (self.count, self.wish) = (0, None);
        self.sound.clear();
        let done = self.do_it(ask, host);
        // What was asked for at the start, too, is only sent when somebody can answer it.
        if !matches!(ask, Ask::Load(_) | Ask::Restore(_) | Ask::Keep(..)) && !self.waits {
            self.wish = self.wishes.front().cloned();
            self.waits = self.wish.is_some();
        }
        let app = self.app.as_ref();
        let facts = app.map(|app| Facts {
            failed: self.failed.clone(),
            screen: app.mode().map(str::to_string),
            over: self.left,
            file: app.file().map(str::to_string),
            options: core::array::from_fn(|i| app.option(i)),
            ..Facts::default()
        });
        let report = Report {
            done, video: app.map(|app| video(&**app)), count: self.count, sound: core::mem::take(&mut self.sound), wish: self.wish.take(), content: self.wishes.is_empty(), facts: facts.unwrap_or_default(), used: host.used(),
        };
        report.put(out);
        self.sound = report.sound;
        match ask {
            // No marks: nobody goes back in an app, and it is never ahead.
            Ask::Run(_) => Ran { can: CanGoBack::Never, ..Ran::default() }.put(out),
            Ask::Keep(..) => {
                if let Some(state) = self.keep() {
                    put_slice(&state, out);
                }
            }
            _ => {}
        }
    }

    /// True: it goes on from a state.
    fn do_it(&mut self, ask: &Ask, host: &dyn Host) -> Result<bool, Error> {
        match ask {
            Ask::Load(start) => return self.load(start, host),
            Ask::Restore(state) => self.restore(state, host)?,
            Ask::Keep(side, _) => self.draw(*side, host),
            Ask::Serve(told) => self.tell(told.as_ref(), host),
            Ask::Picture { input, rate, side, told, .. } => {
                self.tell(told.as_ref(), host);
                self.run(input, *rate, host);
                self.draw(*side, host);
            }
            Ask::Run(run) => {
                self.tell(run.told.as_ref(), host);
                self.run(&run.input, run.rate, host);
                self.draw(run.side, host);
            }
            Ask::State | Ask::Look(_) | Ask::Insert { .. } | Ask::Changes { .. } => {}
        }
        Ok(false)
    }

    fn load(&mut self, start: &ask::Start, host: &dyn Host) -> Result<bool, Error> {
        *self = Self::new();
        self.whose = state::sum(start.data());
        let with = Start { name: start.name, data: start.data(), options: &start.options, words: start.words };
        let app = self.with(0, host, |_, flyback| A::start(&with, flyback)).map_err(Error::Game)?;
        self.app = Some(Box::new(app));
        let Some(state) = start.state else { return Ok(false) };
        // One that it can't read is none: then it begins anew, as after an update that knows nothing of before.
        if self.restore(state, host).is_err() {
            return Ok(false);
        }
        // They may have been changed since.
        if let Some(app) = &mut self.app {
            start.options.iter().enumerate().take(OPTIONS).for_each(|(i, value)| app.set_option(i, *value));
        }
        Ok(true)
    }

    fn restore(&mut self, state: &[u8], host: &dyn Host) -> Result<(), Error> {
        let kept = state::open(state, STATE, self.whose)?;
        // What it had asked for was for itself as it was. It may ask again right now.
        let before = (core::mem::take(&mut self.wishes), self.left, self.failed.take());
        self.left = false;
        if self.with(0, host, |app, flyback| app.is_none_or(|app| app.restore(kept, flyback).is_ok())) {
            self.waits = false;
            return Ok(());
        }
        (self.wishes, self.left, self.failed) = before;
        Err(Error::State)
    }

    fn keep(&mut self) -> Option<Vec<u8>> {
        let app = self.app.as_mut()?;
        let mut out = state::begin(STATE, self.whose);
        out.extend(app.keep());
        Some(state::finish(out))
    }

    fn with<T>(&mut self, rate: u32, host: &dyn Host, work: impl FnOnce(Option<&mut A>, &mut Flyback) -> T) -> T {
        let Self { app, sound, wishes, left, failed, .. } = self;
        work(app.as_deref_mut(), &mut Flyback { sound, rate, wishes, left, failed, host })
    }

    fn run(&mut self, input: &Input, rate: u32, host: &dyn Host) {
        self.with(rate, host, |app, flyback| if let Some(app) = app { app.run(input, flyback) });
        assert!(self.wishes.len() <= MOST_WISHES, "it asks for more and more");
        self.count = self.app.is_some() as u32;
    }

    fn tell(&mut self, told: Option<&Told>, host: &dyn Host) {
        if let Some(told @ Told::Words(_)) = told {
            // Whatever it waits for still comes.
            return self.with(0, host, |app, flyback| if let Some(app) = app { app.told(Wish::Words, told.clone(), flyback) });
        }
        if let Some(told @ Told::Given { .. }) = told
            && !(self.waits && matches!(self.wishes.front(), Some(Wish::Give { .. })))
        {
            // It has asked for that before it was written to the card.
            let wish = Wish::Give { file: String::new(), from: String::new() };
            return self.with(0, host, |app, flyback| if let Some(app) = app { app.told(wish, told.clone(), flyback) });
        }
        let Some(told) = told.filter(|_| core::mem::take(&mut self.waits)) else { return };
        let Some(wish) = self.wishes.pop_front() else { return };
        self.with(0, host, |app, flyback| if let Some(app) = app { app.told(wish, told.clone(), flyback) });
    }

    fn draw(&mut self, side: usize, host: &dyn Host) {
        let Some(app) = &mut self.app else { return };
        let Video { width, height, .. } = video(&**app);
        app.draw(host.canvas(side, width * height), host.crew());
    }
}

/// Said to the app itself, not only found out by Flyback.
fn video<A: App>(app: &A) -> Video {
    let v = app.size();
    let good = (1..=LARGEST_PICTURE.0).contains(&v.width) && (1..=LARGEST_PICTURE.1).contains(&v.height) && v.clock > 0 && v.ticks > 0;
    assert!(good, "a picture of {}x{}, {} / {} seconds: at most {}x{}", v.width, v.height, v.ticks, v.clock, LARGEST_PICTURE.0, LARGEST_PICTURE.1);
    v
}

/// Its values as files in one folder.
fn inside<A: App>(app: &mut A, look: &Look, out: &mut Vec<u8>) {
    fn put<T: Answer>(answer: Result<T, Fault>, out: &mut Vec<u8>) {
        Poll::Ready(answer).put(out);
    }
    let entry = |name: &str, len: usize| Entry { name: name.to_string(), kind: Kind::Value, size: len as u64, time: 0 };
    let values = app.values();
    let find = |path: &str| values.iter().find(|(name, _)| name.eq_ignore_ascii_case(path.trim_matches('/'))).ok_or(Fault::NotFound);
    match *look {
        Look::List(path) if path.trim_matches('/').is_empty() => put(Ok(values.iter().map(|(name, text)| entry(name, text.len())).collect::<Vec<_>>()), out),
        Look::List(path) => put(find(path).and(Err::<Vec<Entry>, _>(Fault::NotAFolder)), out),
        Look::Entry(path) if path.trim_matches('/').is_empty() => put(Ok(Entry { kind: Kind::Folder, ..entry("", 0) }), out),
        Look::Entry(path) => put(find(path).map(|(name, text)| entry(name, text.len())), out),
        Look::Read { path, from, len } => put(find(path).map(|(_, text)| {
            let rest = text.as_bytes().get(from.min(text.len() as u64) as usize..).unwrap_or_default();
            rest[..len.min(rest.len())].to_vec()
        }), out),
        Look::Write { path, data, .. } => {
            let text = core::str::from_utf8(data).unwrap_or("").trim();
            let done = find(path).map(|(name, _)| *name).and_then(|name| if app.set_value(name, text) { Ok(()) } else { Err(Fault::Other(format!("{name} can't be set to this"))) });
            put(done, out);
        }
        Look::Remove(_) | Look::Rename { .. } => put(Err::<(), _>(Fault::ReadOnly), out),
        Look::Room(_) => put(Err::<(u64, u64), _>(Fault::NotFound), out),
    }
}
