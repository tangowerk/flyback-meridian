//! What stays when the power goes, as text in a file of fixed length.

use crate::{geometry::{numbers, shape_numbers}, knobs::Knob, view::Text};
use core::fmt::Write;
use flyback_games::{DRIVE_SOUND_STANDARD, DRIVE_SOUNDS, Picture, System};
use flyback_gpu::{Effect, Look};
use flyback_home::{Geometry, Layout, Setting, Zone};
use flyback_proto::{Mode, Place, Scart, Shape};
use flyback_saver::{MINUTES, Saver};
use flyback_synth::{KINDS, Kind, LEVELS, Level, Manner};

/// None; those of `telnet` and `dial`; `ssh`, too.
pub const MODEM_SOUNDS: [&str; 3] = ["off", "on", "all"];

/// Parts with a sum each. Kernels from before the shapes read only the first, those from before the third system the first two.
pub const FILE_LEN: usize = 4 * PART;
pub const PART: usize = 512;
const TITLE: &str = "luneo-beam settings 1";
const SHAPES: &str = "luneo-beam shapes 1";
/// Places of the pictures that are made for a system.
const PICTURES: &str = "luneo-beam pictures 1";
/// Places of pictures for which the third part had no room. Kernels before this one don't look there.
const MORE: &str = "luneo-beam pictures 2";
/// The line with the sum.
const END: usize = "sum 00000000\n".len();
const EFFECTS: usize = Effect::ALL.len();
const PRESETS: usize = Mode::PRESETS.len();

/// How many pictures the systems have together.
const MADE: usize = {
    let (mut i, mut n) = (0, 0);
    while i < System::ALL.len() {
        n += System::ALL[i].known().pictures.len();
        i += 1;
    }
    n
};

fn pictures() -> impl Iterator<Item = &'static Picture> {
    System::ALL.iter().flat_map(|s| s.about().pictures)
}

/// The mode over SCART that is made for a picture of this size that lasts so many ns.
pub fn made_for(width: usize, height: usize, period: u64) -> Option<Mode> {
    Scart::fitting(width as u16, height as u16, (1_000_000_000_000 / period) as u32).map(Mode::Scart)
}

/// The signal for a machine that makes two fields of a picture now, one after the other, with this one for its whole pictures: twice the lines, and
/// everything else as it is. The upper lines are where all of them were. `None`: it has two fields already, or no TV set could take that.
pub fn laced(mode: Mode) -> Option<Mode> {
    let Mode::Scart(s) = mode else { return None };
    let [seen, first, last, all] = s.v;
    // Half a line comes to each field: one line less before the sync, and what is behind it stays.
    let laced = Scart { interlaced: true, v: [seen, first - 1, last - 1, all - 1], ..s };
    (!s.interlaced && laced.is_safe()).then_some(Mode::Scart(laced))
}

/// Where the sound comes out. Over SCART, and if a display takes no sound, that is the jack whatever is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoundOut {
    #[default]
    Both,
    Jack,
    Hdmi,
}

impl SoundOut {
    pub const ALL: [Self; 3] = [Self::Both, Self::Jack, Self::Hdmi];
}

/// The same in words.
pub const SOUND_OUTS: [&str; 3] = ["both", "jack", "hdmi"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Counts the times it was written: of two files the one with the higher number is right.
    pub number: u32,
    /// Percent.
    pub volume: u8,
    /// Name of the mode after power on.
    pub start: Option<&'static str>,
    /// The shell with 40 letters in a line instead of 80.
    pub large: bool,
    pub keyboard: Layout,
    /// Nobody has said yet which keyboard it is, on a card where nothing was ever set: whoever types there first is asked.
    pub is_new: bool,
    pub zone: Zone,
    /// How loud disk drives are, one of `DRIVE_SOUNDS`, in all games that don't say something else.
    pub drive_sound: usize,
    /// With a picture over HDMI.
    pub sound_out: SoundOut,
    /// How loud Flyback's own sounds are.
    pub system_sound: Level,
    /// Which calls of the shell are heard, in `MODEM_SOUNDS`.
    pub modem_sound: usize,
    /// How fast text comes in on the shell's screen, 0: at once. `None`: as `BAUD_STANDARD`, and nobody has been told yet how to change it.
    pub baud: Option<u32>,
    /// What its letters sound like.
    pub manner: Manner,
    /// The radio for controllers and keyboards without a cable.
    pub bluetooth: bool,
    /// The network without a cable.
    pub wifi: bool,
    /// `/home/autoexec.sh` runs with the start.
    pub autoexec: bool,
    /// A new mode of the picture is told over it.
    pub show_mode: bool,
    /// The line below the shell's text, with the clock in it.
    pub status: bool,
    /// What comes when nobody has pressed a key for so many minutes.
    pub saver: Saver,
    pub saver_after: u16,
    /// What pictures over HDMI go through.
    pub effect: Effect,
    /// How each effect is set, in the order of `Effect::ALL`.
    looks: [Look; EFFECTS],
    /// How the picture is moved and stretched, for each preset. `None`: as in a similar one.
    places: [Option<Place>; PRESETS],
    /// The used part of the picture and its bends, for each preset. Computed by the sender.
    shapes: [Option<Shape>; PRESETS],
    /// The modes made for the systems' pictures, in the order of `pictures`, and their places. Computed once: it takes a moment.
    made: [Option<Mode>; MADE],
    made_places: [Option<Place>; MADE],
}

