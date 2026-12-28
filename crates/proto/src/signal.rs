//! A SCART signal as the hardware makes it, with the picture moved and stretched for one TV set. The pixels stay what
//! they are: wider ones come from a slower pixel clock, a taller picture from fewer and longer lines, as a tube draws all
//! lines at the same speed. The rate of the pictures stays.

use crate::{Mode, Scart};

/// What a picture is moved and stretched by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// To the right and down, as in `Scart::shifted`.
    pub x: i8,
    pub y: i8,
    /// In thousandths of the standard's size.
    pub wide: i8,
    pub high: i8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal {
    /// The pixel clock is 3 GHz / divider, not 54 MHz / divider.
    pub fast: bool,
    pub divider: u16,
    pub interlaced: bool,
    /// As in `Timing`.
    pub h: [u16; 4],
    pub v: [u16; 4],
}

/// Smaller steps than this are none: next to the standard's own clock there may be a fast one that is nearly the same.
const LEAST: i32 = 3;

/// Steps nobody would see aren't offered.
const STEP: i32 = 4;

/// A divider of the fast clock as the two in a row that make it: up to 255, and 2 to 15.
pub fn split(divider: u16) -> Option<(u16, u16)> {
    (2..=15).rev().find(|by| divider.is_multiple_of(*by) && divider / by <= 255).map(|by| (divider / by, by))
}

fn round(x: f64) -> i64 {
    (if x < 0.0 { x - 0.5 } else { x + 0.5 }) as i64
}

impl Signal {
    const fn clock_khz(&self) -> u64 {
        if self.fast { 3_000_000 } else { Scart::CRYSTAL_HZ as u64 / 1000 }
    }

    const fn ns(&self, pixels: u16) -> u64 {
        pixels as u64 * self.divider as u64 * 1_000_000 / self.clock_khz()
    }

    pub const fn line_ns(&self) -> u64 {
        self.ns(self.h[3])
    }

    /// Length of a field.
    pub const fn period_ns(&self) -> u64 {
        let half_lines = self.v[3] as u64 * 2 + self.interlaced as u64;
        self.h[3] as u64 * half_lines * self.divider as u64 * 500_000 / self.clock_khz()
    }

    /// Whether a TV set for 50 and 60 Hz can take it. Others could harm it: the receiver refuses them.
    pub fn is_safe(&self) -> bool {
        let ([h0, h1, h2, h3], [v0, v1, v2, v3]) = (self.h, self.v);
        if !(160..=Scart::MAX_WIDTH).contains(&h0) || !h0.is_multiple_of(2) || !(128..=288).contains(&v0) {
            return false;
        }
        if !(h0 < h1 && h1 < h2 && h2 < h3 && v0 < v1 && v1 < v2 && v2 < v3) {
            return false;
        }
        // Line 15.0 to 16.5 kHz, field 47 to 63 Hz.
        (60_600..=66_700).contains(&self.line_ns())
            && (15_870_000..=21_280_000).contains(&self.period_ns())
            // Sync 4.7 us, blanking 10.7 to 12 us in the standards.
            && (4_000..=5_500).contains(&self.ns(h2 - h1))
            && self.ns(h3 - h0) >= 9_000
            && self.ns(h3 - h2) >= 2_000
            && (2..=6).contains(&(v2 - v1))
            && v3 - v0 >= 14
            && v3 - v2 >= 6
    }

    /// Whether only the place of the picture differs: that can change while it is shown.
    pub fn same_raster(&self, other: &Self) -> bool {
        let raster = |s: &Self| (s.fast, s.divider, s.interlaced, s.h[0], s.h[3], s.v[0], s.v[3]);
        raster(self) == raster(other)
    }
}

impl Scart {
    /// As the standard has it.
    pub const fn plain(&self) -> Signal {
        Signal { fast: false, divider: self.divider as u16, interlaced: self.interlaced, h: self.h, v: self.v }
    }

