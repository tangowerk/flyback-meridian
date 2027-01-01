//! Where all of it comes together: who is heard, and who isn't because of somebody else.

use crate::{Event, Manner, RATE, Tick, Voice, event::Playing, tick::Ticking};
use alloc::boxed::Box;

/// How loud Flyback itself is, apart from the volume of everything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    Off,
    Quiet,
    #[default]
    Normal,
}

/// The same in words.
pub const LEVELS: [&str; 3] = ["off", "quiet", "normal"];

impl Level {
    pub const ALL: [Self; 3] = [Self::Off, Self::Quiet, Self::Normal];

    fn factor(self) -> f32 {
        [0.0, 0.4, 1.0][self as usize]
    }
}

/// The same event once more is only heard after so many samples without it: a hub with five disks is one sound.
const AGAIN: u32 = 2 * RATE;
/// After one that is over nothing less important follows for so long.
const PAUSE: u32 = RATE / 4;

/// What a trial of the terminal says.
const TRIAL: &[u8] = b"READY. FLYBACK 0 1 2 3";

pub struct Desk {
    pub level: Level,
    /// Of the terminal.
    pub manner: Manner,
    /// Of what somebody hears to try the terminal: samples so far.
    trial: Option<u32>,
    /// A game or music has the output: only what is urgent is heard.
    others: bool,
    /// Samples since the start: it wraps around after a day, and then an event may be heard once too often.
    now: u32,
    event: Option<Playing>,
    /// Until then the one before still counts.
    until: u32,
    /// When each one was heard, or told again soon after that.
    told: [Option<u32>; Event::ALL.len()],
    ticking: Ticking,
    voice: Option<Box<dyn Voice>>,
}

impl Default for Desk {
    fn default() -> Self {
        Self::new()
    }
}

impl Desk {
    pub const fn new() -> Self {
        Self { level: Level::Normal, manner: Manner::STANDARD, trial: None, others: false, now: 0, event: None, until: 0, told: [None; Event::ALL.len()], ticking: Ticking::new(), voice: None }
    }

    /// Whether a game or music sounds.
    pub fn set_others(&mut self, others: bool) {
        self.others = others;
    }

    /// Something has happened. False: nobody hears it.
    pub fn tell(&mut self, event: Event) -> bool {
        let told = &mut self.told[event as usize];
        let is_new = told.is_none_or(|t| self.now.wrapping_sub(t) >= AGAIN);
        if !is_new {
            // From the last one on: a row of them stays one sound, however long it is.
            *told = Some(self.now);
        }
        let is_free = match &self.event {
            Some(playing) => (event as u8) < playing.event as u8,
            None => self.until.wrapping_sub(self.now) as i32 <= 0 || event.is_urgent(),
        };
        let is_heard = is_new && is_free && self.level != Level::Off && (event.is_urgent() || !self.others);
        if is_heard {
            self.told[event as usize] = Some(self.now);
            self.event = Some(Playing::new(event));
        }
        is_heard
    }

    /// Somebody wants to hear what it is like, whatever else there is.
    pub fn try_out(&mut self, event: Event) {
        self.event = Some(Playing::new(event));
    }

    /// The terminal: silent next to everything else.
    pub fn tick(&mut self, tick: Tick) {
        if self.level != Level::Off && !self.others && self.event.is_none() && self.voice.is_none() {
            self.ticking.start(tick, self.manner);
        }
    }

    /// Somebody wants to hear what the terminal is like now: a few words of it.
    pub fn try_terminal(&mut self) {
        self.trial = Some(0);
    }

    /// Instead of the one before. It has its own say in how loud it is, `level` doesn't count for it.
    pub fn play(&mut self, voice: Box<dyn Voice>) {
        self.voice = Some(voice);
    }

    pub fn stop(&mut self) {
        self.voice = None;
    }

    /// Whether what came with `play` isn't over.
    pub fn is_playing(&self) -> bool {
        self.voice.is_some()
    }

    /// Whether `sample` would give nothing.
    pub fn is_silent(&self) -> bool {
        self.event.is_none() && self.voice.is_none() && self.trial.is_none() && self.ticking.is_silent()
    }

