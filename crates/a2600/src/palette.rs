//! What the 128 colours look like: eight steps of light, and a hue that is the time by which the colour's wave comes later than the sign for it at the
//! beginning of each line. Here each is taken apart again as a TV set does it.

use core::f32::consts::PI;

/// Which console: the same program has other colours on each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colours {
    #[default]
    Ntsc,
    Pal,
    /// It only has the eight steps of light, and each is a colour.
    Secam,
}

/// The steps of light, as seen on a screen.
const LIGHT: [f32; 8] = [0.0, 0.27, 0.42, 0.55, 0.66, 0.76, 0.85, 0.94];
/// Degrees of the first hue, and from one to the next.
const NTSC: (f32, f32) = (172.0, 26.0);
/// PAL has every second one on the other side.
const PAL: (f32, f32, f32) = (155.0, 209.0, 27.0);
/// How strong a colour is.
const FULL: f32 = 0.24;

/// By the upper seven bits of a colour, 0x00RRGGBB.
pub fn colours(of: Colours) -> [u32; 128] {
    core::array::from_fn(|i| {
        let (hue, light) = (i >> 3, i & 7);
        let angle = match of {
            Colours::Secam => return [0, 0x2121FF, 0xF03C79, 0xFF50FF, 0x7FFF00, 0x7FFFFF, 0xFFFF3F, 0xFFFFFF][light],
            Colours::Ntsc => (hue > 0).then_some(NTSC.0 - NTSC.1 * (hue as f32 - 1.0)),
            Colours::Pal => (2..14).contains(&hue).then(|| if hue & 1 == 0 { PAL.0 - PAL.2 * ((hue - 2) / 2) as f32 } else { PAL.1 + PAL.2 * ((hue - 3) / 2) as f32 }),
        };
        // Black has a colour, too, if it isn't grey: a dark one.
        let y = if angle.is_some() && light == 0 { 0.13 } else { LIGHT[light] };
        let (u, v) = angle.map_or((0.0, 0.0), |a| (FULL * libm::cosf(a * PI / 180.0), FULL * libm::sinf(a * PI / 180.0)));
        let rgb = [y + 1.140 * v, y - 0.395 * u - 0.581 * v, y + 2.032 * u];
        rgb.iter().fold(0, |all, part| all << 8 | (part.clamp(0.0, 1.0) * 255.0 + 0.5) as u32)
    })
}
