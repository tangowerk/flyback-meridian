//! The film's scene file (tools/scene/film/script.py makes it of a text): shots, each from its time to the next one's, with tracks of keys. Between two shots is a hard cut,
//! within one everything moves smoothly. Times are seconds of the music, so whoever asks with the samples that were heard is never beside it.
//!
//! Little endian: "LBSCENE1", shots; for each its beginning (f32) and tracks; for each track its number, values of a key, keys (u32 each), then the keys: time and values (f32).

use super::night::{self, Moon};
use super::show::Moment;
use super::stage::{Land, Mood};
use crate::math::{Camera, Place, V3, v3};
use alloc::vec::Vec;

const MAGIC: &[u8] = b"LBSCENE1";
const MOST_SHOTS: usize = 64;
const MOST_KEYS: usize = 256;
/// Radius of the world as it is seen from space: far smaller than ours, or its places would need more digits than the chip has.
const WORLD: f32 = 6000.0;
/// The sun's light without any air before it.
const NOON: [f32; 3] = [7.6, 7.2, 6.6];

macro_rules! tracks {
    ($($name:ident $text:literal $values:literal)*) => {
        /// What moves; the names and values as in the text.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Track { $($name),* }
        impl Track {
            pub const ALL: &[(Track, &str, usize)] = &[$((Track::$name, $text, $values)),*];
        }
    };
}

tracks! {
    Eye "eye" 3 To "to" 3 Angle "angle" 1 Tilt "tilt" 1 Ship "ship" 3 Roll "roll" 1 Engine "engine" 1 Air "air" 1 Cloud "cloud" 1 Exposure "exposure" 1 Contrast "contrast" 1
    Saturation "saturation" 1 Bloom "bloom" 1 Tint "tint" 3 Streaks "streaks" 1 Shown "shown" 1 Heading "heading" 1 Legs "legs" 1 Lamps "lamps" 1 Dust "dust" 3 Night "night" 1
    Stars "stars" 1 Windows "windows" 1 Planet "planet" 3 Dawn "dawn" 1 Fire "fire" 1 Rush "rush" 1 Under "under" 1 Veil "veil" 3
}

/// Time and values.
type Key = (f32, [f32; 3]);

#[derive(Clone, Debug)]
struct Keys {
    track: Track,
    /// Rising times.
    keys: Vec<Key>,
}

#[derive(Clone, Debug)]
struct Shot {
    start: f32,
    tracks: Vec<Keys>,
}

#[derive(Clone, Debug)]
pub struct Script {
    shots: Vec<Shot>,
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn word(&mut self) -> Option<u32> {
        let (word, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*word))
    }

    /// Only numbers one can calculate with.
    fn float(&mut self) -> Option<f32> {
        Some(f32::from_bits(self.word()?)).filter(|v| v.abs() <= 1e6)
    }
}

impl Script {
    /// `None`: not such a file, or a damaged one.
    pub fn read(file: &[u8]) -> Option<Self> {
        let mut r = Reader(file.strip_prefix(MAGIC)?);
        let count = r.word()? as usize;
        let mut shots: Vec<Shot> = Vec::new();
        for _ in 0..Some(count).filter(|c| (1..=MOST_SHOTS).contains(c))? {
            let (start, count) = (r.float()?, r.word()? as usize);
            if count > Track::ALL.len() || shots.last().is_some_and(|s| s.start >= start) {
                return None;
            }
            let mut tracks = Vec::new();
            for _ in 0..count {
                let &(track, _, values) = Track::ALL.get(r.word()? as usize)?;
                let (has, keys) = (r.word()? as usize, r.word()? as usize);
                if has != values || !(1..=MOST_KEYS).contains(&keys) {
                    return None;
                }
                let mut out: Vec<Key> = Vec::new();
                for _ in 0..keys {
                    let (time, mut value) = (r.float()?, [0.0; 3]);
                    for v in &mut value[..values] {
                        *v = r.float()?;
                    }
                    if out.last().is_some_and(|(last, _)| *last >= time) {
                        return None;
                    }
                    out.push((time, value));
                }
                tracks.push(Keys { track, keys: out });
            }
            // A shot nobody can look at isn't one.
            if ![Track::Eye, Track::To].iter().all(|t| tracks.iter().any(|k| k.track == *t)) {
                return None;
            }
            shots.push(Shot { start, tracks });
        }
        Some(Self { shots })
    }