    /// The next one, to be added to all others.
    pub fn sample(&mut self) -> i16 {
        self.now = self.now.wrapping_add(1);
        if self.is_silent() {
            return 0;
        }
        // To try one out with everything off would say nothing.
        let level = if self.level == Level::Off { Level::Quiet } else { self.level }.factor();
        if let Some(at) = self.trial {
            // Thirty letters a second.
            if at.is_multiple_of(RATE / 30) {
                match TRIAL.get((at / (RATE / 30)) as usize) {
                    Some(c) => self.ticking.start(Tick::Letter(*c as char), self.manner),
                    None => self.trial = None,
                }
            }
            self.trial = self.trial.map(|at| at + 1);
        }
        let mut sum = self.ticking.next() * level;
        if let Some(playing) = &mut self.event {
            match playing.next() {
                Some(s) => sum += s * level,
                None => (self.event, self.until) = (None, self.now.wrapping_add(PAUSE)),
            }
        }
        if let Some(voice) = &mut self.voice {
            match voice.next() {
                Some(s) => sum += s,
                None => self.voice = None,
            }
        }
        // A cast that is out of range ends at the largest one.
        (sum * 32767.0) as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(desk: &mut Desk, seconds: f32) -> i16 {
        (0..(seconds * RATE as f32) as usize).map(|_| desk.sample().saturating_abs()).max().unwrap_or(0)
    }

    #[test]
    fn a_hub_with_five_disks_is_one_sound() {
        let mut d = Desk::new();
        assert!(d.tell(Event::DiskIn));
        for _ in 0..4 {
            assert!(run(&mut d, 0.9) >= 0 && !d.tell(Event::DiskIn));
        }
        assert!(run(&mut d, 1.9) == 0 && !d.tell(Event::DiskIn));
        run(&mut d, 2.1);
        assert!(d.tell(Event::DiskIn));
        // Another one waits for the end of this, and a little longer; what matters more doesn't.
        assert!(!d.tell(Event::ControllerIn) && d.tell(Event::Crash) && !d.tell(Event::Error));
        assert!(run(&mut d, 1.65) > 10_000);
        assert!(!d.tell(Event::Done));
        run(&mut d, 0.3);
        assert!(d.tell(Event::Done));
    }

    #[test]
    fn over_a_game_only_what_is_urgent_is_heard() {
        let mut d = Desk::new();
        d.set_others(true);
        assert!(!d.tell(Event::Done) && !d.tell(Event::DiskIn));
        d.tick(Tick::Letter('a'));
        assert!(d.is_silent() && run(&mut d, 0.1) == 0);
        assert!(d.tell(Event::Crash) && run(&mut d, 0.5) > 10_000);
    }

    #[test]
    fn off_is_silent_but_for_a_trial_and_quiet_is_less() {
        let peak = |level| {
            let mut d = Desk::new();
            d.level = level;
            d.tell(Event::Crash);
            run(&mut d, 1.0) as i32
        };
        assert_eq!(peak(Level::Off), 0);
        assert!(peak(Level::Quiet) > 1000 && peak(Level::Quiet) * 2 < peak(Level::Normal));
        let mut d = Desk::new();
        d.level = Level::Off;
        d.tick(Tick::Key);
        assert!(d.is_silent());
        d.try_out(Event::Done);
        assert!(run(&mut d, 0.5) > 100);
    }

    #[test]
    fn the_terminal_can_be_tried_whatever_else_there_is() {
        let mut d = Desk::new();
        d.set_others(true);
        d.tick(Tick::Letter('a'));
        assert!(d.is_silent());
        d.try_terminal();
        assert!(run(&mut d, 0.5) > 100 && !d.is_silent());
        run(&mut d, 1.0);
        assert!(d.is_silent());
    }

    struct Three(u8);

    impl Voice for Three {
        fn next(&mut self) -> Option<f32> {
            self.0 = self.0.checked_sub(1)?;
            Some(2.0)
        }
    }

    #[test]
    fn a_voice_of_somebody_else_ends_and_never_wraps_around() {
        let mut d = Desk::new();
        d.play(Box::new(Three(3)));
        assert!(d.is_playing());
        assert_eq!([(); 5].map(|_| d.sample()), [i16::MAX, i16::MAX, i16::MAX, 0, 0]);
        assert!(!d.is_playing() && d.is_silent());
    }
}
