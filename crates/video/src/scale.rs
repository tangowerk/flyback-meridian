//! From the pixels of a machine to those of the video, in the shape of a TV set: as if each pixel was a rectangle with sharp edges, and each of
//! the video's shows how much of which ones it covers. The same as a large whole number first and then smoothly down.

/// The part of an axis that goes to one pixel: the first source and the weights from there on, together ONE.
type Part = (usize, Vec<u32>);
const BITS: u32 = 12;
const ONE: u32 = 1 << BITS;

pub struct Scaler {
    source: (usize, usize),
    /// In the video: where the picture begins and how large it is.
    pub place: (usize, usize),
    pub size: (usize, usize),
    canvas: (usize, usize),
    across: Vec<Part>,
    down: Vec<Part>,
    /// Source lines that are scaled across already.
    lines: Vec<Vec<u16>>,
}

fn parts(from: usize, to: usize) -> Vec<Part> {
    let step = from as f64 / to as f64;
    (0..to).map(|i| {
        let (a, b) = (i as f64 * step, (i + 1) as f64 * step);
        let first = a as usize;
        // Rounding must not begin a source for nothing.
        let last = ((b - 1e-9) as usize).clamp(first, from - 1);
        let covers = |n: usize| (b.min(n as f64 + 1.0) - a.max(n as f64)).max(0.0) / step;
        let mut weights: Vec<u32> = (first..=last).map(|n| (covers(n) * ONE as f64).round() as u32).collect();
        let sum: u32 = weights.iter().sum();
        let largest = weights.iter_mut().max().expect("at least one");
        *largest = *largest + ONE - sum;
        (first, weights)
    }).collect()
}

/// Where a picture lies in the video: as wide (in ten thousandths of a screen of 4:3) and as high as it is on such a screen, or on one of 16:9.
pub fn place(canvas: (usize, usize), wide: u16, high: u16) -> [usize; 4] {
    let (w, h) = (canvas.0 as f64, canvas.1 as f64);
    let (wide, high) = (wide as f64 / 1e4, high as f64 / 1e4);
    let shape = 4.0 / 3.0 * wide / high;
    // On a wide screen its height is that of the screen, too.
    let (screen, wide, high) = if is_wide(shape) { (16.0 / 9.0, 1.0, 1.0) } else { (4.0 / 3.0, wide, high) };
    let (sw, sh) = if w / h > screen { (h * screen, h) } else { (w, w / screen) };
    let size = |x: f64, most: usize| (x.round() as usize).clamp(1, most);
    let (width, height) = (size(sw * wide, canvas.0), size(sh * high, canvas.1));
    [(canvas.0 - width) / 2, (canvas.1 - height) / 2, width, height]
}

pub fn is_wide(shape: f64) -> bool {
    shape > 1.7
}

impl Scaler {
    pub fn new(source: (usize, usize), canvas: (usize, usize), wide: u16, high: u16) -> Self {
        let [x, y, width, height] = place(canvas, wide, high);
        Self { source, place: (x, y), size: (width, height), canvas, across: parts(source.0, width), down: parts(source.1, height), lines: vec![vec![0; width * 3]; source.1] }
    }

    /// `out`: the whole video picture, three bytes a pixel, black around this one.
    pub fn scale(&mut self, pixels: &[u32], out: &mut [u8]) {
        let (width, _) = self.source;
        for (line, to) in pixels.chunks(width).zip(&mut self.lines) {
            for ((first, weights), to) in self.across.iter().zip(to.as_chunks_mut::<3>().0) {
                let mut sum = [0u32; 3];
                for (p, weight) in line[*first..].iter().zip(weights) {
                    let [b, g, r, _] = p.to_le_bytes();
                    [r, g, b].iter().zip(&mut sum).for_each(|(c, sum)| *sum += *c as u32 * weight);
                }
                // Four bits more than they had, for the second time.
                *to = sum.map(|s| (s >> (BITS - 4)) as u16);
            }
        }
        out.fill(0);
        let row = self.canvas.0 * 3;
        let mut sums = vec![0u32; self.size.0 * 3];
        for (y, (first, weights)) in self.down.iter().enumerate() {
            sums.fill(1 << (BITS + 3));
            for (line, weight) in self.lines[*first..].iter().zip(weights) {
                sums.iter_mut().zip(line).for_each(|(sum, c)| *sum += *c as u32 * weight);
            }
            let to = &mut out[(self.place.1 + y) * row + self.place.0 * 3..][..self.size.0 * 3];
            to.iter_mut().zip(&sums).for_each(|(to, sum)| *to = (sum >> (BITS + 4)) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_stay_sharp() {
        let pixels: Vec<u32> = (0..12).map(|i| i * 0x10_0503).collect();
        let mut scaler = Scaler::new((4, 3), (16, 12), 10_000, 10_000);
        let mut out = vec![9; 16 * 12 * 3];
        scaler.scale(&pixels, &mut out);
        for y in 0..12 {
            for x in 0..16 {
                let [_, r, g, b] = pixels[y / 4 * 4 + x / 4].to_be_bytes();
                assert_eq!(out[(y * 16 + x) * 3..][..3], [r, g, b]);
            }
        }
    }

    #[test]
    fn nothing_gets_brighter_or_darker() {
        for (from, to) in [(576, 1080), (240, 1080), (403, 1390), (1280, 1440), (720, 100), (5, 7)] {
            let all = parts(from, to);
            assert_eq!(all.len(), to);
            assert!(all.iter().all(|(first, w)| w.iter().sum::<u32>() == ONE && first + w.len() <= from));
            // Every source gets its share.
            let mut shares = vec![0.0; from];
            all.iter().for_each(|(first, w)| w.iter().enumerate().for_each(|(i, w)| shares[first + i] += *w as f64 / ONE as f64 * from as f64 / to as f64));
            assert!(shares.iter().all(|s| (s - 1.0).abs() < 0.02), "{from} to {to}");
        }
        let mut scaler = Scaler::new((403, 284), (1440, 1080), 9_000, 9_861);
        let mut out = vec![0; 1440 * 1080 * 3];
        scaler.scale(&vec![0xFF_80_01; 403 * 284], &mut out);
        let at = |x: usize, y: usize| <[u8; 3]>::try_from(&out[(y * 1440 + x) * 3..][..3]).unwrap();
        assert_eq!((scaler.size, at(720, 540), at(10, 540), at(720, 2)), ((1296, 1065), [0xFF, 0x80, 1], [0; 3], [0; 3]));
    }

    #[test]
    fn every_shape_finds_its_place() {
        assert_eq!(place((1440, 1080), 10_000, 10_000), [0, 0, 1440, 1080]);
        assert_eq!(place((1440, 1080), 10_000, 7_500), [0, 135, 1440, 810]);
        assert_eq!(place((1920, 1080), 10_000, 7_500), [0, 0, 1920, 1080]);
        assert_eq!(place((1920, 1080), 10_000, 10_000), [240, 0, 1440, 1080]);
        assert_eq!(place((1440, 1080), 8_888, 10_000), [80, 0, 1280, 1080]);
        assert_eq!(place((720, 1280), 10_000, 10_000), [0, 370, 720, 540]);
    }
}