    /// When the first shot begins.
    pub fn start(&self) -> f32 {
        self.shots.first().map_or(0.0, |s| s.start)
    }

    /// Which shot there is at a time: a change is a cut.
    pub fn shot(&self, seconds: f32) -> usize {
        self.shots.iter().rposition(|s| s.start <= seconds).unwrap_or(0)
    }

    /// What there is to see at a time; `mood` and `land`: all that no track says.
    pub fn at(&self, seconds: f32, mood: &Mood, land: &Land, moon: Option<&Moon>) -> Moment {
        let shot = &self.shots[self.shot(seconds)];
        let find = |track: Track| shot.tracks.iter().find(|k| k.track == track);
        let get = |track: Track, usual: f32| find(track).map_or(usual, |k| k.at(seconds)[0]);
        let place = |track: Track| find(track).map(|k| V3::from(k.at(seconds)));
        let (eye, mut to) = (place(Track::Eye).unwrap_or(V3::ZERO), place(Track::To).unwrap_or(V3::ZERO));
        if (to - eye).length() < 0.01 {
            to = eye + v3(1.0, 0.0, 0.0);
        }
        let mut camera = Camera::looking(eye, to, get(Track::Angle, 43.0).clamp(5.0, 120.0).to_radians(), 0.5);
        camera.place = Place::along(eye, to - eye, get(Track::Tilt, 0.0).to_radians());
        // The ship points to where it flies. The slower it is, the more level it stays: it sinks onto a pad, it doesn't dive. `heading` says where to when it has stopped.
        let ship = find(Track::Ship).map(|k| {
            let ahead = k.speed(seconds);
            let along = libm::sqrtf(ahead.x * ahead.x + ahead.z * ahead.z);
            let climb = if along > 0.05 { (ahead.y / along).clamp(-0.5, 0.5) * (along / 120.0).min(1.0) } else { 0.0 };
            let own = if along > 0.05 { libm::atan2f(ahead.x, -ahead.z).to_degrees() } else { 90.0 };
            let heading = get(Track::Heading, own).to_radians();
            Place::along(k.at(seconds).into(), v3(libm::sinf(heading), climb, -libm::cosf(heading)), get(Track::Roll, 0.0).to_radians())
        });
        let mut mood = *mood;
        mood.air = get(Track::Air, mood.air);
        mood.cloud = get(Track::Cloud, mood.cloud);
        mood.streaks = get(Track::Streaks, mood.streaks);
        mood.glow[2] = get(Track::Dawn, 1000.0);
        mood.stars = get(Track::Stars, mood.stars).clamp(0.0, 100.0);
        mood.windows = get(Track::Windows, mood.windows).clamp(0.0, 100.0);
        mood.glow[3] = get(Track::Under, 0.0).clamp(0.0, 100.0);
        if let Some(moon) = moon {
            night::evening(&mut mood, moon, get(Track::Night, 0.0).clamp(0.0, 1.0));
        }
        mood.lamps = get(Track::Lamps, mood.lamps).clamp(0.0, 100.0);
        // Its only key says where the ship stands, and from when on.
        let dust = find(Track::Dust).and_then(|k| k.keys.first()).map(|(time, at)| (V3::from(*at), seconds - time));
        mood.shown = get(Track::Shown, mood.shown).clamp(0.0, 1.0);
        mood.veil = find(Track::Veil).map_or(mood.veil, |k| k.at(seconds).map(|v| v.clamp(0.0, 1.0)));
        mood.glow[1] = get(Track::Engine, mood.glow[1]);
        for (value, track) in mood.grade.iter_mut().zip([Track::Exposure, Track::Contrast, Track::Saturation, Track::Bloom]) {
            *value = get(track, *value);
        }
        if let Some(tint) = find(Track::Tint) {
            mood.tint = tint.at(seconds);
        }
        let planet = place(Track::Planet).map_or([0.0; 4], |p| [p.x, p.y, p.z, WORLD]);
        let [fire, rush] = [Track::Fire, Track::Rush].map(|t| get(t, 0.0).clamp(0.0, 1.0));
        if planet[3] > 0.0 {
            // Outside there is no evening.
            mood.sun = NOON;
        }
        Moment { camera, seconds, mood, land: Land { planet, ..*land }, ship, fire, rush, legs: get(Track::Legs, 0.0).clamp(0.0, 1.0), dust }
    }
}