    /// The pixel clock for a width.
    fn clock(&self, wide: i32) -> (bool, u16) {
        if wide == 0 {
            return (false, self.divider as u16);
        }
        // 3000 / 54 = 500 / 9.
        let n = (500 * self.divider as i32 * (1000 + wide) + 4500) / 9000;
        // The nearest one that the hardware can divide by.
        let near = (0..n).flat_map(|by| [n - by, n + by]).find(|&n| split(n as u16).is_some());
        (true, near.unwrap_or(n) as u16)
    }

    /// Lines of a field for a height; interlaced half a line comes to them.
    fn lines(&self, high: i32) -> u16 {
        let half = self.interlaced as i64 as f64 / 2.0;
        round((self.v[3] as f64 + half) * 1000.0 / (1000 + high) as f64 - half) as u16
    }

    /// `None`: no TV set should get that.
    pub fn signal(&self, place: Place) -> Option<Signal> {
        if (place.wide, place.high) == (0, 0) {
            return self.shifted(place.x.into(), place.y.into()).map(|s| s.plain());
        }
        let old = self.plain();
        let (fast, divider) = self.clock(place.wide.into());
        let v3 = self.lines(place.high.into());
        let mut s = Signal { fast, divider, ..old };
        let us = |s: &Signal| s.divider as f64 * 1000.0 / s.clock_khz() as f64;
        let (was, is) = (us(&old), us(&s));
        // As many pixels to a line that the pictures come as often as before; an even number, as every other field starts
        // in the middle of one.
        let half_lines = |v3: u16| v3 as f64 * 2.0 + self.interlaced as i64 as f64;
        let h3 = self.h[3] as f64 * was * half_lines(self.v[3]) / half_lines(v3) / is;
        let h3 = if self.interlaced { round(h3 / 2.0) * 2 } else { round(h3) };
        let longer = h3 as f64 * is / (self.h[3] as f64 * was);
        // The middle of the picture stays: across in the same part of the line, down at the same time after the sync.
        let [h0, h1, h2, _] = self.h.map(f64::from);
        let [v0, v1, v2, _] = self.v.map(f64::from);
        let middle = ((self.h[3] as f64 - h1 + h0 / 2.0) * was + place.x as f64 * 4000.0 / 54_000.0) * longer;
        let down = (self.v[3] as f64 - v1 + v0 / 2.0 + place.y as f64) / longer;
        let h1_new = h3 - round(middle / is - h0 / 2.0);
        let v1_new = v3 as i64 - round(down - v0 / 2.0);
        let part = |x: i64| u16::try_from(x).ok();
        s.h = [self.h[0], part(h1_new)?, part(h1_new + round((h2 - h1) * was / is))?, part(h3)?];
        s.v = [self.v[0], part(v1_new)?, part(v1_new + (v2 - v1) as i64)?, v3];
        s.is_safe().then_some(s)
    }

    /// The next size that the hardware can make, wider (or taller) or the other way. `None`: this is the last one.
    pub fn stretched(&self, place: Place, across: bool, more: bool) -> Option<Place> {
        let now = i32::from(if across { place.wide } else { place.high });
        for by in if across { STEP..100 } else { 1..100 } {
            let to = if more { now + by } else { now - by };
            // What it really comes to.
            let real = if across {
                if self.clock(to) == self.clock(now) {
                    continue;
                }
                match self.clock(to) {
                    (false, _) => 0,
                    (true, n) => round((n as f64 * 9.0 / (500.0 * self.divider as f64) - 1.0) * 1000.0) as i32,
                }
            } else {
                if self.lines(to) == self.lines(now) {
                    continue;
                }
                let half = self.interlaced as i64 as f64 / 2.0;
                round(((self.v[3] as f64 + half) / (self.lines(to) as f64 + half) - 1.0) * 1000.0) as i32
            };
            // The standard's own size is always one of them, though the next to it may be nearer.
            let real = if real.signum() * now.signum() < 0 { 0 } else { real };
            if real != 0 && real.abs() < LEAST || (real > now) != more {
                continue;
            }
            let real = i8::try_from(real).ok()?;
            let to = if across { Place { wide: real, ..place } } else { Place { high: real, ..place } };
            return self.signal(to).map(|_| to);
        }
        None
    }
}