/// Of the shell's screen, ten bits for a letter. The menu has the ones that there were; whoever types can have any.
pub const BAUDS: [i32; 10] = [0, 110, 300, 600, 1200, 2400, 4800, 9600, 14_400, 19_200];
pub const BAUD_STANDARD: u32 = 300;
pub const BAUD_MOST: u32 = 115_200;

/// Letters in a second, 0: at once.
pub fn letters_a_second(baud: u32) -> u32 {
    baud.div_ceil(10)
}

fn manner(words: &str) -> Option<Manner> {
    let mut words = words.split(' ');
    let kind = words.next()?;
    let kind = Kind::ALL[KINDS.iter().position(|k| *k == kind)?];
    let volume = words.next()?.parse().ok().filter(|v| *v <= 100)?;
    let pitch = words.next()?.parse().ok().filter(|p| (Manner::PITCHES.0..=Manner::PITCHES.1).contains(p))?;
    Some(Manner { kind, volume, pitch })
}

impl Default for Settings {
    fn default() -> Self {
        let mut made = [None; MADE];
        for (mode, p) in made.iter_mut().zip(pictures()) {
            // Some are a preset, which is there already.
            *mode = made_for(p.width.into(), p.height.into(), p.ticks as u64 * 1_000_000_000 / p.clock as u64).filter(|m| m.name().is_none());
        }
        Self::with(made)
    }
}

/// The preset with this signal, wherever the picture is.
fn own(mode: Mode) -> Option<usize> {
    let Mode::Scart(s) = mode else { return None };
    Mode::PRESETS.iter().position(|(_, m)| matches!(m, Mode::Scart(p) if p.same_raster(&s)))
}

/// The preset whose place a mode has: itself, or for the signals made for single games the general one of that kind.
fn preset(mode: Mode) -> Option<usize> {
    own(mode).or_else(|| mode.is_scart().then(|| general(mode)).flatten())
}

fn general(mode: Mode) -> Option<usize> {
    let slow = mode.period_ns() > 18_000_000;
    let name = match (mode.timing().interlaced, slow) {
        (false, false) => "240p60",
        (false, true) => "288p50",
        (true, false) => "480i60",
        (true, true) => "576i50",
    };
    Mode::PRESETS.iter().position(|(n, _)| *n == name)
}

impl Settings {
    fn with(made: [Option<Mode>; MADE]) -> Self {
        let looks = Effect::ALL.map(Effect::standard);
        Self { number: 0, volume: 100, start: None, large: false, keyboard: Layout::German, is_new: false, zone: Zone::Utc, drive_sound: DRIVE_SOUND_STANDARD, sound_out: SoundOut::Both, system_sound: Level::Normal, modem_sound: 1, baud: None, manner: Manner::STANDARD, bluetooth: false, wifi: false, autoexec: true, show_mode: true, status: true, saver: Saver::Intro, saver_after: MINUTES.1, effect: Effect::Off, looks, places: [None; PRESETS], shapes: [None; PRESETS], made, made_places: [None; MADE] }
    }

    /// As Flyback came, without computing the modes again: that takes longer than a turn of the main loop may.
    pub fn standard(&self) -> Self {
        Self::with(self.made)
    }

    pub fn look(&self) -> Look {
        self.looks[self.effect as usize]
    }

    /// Sets the effect and how it looks.
    pub fn set_look(&mut self, look: Look) {
        self.effect = look.effect;
        self.looks[look.effect as usize] = look;
    }

    /// The modes made for the systems, by name.
    pub fn made(&self) -> impl Iterator<Item = (&'static str, Mode)> + use<> {
        pictures().map(|p| p.name).zip(self.made).filter_map(|(name, mode)| Some((name, mode?)))
    }

