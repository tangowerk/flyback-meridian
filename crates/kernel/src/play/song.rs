//! Music goes on behind the shell: the player and the radio are still computed while the shell has the screen, only nobody sees their pictures. What
//! they play is asked about once in a second.

use super::*;
use emu::ask::Look;
use flyback_home::Playing;

/// From one question to the next, in microseconds.
const ASKS_US: u64 = 1_000_000;
/// A title may be as long.
const MOST: usize = 256;

#[derive(Default)]
pub(super) struct Song {
    /// Of the last answer. `None`: there was none yet.
    now: Option<Playing>,
    asked: u64,
    /// Somebody wants it to play, or not.
    wants: Option<bool>,
    /// It was made silent from outside, without the app knowing that.
    hushed: bool,
    /// It was heard until now: what waits to be played is its own.
    pub heard: bool,
}

/// `1 12 290 Space Debris`: it plays, and where. All of it comes out of a guest.
fn read(text: &[u8]) -> Option<Playing> {
    let text = String::from_utf8_lossy(text);
    let mut words = text.trim_end().splitn(4, ' ');
    let paused = words.next()? == "0";
    let (at, all) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
    let title: String = words.next()?.chars().filter(|c| !c.is_control()).collect();
    (!title.is_empty()).then_some(Playing { title, paused, at, all })
}

impl Play {
    /// The shell is in front, and the program behind it is still heard.
    pub(super) fn plays_on(&self) -> bool {
        self.runs() && self.frozen && self.system.plays_on().is_some() && !self.song.hushed && !self.song.now.as_ref().is_some_and(|s| s.paused)
    }

    /// The program in front gets no pictures now.
    pub(super) fn rests(&self) -> bool {
        if self.frozen { !self.plays_on() } else { self.paused }
    }

    /// Nothing is heard of it behind the shell until somebody wants that again.
    pub fn hush(&mut self) {
        self.song.hushed = true;
    }

    /// What plays behind the shell, or stands still there.
    pub fn playing(&self) -> Option<Playing> {
        let song = self.song.now.as_ref().filter(|_| self.runs() && self.frozen)?;
        Some(Playing { paused: song.paused || self.song.hushed, ..song.clone() })
    }

    /// It stops where it is, or goes on.
    pub fn pause_song(&mut self) {
        if let Some(song) = self.playing() {
            self.song.wants = Some(song.paused);
        }
    }

    /// In every turn while it runs.
    pub(super) fn follow_song(&mut self) {
        let Some((now, switch, on)) = self.system.plays_on() else {
            // What played behind the shell before isn't here any more.
            if self.song.now.is_some() || self.song.heard || self.song.hushed {
                self.song = Song::default();
            }
            return;
        };
        if !self.frozen {
            // In front its own keys do all of it.
            self.song = Song { heard: true, ..Song::default() };
            return;
        }
        self.song.heard = self.plays_on();
        let id = self.id;
        if let Some(plays) = self.song.wants {
            let data: &[u8] = if plays == on { b"1" } else { b"0" };
            let done: Answer<()> = self.inside(User::Play, id, "switch", Look::Write { path: switch, from: 0, data });
            if done.is_pending() {
                return;
            }
            (self.song.wants, self.song.hushed, self.song.asked) = (None, false, 0);
            self.song.now.iter_mut().for_each(|s| s.paused = !plays);
        }
        if time::micros() < self.song.asked + ASKS_US {
            return;
        }
        let said: Answer<Vec<u8>> = self.inside(User::Play, id, "song", Look::Read { path: now, from: 0, len: MOST });
        if let Poll::Ready(said) = said {
            self.song.asked = time::micros();
            self.song.now = said.ok().and_then(|text| read(&text));
        }
    }
}