impl Keys {
    /// The key before a time, and how fast the value changes at a key: so that there is no jerk, and it stands still at the ends only if two keys say so.
    fn slope(&self, i: usize) -> [f32; 3] {
        let (before, behind) = (i.saturating_sub(1), (i + 1).min(self.keys.len() - 1));
        let ((ta, a), (tb, b)) = (self.keys[before], self.keys[behind]);
        core::array::from_fn(|n| if tb > ta { (b[n] - a[n]) / (tb - ta) } else { 0.0 })
    }

    fn at(&self, seconds: f32) -> [f32; 3] {
        let after = self.keys.partition_point(|(t, _)| *t <= seconds);
        let (Some(before), Some(&(tb, b))) = (after.checked_sub(1), self.keys.get(after)) else { return self.keys[after.saturating_sub(1)].1 };
        let (ta, a) = self.keys[before];
        let (long, t) = (tb - ta, (seconds - ta) / (tb - ta));
        let (from, to) = (self.slope(before), self.slope(after));
        // Hermite: through both keys with the speed at each.
        let (t2, t3) = (t * t, t * t * t);
        core::array::from_fn(|n| (2.0 * t3 - 3.0 * t2 + 1.0) * a[n] + (t3 - 2.0 * t2 + t) * long * from[n] + (3.0 * t2 - 2.0 * t3) * b[n] + (t3 - t2) * long * to[n])
    }

