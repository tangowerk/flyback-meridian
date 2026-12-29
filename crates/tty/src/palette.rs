//! Colours, as 0xRRGGBB.

/// In the order of ANSI: black, red, green, brown, blue, magenta, cyan, grey, and the bright ones.
pub const VGA: [u32; 16] = [
    0x000000, 0xAA0000, 0x00AA00, 0xAA5500, 0x0000AA, 0xAA00AA, 0x00AAAA, 0xAAAAAA, 0x555555, 0xFF5555, 0x55FF55, 0xFFFF55, 0x5555FF, 0xFF55FF, 0x55FFFF, 0xFFFFFF,
];

/// In the order of the C64: black, white, red, cyan ...
pub const C64: [u32; 16] = [
    0x000000, 0xFFFFFF, 0x813338, 0x75CEC8, 0x8E3C97, 0x56AC4D, 0x2E2C9B, 0xEDF171, 0x8E5029, 0x553800, 0xC46C71, 0x4A4A4A, 0x7B7B7B, 0xA9FF9F, 0x706DEB, 0xB2B2B2,
];

const STEPS: [u32; 6] = [0, 95, 135, 175, 215, 255];

/// The 256 colours of xterm: 16, a cube of 6x6x6, and greys.
pub fn xterm(n: u8) -> u32 {
    match n as u32 {
        n @ 0..16 => VGA[n as usize],
        n @ 16..232 => STEPS[((n - 16) / 36) as usize] << 16 | STEPS[((n - 16) / 6 % 6) as usize] << 8 | STEPS[((n - 16) % 6) as usize],
        n => (8 + (n - 232) * 10) * 0x010101,
    }
}

/// The nearest of these colours.
pub fn nearest(rgb: [u8; 3], among: impl Iterator<Item = (u8, u32)>) -> u8 {
    let far = |c: u32| [16, 8, 0].iter().zip(rgb).map(|(s, v)| ((c >> s & 255) as i32 - v as i32).pow(2)).sum::<i32>();
    among.min_by_key(|(_, c)| far(*c)).map_or(0, |(n, _)| n)
}