    /// Of a preset or a mode made for a system, also while that has two fields.
    pub fn name(&self, mode: Mode) -> Option<&'static str> {
        mode.name().or_else(|| pictures().nth(self.made_index(mode)?).map(|p| p.name))
    }

    /// The same with two fields has the same place.
    fn made_index(&self, mode: Mode) -> Option<usize> {
        let is = |m: Mode| m == mode || mode.timing().interlaced && laced(m) == Some(mode);
        self.made.iter().position(|m| m.is_some_and(is))
    }

    /// Of the picture in this mode. One made for a system begins where the general one of its kind is.
    pub fn place(&self, mode: Mode) -> Place {
        if let Some(place) = self.made_index(mode).and_then(|i| self.made_places[i]) {
            return place;
        }
        let of = |i: Option<usize>| i.and_then(|i| self.places[i]);
        of(preset(mode)).or_else(|| mode.is_scart().then(|| of(general(mode))).flatten()).unwrap_or_default()
    }

    /// False if a TV set couldn't take the signal any more, or for a mode without a place to choose.
    pub fn set_place(&mut self, mode: Mode, place: Place) -> bool {
        let made = self.made_index(mode).map(|i| &mut self.made_places[i]);
        let (Mode::Scart(s), Some(at)) = (mode, made.or_else(|| preset(mode).map(|i| &mut self.places[i]))) else { return false };
        let ok = s.signal(place).is_some();
        if ok {
            *at = Some(place);
        }
        ok
    }

    /// Of the picture in this mode, if one was set. A game's own mode has none: its pixels stay whole.
    pub fn shape(&self, mode: Mode) -> Option<Shape> {
        own(mode).and_then(|i| self.shapes[i])
    }

    /// The same as numbers, or (`pc`) the shape there: empty if the mode has none. `is_on`: the picture has this mode.
    pub fn geometry(&self, mode: Mode, is_on: bool, pc: bool) -> Geometry {
        // One that a program made for itself has no name, and the place of the general one of its kind.
        let name = self.name(mode).unwrap_or("game");
        let shape = || own(mode).map(|i| shape_numbers(self.shapes[i].unwrap_or_default()).to_vec());
        Geometry { mode: name, is_on, values: if pc { shape().unwrap_or_default() } else { numbers(self.place(mode)).to_vec() } }
    }

    /// What `set` shows and changes, if there is such a one now. `hdmi`: the picture goes to a display that way.
    pub fn setting(&self, name: &str, hdmi: bool) -> Option<Setting> {
        let knob = Knob::of(name).filter(|k| (!k.hdmi || hdmi) && k.is_there(self))?;
        Some(Setting { value: (knob.get)(self), min: knob.min, max: knob.max, words: knob.words })
    }

    /// False for a mode without a shape.
    pub fn set_shape(&mut self, mode: Mode, shape: Shape) -> bool {
        let place = own(mode).map(|i| &mut self.shapes[i]);
        place.map(|p| *p = Some(shape.limited((mode.width(), mode.height())))).is_some()
    }

    pub fn write(&self) -> [u8; FILE_LEN] {
        let mut t = Text::<PART>::new();
        // Never fails: what doesn't fit is cut off, and all together does fit.
        let _ = writeln!(t, "{TITLE}\nnumber {}\nvolume {}", self.number, self.volume);
        if let Some(name) = self.start {
            let _ = writeln!(t, "start {name}");
        }
        if self.effect != Effect::Off {
            let _ = writeln!(t, "effect {}", self.effect.name());
        }
        for look in self.looks.iter().filter(|l| **l != l.effect.standard()) {
            let _ = write!(t, "{}", look.effect.name());
            look.controls.iter().for_each(|c| _ = write!(t, " {c}"));
            let _ = writeln!(t);
        }
        Mode::PRESETS.iter().zip(self.places).for_each(|((name, _), place)| write_place(&mut t, name, place));
        let mut out = [b'\n'; FILE_LEN];
        close(t, &mut out[..PART]);
        let mut t = Text::<PART>::new();
        let _ = writeln!(t, "{SHAPES}\nnumber {}", self.number);
        if self.large {
            let _ = writeln!(t, "letters large");
        }
        if self.keyboard != Layout::German {
            let _ = writeln!(t, "keyboard {}", self.keyboard.code());
        }
        for ((name, _), shape) in Mode::PRESETS.iter().zip(self.shapes) {
            if let Some(Shape { left, right, top, bottom, pincushion, trapezoid, slant, bow }) = shape {
                let _ = writeln!(t, "shape {name} {left} {right} {top} {bottom} {pincushion} {trapezoid} {slant} {bow}");
            }
        }
        close(t, &mut out[PART..2 * PART]);
        let mut t = Text::<PART>::new();
        let _ = writeln!(t, "{PICTURES}\nnumber {}", self.number);
        if self.zone != Zone::Utc {
            let _ = writeln!(t, "zone {}", self.zone);
        }
        if self.drive_sound != DRIVE_SOUND_STANDARD {
            let _ = writeln!(t, "drive-sound {}", DRIVE_SOUNDS[self.drive_sound]);
        }
        if self.sound_out != SoundOut::Both {
            let _ = writeln!(t, "sound-out {}", SOUND_OUTS[self.sound_out as usize]);
        }
        if self.system_sound != Level::Normal {
            let _ = writeln!(t, "system-sound {}", LEVELS[self.system_sound as usize]);
        }
        if self.modem_sound != 1 {
            let _ = writeln!(t, "modem-sound {}", MODEM_SOUNDS[self.modem_sound.min(2)]);
        }
        if let Some(baud) = self.baud {
            // The word is what kernels before this one know.
            let _ = if baud == 0 { writeln!(t, "baud off") } else { writeln!(t, "baud {baud}") };
        }
        if self.manner != Manner::STANDARD {
            let Manner { kind, volume, pitch } = self.manner;
            let _ = writeln!(t, "tick {} {volume} {pitch}", KINDS[kind as usize]);
        }
        if self.bluetooth {
            let _ = writeln!(t, "bluetooth on");
        }
        if self.wifi {
            let _ = writeln!(t, "wifi on");
        }
        if !self.autoexec {
            let _ = writeln!(t, "autoexec off");
        }
        if !self.show_mode {
            let _ = writeln!(t, "show-mode off");
        }
        if !self.status {
            let _ = writeln!(t, "status off");
        }
        if (self.saver, self.saver_after) != (Saver::Intro, MINUTES.1) {
            let _ = writeln!(t, "saver {} {}", self.saver.name(), self.saver_after);
        }
        if self.is_new {
            let _ = writeln!(t, "keyboard new");
        }
        let mut more = Text::<PART>::new();
        let _ = writeln!(more, "{MORE}\nnumber {}", self.number);
        for (p, place) in pictures().zip(self.made_places) {
            let mut line = Text::<PART>::new();
            write_place(&mut line, p.name, place);
            let to = if t.bytes().len() + line.bytes().len() + END <= PART { &mut t } else { &mut more };
            let _ = to.write_str(line.as_str());
        }
        close(t, &mut out[2 * PART..3 * PART]);
        close(more, &mut out[3 * PART..]);
        out
    }

    /// There are two files, written by turns: whatever happens to one, the other is whole. Which one is to be written.
    pub fn file(&self) -> usize {
        self.number as usize % 2
    }

    /// Whether the first ones were written after the second ones.
    pub fn is_newer(a: Option<&Self>, b: Option<&Self>) -> bool {
        a.is_some_and(|a| b.is_none_or(|b| a.number.wrapping_sub(b.number) as i32 > 0))
    }

    /// The newer one of what is in the two files.
    pub fn newer(files: [&[u8]; 2]) -> Option<Self> {
        let up_to = |data: &[u8], parts: usize| Self::read(&data[..data.len().min(parts * PART)]);
        let newer = |files: [Option<(Self, bool)>; 2]| match files {
            [Some(a), Some(b)] => Some(if Self::is_newer(Some(&a.0), Some(&b.0)) { a } else { b }),
            [a, b] => a.or(b),
        };
        // An older kernel writes only the first three parts, and the fourth doesn't fit to them any more. They count beside a whole file, too: else what was
        // set with such a kernel would be forgotten. If the power went before the fourth one, the three are what was set last as well.
        let found = newer(files.map(|data| Self::read(data).map(|s| (s, true)).or_else(|| up_to(data, 3).map(|s| (s, false)))));
        let Some((mut s, is_whole)) = found else {
            // One that is older still knows two.
            return newer(files.map(|data| up_to(data, 2).map(|s| (s, true)))).map(|(s, _)| s);
        };
        if !is_whole {
            // The places of pictures from the newest fourth part that there is, unless the three say something else.
            let of = |data: &[u8]| -> Option<u32> { checked(data.get(3 * PART..)?, MORE)?.next()?.strip_prefix("number ")?.parse().ok() };
            let [a, b] = files.map(of);
            let from = if a.is_some_and(|a| b.is_none_or(|b| a.wrapping_sub(b) as i32 > 0)) { files[0] } else { files[1] };
            let said = s.made_places;
            checked(from.get(3 * PART..).unwrap_or(&[]), MORE).into_iter().flatten().for_each(|line| _ = s.read_place(line));
            s.made_places.iter_mut().zip(said).for_each(|(place, said)| *place = said.or(*place));
        }
        Some(s)
    }

    /// `None` if the file was cut off or isn't one of ours. Lines that a later version added are left out.
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut parts = data.chunks(PART);
        let mut s = Self::read_first(parts.next()?)?;
        let number = s.number;
        // Without the others it is of an older kernel; with a wrong one, the power went between them.
        let further = |part, title| {
            let mut lines = checked(part, title)?;
            (lines.next()?.strip_prefix("number ")?.parse() == Ok(number)).then_some(lines)
        };
        if let Some(part) = parts.next() {
            further(part, SHAPES)?.for_each(|line| match line {
                "letters large" => s.large = true,
                _ => match line.strip_prefix("keyboard ") {
                    // One of a later version is the usual one here.
                    Some(code) => s.keyboard = Layout::from_code(code).unwrap_or_default(),
                    None => _ = s.read_shape(line),
                },
            });
        }
        if let Some(part) = parts.next() {
            further(part, PICTURES)?.for_each(|line| match line.split_once(' ') {
                Some(("zone", zone)) => s.zone = Zone::parse(zone).unwrap_or_default(),
                Some(("drive-sound", word)) => s.drive_sound = DRIVE_SOUNDS.iter().position(|w| *w == word).unwrap_or(DRIVE_SOUND_STANDARD),
                Some(("system-sound", word)) => s.system_sound = LEVELS.iter().position(|w| *w == word).map_or(Level::Normal, |i| Level::ALL[i]),
                Some(("modem-sound", word)) => s.modem_sound = MODEM_SOUNDS.iter().position(|w| *w == word).unwrap_or(1),
                Some(("baud", word)) => s.baud = if word == "off" { Some(0) } else { word.parse().ok().filter(|b| *b <= BAUD_MOST) },
                Some(("tick", words)) => s.manner = manner(words).unwrap_or(Manner::STANDARD),
                Some(("bluetooth", word)) => s.bluetooth = word == "on",
                Some(("wifi", word)) => s.wifi = word == "on",
                Some(("autoexec", word)) => s.autoexec = word != "off",
                Some(("show-mode", word)) => s.show_mode = word != "off",
                Some(("status", word)) => s.status = word != "off",
                Some(("saver", words)) => {
                    // A saver of a later version is the usual one here.
                    let (name, after) = words.split_once(' ').unwrap_or((words, ""));
                    s.saver = Saver::from_name(name).unwrap_or_default();
                    s.saver_after = after.parse().ok().filter(|m| (MINUTES.0..=MINUTES.2).contains(m)).unwrap_or(MINUTES.1);
                }
                Some(("keyboard", word)) => s.is_new = word == "new",
                Some(("sound-out", word)) => s.sound_out = SOUND_OUTS.iter().position(|w| *w == word).map_or(SoundOut::Both, |i| SoundOut::ALL[i]),
                _ => _ = s.read_place(line),
            });
        }
        if let Some(part) = parts.next() {
            further(part, MORE)?.for_each(|line| _ = s.read_place(line));
        }
        Some(s)
    }

    /// Of a preset, or of a system's own picture.
    fn read_place(&mut self, line: &str) -> Option<()> {
        let mut words = line.strip_prefix("shift ")?.split(' ');
        let name = words.next()?;
        let made = self.made().find(|(n, _)| *n == name).map(|(_, mode)| mode);
        let mut next = || words.next().and_then(|w| w.parse().ok());
        let (x, y) = (next()?, next()?);
        self.set_place(made.or_else(|| Mode::from_name(name))?, Place { x, y, wide: next().unwrap_or(0), high: next().unwrap_or(0) });
        Some(())
    }

    fn read_shape(&mut self, line: &str) -> Option<()> {
        let (name, values) = line.strip_prefix("shape ")?.split_once(' ')?;
        let mut v = values.split(' ').map(|v| v.parse::<i16>().unwrap_or(0));
        let mut next = || v.next().unwrap_or(0);
        let sides = [next(), next(), next(), next()].map(|v| v.clamp(0, 255) as u8);
        let bends = [next(), next(), next(), next()].map(|v| v.clamp(-127, 127) as i8);
        let [left, right, top, bottom] = sides;
        let [pincushion, trapezoid, slant, bow] = bends;
        self.set_shape(Mode::from_name(name)?, Shape { left, right, top, bottom, pincushion, trapezoid, slant, bow });
        Some(())
    }

    fn read_first(data: &[u8]) -> Option<Self> {
        let mut s = Self::default();
        for line in checked(data, TITLE)? {
            let mut words = line.split(' ');
            let mut next = || words.next().unwrap_or("");
            match next() {
                "effect" => s.effect = Effect::from_name(next()).unwrap_or_default(),
                "number" => s.number = next().parse().ok()?,
                "volume" => s.volume = next().parse::<u8>().ok()?.min(100),
                "start" => {
                    let name = next();
                    s.start = Mode::PRESETS.iter().map(|(n, _)| *n).find(|n| *n == name);
                }
                // Before the third part those of the systems were here, too.
                "shift" => _ = s.read_place(line),
                // An effect and its controls; or something of a later version.
                word => {
                    if let Some(effect) = Effect::from_name(word) {
                        let controls = effect.standard().controls.map(|c| next().parse().map_or(c, |v: u8| v.min(100)));
                        s.looks[effect as usize] = Look { effect, controls };
                    }
                }
            }
        }
        Some(s)
    }
}