    /// Change for each second.
    fn speed(&self, seconds: f32) -> V3 {
        const STEP: f32 = 0.05;
        (V3::from(self.at(seconds + STEP)) - V3::from(self.at(seconds - STEP))) * (0.5 / STEP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Number and keys.
    type Tracks<'a> = &'a [(u32, &'a [&'a [f32]])];

    fn file(shots: &[(f32, Tracks)]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend((shots.len() as u32).to_le_bytes());
        for (start, tracks) in shots {
            out.extend(start.to_le_bytes());
            out.extend((tracks.len() as u32).to_le_bytes());
            for (track, keys) in *tracks {
                out.extend([*track, keys[0].len() as u32 - 1, keys.len() as u32].map(u32::to_le_bytes).concat());
                keys.iter().flat_map(|k| k.iter()).for_each(|v| out.extend(v.to_le_bytes()));
            }
        }
        out
    }

    fn mood() -> Mood {
        Mood {
            to_sun: V3::UP, sun: [1.0; 3], night: 0.0, sky: [1.0; 3], air: 0.5, zenith: [0.0; 3], cloud: 1.0, sea: [0.0; 3], calm: 1.0, glow: [1.0; 4], windows: 0.0, lamps: 0.0, stars: 0.0,
            grade: [0.5, 0.4, 1.4, 0.2], tint: [1.0; 3], streaks: 0.1, shadows: [0.0; 3], shown: 1.0, veil: [0.0; 3], six_bits: false,
        }
    }

    fn two() -> Vec<u8> {
        let eye: &[&[f32]] = &[&[10.0, 0.0, 100.0, 0.0], &[12.0, 200.0, 100.0, 0.0], &[14.0, 400.0, 100.0, 0.0]];
        let to: &[&[f32]] = &[&[10.0, 0.0, 100.0, -500.0]];
        let ship: &[&[f32]] = &[&[10.0, 0.0, 90.0, -80.0], &[14.0, 0.0, 90.0, -480.0]];
        file(&[(10.0, &[(0, eye), (1, to), (4, ship)]), (14.0, &[(0, to), (1, eye), (15, &[&[14.0, 0.0], &[15.0, 1.0]])])])
    }

    #[test]
    fn it_goes_through_its_keys_without_a_jerk() {
        let script = Script::read(&two()).unwrap();
        let (mood, land) = (mood(), Land::default());
        let eye = |t: f32| script.at(t, &mood, &land, None).camera.place.at;
        assert!((eye(12.0).x - 200.0).abs() < 0.01 && (eye(11.0).x - 100.0).abs() < 1.0);
        for i in 1..190 {
            let t = 10.0 + i as f32 * 0.02;
            let (a, b) = ((eye(t + 0.02) - eye(t)).length(), (eye(t) - eye(t - 0.02)).length());
            assert!((a - b).abs() < 0.05, "at {t}: {b} then {a}");
        }
        // The ship looks to where it flies: north is -z, and so is its own.
        let ship = script.at(12.0, &mood, &land, None).ship.unwrap();
        assert!((-ship.z).dot(v3(0.0, 0.0, -1.0)) > 0.99);
    }

    #[test]
    fn it_sinks_level() {
        let ship: &[&[f32]] = &[&[0.0, 0.0, 90.0, 0.0], &[4.0, 4.0, 10.0, 0.0]];
        let still: &[&[f32]] = &[&[0.0, 0.0, 0.0, 0.0]];
        let script = Script::read(&file(&[(0.0, &[(0, still), (1, ship), (4, ship), (16, &[&[0.0, 180.0]])])])).unwrap();
        let place = script.at(2.0, &mood(), &Land::default(), None).ship.unwrap();
        // By the compass to the south, and hardly down.
        assert!((-place.z).z > 0.99 && place.z.y.abs() < 0.05);
    }

    #[test]
    fn a_cut_is_a_cut() {
        let script = Script::read(&two()).unwrap();
        assert_eq!([9.0, 10.0, 13.99, 14.0, 99.0].map(|t| script.shot(t)), [0, 0, 0, 1, 1]);
        let (mood, land) = (mood(), Land::default());
        assert!(script.at(14.0, &mood, &land, None).ship.is_none() && script.at(14.0, &mood, &land, None).mood.shown < 0.01);
        // Before the first and behind the last key it stays as it is.
        assert_eq!(script.at(-5.0, &mood, &land, None).camera.place.at, script.at(10.0, &mood, &land, None).camera.place.at);
    }

    #[test]
    fn a_damaged_file_never_panics() {
        let good = two();
        assert!((0..good.len()).all(|n| Script::read(&good[..n]).is_none()));
        for at in 0..good.len() {
            for with in [0, 1, 0x7F, 0x80, 0xFF] {
                let mut bad = good.clone();
                bad[at] = with;
                if let Some(script) = Script::read(&bad) {
                    for t in [-1.0, 10.0, 11.3, 14.0, 1e9] {
                        let m = script.at(t, &mood(), &Land::default(), None);
                        assert!(m.camera.place.at.x.is_finite() && m.camera.tall.is_finite());
                    }
                }
            }
        }
    }

    /// The tool knows the same tracks in the same order.
    #[test]
    fn tracks_are_those_of_the_tool() {
        let tool = include_str!("../../../../tools/scene/film/script.py");
        let line = tool.lines().find_map(|l| l.strip_prefix("TRACKS = \"")).unwrap().trim_end_matches('"');
        assert_eq!(line, Track::ALL.iter().map(|(_, n, v)| format!("{n}:{v}")).collect::<Vec<_>>().join(" "));
    }
}
