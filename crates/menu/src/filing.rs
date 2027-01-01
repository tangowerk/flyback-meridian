//! Brings what somebody has set into `/home/autoexec.sh` (part.rs says how it gets there): reads the file, writes the new one beside it, reads that
//! again, and puts it in the place of the old one if nobody has changed that meanwhile. One question at a time, so no turn waits; whenever the power
//! goes the file is the old one or the new one.

use crate::{
    part::{self, LARGEST, Left},
    settings::Settings,
};
use alloc::{format, string::String, vec, vec::Vec};
use core::task::Poll::{self, Pending, Ready};
use flyback_home::{Answer, Fault, Kind, Where, World, places::AUTOEXEC};

/// No command of the shell writes under this name: theirs have no number, or begin with 2. They know it as one that is being written, and what is left
/// of it when the power goes is written over.
const BESIDE: &str = "/home/autoexec.sh.new0~";
const HOME: &str = "/home";
/// Hardly any such file is longer: then it is compared and replaced without anybody in between.
const PIECE: usize = 16 << 10;
/// Letters of a line of the user's.
const SHOWN: usize = 48;
/// Somebody else may write the file again and again.
const TRIES: u8 = 5;

/// Settings on their way.
struct News {
    settings: Settings,
    keys: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Look,
    Read,
    /// A new card has no home yet.
    Home,
    Write,
    Settle,
    Compare,
    /// Whether the old one is still as it was read.
    Again,
    AgainRead,
    Replace,
    Remove,
}

/// What came of it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// It was written.
    pub written: bool,
    /// For whoever has set something.
    pub words: Option<String>,
    /// For the log: why it wasn't written.
    pub fault: Option<String>,
}

pub struct Filing {
    now: Option<News>,
    /// What was set while `now` is written comes after it.
    next: Option<News>,
    step: Step,
    tries: u8,
    /// Of the old file, if there is one.
    size: usize,
    old: Option<Vec<u8>>,
    new: Vec<u8>,
    /// What is read.
    got: Vec<u8>,
    done: Said,
    /// Settings that didn't get there. They come with the next ones.
    owed: Vec<String>,
    /// Said already, and it is still so.
    told: Option<String>,
}

impl Default for Filing {
    fn default() -> Self {
        Self { now: None, next: None, step: Step::Look, tries: 0, size: 0, old: None, new: Vec::new(), got: Vec::new(), done: Said::default(), owed: Vec::new(), told: None }
    }
}