fn write_place(t: &mut Text<PART>, name: &str, place: Option<Place>) {
    // Kernels before the stretching read only the first two numbers.
    if let Some(Place { x, y, wide, high }) = place {
        let _ = writeln!(t, "shift {name} {x} {y} {wide} {high}");
    }
}

/// Adds the sum to a part.
fn close(mut t: Text<PART>, out: &mut [u8]) {
    let sum = sum(t.bytes());
    let _ = writeln!(t, "sum {sum:08x}");
    out[..t.bytes().len()].copy_from_slice(t.bytes());
}

/// The lines of a part between its title and its sum.
fn checked<'a>(data: &'a [u8], title: &str) -> Option<core::str::Lines<'a>> {
    let text = core::str::from_utf8(data).ok()?;
    let end = text.rfind("sum ")?;
    let want = u32::from_str_radix(text[end..].strip_prefix("sum ")?.trim_ascii_end(), 16).ok()?;
    let mut lines = text[..end].lines();
    (want == sum(&data[..end]) && lines.next() == Some(title)).then_some(lines)
}

/// CRC-32.
fn sum(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, &b| (0..8).fold(crc ^ b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(name: &str) -> Mode {
        Mode::from_name(name).unwrap()
    }

    fn at(x: i8, y: i8) -> Place {
        Place { x, y, ..Place::default() }
    }

    /// Every machine's own signal has one with two fields, at the same place and with lines of the same length.
    #[test]
    fn two_fields_are_where_the_whole_picture_was() {
        let mut s = Settings::default();
        for (name, whole) in Settings::default().made() {
            let Some(two) = laced(whole) else { panic!("{name}") };
            let (a, b) = (whole.timing(), two.timing());
            assert!(!a.interlaced && b.interlaced && two.height() == 2 * whole.height(), "{name}");
            assert_eq!((a.clock_khz, a.h, a.v[3] - a.v[2], a.v[2] - a.v[1]), (b.clock_khz, b.h, b.v[3] - b.v[2], b.v[2] - b.v[1]), "{name}");
            // Half a line less than the longer of the machine's fields.
            assert_eq!(whole.period_ns().abs_diff(two.period_ns()), whole.period_ns() - two.period_ns(), "{name}");
            let half = whole.period_ns() / (2 * a.v[3] as u64);
            assert!((whole.period_ns() - two.period_ns()).abs_diff(half) < 100, "{name}");
            assert_eq!((laced(two), s.name(two)), (None, Some(name)), "{name}");
            assert!(s.set_place(two, at(3, 2)), "{name}");
            assert_eq!((s.place(whole), s.place(two)), (at(3, 2), at(3, 2)), "{name}");
            assert!(two.placed(s.place(two)).is_some_and(|signal| signal.interlaced), "{name}");
            // In both of them the same, to the line.
            let sync = |m: Mode| m.placed(at(3, 2)).map(|t| (t.h, t.v[3] - t.v[2]));
            assert_eq!(sync(whole), sync(two), "{name}");
        }
        // What the machine makes in the mean of its two fields, to 0.1 %: no picture is lost.
        let amiga = Settings::default().made().find(|(name, _)| *name == "AMIGA").and_then(|(_, m)| laced(m)).unwrap();
        assert_eq!((amiga.width(), amiga.height()), (720, 570));
        let field = 227 * 625 * 1_000_000_000 / 3_546_895 / 2;
        assert!(amiga.period_ns().abs_diff(field) * 1000 < field, "{} ns", amiga.period_ns());
        for no in ["576i50", "720p50"] {
            assert_eq!(laced(mode(no)), None);
        }
    }

    #[test]
    fn come_back_as_written() {
        let mut s = Settings { number: 4_000_000_000, volume: 35, start: Some("240p60-384"), large: true, keyboard: Layout::Spanish, zone: Zone::Fixed(-570), drive_sound: 1, sound_out: SoundOut::Hdmi, system_sound: Level::Quiet, modem_sound: 0, baud: Some(115_200), manner: Manner { kind: Kind::Click, volume: 100, pitch: 6000 }, bluetooth: true, wifi: true, autoexec: false, show_mode: false, status: false, saver: Saver::Plasma, saver_after: 600, is_new: true, ..Default::default() };
        for effect in Effect::ALL.into_iter().skip(1) {
            s.set_look(Look { effect, controls: [100; 6] });
        }
        for (_, m) in Mode::PRESETS {
            assert_eq!(s.set_place(m, Place { x: -7, y: -1, wide: -100, high: -23 }), m.is_scart(), "{m}");
            let shape = Shape { left: 255, right: 100, top: 255, bottom: 255, pincushion: -80, trapezoid: -80, slant: -80, bow: -80 };
            assert_eq!(s.set_shape(m, shape), m.is_scart(), "{m}");
        }
        for (_, m) in s.made() {
            assert!(s.set_place(m, Place { x: -7, y: -1, wide: -10, high: -23 }));
        }
        let file = s.write();
        assert!(file.chunks(PART).all(|part| std::str::from_utf8(part).unwrap().contains("\nsum ")), "it all fits");
        // An older kernel reads the first half, a new one the file of an older kernel.
        assert_eq!(Settings::read(&file[..PART]).map(|r| (r.number, r.volume, r.shape(mode("480i60")))), Some((s.number, 35, None)));
        assert_eq!(Settings::read(&file), Some(s));
        // A kernel that knows three parts has all but the places that are in the fourth, and this one reads what such a kernel has written over it.
        let three = Settings::read(&file[..3 * PART]).unwrap();
        assert_eq!((three.volume, three.saver, three.made_places[0]), (35, Saver::Plasma, s.made_places[0]));
        let mut mixed = file;
        mixed[..3 * PART].copy_from_slice(&Settings { number: 7, ..s }.write()[..3 * PART]);
        assert_eq!((Settings::read(&mixed), Settings::newer([&mixed, &[]]).map(|s| s.number)), (None, Some(7)));
        // Also beside a whole one that is older, and not beside one that is newer. What only the fourth part says stays.
        let whole = |number| Settings { number, volume: 80, ..s }.write();
        for (other, number, volume) in [(6, 7, 35), (8, 8, 80)] {
            for files in [[&mixed, &whole(other)], [&whole(other), &mixed]] {
                let found = Settings::newer(files.map(|f| &f[..])).unwrap();
                assert_eq!((found.number, found.volume, found.made_places), (number, volume, s.made_places));
            }
        }
        assert_eq!(Settings::read(&Settings::default().write()), Some(Settings::default()));
        // As written before the third part: the place of a system's picture is in the first one.
        let part = |text: String| format!("{text}sum {:08x}\n", sum(text.as_bytes())) + &"\n".repeat(PART - text.len() - 13);
        let two = part(format!("{TITLE}\nnumber 13\nvolume 80\nshift C64 27 -5 -10 10\n")) + &part(format!("{SHAPES}\nnumber 13\nletters large\n"));
        assert_eq!(two.len(), 2 * PART);
        let read = Settings::read(two.as_bytes()).unwrap();
        let c64 = read.made().find(|(name, _)| *name == "C64").unwrap().1;
        assert_eq!((read.place(c64), read.large), (Place { x: 27, y: -5, wide: -10, high: 10 }, true));
        assert_eq!(Settings::read(&read.write()), Some(read));
        let second = |lines: &str| Settings::read((part(format!("{TITLE}\nnumber 13\nvolume 80\n")) + &part(format!("{SHAPES}\nnumber 13\n{lines}"))).as_bytes()).unwrap().keyboard;
        assert_eq!(["", "keyboard us\n", "keyboard it\n", "keyboard xx\n"].map(second), [Layout::German, Layout::Us, Layout::Italian, Layout::German]);
        // As written before the drives were heard: nobody has said anything of them. The third part of a kernel that knows them has a line that the
        // kernels before leave out, as all they don't know.
        assert_eq!(read.drive_sound, DRIVE_SOUND_STANDARD);
        let third = |lines: &str| Settings::read((two.clone() + &part(format!("{PICTURES}\nnumber 13\nshift C64 1 1 0 0\n{lines}"))).as_bytes()).unwrap();
        assert_eq!((third("").drive_sound, third("drive-sound off\n").drive_sound, third("drive-sound deafening\n").drive_sound), (3, 0, 3));
        assert_eq!(third("something new\n"), third(""));
        // The speeds that there were once, and what somebody has written there by hand.
        assert_eq!(["", "baud off\n", "baud 9600\n", "baud 4800\n", "baud fast\n"].map(|l| third(l).baud), [None, Some(0), Some(9600), Some(4800), None]);
        assert_eq!(["tick beep 60 2000\n", "tick beep\n", "tick beep 101 2000\n"].map(|l| third(l).manner.volume), [60, 20, 20]);
        // As written before there was a size.
        let text = format!("{TITLE}\nnumber 3\nvolume 80\nshift 480i60 2 1\n");
        let old = format!("{text}sum {:08x}\n", sum(text.as_bytes()));
        assert_eq!(Settings::read(old.as_bytes()).map(|s| s.place(mode("480i60"))), Some(at(2, 1)));
    }

    #[test]
    fn a_damaged_file_is_none() {
        let mut s = Settings::default();
        s.set_place(mode("480i60"), at(3, 1));
        s.set_shape(mode("480i60"), Shape { left: 58, ..Shape::default() });
        let file = s.write();
        // The power went after the first half.
        let mut newer = Settings { number: 2, ..s }.write();
        newer[PART..].copy_from_slice(&file[PART..]);
        assert_eq!(Settings::read(&newer), None);
        for len in [0, 10, 40, 60] {
            assert_eq!(Settings::read(&file[..len]), None);
        }
        let end = file.iter().rposition(|&b| b != b'\n').unwrap();
        for at in 0..=end {
            let mut bad = file;
            bad[at] ^= 1;
            assert_eq!(Settings::read(&bad), None, "{at}");
        }
        assert_eq!(Settings::read(&[0xFF; FILE_LEN]), None);
    }

    #[test]
    fn only_presets_have_a_shape() {
        let (mut s, shape) = (Settings::default(), Shape { left: 58, bow: -3, ..Shape::default() });
        assert!(s.set_shape(mode("240p60"), shape));
        assert!(!s.set_shape(mode("384x240@59.63"), shape) && !s.set_shape(Mode::Hdmi480p60, shape));
        assert_eq!((s.shape(mode("240p60")), s.shape(mode("384x240@59.63")), s.shape(mode("240p60-256"))), (Some(shape), None, None));
        let Mode::Scart(moved) = mode("240p60") else { panic!() };
        assert_eq!(s.shape(Mode::Scart(moved.shifted(3, 1).unwrap())), Some(shape));
    }

    #[test]
    fn games_own_modes_follow_the_general_ones() {
        let mut s = Settings::default();
        assert!(s.set_place(mode("240p60"), at(5, 1)));
        assert_eq!(s.place(mode("384x240@59.63")), at(5, 1));
        assert_eq!(s.place(mode("240p60-256")), at(5, 1));
        assert_eq!(s.place(mode("480i60")), at(0, 0));
        assert_eq!(s.place(Mode::Hdmi480p60), at(0, 0));
        // One of its own from then on.
        assert!(s.set_place(mode("240p60-256"), at(2, 0)));
        assert_eq!((s.place(mode("240p60-256")), s.place(mode("240p60"))), (at(2, 0), at(5, 1)));
        assert!(!s.set_place(mode("240p60"), at(127, 0)));
        assert_eq!(s.place(mode("240p60")), at(5, 1));
    }

    #[test]
    fn a_mode_made_for_a_system_has_a_place_of_its_own() {
        let mut s = Settings::default();
        let (name, c64) = s.made().next().unwrap();
        assert_eq!((name, s.name(c64), c64.width(), c64.height()), ("C64", Some("C64"), 384, 272));
        assert!(c64.period_ns().abs_diff(19_950_310) < 10_000, "{}", c64.period_ns());
        // First that of the general one, then its own, and the other stays.
        s.set_place(mode("288p50"), at(3, 1));
        assert_eq!(s.place(c64), at(3, 1));
        assert!(s.set_place(c64, at(-2, 4)));
        assert_eq!((s.place(c64), s.place(mode("288p50")), s.place(mode("384x270@50"))), (at(-2, 4), at(3, 1), at(3, 1)));
        assert_eq!(Settings::read(&s.write()), Some(s));
        assert!(pictures().all(|p| p.name.len() <= 10 && !p.name.contains(' ') && Mode::from_name(p.name).is_none()));
    }
}
