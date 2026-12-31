//! Beam's own files on the card, for the `Shelf`: they move to `/system` with the first start (`luneo_beam_files::Moving`), and until that is done
//! whoever needs them waits.

use super::{Shelf, User};
use crate::{println, sd, seat, time};
use core::task::{Poll, ready};
use luneo_beam_files::{Ask, Moving};
use luneo_beam_home::{Answer, Fault, places};
use luneo_beam_menu::Settings;

/// Without a card it is tried again after this long.
const AGAIN_US: u64 = 1_000_000;
/// The first version that removes the copies for older kernels: every kernel that could still be the other one on the card knows `/system` then.
const DROPS: bool = match (env!("CARGO_PKG_VERSION_MAJOR").as_bytes(), env!("CARGO_PKG_VERSION_MINOR").as_bytes()) {
    (b"0", b"0" | b"1") => false,
    _ => true,
};

#[derive(Default)]
pub(super) struct System {
    moving: Option<Moving>,
    /// Of which card that is.
    card: u32,
    /// There is none, and when to look again.
    missing: Option<u64>,
}

/// How far the settings are on their way to the card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Written {
    #[default]
    Nothing,
    Here,
    /// An older kernel looks for them elsewhere: they go there, too.
    There,
    All,
}

impl Shelf {
    pub(super) fn poll_system(&mut self) {
        if core::mem::replace(&mut self.system.card, sd::cards()) != sd::cards() {
            (self.system.moving, self.system.missing) = (None, None);
        }
        if self.system.missing.is_some_and(|at| time::micros() < at) {
            return;
        }
        self.system.missing = None;
        let mut moving = self.system.moving.take().unwrap_or_else(|| Moving::new(seat::is_usb()));
        if self.apps.stays {
            moving.counts();
            if DROPS && !super::settings_are_old() {
                moving.drops();
            }
        }
        let there = moving.poll(|ask| {
            let done = self.tree(User::System, |t| ask.put(t));
            if done.is_ready() && !matches!(ask, Ask::Read(..)) {
                self.changed(places::SYSTEM);
            }
            done
        });
        moving.take_log().iter().for_each(|line| println!("system: {line}"));
        if !there {
            self.system.missing = Some(time::micros() + AGAIN_US);
        }
        self.system.moving = Some(moving);
    }

    /// Whether Beam's own files can be used.
    pub fn system(&self) -> Answer<()> {
        match &self.system.moving {
            Some(moving) if moving.is_ready() => Poll::Ready(Ok(())),
            _ if self.system.missing.is_some() => Poll::Ready(Err(Fault::NoCard)),
            _ => Poll::Pending,
        }
    }

    /// Notes that the file of the start begins, or that it is over.
    pub fn note_begun(&mut self, begins: bool) -> Answer<()> {
        ready!(self.system())?;
        match begins {
            true => self.keep(places::BEGUN, b"autoexec.sh has begun\n"),
            false => self.tree(User::Start, |t| t.remove_own(places::BEGUN)),
        }
    }

    /// Whether all is where it belongs: before a restart.
    pub fn system_rests(&self) -> bool {
        self.system.missing.is_some() || self.system.moving.as_ref().is_some_and(Moving::is_idle)
    }

    /// Call when one of the files was changed.
    pub(super) fn system_changed(&self) {
        if let Some(moving) = &self.system.moving {
            moving.changed();
        }
    }

    /// The settings of the system. The same has to be asked again until there is an answer, with `written` as it was left.
    pub fn save_settings(&mut self, settings: &Settings, written: &mut Written) -> Answer<()> {
        ready!(self.system())?;
        let (file, data) = (settings.file(), settings.write());
        if *written == Written::Nothing {
            ready!(self.keep(places::SETTINGS[file], &data))?;
            *written = Written::Here;
        }
        // Not asked again while the file is written: that would end the writing.
        if *written == Written::Here {
            *written = if ready!(self.has_old_settings())? { Written::There } else { Written::All };
        }
        if *written == Written::There {
            ready!(self.keep(places::OLD_SETTINGS[file], &data))?;
            *written = Written::All;
        }
        super::settings_are_here();
        // A disk that Beam was started from has them only in its memory until then.
        match seat::is_stored() {
            Ok(true) => Poll::Ready(Ok(())),
            Ok(false) => Poll::Pending,
            Err(_) => Poll::Ready(Err(Fault::NoCard)),
        }
    }

    /// Whether the settings are to be in the old place, too.
    fn has_old_settings(&mut self) -> Answer<bool> {
        if !self.system.moving.as_ref().is_some_and(Moving::is_moved) {
            return Poll::Ready(Ok(true));
        }
        for path in places::OLD_SETTINGS {
            match ready!(self.tree(User::Settings, |t| t.find(path))) {
                Err(Fault::NotFound) => {}
                found => return Poll::Ready(found.map(|_| true)),
            }
        }
        Poll::Ready(Ok(false))
    }

    pub(super) fn keep(&mut self, path: &str, data: &[u8]) -> Answer<()> {
        let done = ready!(self.tree(User::Settings, |t| t.keep(path, data)));
        // A new file: how much is free is to be noted.
        if self.tree.as_ref().is_some_and(|t| t.is_untidy()) {
            self.changed.get_or_insert(time::micros());
        }
        Poll::Ready(done)
    }
}