fn join(keys: &mut Vec<String>, more: Vec<String>) {
    for key in more {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
}

/// Reads on: true when there are `size` bytes, or the file ends before.
fn read(world: &mut dyn World, path: &str, size: usize, got: &mut Vec<u8>) -> Answer<bool> {
    let mut piece = vec![0; PIECE.min(size - got.len())];
    if piece.is_empty() {
        return Ready(Ok(true));
    }
    world.read(path, got.len() as u64, &mut piece).map_ok(|n| {
        got.extend_from_slice(&piece[..n.min(piece.len())]);
        n == 0 || got.len() == size
    })
}

/// Why it can't be written, where the reason isn't the file.
fn is_away(home: Where) -> Option<Poll<String>> {
    match home {
        Where::Card | Where::Disk(_) => None,
        Where::Looks(_) => Some(Pending),
        Where::Missed(name, _) | Where::Gone(name) => Some(Ready(format!("{name} isn't there, and autoexec.sh is on it: it may set this back when it is there again"))),
    }
}

impl Filing {
    /// These were changed, and the settings are like this now.
    pub fn want(&mut self, settings: Settings, mut keys: Vec<String>) {
        if keys.is_empty() {
            return;
        }
        join(&mut keys, core::mem::take(&mut self.owed));
        if let Some(next) = self.next.take() {
            join(&mut keys, next.keys);
        }
        self.next = Some(News { settings, keys });
    }

    /// Lines that an older Flyback has written into the menu's part are written as they are typed now, see `part::is_old`.
    pub fn renew(&mut self, settings: Settings) {
        self.next.get_or_insert(News { settings, keys: Vec::new() });
    }

    /// Nothing is on its way.
    pub fn is_done(&self) -> bool {
        self.now.is_none() && self.next.is_none()
    }

    /// Call in every turn of the main loop, until there is an answer. `waits`: somebody has the file open in an editor, and would write it over when they
    /// save. `leaves`: the device goes off soon, and nothing is waited for.
    pub fn poll(&mut self, world: &mut dyn World, waits: bool, leaves: bool) -> Option<Said> {
        if self.now.is_none() {
            self.now = Some(self.next.take()?);
            self.tries = 0;
        }
        match self.go(world, waits && !leaves, leaves) {
            Pending => None,
            Ready(Ok(())) => {
                self.now = None;
                let done = core::mem::take(&mut self.done);
                self.begin();
                if done.fault.is_none() && done.words.is_none() {
                    self.told = None;
                }
                Some(done)
            }
            Ready(Err(why)) => self.fail(why),
        }
    }

    fn begin(&mut self) {
        (self.step, self.size, self.old, self.done) = (Step::Look, 0, None, Said::default());
        (self.new, self.got) = (Vec::new(), Vec::new());
    }

    /// Nothing is lost by it: the card has the settings, too. Everybody hears of it once.
    fn fail(&mut self, why: String) -> Option<Said> {
        join(&mut self.owed, self.now.as_mut().map_or(Vec::new(), |n| core::mem::take(&mut n.keys)));
        // While the file is switched off nothing of it counts.
        let counts = self.now.as_ref().is_some_and(|n| n.settings.autoexec);
        let words = (counts && self.told.as_ref() != Some(&why)).then(|| why.clone());
        self.told = Some(why.clone());
        self.done = Said { written: false, words, fault: Some(why) };
        if matches!(self.step, Step::Look | Step::Read) {
            self.now = None;
            let done = core::mem::take(&mut self.done);
            self.begin();
            return Some(done);
        }
        self.step = Step::Remove;
        None
    }

    /// One question, or several with an answer.
    fn go(&mut self, world: &mut dyn World, waits: bool, leaves: bool) -> Poll<Result<(), String>> {
        let plain = |why: Fault| match why {
            Fault::ReadOnly => String::from("autoexec.sh is write protected: it may set this back with the next start"),
            why => format!("autoexec.sh can't be written: {why}. It may set this back with the next start"),
        };
        loop {
            match self.step {
                Step::Look => {
                    if waits {
                        return Pending;
                    }
                    match is_away(world.home()) {
                        Some(Pending) if !leaves => return Pending,
                        Some(Pending) => return Ready(Err("its disk wasn't found in time".into())),
                        Some(Ready(why)) => return Ready(Err(why)),
                        None => {}
                    }
                    match world.entry(AUTOEXEC) {
                        Pending => return Pending,
                        Ready(Ok(entry)) if entry.kind == Kind::Folder => return Ready(Err(plain(Fault::IsAFolder))),
                        Ready(Ok(entry)) if entry.size > LARGEST as u64 => return Ready(Err(left(Left::TooLarge))),
                        Ready(Ok(entry)) => (self.size, self.step) = (entry.size as usize, Step::Read),
                        Ready(Err(Fault::NotFound)) => {
                            if let Some(done) = self.make() {
                                return Ready(done);
                            }
                        }
                        // Nothing stays then, and nobody expects it.
                        Ready(Err(Fault::NoCard)) => {
                            self.done = Said { fault: Some("no card".into()), ..Said::default() };
                            return Ready(Ok(()));
                        }
                        Ready(Err(why)) => return Ready(Err(plain(why))),
                    }
                }
                Step::Read => match read(world, AUTOEXEC, self.size, &mut self.got) {
                    Pending => return Pending,
                    Ready(Ok(false)) => {}
                    Ready(Ok(true)) => {
                        self.old = Some(core::mem::take(&mut self.got));
                        if let Some(done) = self.make() {
                            return Ready(done);
                        }
                    }
                    Ready(Err(why)) => return Ready(Err(plain(why))),
                },
                // If none can be made the writing tells.
                Step::Home => match world.make_folder(HOME) {
                    Pending => return Pending,
                    Ready(_) => self.step = Step::Write,
                },
                Step::Write => match world.write(BESIDE, 0, &self.new) {
                    Pending => return Pending,
                    Ready(Ok(())) => self.step = Step::Settle,
                    Ready(Err(why)) => return Ready(Err(plain(why))),
                },
                Step::Settle => match world.settle(BESIDE) {
                    Pending => return Pending,
                    Ready(Ok(())) => self.step = Step::Compare,
                    Ready(Err(why)) => return Ready(Err(plain(why))),
                },
                Step::Compare => match read(world, BESIDE, self.new.len(), &mut self.got) {
                    Pending => return Pending,
                    Ready(Ok(false)) => {}
                    Ready(Ok(true)) if core::mem::take(&mut self.got) == self.new => self.step = Step::Again,
                    Ready(Ok(true)) => return Ready(Err("autoexec.sh can't be written: what was read again is something else".into())),
                    Ready(Err(why)) => return Ready(Err(plain(why))),
                },
                // What is beside the file is written anew when the editor is closed.
                Step::Again if waits => self.begin(),
                Step::Again => match world.entry(AUTOEXEC) {
                    Pending => return Pending,
                    Ready(Ok(entry)) if self.old.as_ref().is_some_and(|o| o.len() as u64 == entry.size) => self.step = Step::AgainRead,
                    Ready(Err(Fault::NotFound)) if self.old.is_none() => self.step = Step::Replace,
                    Ready(Ok(_) | Err(Fault::NotFound)) => match self.anew() {
                        Ok(()) => {}
                        Err(why) => return Ready(Err(why)),
                    },
                    Ready(Err(why)) => return Ready(Err(plain(why))),
                },
                Step::AgainRead => match read(world, AUTOEXEC, self.size, &mut self.got) {
                    Pending => return Pending,
                    Ready(Ok(false)) => {}
                    Ready(Ok(true)) if self.old.as_ref() == Some(&self.got) => self.step = Step::Replace,
                    Ready(Ok(true)) => match self.anew() {
                        Ok(()) => {}
                        Err(why) => return Ready(Err(why)),
                    },
                    Ready(Err(why)) => return Ready(Err(plain(why))),
                },
                Step::Replace => match world.replace(BESIDE, AUTOEXEC) {
                    Pending => return Pending,
                    Ready(Ok(())) => {
                        self.done.written = true;
                        return Ready(Ok(()));
                    }
                    Ready(Err(why)) => return Ready(Err(plain(why))),
                },
                Step::Remove => {
                    // The reason is told whether there is something to remove or not.
                    let Ready(_) = world.remove(BESIDE) else { return Pending };
                    return Ready(Ok(()));
                }
            }
        }
    }

    /// Somebody has written the file meanwhile: theirs counts.
    fn anew(&mut self) -> Result<(), String> {
        self.tries += 1;
        if self.tries > TRIES {
            return Err("autoexec.sh is being written by somebody else all the time".into());
        }
        self.begin();
        Ok(())
    }

    /// The new file. `Some`: there is nothing to write.
    fn make(&mut self) -> Option<Result<(), String>> {
        let News { settings, keys } = self.now.as_ref()?;
        let update = match part::update(self.old.as_deref(), settings, keys) {
            Ok(update) => update,
            Err(why) => return Some(Err(left(why))),
        };
        self.done.words = match &update.against[..] {
            _ if !settings.autoexec => None,
            [] => update.is_new.then(|| "What you set in the menu also stands in /home/autoexec.sh from now on".into()),
            [one, ..] => {
                // The end says what it is about, and a message has an end of its own.
                let cut: String = one.text.chars().take(SHOWN).collect();
                let dots = if cut.len() < one.text.len() { " ..." } else { "" };
                Some(format!("Your own line {} in autoexec.sh, {cut}{dots}, sets this back with each start", one.line))
            }
        };
        let Some(text) = update.text else { return Some(Ok(())) };
        if text.len() > LARGEST {
            return Some(Err(left(Left::TooLarge)));
        }
        (self.new, self.step) = (text, if self.old.is_none() { Step::Home } else { Step::Write });
        None
    }
}

fn left(why: Left) -> String {
    format!("autoexec.sh is left as it is: {}. It may set this back with the next start", why.why())
}
