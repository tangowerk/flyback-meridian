//! Lettering: lines of a texture (tools/scene/film/words.py sets them) that come and go over the picture.

use alloc::vec::Vec;

/// Bytes of a line in the file: from when to when (seconds of the music); left, upper edge, width and height in the picture, then in the texture, each from 0 to 1; how much they shine; how dark, if it is only a shade behind others. f32.
const LINE: usize = 48;
const MOST: usize = 256;
/// Seconds they take to come and to go.
const FADE: f32 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Line {
    from: f32,
    until: f32,
    places: [f32; 8],
    shine: f32,
    shade: f32,
}

/// `None`: damaged.
pub(super) fn read(content: &[u8]) -> Option<Vec<Line>> {
    let (count, lines) = content.split_first_chunk::<4>()?;
    let count = u32::from_le_bytes(*count) as usize;
    if count > MOST || lines.len() != count * LINE {
        return None;
    }
    lines.as_chunks::<LINE>().0.iter().map(|line| {
        let mut v = [0.0; 12];
        for (to, bytes) in v.iter_mut().zip(line.as_chunks::<4>().0) {
            *to = Some(f32::from_le_bytes(*bytes)).filter(|v| v.abs() <= 1e5)?;
        }
        let places = *v[2..].first_chunk::<8>()?;
        // Beside the picture is allowed, much larger than it isn't.
        places.iter().all(|p| p.abs() <= 2.0).then_some(Line { from: v[0], until: v[1], places, shine: v[10].clamp(0.0, 1.0), shade: v[11].clamp(0.0, 1.0) })
    }).collect()
}

impl Line {
    /// Bytes for the chip, if it can be seen at this time. `down`: as in `Camera`.
    pub(super) fn shown(&self, seconds: f32, down: f32) -> Option<[u8; LINE]> {
        let much = ((seconds - self.from) / FADE).min((self.until - seconds) / FADE).min(1.0);
        // `min` leaves out what isn't a number.
        if much <= 0.0 || !seconds.is_finite() {
            return None;
        }
        let mut out = [0; LINE];
        let mut places = self.places;
        places[1] += down;
        for (to, v) in out.as_chunks_mut::<4>().0.iter_mut().zip(places.into_iter().chain([much * much * (3.0 - 2.0 * much), self.shine, self.shade])) {
            *to = v.to_le_bytes();
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_come_and_go() {
        let values = [10.0f32, 20.0, 0.1, 0.2, 0.3, 0.05, 0.0, 0.5, 0.3, 0.05, 0.0, 0.0];
        let mut file = 1u32.to_le_bytes().to_vec();
        file.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        let line = read(&file).unwrap()[0];
        assert!(line.shown(9.9, 0.0).is_none() && line.shown(20.1, 0.0).is_none() && line.shown(f32::NAN, 0.0).is_none());
        let bytes = line.shown(15.0, 0.01).unwrap();
        let at = |i: usize| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        assert!(at(0) == 0.1 && (at(1) - 0.21).abs() < 1e-6 && at(8) == 1.0);
        // Damaged: too short, too many, not a number.
        assert!(read(&file[..40]).is_none() && read(&[255; 52]).is_none() && read(&[]).is_none());
        file[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(read(&file).is_none());
    }
}
