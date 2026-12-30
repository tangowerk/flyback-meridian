//! The curve P-256, as far as we need it ourselves: whether what a stranger sent is a point of it. The chip does the secret part, and an old one computes
//! with anything, which tells the stranger about the secret (CVE-2018-5383). Nothing here is secret, so its time may depend on the numbers.

/// The lowest 64 bits first.
pub type Number = [u64; 4];

const P: Number = [0xFFFF_FFFF_FFFF_FFFF, 0x0000_0000_FFFF_FFFF, 0, 0xFFFF_FFFF_0000_0001];
const B: Number = [0x3BCE_3C3E_27D2_604B, 0x651D_06B0_CC53_B0F6, 0xB3EB_BD55_7698_86BC, 0x5AC6_35D8_AA3A_93E7];

/// The lowest byte first, as the radio has them.
pub fn number(bytes: &[u8]) -> Number {
    let mut out = [0; 4];
    bytes.as_chunks().0.iter().zip(&mut out).for_each(|(b, o)| *o = u64::from_le_bytes(*b));
    out
}

/// And whether it borrowed.
fn minus(a: Number, b: Number) -> (Number, bool) {
    let (mut out, mut borrow) = (a, false);
    for (a, b) in out.iter_mut().zip(b) {
        let (x, first) = a.overflowing_sub(b);
        let (x, second) = x.overflowing_sub(borrow as u64);
        (*a, borrow) = (x, first | second);
    }
    (out, borrow)
}

/// The sum modulo P of two that are smaller.
pub fn add(a: Number, b: Number) -> Number {
    let (mut out, mut carry) = (a, false);
    for (a, b) in out.iter_mut().zip(b) {
        let (x, first) = a.overflowing_add(b);
        let (x, second) = x.overflowing_add(carry as u64);
        (*a, carry) = (x, first | second);
    }
    let (less, borrow) = minus(out, P);
    if borrow && !carry { out } else { less }
}

pub fn sub(a: Number, b: Number) -> Number {
    if b == [0; 4] { a } else { add(a, minus(P, b).0) }
}

pub fn mul(a: Number, b: Number) -> Number {
    (0..256).rev().fold([0; 4], |sum, bit| {
        let sum = add(sum, sum);
        if b[bit / 64] >> (bit % 64) & 1 != 0 { add(sum, a) } else { sum }
    })
}

/// y² = x³ - 3x + b
pub fn is_point(x: Number, y: Number) -> bool {
    let is_small = |n| minus(n, P).1;
    is_small(x) && is_small(y) && mul(y, y) == add(sub(mul(mul(x, x), x), add(x, add(x, x))), B)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Where the curve begins (FIPS 186-4, D.1.2.3).
    const X: Number = [0xF4A1_3945_D898_C296, 0x7703_7D81_2DEB_33A0, 0xF8BC_E6E5_63A4_40F2, 0x6B17_D1F2_E12C_4247];
    const Y: Number = [0xCBB6_4068_37BF_51F5, 0x2BCE_3357_6B31_5ECE, 0x8EE7_EB4A_7C0F_9E16, 0x4FE3_42E2_FE1A_7F9B];

    #[test]
    fn knows_a_point() {
        assert!(is_point(X, Y) && is_point(X, sub([0; 4], Y)));
        for bit in 0..256 {
            let mut other = Y;
            other[bit / 64] ^= 1 << (bit % 64);
            assert!(!is_point(X, other) && !is_point(other, X));
        }
        // The same numbers once more, larger than allowed; and the zeros of a stranger who hopes that nobody looks.
        let small = [5, 0, 0, 0];
        assert!(!is_point(add(X, [0; 4]), minus(P, [0; 4]).0) && !is_point([0; 4], [0; 4]) && !is_point(P, small) && !is_point([u64::MAX; 4], [u64::MAX; 4]));
    }
}
