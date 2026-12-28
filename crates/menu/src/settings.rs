//! What stays when the power goes, as text in a file of fixed length.

use crate::view::Text;
use core::fmt::Write;
use luneo_beam_proto::Mode;

pub const FILE_LEN: usize = 512;
const TITLE: &str = "luneo-beam settings 1";
const PRESETS: usize = Mode::PRESETS.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Counts the times it was written: of two files the one with the higher number is right.
    pub number: u32,
    /// Percent.
    pub volume: u8,
    /// Name of the mode after power on.
    pub start: Option<&'static str>,
    /// How far the picture is moved to the right and down, for each preset. `None`: as in a similar one.
    shift: [Option<[i8; 2]>; PRESETS],
}

impl Default for Settings {
    fn default() -> Self {
        Self { number: 0, volume: 100, start: None, shift: [None; PRESETS] }
    }
}

/// The preset whose place a mode has: itself, or for the signals made for single games the general one of that kind.
fn preset(mode: Mode) -> Option<usize> {
    let Mode::Scart(s) = mode else { return None };
    let own = Mode::PRESETS.iter().position(|(_, m)| matches!(m, Mode::Scart(p) if p.same_raster(&s)));
    own.or_else(|| general(mode))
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
    /// Of the picture in this mode.
    pub fn shift(&self, mode: Mode) -> [i8; 2] {
        let of = |i: Option<usize>| i.and_then(|i| self.shift[i]);
        of(preset(mode)).or_else(|| mode.is_scart().then(|| of(general(mode))).flatten()).unwrap_or_default()
    }

    /// False if a TV set couldn't take the signal any more, or for a mode without a place to choose.
    pub fn set_shift(&mut self, mode: Mode, shift: [i8; 2]) -> bool {
        let (Mode::Scart(s), Some(i)) = (mode, preset(mode)) else { return false };
        let ok = s.shifted(shift[0].into(), shift[1].into()).is_some();
        if ok {
            self.shift[i] = Some(shift);
        }
        ok
    }

    pub fn write(&self) -> [u8; FILE_LEN] {
        let mut t = Text::<FILE_LEN>::new();
        // Never fails: what doesn't fit is cut off, and all together does fit.
        let _ = writeln!(t, "{TITLE}\nnumber {}\nvolume {}", self.number, self.volume);
        if let Some(name) = self.start {
            let _ = writeln!(t, "start {name}");
        }
        for ((name, _), shift) in Mode::PRESETS.iter().zip(self.shift) {
            if let Some([x, y]) = shift {
                let _ = writeln!(t, "shift {name} {x} {y}");
            }
        }
        let sum = sum(t.bytes());
        let _ = writeln!(t, "sum {sum:08x}");
        let mut out = [b'\n'; FILE_LEN];
        out[..t.bytes().len()].copy_from_slice(t.bytes());
        out
    }

    /// `None` if the file was cut off or isn't one of ours. Lines that a later version added are left out.
    pub fn read(data: &[u8]) -> Option<Self> {
        let text = core::str::from_utf8(data).ok()?;
        let end = text.rfind("sum ")?;
        let want = u32::from_str_radix(text[end..].strip_prefix("sum ")?.trim_ascii_end(), 16).ok()?;
        if want != sum(&data[..end]) || text.lines().next() != Some(TITLE) {
            return None;
        }
        let mut s = Self::default();
        for line in text[..end].lines().skip(1) {
            let mut words = line.split(' ');
            let mut next = || words.next().unwrap_or("");
            match next() {
                "number" => s.number = next().parse().ok()?,
                "volume" => s.volume = next().parse::<u8>().ok()?.min(100),
                "start" => {
                    let name = next();
                    s.start = Mode::PRESETS.iter().map(|(n, _)| *n).find(|n| *n == name);
                }
                "shift" => {
                    let name = next();
                    if let (Some(mode), Ok(x), Ok(y)) = (Mode::from_name(name), next().parse(), next().parse()) {
                        s.set_shift(mode, [x, y]);
                    }
                }
                _ => {}
            }
        }
        Some(s)
    }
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

    #[test]
    fn come_back_as_written() {
        let mut s = Settings { number: 4_000_000_000, volume: 35, start: Some("240p60-384"), ..Default::default() };
        for (_, m) in Mode::PRESETS {
            assert_eq!(s.set_shift(m, [-7, -1]), m.is_scart());
        }
        let file = s.write();
        assert!(std::str::from_utf8(&file).unwrap().contains("\nsum "), "it all fits");
        assert_eq!(Settings::read(&file), Some(s));
        assert_eq!(Settings::read(&Settings::default().write()), Some(Settings::default()));
    }

    #[test]
    fn a_damaged_file_is_none() {
        let mut s = Settings::default();
        s.set_shift(mode("480i60"), [3, 1]);
        let file = s.write();
        for len in [0, 10, 40, 60] {
            assert_eq!(Settings::read(&file[..len]), None);
        }
        let end = file.iter().rposition(|&b| b != b'\n').unwrap();
        for at in 0..=end {
            let mut bad = file;
            bad[at] ^= 1;
            assert_eq!(Settings::read(&bad), None, "{at}");
        }
        assert_eq!(Settings::read(&[0xFF; 512]), None);
    }

    #[test]
    fn games_own_modes_follow_the_general_ones() {
        let mut s = Settings::default();
        assert!(s.set_shift(mode("240p60"), [5, 1]));
        assert_eq!(s.shift(mode("384x240@59.63")), [5, 1]);
        assert_eq!(s.shift(mode("240p60-256")), [5, 1]);
        assert_eq!(s.shift(mode("480i60")), [0, 0]);
        assert_eq!(s.shift(Mode::Hdmi480p60), [0, 0]);
        // One of its own from then on.
        assert!(s.set_shift(mode("240p60-256"), [2, 0]));
        assert_eq!((s.shift(mode("240p60-256")), s.shift(mode("240p60"))), ([2, 0], [5, 1]));
        assert!(!s.set_shift(mode("240p60"), [127, 0]));
        assert_eq!(s.shift(mode("240p60")), [5, 1]);
    }
}