impl Mode {
    /// The signal of a mode over SCART in its place; what of the place doesn't fit this mode is left out.
    pub fn placed(self, place: Place) -> Option<Signal> {
        let Mode::Scart(s) = self else { return None };
        let only_moved = Place { wide: 0, high: 0, ..place };
        Some(s.signal(place).or_else(|| s.signal(only_moved)).unwrap_or(s.plain()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> impl Iterator<Item = (&'static str, Scart)> {
        Mode::PRESETS.into_iter().filter_map(|(name, m)| if let Mode::Scart(s) = m { Some((name, s)) } else { None })
    }

    /// Width and height on a tube, and the middle of the picture in its line and field.
    fn seen(s: &Signal) -> [f64; 4] {
        let us = s.divider as f64 * 1000.0 / s.clock_khz() as f64;
        let line = s.h[3] as f64 * us;
        [
            s.h[0] as f64 * us, s.v[0] as f64 * line,
            (s.h[3] - s.h[1]) as f64 / s.h[3] as f64 + s.h[0] as f64 / 2.0 / s.h[3] as f64,
            ((s.v[3] - s.v[1]) as f64 + s.v[0] as f64 / 2.0) * line,
        ]
    }

    #[test]
    fn every_size_is_safe_and_only_the_size_changes() {
        for (name, s) in all() {
            assert_eq!(s.signal(Place::default()), Some(s.plain()), "{name}");
            let plain = seen(&s.plain());
            let mut sizes = std::vec![Place::default()];
            // Narrower first, as that gives the lines room to become shorter.
            for (across, more) in [(true, false), (false, false), (true, true), (false, true)] {
                let mut place = if more { Place::default() } else { *sizes.last().unwrap() };
                while let Some(next) = s.stretched(place, across, more) {
                    assert_ne!(next, place);
                    place = next;
                    sizes.push(place);
                }
            }
            for place in &sizes {
                let t = s.signal(*place).unwrap();
                assert!(t.is_safe() && (!t.fast || split(t.divider).is_some()), "{name} {place:?}");
                let real = seen(&t);
                let off = |i: usize, by: i8| real[i] / plain[i] / (1.0 + by as f64 / 1000.0) - 1.0;
                assert!(off(0, place.wide).abs() < 0.0006, "{name} {place:?}: wide {}", off(0, place.wide));
                assert!(off(1, place.high).abs() < 0.0020, "{name} {place:?}: high {}", off(1, place.high));
                assert!((real[2] - plain[2]).abs() < 0.003, "{name} {place:?}: middle {real:?} {plain:?}");
                assert!((real[3] / plain[3] - 1.0).abs() < 0.007, "{name} {place:?}: middle {real:?} {plain:?}");
                let rate = t.period_ns() as f64 / s.plain().period_ns() as f64 - 1.0;
                // As near as whole pixels of a narrow mode allow.
                assert!(rate.abs() < 0.0018, "{name} {place:?}: rate {rate}");
            }
            let range = |of: fn(&Place) -> i8| (sizes.iter().map(of).min().unwrap(), sizes.iter().map(of).max().unwrap());
            std::println!("{name}: wide {:?}, high {:?}, {} sizes", range(|p| p.wide), range(|p| p.high), sizes.len());
            assert!(range(|p| p.wide).0 <= -50 && range(|p| p.high).0 <= -35 && range(|p| p.high).1 >= 5, "{name}");
        }
    }

    #[test]
    fn there_and_back() {
        for (name, s) in all() {
            for across in [true, false] {
                let less = s.stretched(Place::default(), across, false).unwrap_or_else(|| panic!("{name}"));
                assert_eq!(s.stretched(less, across, true), Some(Place::default()), "{name} {across}");
            }
        }
    }

    #[test]
    fn what_does_not_fit_a_mode_is_left_out() {
        let mode = Mode::from_name("240p60").unwrap();
        let Mode::Scart(s) = mode else { panic!() };
        assert_eq!(mode.placed(Place { x: 3, y: 1, wide: 120, high: 0 }), Some(s.shifted(3, 1).unwrap().plain()));
        assert_eq!(mode.placed(Place { x: 127, ..Place::default() }), Some(s.plain()));
        assert_eq!(Mode::Hdmi480p60.placed(Place::default()), None);
    }
}
