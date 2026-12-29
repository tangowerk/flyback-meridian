//! Check sums.

/// CRC-16 as in XMODEM.
pub fn crc16(from: u16, bytes: &[u8]) -> u16 {
    bytes.iter().fold(from, |c, b| (0..8).fold(c ^ (*b as u16) << 8, |c, _| c << 1 ^ if c >> 15 == 1 { 0x1021 } else { 0 }))
}

/// CRC-32 as everywhere, to go on with: begins with all bits set and is turned over at the end.
pub fn crc32(from: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(from, |c, b| c >> 8 ^ TABLE[(c as u8 ^ b) as usize])
}

const TABLE: [u32; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let (mut c, mut bit) = (i as u32, 0);
        while bit < 8 {
            c = c >> 1 ^ if c & 1 == 1 { 0xEDB8_8320 } else { 0 };
            bit += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// The two of Punter: all bytes added, and mixed in while turning.
pub fn punter(bytes: &[u8]) -> [u8; 4] {
    let (add, turn) = bytes.iter().fold((0u16, 0u16), |(a, t), b| (a.wrapping_add(*b as u16), (t ^ *b as u16).rotate_left(1)));
    let ([a, b], [c, d]) = (add.to_le_bytes(), turn.to_le_bytes());
    [a, b, c, d]
}

#[test]
fn known_ones() {
    assert_eq!((crc16(0, b"123456789"), !crc32(!0, b"123456789")), (0x31C3, 0xCBF4_3926));
    assert_eq!(punter(&[1, 2, 0x80]), [0x83, 0, 0, 1]);
}
