//! What somebody has set, as lines that the shell runs: `set -p`, for autoexec.sh or another card.

use crate::{
    geometry::{fit, numbers, percent, shape_numbers},
    knobs::{KNOBS, Knob},
    settings::Settings,
};
use alloc::{format, string::String, vec::Vec};
use flyback_gpu::Effect;
use flyback_home::{PLACE, SHAPE, Zone};
use flyback_proto::Mode;

/// The commands of these names do something else, or say something.
pub(crate) const COMMANDS: [&str; 3] = ["saver", "bluetooth", "wifi"];

impl Knob {
    /// The setting that this one is a part of, and its word behind that: `tick` and `volume`.
    pub fn whole(&self) -> Option<(&'static str, &'static str)> {
        let (whole, part) = self.name.split_once('-')?;
        Self::of(whole).map(|_| (whole, part))
    }

    /// Its own value and those of its parts, as far as they are other ones than before.
    fn line(&self, before: &Settings, now: &Settings) -> Option<String> {
        let is_new = |k: &Self| k.is_there(now) && (k.get)(now) != (k.get)(before);
        let mut words = String::new();
        if is_new(self) {
            words += &format!(" {}", self.word(now));
        }
        for (part, k) in KNOBS.iter().filter_map(|k| Some((k.whole().filter(|w| w.0 == self.name)?.1, k))).filter(|(_, k)| is_new(k)) {
            words += &format!(" {part} {}", k.word(now));
        }
        let set = if COMMANDS.contains(&self.name) { "set " } else { "" };
        (!words.is_empty()).then(|| format!("{set}{}{words}", self.name))
    }

    /// Its value as it is typed.
    pub(crate) fn word(&self, settings: &Settings) -> String {
        let value = (self.get)(settings);
        self.words.get((value - self.min) as usize).map_or_else(|| format!("{value}"), |w| (*w).into())
    }
}

/// Values with their names, those that are other ones than before.
fn pairs(names: &[&str], before: &[i16], now: &[i16], word: fn(i16) -> String) -> String {
    names.iter().zip(before.iter().zip(now)).filter(|(_, (before, now))| before != now).map(|(name, (_, now))| format!(" {name} {}", word(*now))).collect()
}

impl Settings {
    /// Everything that is another way than Flyback came with. `hdmi`: there is a picture for such a display; without one its settings can't be typed.
    pub fn lines(&self, hdmi: bool) -> Vec<String> {
        // Grows with the lines: some begin where the ones before have led.
        let mut before = self.standard();
        let mut all = Vec::new();
        for knob in KNOBS.iter().filter(|k| k.whole().is_none()) {
            let mut lines = Vec::new();
            if knob.name == "effect" {
                // Each has its own look, also while another one is on: that one comes last.
                let mut now = *self;
                let others = Effect::ALL.into_iter().filter(|e| *e != self.effect);
                for effect in others.chain([self.effect]) {
                    let mut standard = self.standard();
                    (now.effect, standard.effect) = (effect, effect);
                    let look = knob.line(&standard, &now).map_or(String::new(), |l| l["effect".len()..].into());
                    let is_last = effect == self.effect;
                    if !look.is_empty() || is_last && effect != before.effect {
                        lines.push(format!("effect {}{look}", knob.word(&now)));
                        before.effect = effect;
                    }
                }
            } else {
                lines.extend(knob.line(&before, self));
            }
            all.extend(lines.into_iter().map(|line| match knob.name {
                _ if knob.hdmi && !hdmi => format!("# only over HDMI: {line}"),
                "autoexec" => format!("# typed once, as this file wouldn't run any more: {line}"),
                _ => line,
            }));
        }
        if self.zone != Zone::default() {
            all.push(format!("zone {}", self.zone));
        }
        if let Some(name) = self.start {
            all.push(format!("mode start {name}"));
        }
        // Those that others begin with come first, as there.
        let presets = Mode::PRESETS.into_iter().filter(|(_, m)| m.is_scart());
        for (name, mode) in presets.chain(self.made()) {
            let (old, new) = (numbers(before.place(mode)), numbers(self.place(mode)));
            let standard = before.place(mode);
            before.set_place(mode, self.place(mode));
            let (at, size) = (pairs(&PLACE[..2], &old[..2], &new[..2], |v| format!("{v}")), pairs(&PLACE[2..], &old[2..], &new[2..], |v| percent(v).replace('%', "")));
            // Another size can only be set while the picture has this mode, and it asks: the rest doesn't wait for that, unless only a smaller picture can be there.
            let alone = [new[0], new[1], old[2], old[3]];
            let words = if matches!(mode, Mode::Scart(s) if fit(&s, standard, alone).is_ok()) { [at, size] } else { [at + &size, String::new()] };
            all.extend(words.into_iter().filter(|words| !words.is_empty()).map(|words| format!("geometry {name}{words}")));
            let shapes = [&before, self].map(|s| shape_numbers(s.shape(mode).unwrap_or_default()));
            let shape = pairs(&SHAPE, &shapes[0], &shapes[1], |v| format!("{v}"));
            if !shape.is_empty() {
                all.push(format!("shape {name}{shape}"));
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flyback_proto::{Place, Shape};
    use std::vec;

    #[test]
    fn only_what_is_another_way() {
        let mut s = Settings::default();
        assert_eq!(s.lines(true), [""; 0]);
        let mut set = |name: &str, value: i32| (Knob::of(name).unwrap().set)(&mut s, value);
        set("volume", 65);
        set("keyboard", 2);
        set("tick", 2);
        set("tick-pitch", 800);
        set("saver-after", 5);
        set("autoexec", 0);
        set("effect", 1);
        set("effect-glow", 30);
        set("effect", 2);
        s.zone = Zone::Fixed(330);
        s.start = Some("576i50");
        let mode = |name| Mode::from_name(name).unwrap();
        s.set_place(mode("288p50"), Place { x: 2, y: -1, wide: -12, high: 0 });
        s.set_shape(mode("288p50"), Shape { left: 8, bow: -3, ..Shape::default() });
        let tail = ["tick beep pitch 800", "set saver after 5", "# typed once, as this file wouldn't run any more: autoexec off", "zone +5:30", "mode start 576i50", "geometry 288p50 x 2 y -1", "geometry 288p50 width -1.2", "shape 288p50 left 8 bow -3"];
        let effects = ["effect tube glow 30", "effect monitor"];
        assert_eq!(s.lines(true), [&["volume 65", "keyboard US"][..], &effects, &tail].concat());
        let far = effects.map(|l| format!("# only over HDMI: {l}"));
        assert_eq!(s.lines(false), [&vec!["volume 65".into(), "keyboard US".into()][..], &far, &tail.map(String::from)].concat());
        s.effect = Effect::Off;
        assert_eq!(&s.lines(true)[2..4], ["effect tube glow 30", "effect off"]);
    }
}
