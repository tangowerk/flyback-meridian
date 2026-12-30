//! Machines that make a picture of two fields, over SCART: as long as they do that the signal has two as well. Everything that can be tested on a PC is
//! in `luneo_beam_emu::lace`: when the signal changes, and how each of its fields finds its own lines, whichever comes next.

use super::{Drawing, Play};
#[cfg(feature = "test-keys")]
use crate::display::Vsync;
use crate::{display::Display, picture::Picture, println};
#[cfg(feature = "test-keys")]
use alloc::{format, string::String};
use luneo_beam_emu::{Field, INTERLACE, Video, ask::Ran, lace::Lace};
use luneo_beam_gpu::{Effect, Look};
use luneo_beam_menu::laced;
use luneo_beam_proto::Mode;

/// Of a game, also while another one is in front.
#[derive(Clone, Copy, Default)]
pub struct Fields {
    lace: Lace,
    /// Which one the last picture is.
    last: Option<Field>,
    /// The last picture has the lines of both.
    is_whole: bool,
}

impl Fields {
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    /// How long a picture lasts, in ns. Of two fields one is longer, which is nobody's business.
    pub fn period(&mut self, video: Video) -> u64 {
        self.lace.two(video.ticks, self.last) as u64 * 500_000_000 / video.clock as u64
    }
}

impl Play {
    /// So many pictures were made at once.
    pub(super) fn note_field(&mut self, count: u32, ran: Option<&Ran>, video: Option<Video>) {
        let (wanted, goes_on) = (self.wants_fields(), count == 1 && !self.rush.is_on());
        let f = &mut self.memory.fields;
        f.last = ran.and_then(|ran| ran.field);
        f.is_whole = f.last.is_some() && video.is_some_and(|v| v.height > Mode::SCART_576I50.height() / 2);
        match (wanted, goes_on) {
            (false, _) => f.lace.off(),
            (_, false) => f.lace.jumps(),
            _ => f.lace.picture(f.last),
        }
    }

    /// Its option says so.
    fn wants_fields(&self) -> bool {
        self.options().any(|(option, now)| option.name == INTERLACE.name && now == INTERLACE.standard)
    }

    /// Whether the next picture should have the lines of both fields: each field of the signal takes its own of them, and where there are no fields,
    /// nor an effect that makes lines of its own, nothing trembles. If machine and signal don't go at the same pace two halves of a picture would be
    /// seen for different times.
    pub(super) fn weaves(&self, look: Look, mode: Mode) -> bool {
        let fits = if mode.is_scart() { mode.timing().interlaced } else { look.effect == Effect::Off };
        fits && self.pace.locked && self.wants_fields()
    }

    /// The mode made for it, as it is now.
    pub(super) fn own_mode(&self) -> Option<Mode> {
        self.mode.map(|mode| if self.memory.fields.lace.is_on() { laced(mode).unwrap_or(mode) } else { mode })
    }

    /// Between two pictures: changes the signal if the machine makes other ones now. A mode that somebody has chosen stays.
    pub(super) fn follow_fields(&mut self, display: &mut Display, picture: &mut Picture) {
        let (Some(whole), Some(now)) = (self.mode, self.own_mode()) else { return };
        let shown = display.mode();
        if now == shown || shown != whole && Some(shown) != laced(whole) || display.is_changing() || self.before.is_none() || matches!(self.drawing, Drawing::Chip(..)) {
            return;
        }
        println!("{} makes {} now", self.title, if now == whole { "whole pictures" } else { "two fields of a picture" });
        self.drawing = Drawing::None;
        picture.hold(now, display);
        (self.pace.vsyncs, self.pace.due, self.pace.display, self.fresh) = (display.count(), true, 0, true);
    }
}

/// What was seen of the pictures of `emu-check`'s program for this, which has a mark in each line: which field it belongs to, and the number of its picture.
#[cfg(feature = "test-keys")]
#[derive(Default)]
pub struct Seen {
    fields: u32,
    /// Lines of the other field.
    wrong: u32,
    /// The same as in the other field, as while it goes back: each line twice.
    twice: u32,
    /// Older than the field before, or as old; and pictures that nobody has seen.
    again: u32,
    left_out: u32,
    no_mark: u32,
    last: Option<u32>,
}

#[cfg(feature = "test-keys")]
impl Seen {
    /// Right after every vsync.
    pub fn look(&mut self, vsync: &Vsync, display: &mut Display) {
        /// The mark in the program's own 285 lines, see `LACED_MARK`.
        const PLACE: (usize, usize) = (72, 45);
        let mode = display.mode();
        if !mode.timing().interlaced || mode.width() != 720 || mode.height() < 570 || display.is_changing() {
            self.last = None;
            return;
        }
        // QEMU has no fields: there they take turns.
        let lower = if display.has_hardware() { vsync.lower_field } else { vsync.seq & 1 == 1 };
        let upper_line = (mode.height() - 570) / 2 / 2 * 2 + 2 * PLACE.1;
        let mut mark = |line: usize| {
            // The dither has added up to 3.
            let [_, r, g, b] = display.fb.line(vsync.page, line)[PLACE.0].to_be_bytes().map(|c| (c as u32 + 8) / 17);
            match (r, g) {
                (15, 0) => Some((false, b.min(15))),
                (0, 15) => Some((true, b.min(15))),
                _ => None,
            }
        };
        let (own, other) = (mark(upper_line + lower as usize), mark(upper_line + 1 - lower as usize));
        self.fields += 1;
        let (Some((is_lower, n)), Some(other)) = (own, other) else {
            (self.no_mark, self.last) = (self.no_mark + 1, None);
            return;
        };
        if own == Some(other) {
            self.twice += 1;
        } else if is_lower != lower {
            self.wrong += 1;
        }
        match self.last.replace(n).map(|last| (n + 16 - last) % 16) {
            None | Some(1) => {}
            Some(2..8) => self.left_out += 1,
            _ => self.again += 1,
        }
    }

    /// Since the last time.
    pub fn take(&mut self) -> String {
        let Self { fields, wrong, twice, again, left_out, no_mark, .. } = core::mem::replace(self, Self { last: self.last, ..Self::default() });
        format!("{fields} fields: {wrong} wrong, {twice} twice, {again} again, {left_out} left out, {no_mark} without a mark")
    }
}
