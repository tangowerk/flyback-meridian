//! Whole numbers only: the same on every processor. A turn has 0x1_0000 parts, a pixel [`PX`].

pub const PX: i32 = 256;
/// What `sin` calls 1.
pub const ONE: i32 = 1 << 14;

const TURN: f64 = core::f64::consts::TAU;

/// Good for a quarter turn to each side.
const fn sine(x: f64) -> f64 {
    let s = x * x;
    x * (1.0 - s / 6.0 * (1.0 - s / 20.0 * (1.0 - s / 42.0 * (1.0 - s / 72.0 * (1.0 - s / 110.0)))))
}

/// With one more at the end, for what is in between.
static SIN: [i16; 257] = {
    let mut t = [0; 257];
    let mut i = 0;
    while i < 257 {
        let a = i as f64 / 256.0;
        let a = if a > 0.75 { a - 1.0 } else if a > 0.25 { 0.5 - a } else { a };
        t[i] = (sine(a * TURN) * ONE as f64) as i16;
        i += 1;
    }
    t
};

pub fn sin(angle: i32) -> i32 {
    let (i, rest) = ((angle >> 8 & 255) as usize, angle & 255);
    let (a, b) = (SIN[i] as i32, SIN[i + 1] as i32);
    a + (((b - a) * rest) >> 8)
}

pub fn cos(angle: i32) -> i32 {
    sin(angle + 0x4000)
}

pub fn length(x: i32, y: i32) -> i32 {
    (x as i64 * x as i64 + y as i64 * y as i64).isqrt() as i32
}

/// The same direction, `to` long.
pub fn towards(x: i32, y: i32, to: i32) -> (i32, i32) {
    let l = length(x, y).max(1) as i64;
    ((x as i64 * to as i64 / l) as i32, (y as i64 * to as i64 / l) as i32)
}

pub fn near(ax: i32, ay: i32, bx: i32, by: i32, pixels: i32) -> bool {
    let (x, y, far) = (ax - bx, ay - by, pixels * PX);
    x.abs() < far && y.abs() < far && x * x + y * y < far * far
}

pub fn random(seed: &mut u32) -> u32 {
    let mut n = *seed | (*seed == 0) as u32;
    n ^= n << 13;
    n ^= n >> 17;
    n ^= n << 5;
    *seed = n;
    n.wrapping_mul(0x9E37_79B1) >> 8
}

/// From `from` to before `to`.
pub fn between(seed: &mut u32, from: i32, to: i32) -> i32 {
    from + (random(seed) % (to - from).max(1) as u32) as i32
}
