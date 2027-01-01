//! What can be set: the names that `set` takes, the values with their words, and where somebody without a keyboard finds it. The shell and the pages
//! both read this one list.

use crate::settings::{BAUD_MOST, BAUD_STANDARD, BAUDS, MODEM_SOUNDS, SOUND_OUTS, Settings, SoundOut};
use flyback_games::DRIVE_SOUNDS;
use flyback_gpu::{Control, Effect};
use flyback_home::{Layout, Section, Sheet};
use flyback_saver::{MINUTES, Saver};
use flyback_synth::{KINDS, Kind, LEVELS, Level, Manner};

/// Where the menu has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// As a row of this page.
    Page(Sheet),
    /// As a line of its own in this menu.
    Menu(Section),
}

pub struct Knob {
    /// As it is typed.
    pub name: &'static str,
    /// Of its row.
    pub title: &'static str,
    pub place: Place,
    /// The first value has the first word. Without one it is a number: all of them, or those after the last word.
    pub words: &'static [&'static str],
    /// Behind a number.
    pub unit: &'static str,
    /// Of a number: where the menu stops. Empty: at each one.
    pub steps: &'static [i32],
    pub min: i32,
    pub max: i32,
    /// Only for a display over HDMI.
    pub hdmi: bool,
    /// Only for an effect that has this control.
    pub control: Option<Control>,
    pub get: fn(&Settings) -> i32,
    pub set: fn(&mut Settings, i32),
}

const SWITCH: &[&str] = &["off", "on"];
/// As `Effect::ALL`, in small letters.
const EFFECTS: [&str; Effect::ALL.len()] = ["off", "tube", "monitor", "scanlines", "soft"];

/// As `Layout::ALL`.
const KEYBOARDS: [&str; Layout::ALL.len()] = {
    let mut names = [""; Layout::ALL.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = Layout::ALL[i].name();
        i += 1;
    }
    names
};

const fn words(name: &'static str, title: &'static str, place: Place, words: &'static [&'static str], min: i32, get: fn(&Settings) -> i32, set: fn(&mut Settings, i32)) -> Knob {
    Knob { name, title, place, words, unit: "", steps: &[], min, max: min + words.len() as i32 - 1, hdmi: false, control: None, get, set }
}

const fn control<const N: usize>(name: &'static str, title: &'static str) -> Knob {
    let set = |s: &mut Settings, v| {
        let mut look = s.look();
        look.controls[N] = v as u8;
        s.set_look(look);
    };
    Knob { name, title, place: Place::Page(Sheet::Effects), words: &[], unit: "", steps: &[], min: 0, max: 100, hdmi: true, control: Some(Control::ALL[N]), get: |s| s.look().controls[N].into(), set }
}

const VOLUMES: [i32; 11] = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
const PITCHES: [i32; 12] = [400, 600, 800, 1000, 1200, 1500, 1800, 2200, 2600, 3000, 4000, 5000];

/// Minutes.
const AFTER: [i32; 10] = [1, 2, 5, 10, 15, 20, 30, 45, 60, 120];

pub static KNOBS: [Knob; 25] = [
    Knob { name: "volume", title: "Volume", place: Place::Page(Sheet::Sound), words: &[], unit: " %", steps: &[], min: 0, max: 100, hdmi: false, control: None, get: |s| s.volume.into(), set: |s, v| s.volume = v as u8 },
    words("letters", "Letters", Place::Menu(Section::View), &["small", "large"], 1, |s| 1 + s.large as i32, |s, v| s.large = v == 2),
    words("keyboard", "Keyboard", Place::Page(Sheet::System), &KEYBOARDS, 1, |s| 1 + s.keyboard as i32, |s, v| (s.keyboard, s.is_new) = (Layout::of(v as u8 - 1), false)),
    Knob { hdmi: true, ..words("effect", "Effect", Place::Page(Sheet::Effects), &EFFECTS, 0, |s| s.effect as i32, |s, v| s.effect = Effect::ALL[v as usize]) },
    control::<0>("effect-curvature", "Curvature"),
    control::<1>("effect-lines", "Lines"),
    control::<2>("effect-glow", "Glow"),
    control::<3>("effect-mask", "Mask"),
    control::<4>("effect-sharpness", "Sharpness"),
    control::<5>("effect-light", "Light"),
    words("drive-sound", "Disk drives", Place::Page(Sheet::Sound), &DRIVE_SOUNDS, 0, |s| s.drive_sound as i32, |s, v| s.drive_sound = v as usize),
    words("system-sound", "System", Place::Page(Sheet::Sound), &LEVELS, 0, |s| s.system_sound as i32, |s, v| s.system_sound = Level::ALL[v as usize]),
    words("modem-sound", "Modem", Place::Page(Sheet::Sound), &MODEM_SOUNDS, 0, |s| s.modem_sound as i32, |s, v| s.modem_sound = v as usize),
    Knob { name: "baud", title: "Speed", place: Place::Page(Sheet::Terminal), words: &["off"], unit: " baud", steps: &BAUDS, min: 0, max: BAUD_MOST as i32, hdmi: false, control: None, get: |s| s.baud.unwrap_or(BAUD_STANDARD) as i32, set: |s, v| s.baud = Some(v as u32) },
    words("tick", "Letters", Place::Page(Sheet::Terminal), &KINDS, 0, |s| s.manner.kind as i32, |s, v| s.manner.kind = Kind::ALL[v as usize]),
    Knob { name: "tick-volume", title: "How loud", place: Place::Page(Sheet::Terminal), words: &[], unit: " %", steps: &VOLUMES, min: 0, max: 100, hdmi: false, control: None, get: |s| s.manner.volume.into(), set: |s, v| s.manner.volume = v as u8 },
    Knob { name: "tick-pitch", title: "How high", place: Place::Page(Sheet::Terminal), words: &[], unit: " Hz", steps: &PITCHES, min: Manner::PITCHES.0 as i32, max: Manner::PITCHES.1 as i32, hdmi: false, control: None, get: |s| s.manner.pitch.into(), set: |s, v| s.manner.pitch = v as u16 },
    words("saver", "Shows", Place::Page(Sheet::Saver), &flyback_saver::NAMES, 0, |s| s.saver as i32, |s, v| s.saver = Saver::ALL[v as usize]),
    Knob { name: "saver-after", title: "Comes after", place: Place::Page(Sheet::Saver), words: &[], unit: " min", steps: &AFTER, min: MINUTES.0 as i32, max: MINUTES.2 as i32, hdmi: false, control: None, get: |s| s.saver_after.into(), set: |s, v| s.saver_after = v as u16 },
    Knob { hdmi: true, ..words("sound-out", "Goes to", Place::Page(Sheet::Sound), &SOUND_OUTS, 0, |s| s.sound_out as i32, |s, v| s.sound_out = SoundOut::ALL[v as usize]) },
    words("bluetooth", "Bluetooth", Place::Page(Sheet::Bluetooth), SWITCH, 0, |s| s.bluetooth as i32, |s, v| s.bluetooth = v == 1),
    words("wifi", "Wi-Fi", Place::Page(Sheet::Network), SWITCH, 0, |s| s.wifi as i32, |s, v| s.wifi = v == 1),
    words("autoexec", "Run autoexec.sh", Place::Menu(Section::Flyback), SWITCH, 0, |s| s.autoexec as i32, |s, v| s.autoexec = v == 1),
    words("show-mode", "Tell a new mode", Place::Menu(Section::View), SWITCH, 0, |s| s.show_mode as i32, |s, v| s.show_mode = v == 1),
    words("status", "Status line", Place::Menu(Section::View), SWITCH, 0, |s| s.status as i32, |s, v| s.status = v == 1),
];

