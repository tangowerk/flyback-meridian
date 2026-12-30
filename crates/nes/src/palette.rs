//! What the picture unit's 64 colours look like. It makes the signal of a TV set directly: a colour is two voltages that take turns, twelve
//! half clocks a round, and when they do is the hue. Here that signal is made and taken apart as a TV set does it.

use crate::Region;

/// Voltages of the four rows, low and high; black is 0.518 V below which nothing is seen, white 1.962 V.
const LOW: [f32; 4] = [0.350, 0.518, 0.962, 1.550];
const HIGH: [f32; 4] = [1.094, 1.506, 1.962, 1.962];
const BLACK: f32 = 0.518;
const WHITE: f32 = 1.962;
/// What one of the emphasis bits leaves of the signal during its half of a round.
const LESS: f32 = 0.746;

/// How the TV set is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// As the standard says.
    Neutral,
    /// A tube with a warmer white and the hue some degrees towards red, as many were set at home.
    Warm,
}

/// Every colour, 0x00RRGGBB, by its number and then the three bits of emphasis.
pub fn colours(region: Region, look: Look) -> [u32; 512] {
    core::array::from_fn(|i| colour(i, region, look))
}

fn colour(i: usize, region: Region, look: Look) -> u32 {
    let (hue, row, mut emphasis) = (i & 15, i >> 4 & 3, i >> 6);
    if region != Region::Ntsc {
        // Red and green are swapped.
        emphasis = emphasis & 4 | emphasis >> 1 & 1 | emphasis << 1 & 2;
    }
    let (low, high) = match hue {
        0 => (HIGH[row], HIGH[row]),
        1..=12 => (LOW[row], HIGH[row]),
        13 => (LOW[row], LOW[row]),
        _ => (BLACK, BLACK),
    };
    // Whether a hue's high half is there in this twelfth of a round.
    let is_high = |hue: usize, at: usize| (hue + 8 + at) % 12 < 6;
    let (turn, full) = if look == Look::Warm { (6.0, 0.88) } else { (0.0, 0.82) };
    let (mut y, mut i_part, mut q_part) = (0.0f32, 0.0f32, 0.0f32);
    for at in 0..12 {
        let mut volt = if is_high(hue, at) { high } else { low };
        if hue < 14 && [(0, 0), (1, 4), (2, 8)].iter().any(|(bit, of)| emphasis >> bit & 1 != 0 && is_high(*of, at)) {
            volt *= LESS;
        }
        let level = (volt - BLACK) / (WHITE - BLACK);
        // The burst is where hue 8 is, and arrives a little late; I and Q are 33 degrees off its axes.
        let angle = core::f32::consts::PI * (at as f32 / 6.0 + (3.0 - turn) / 180.0);
        y += level / 12.0;
        i_part += level * libm::cosf(angle) / 6.0;
        q_part += level * libm::sinf(angle) / 6.0;
    }
    let (i, q) = (i_part * full, q_part * full);
    let rgb = [y + 0.956 * i + 0.621 * q, y - 0.272 * i - 0.647 * q, y - 1.105 * i + 1.702 * q];
    let white = if look == Look::Warm { [1.0, 0.965, 0.89] } else { [1.0; 3] };
    let mut all = 0;
    for (part, white) in rgb.into_iter().zip(white) {
        all = all << 8 | (part.clamp(0.0, 1.0) * white * 255.0 + 0.5) as u32;
    }
    all
}
