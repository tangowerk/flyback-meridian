//! What a start from the card clears up: `/tmp` is empty, the user's folders are there, and scripts from `/programs` are in `/home/bin`. Each step
//! is one change of the file system, and the next start goes on where the power went.

use super::{Shelf, User};
use crate::println;
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_home::{Answer, Fault, Kind, places::{BIN, OLD_BIN, OLD_TMP, TMP, USERS}};

/// Files and folders that are to be removed or moved, from one folder. More than that is left for the next start.
const MOST: usize = 4000;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Step {
    /// Removes what was put away.
    #[default]
    Clear,
    /// Whether there is anything in `/tmp`.
    Full,
    /// All of it is put away at once, so that whoever wants the folder has it empty.
    Away(usize),
    /// The user's folders, from this one on.
    Make(usize),
    /// What is in `/programs`.
    Look,
    Move,
    Over,
}

#[derive(Default)]
pub(super) struct Tidy {
    step: Step,
    /// To be removed, the last one first, and whether it is a folder that was looked into.
    rest: Vec<(String, Option<bool>)>,
    begun: bool,
    /// Names in `/programs`, and whether one has to stay there.
    names: Vec<String>,
    stays: bool,
}

impl Shelf {
    pub(super) fn poll_tidy(&mut self) {
        if self.tidy.step == Step::Over || !self.apps.stays || !matches!(self.system(), Poll::Ready(Ok(()))) || !self.saves.is_empty() {
            return;
        }
        let mut tidy = core::mem::take(&mut self.tidy);
        if let Poll::Ready(Err(why)) = tidy.poll(self) {
            println!("tidy: {why}");
            // The rest at the next start.
            tidy = Tidy { step: Step::Over, ..Tidy::default() };
        }
        self.tidy = tidy;
    }

    /// Within one volume.
    fn move_to(&mut self, from: &str, to: &str) -> Answer<()> {
        let target = ready!(self.resolve(to))?;
        let target = super::nas::outside(&target).map_or_else(|| target.to_string(), |(_, rest)| format!("/{rest}"));
        self.at(User::Broom, from, |t, p| t.rename(p, &target))
    }
}

impl Tidy {
    /// One question at most, or the next turn would ask the first one again and not the one that is under way.
    fn poll(&mut self, shelf: &mut Shelf) -> Answer<()> {
        match self.step {
            Step::Clear => {
                if !core::mem::replace(&mut self.begun, true) {
                    self.rest = Vec::from([(OLD_TMP.into(), Some(false))]);
                }
                let Some((path, folder)) = self.rest.last().cloned() else {
                    self.step = Step::Full;
                    return Poll::Ready(Ok(()));
                };
                if folder == Some(false) {
                    match ready!(shelf.list(User::Broom, &path)) {
                        Err(Fault::NotFound) => _ = self.rest.pop(),
                        found => {
                            self.rest.last_mut().into_iter().for_each(|r| r.1 = Some(true));
                            let found = found?;
                            if self.rest.len() + found.len() > MOST {
                                return Poll::Ready(Err(Fault::Other(format!("{path} has too much in it"))));
                            }
                            self.rest.extend(found.into_iter().map(|f| (format!("{path}/{}", f.entry.name), (f.entry.kind == Kind::Folder).then_some(false))));
                        }
                    }
                    return Poll::Ready(Ok(()));
                }
                ready!(shelf.at(User::Broom, &path, |t, p| t.remove(p)))?;
                self.rest.pop();
            }
            Step::Full => {
                self.step = match ready!(shelf.list(User::Broom, TMP)) {
                    Ok(all) if !all.is_empty() => Step::Away(all.len()),
                    _ => Step::Make(0),
                };
            }
            Step::Away(n) => {
                ready!(shelf.move_to(TMP, OLD_TMP))?;
                println!("tidy: {n} things in {TMP} go");
                shelf.changed(TMP);
                // And now that is removed.
                (self.step, self.begun) = (Step::Clear, false);
            }
            Step::Make(n) => {
                match ready!(shelf.at(User::Broom, USERS[n], |t, p| t.make_folder(p))) {
                    Ok(()) => shelf.changed(USERS[n]),
                    Err(Fault::Exists) => {}
                    Err(why) => return Poll::Ready(Err(why)),
                }
                self.step = if n + 1 < USERS.len() { Step::Make(n + 1) } else { Step::Look };
            }
            Step::Look => match ready!(shelf.list(User::Broom, OLD_BIN)) {
                Err(_) => self.step = Step::Over,
                Ok(all) => {
                    self.names = all.into_iter().map(|f| f.entry.name).collect();
                    self.step = Step::Move;
                }
            },
            Step::Move => match self.names.last() {
                Some(name) => {
                    match ready!(shelf.move_to(&format!("{OLD_BIN}/{name}"), &format!("{BIN}/{name}"))) {
                        Ok(()) => println!("tidy: {OLD_BIN}/{name} is in {BIN} now"),
                        // Two with the same name: it is found where it is, too, after the other one.
                        Err(Fault::Exists) => self.stays = true,
                        Err(why) => return Poll::Ready(Err(why)),
                    }
                    self.names.pop();
                }
                None => {
                    if !self.stays {
                        ready!(shelf.at(User::Broom, OLD_BIN, |t, p| t.remove(p)))?;
                    }
                    shelf.changed(BIN);
                    shelf.changed(OLD_BIN);
                    self.step = Step::Over;
                }
            },
            Step::Over => {}
        }
        Poll::Ready(Ok(()))
    }
}