/// All names, in this order.
pub static NAMES: [&str; KNOBS.len()] = {
    let (mut names, mut i) = ([""; KNOBS.len()], 0);
    while i < names.len() {
        names[i] = KNOBS[i].name;
        i += 1;
    }
    names
};

/// For people.
pub enum Said {
    Word(&'static str),
    Number(i32, &'static str),
}

impl core::fmt::Display for Said {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Self::Word(word) => f.write_str(word),
            Self::Number(n, unit) => write!(f, "{n}{unit}"),
        }
    }
}

impl Knob {
    pub fn of(name: &str) -> Option<&'static Self> {
        KNOBS.iter().find(|k| k.name == name)
    }

    /// Whether it does anything now.
    pub fn is_there(&self, settings: &Settings) -> bool {
        self.control.is_none_or(|c| settings.effect.controls().contains(&c))
    }

    /// The value in words.
    pub fn said(&self, settings: &Settings) -> Said {
        let value = (self.get)(settings);
        match self.words.get((value - self.min) as usize) {
            Some(word) => Said::Word(word),
            None => Said::Number(value, self.unit),
        }
    }

    /// The next one or the one before, all around.
    pub fn turn(&self, settings: &mut Settings, more: bool) {
        let (count, now) = (self.max - self.min + 1, (self.get)(settings));
        if let [first, .., last] = *self.steps {
            let next = if more { self.steps.iter().find(|s| **s > now) } else { self.steps.iter().rev().find(|s| **s < now) };
            return (self.set)(settings, next.copied().unwrap_or(if more { first } else { last }));
        }
        let at = now - self.min;
        (self.set)(settings, self.min + (at + if more { 1 } else { count - 1 }) % count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_can_be_set_and_has_its_word() {
        for k in &KNOBS {
            let mut s = Settings::default();
            s.effect = Effect::Tube;
            assert!(k.is_there(&s) && k.control.is_none_or(|c| c.name() == k.title));
            assert!(k.steps.is_sorted() && k.steps.iter().all(|s| (k.min..=k.max).contains(s)), "{}", k.name);
            for value in (k.min..=k.max).step_by(if k.max > 1000 { 77 } else { 1 }).chain([k.max]) {
                (k.set)(&mut s, value);
                assert_eq!((k.get)(&s), value, "{}", k.name);
            }
            let turns = if k.steps.is_empty() { k.max - k.min + 1 } else { k.steps.len() as i32 };
            assert!(!k.steps.is_empty() || k.words.is_empty() || k.words.len() as i32 == turns, "{}", k.name);
            if k.name != "volume" {
                (k.set)(&mut s, *k.steps.last().unwrap_or(&k.max));
                let before = (k.get)(&s);
                (0..turns).for_each(|_| k.turn(&mut s, true));
                assert_eq!((k.get)(&s), before);
                k.turn(&mut s, true);
                k.turn(&mut s, false);
                assert_eq!((k.get)(&s), before);
            }
        }
        assert!(KNOBS.iter().filter_map(|k| k.control).eq(Control::ALL));
        for (word, effect) in EFFECTS.iter().zip(Effect::ALL) {
            assert!(word.eq_ignore_ascii_case(effect.name()));
        }
    }
}
