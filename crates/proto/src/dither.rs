//! From 8 to 6 bits per colour, for outputs that only take the upper 6.

/// Added before the lower 2 bits are cut off. Four neighbours together keep the exact brightness.
const THRESHOLDS: [[u8; 2]; 2] = [[0, 2], [3, 1]];

/// Prepares a line of 0x00RRGGBB pixels whose lower 2 bits per colour will be lost. The pattern stands still, and in
/// interlaced modes each field has a whole one, or the picture would flicker.
pub fn dither(line: &mut [u32], y: usize, interlaced: bool) {
    let row = THRESHOLDS[(y >> interlaced as usize) & 1];
    // Green, the brightest, the other way round than red and blue: that hides the pattern.
    let add: [u8; 16] = core::array::from_fn(|i| {
        let t = row[i / 4 % 2];
        [3 - t, t, 3 - t, 0][i % 4]
    });
    add_bytes(luneo_beam_memory::bytes(line), &add);
}

/// As bytes one instruction does it for four pixels, but only if the compiler doesn't know the numbers: then it takes every byte alone, to leave
/// out those that get 0.
#[inline(never)]
fn add_bytes(line: &mut [u8], add: &[u8; 16]) {
    let (fours, rest) = line.as_chunks_mut::<16>();
    for four in fours {
        for (byte, add) in four.iter_mut().zip(add) {
            *byte = byte.saturating_add(*add);
        }
    }
    rest.iter_mut().zip(add).for_each(|(byte, add)| *byte = byte.saturating_add(*add));
}

/// Whether both lines get the same pattern.
pub fn dithers_alike(a: usize, b: usize, interlaced: bool) -> bool {
    (a ^ b) >> interlaced as usize & 1 == 0
}
