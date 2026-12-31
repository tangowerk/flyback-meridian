//! Place and size of a mode's picture, and what a PC does to its own, as numbers that somebody types. The pages (menu.rs) go there step by step.

use alloc::{format, string::String};
use luneo_beam_home::{PLACE, SHAPE};
use luneo_beam_proto::{Place, Scart, Shape};

/// As `PLACE` names them.
pub fn numbers(p: Place) -> [i16; 4] {
    [p.x, p.y, p.wide, p.high].map(i16::from)
}

/// The same for `SHAPE`.
pub fn shape_numbers(s: Shape) -> [i16; 8] {
    let bends = [s.pincushion, s.trapezoid, s.slant, s.bow].map(i16::from);
    let [left, right, top, bottom] = [s.left, s.right, s.top, s.bottom].map(i16::from);
    [left, right, top, bottom, bends[0], bends[1], bends[2], bends[3]]
}

fn place([x, y, wide, high]: [i16; 4]) -> Option<Place> {
    let part = |v: i16| i8::try_from(v).ok();
    Some(Place { x: part(x)?, y: part(y)?, wide: part(wide)?, high: part(high)? })
}

/// How much more `a` is than `b`, in thousandths. Calculated as there: what is half of one has to come out the same.
fn more(a: f64, b: f64) -> i32 {
    let by = (a / b - 1.0) * 1000.0;
    (if by < 0.0 { by - 0.5 } else { by + 0.5 }) as i32
}

/// The place with the size that the hardware really makes of it, as `Scart::stretched` has it. `None`: no TV set should get that.
fn real(s: &Scart, to: [i16; 4]) -> Option<Place> {
    /// Less is none, as there.
    const LEAST: i32 = 3;
    let size = |v: i32| i16::try_from(if v.abs() < LEAST { 0 } else { v }).ok();
    let t = s.signal(place(to)?)?;
    let wide = if t.fast { more(t.divider as f64 * 9.0, 500.0 * s.divider as f64) } else { 0 };
    let half = s.interlaced as i32 as f64 / 2.0;
    let high = more(s.v[3] as f64 + half, t.v[3] as f64 + half);
    let is = place([to[0], to[1], size(wide)?, size(high)?])?;
    s.signal(is).map(|_| is)
}

/// What comes of this, or why it can't be. `now`: how it is.
pub fn fit(s: &Scart, now: Place, to: [i16; 4]) -> Result<Place, String> {
    if let Some(is) = real(s, to) {
        return Ok(is);
    }
    let now = numbers(now);
    // Whose fault it is: how far each could go, with the others as they shall be, or else as they are.
    for others in [to, now] {
        for i in (0..4).filter(|i| to[*i] != now[*i]) {
            let step = if to[i] > now[i] { -1 } else { 1 };
            let mut most = others;
            most[i] = to[i].clamp(-128, 127);
            while real(s, most).is_none() && most[i] != now[i] {
                most[i] += step;
            }
            if real(s, most).is_some() {
                return Err(format!("{} goes no further than {}", PLACE[i], if i < 2 { format!("{:+}", most[i]) } else { percent(most[i]) }));
            }
        }
    }
    Err("no TV set should get that".into())
}

/// The same for what a PC does.
pub fn fit_shape(size: (usize, usize), to: [i16; 8]) -> Result<Shape, String> {
    let side = |i: usize| to[i].clamp(0, 255) as u8;
    let bend = |i: usize| to[i].clamp(-127, 127) as i8;
    let is = Shape { left: side(0), right: side(1), top: side(2), bottom: side(3), pincushion: bend(4), trapezoid: bend(5), slant: bend(6), bow: bend(7) }.limited(size);
    match shape_numbers(is).iter().zip(to).position(|(is, to)| *is != to) {
        Some(i) => Err(format!("{} goes no further than {}", SHAPE[i], shape_numbers(is)[i])),
        None => Ok(is),
    }
}

