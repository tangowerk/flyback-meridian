//! A picture without an effect and without the graphics chip.

/// Draws line `y` of a screen of `screen` pixels, 16:9, with a 4:3 picture in the middle, black beside it. `line` gives a line of
/// the picture; `buffer` holds one.
pub fn plain(picture: (usize, usize), screen: (usize, usize), y: usize, out: &mut [u32], buffer: &mut [u32], line: impl FnOnce(usize, &mut [u32])) {
    const OPAQUE: u32 = 0xFF00_0000;
    let width = screen.0 * 3 / 4;
    let left = (screen.0 - width) / 2;
    let buffer = &mut buffer[..picture.0];
    line((2 * y + 1) * picture.1 / (2 * screen.1), buffer);
    out.fill(OPAQUE);
    // 16 bits behind the point.
    let step = (picture.0 << 16) / width;
    for (i, p) in out[left..left + width].iter_mut().enumerate() {
        *p = buffer[(i * step + step / 2) >> 16] | OPAQUE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_the_middle() {
        for screen in [(720, 480), (720, 576), (1280, 720)] {
            for picture in [(384, 272), (256, 240), (720, 576)] {
                let (mut out, mut buffer) = (vec![0; screen.0], [0; 768]);
                plain(picture, screen, screen.1 - 1, &mut out, &mut buffer, |y, line| {
                    assert_eq!(y, picture.1 - 1);
                    line.iter_mut().enumerate().for_each(|(x, p)| *p = x as u32 + 1);
                });
                let left = screen.0 / 8;
                assert_eq!((out[left - 1], out[left], out[screen.0 - left]), (0xFF00_0000, 0xFF00_0001, 0xFF00_0000));
                assert_eq!(out[screen.0 - left - 1] & 0xFFFF, picture.0 as u32);
            }
        }
    }
}
