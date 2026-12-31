//! What can be set: the names that `set` takes, the values with their words, and where somebody without a keyboard finds it. The shell and the pages
//! both read this one list.

use crate::settings::{BAUD_STANDARD, BAUDS, MODEM_SOUNDS, SOUND_OUTS, Settings, SoundOut};
use luneo_beam_games::DRIVE_SOUNDS;
use luneo_beam_gpu::Effect;
use luneo_beam_home::{Section, Sheet};
use luneo_beam_synth::{LEVELS, Level};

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
    /// The first value has the first word. Empty: it is a number.
    pub words: &'static [&'static str],
    pub min: i32,
    pub max: i32,
    /// Only for a display over HDMI.
    pub hdmi: bool,
    pub get: fn(&Settings) -> i32,
    pub set: fn(&mut Settings, i32),
}

const SWITCH: &[&str] = &["off", "on"];
/// As `Effect::ALL`, in small letters.
const EFFECTS: [&str; Effect::ALL.len()] = ["off", "tube", "monitor", "scanlines", "soft"];

const fn words(name: &'static str, title: &'static str, place: Place, words: &'static [&'static str], min: i32, get: fn(&Settings) -> i32, set: fn(&mut Settings, i32)) -> Knob {
    Knob { name, title, place, words, min, max: min + words.len() as i32 - 1, hdmi: false, get, set }
}

pub static KNOBS: [Knob; 12] = [
    Knob { name: "volume", title: "Volume", place: Place::Page(Sheet::Sound), words: &[], min: 0, max: 100, hdmi: false, get: |s| s.volume.into(), set: |s, v| s.volume = v as u8 },
    words("letters", "Letters", Place::Menu(Section::View), &["small", "large"], 1, |s| 1 + s.large as i32, |s, v| s.large = v == 2),
    words("keyboard", "Keyboard", Place::Page(Sheet::System), &["German", "US"], 1, |s| 1 + s.us as i32, |s, v| (s.us, s.is_new) = (v == 2, false)),
    Knob { hdmi: true, ..words("effect", "Effect", Place::Page(Sheet::Effects), &EFFECTS, 0, |s| s.effect as i32, |s, v| s.effect = Effect::ALL[v as usize]) },
    words("drive-sound", "Disk drives", Place::Page(Sheet::Sound), &DRIVE_SOUNDS, 0, |s| s.drive_sound as i32, |s, v| s.drive_sound = v as usize),
    words("system-sound", "Beam itself", Place::Page(Sheet::Sound), &LEVELS, 0, |s| s.system_sound as i32, |s, v| s.system_sound = Level::ALL[v as usize]),
    words("modem-sound", "Modem", Place::Page(Sheet::Sound), &MODEM_SOUNDS, 0, |s| s.modem_sound as i32, |s, v| s.modem_sound = v as usize),
    words("baud", "Terminal", Place::Page(Sheet::Sound), &BAUDS, 0, |s| s.baud.unwrap_or(BAUD_STANDARD) as i32, |s, v| s.baud = Some(v as usize)),
    Knob { hdmi: true, ..words("sound-out", "Goes to", Place::Page(Sheet::Sound), &SOUND_OUTS, 0, |s| s.sound_out as i32, |s, v| s.sound_out = SoundOut::ALL[v as usize]) },
    words("bluetooth", "Bluetooth", Place::Page(Sheet::Bluetooth), SWITCH, 0, |s| s.bluetooth as i32, |s, v| s.bluetooth = v == 1),
    words("autoexec", "Run autoexec.sh", Place::Menu(Section::Beam), SWITCH, 0, |s| s.autoexec as i32, |s, v| s.autoexec = v == 1),
    words("show-mode", "Tell a new mode", Place::Menu(Section::View), SWITCH, 0, |s| s.show_mode as i32, |s, v| s.show_mode = v == 1),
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

impl Knob {
    pub fn of(name: &str) -> Option<&'static Self> {
        KNOBS.iter().find(|k| k.name == name)
    }

    /// The value in words.
    pub fn said(&self, settings: &Settings) -> &'static str {
        self.words.get(((self.get)(settings) - self.min) as usize).copied().unwrap_or("")
    }

    /// The next one or the one before, all around.
    pub fn turn(&self, settings: &mut Settings, more: bool) {
        let count = self.max - self.min + 1;
        let at = (self.get)(settings) - self.min;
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
            for value in k.min..=k.max {
                (k.set)(&mut s, value);
                assert_eq!((k.get)(&s), value, "{}", k.name);
            }
            assert!(k.words.is_empty() || k.words.len() as i32 == k.max - k.min + 1, "{}", k.name);
            if !k.words.is_empty() {
                let before = (k.get)(&s);
                k.words.iter().for_each(|_| k.turn(&mut s, true));
                assert_eq!((k.get)(&s), before);
                k.turn(&mut s, true);
                k.turn(&mut s, false);
                assert_eq!((k.get)(&s), before);
            }
        }
        for (word, effect) in EFFECTS.iter().zip(Effect::ALL) {
            assert!(word.eq_ignore_ascii_case(effect.name()));
        }
    }
}
