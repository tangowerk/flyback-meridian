//! The status line below the text: where one is, what plays, the few things one should know, and the time.

use crate::{Shell, Want, path, text};
use alloc::{format, string::String, vec::Vec};
use flyback_home::{Status, StatusSpot, Wish, World};

/// How often it is looked at what plays and what is open, in microseconds.
const LOOK: u64 = 250_000;

#[derive(Default)]
pub(crate) struct State {
    /// When that was; 0: it is to be done at once.
    looked: u64,
    /// `$?` of the last line that somebody typed.
    pub code: i32,
}

impl Shell {
    /// Something has changed that the line shows.
    pub(crate) fn look_at_status(&mut self) {
        self.status.looked = 0;
    }

    /// Once a turn, also while the start is told.
    pub(crate) fn tend_status(&mut self, world: &mut dyn World) {
        let now = self.port.borrow().now;
        if self.status.looked != 0 && now < self.status.looked + LOOK {
            return;
        }
        self.status.looked = now.max(1);
        let status = if world.setting("status").is_some_and(|s| s.value != 0) { self.status_now(world) } else { Status::default() };
        if self.answers.transcript.status != status {
            self.answers.transcript.status = status;
        }
    }

    fn status_now(&self, world: &dyn World) -> Status {
        let now = world.now();
        let playing = world.playing();
        let mut notes = Vec::new();
        // Whoever has stopped it knows that.
        if ![0, crate::STOPPED].contains(&self.status.code) {
            notes.push(format!("exit {}", self.status.code));
        }
        notes.extend(world.strain().map(String::from));
        // What plays is there already.
        let open = world.opened().iter().filter(|o| !(o.front && playing.is_some())).count() + self.port.borrow().rack.borrow().all.len();
        if open > 0 {
            notes.push(format!("{open} open"));
        }
        Status { folder: path::shown(&self.folder), playing, notes, clock: if now == 0 { String::new() } else { text::clock(world.zone().local(now)) } }
    }

    /// The left button went down there.
    pub fn status_down(&mut self, spot: StatusSpot) {
        match spot {
            StatusSpot::Pause => self.bar_wish(Wish::Pause),
            StatusSpot::Song => self.wants.push(Want::Go),
            StatusSpot::Ground => return,
        }
        self.look_at_status();
    }
}