/// A size as people read it.
pub fn percent(by: i16) -> String {
    format!("{}{}.{}%", if by < 0 { '-' } else { '+' }, by.unsigned_abs() / 10, by.unsigned_abs() % 10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use luneo_beam_proto::Mode;
    use std::vec::Vec;

    fn all() -> impl Iterator<Item = (&'static str, Scart)> {
        Mode::PRESETS.into_iter().chain(crate::Settings::default().made()).filter_map(|(name, m)| if let Mode::Scart(s) = m { Some((name, s)) } else { None })
    }

    /// Whatever the page reaches with the arrows can be typed, and typed again: a script brings back what it has read.
    #[test]
    fn what_the_page_makes_can_be_typed() {
        for (name, s) in all() {
            let mut places = Vec::from([Place { x: 2, y: -1, ..Place::default() }]);
            for (across, more) in [(true, false), (false, false), (true, true), (false, true)] {
                let mut at = places[if more { 0 } else { places.len() - 1 }];
                while let Some(next) = s.stretched(at, across, more) {
                    at = next;
                    places.push(at);
                }
            }
            assert!(places.len() > 10, "{name}");
            for p in places {
                assert_eq!(fit(&s, Place::default(), numbers(p)), Ok(p), "{name}");
            }
            // And any number comes to one that stays as it is.
            for by in -127..=127 {
                for to in [[0, 0, by, 0], [0, 0, 0, by], [0, 0, -40, by], [by, 0, 0, 0], [0, by, 0, 0]] {
                    if let Ok(p) = fit(&s, Place::default(), to) {
                        assert_eq!(fit(&s, Place::default(), numbers(p)), Ok(p), "{name} {to:?}");
                        assert!(numbers(p).iter().zip(to).all(|(is, to)| (is - to).abs() <= 6), "{name} {to:?} {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn says_how_far_it_goes() {
        let Some(Mode::Scart(s)) = Mode::from_name("576i50") else { panic!() };
        let now = Place { x: 1, ..Place::default() };
        for (i, name) in PLACE.iter().enumerate() {
            for far in [i16::MIN, -128, 127, i16::MAX] {
                let mut to = numbers(now);
                to[i] = far;
                // Some are as narrow as a number can say.
                let Err(why) = fit(&s, now, to) else {
                    assert!(i == 2 && far == -128);
                    continue;
                };
                let most = why.strip_prefix(&format!("{name} goes no further than ")).unwrap_or_else(|| panic!("{why}"));
                // That is one that it takes.
                let number = most.trim_end_matches('%').parse::<f64>().unwrap();
                to[i] = if i < 2 { number as i16 } else { (number * 10.0).round() as i16 };
                assert!(to[i] != numbers(now)[i] && to[i].signum() == far.signum() && fit(&s, now, to).is_ok(), "{why}");
            }
        }
        // Both are too much, and one is, but only with the other.
        assert!(fit(&s, now, [900, 900, 900, 900]).unwrap_err().starts_with("x goes"));
        assert!(fit(&s, now, [1, 0, 0, -50]).unwrap_err().starts_with("height goes"));
        assert!(fit(&s, now, [1, 0, -60, -50]).is_ok());
    }

    #[test]
    fn shapes_have_limits() {
        let to = [144, 0, 115, 3, -80, 80, 0, -1];
        assert_eq!(fit_shape((720, 576), to).map(shape_numbers), Ok(to));
        assert_eq!(fit_shape((720, 576), [145, 0, 0, 0, 0, 0, 0, 0]).unwrap_err(), "left goes no further than 144");
        assert_eq!(fit_shape((720, 576), [0, -1, 0, 0, 0, 0, 0, 0]).unwrap_err(), "right goes no further than 0");
        assert_eq!(fit_shape((720, 576), [0, 0, 0, 0, 0, 0, i16::MIN, 0]).unwrap_err(), "slant goes no further than -80");
    }
}
