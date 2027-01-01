//! A picture as a PNG in base64.

use alloc::{string::String, vec::Vec};
use miniz_oxide::deflate::compress_to_vec_zlib;

const LEVEL: u8 = 6;

/// How often each pixel comes across and down, so that it can be read: small pictures twice, and lines that are twice as high as wide on a
/// TV set, too.
pub fn scale(width: usize, height: usize) -> (usize, usize) {
    (if width <= 400 { 2 } else { 1 }, if width <= 400 || height <= 300 { 2 } else { 1 })
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend(kind);
    out.extend(data);
    let mut crc = u32::MAX;
    for byte in &out[from..] {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = crc >> 1 ^ if crc & 1 != 0 { 0xEDB8_8320 } else { 0 };
        }
    }
    out.extend((!crc).to_be_bytes());
}

/// `pixels`: 0xRRGGBB.
pub fn png(pixels: &[u32], width: usize, (across, down): (usize, usize)) -> Vec<u8> {
    let mut lines = Vec::new();
    for line in pixels.chunks_exact(width) {
        let from = lines.len();
        lines.push(0);
        for p in line {
            for _ in 0..across {
                lines.extend(&p.to_be_bytes()[1..]);
            }
        }
        let one = lines[from..].to_vec();
        (1..down).for_each(|_| lines.extend(&one));
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let size = [width * across, pixels.len() / width * down].map(|n| (n as u32).to_be_bytes()).concat();
    // 8 bits each of red, green and blue
    chunk(&mut out, b"IHDR", &[&size[..], &[8, 2, 0, 0, 0]].concat());
    chunk(&mut out, b"IDAT", &compress_to_vec_zlib(&lines, LEVEL));
    chunk(&mut out, b"IEND", &[]);
    out
}

pub fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for part in data.chunks(3) {
        let all = part.iter().enumerate().fold(0u32, |all, (i, b)| all | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= part.len() { LETTERS[(all >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_as_everybody_has_them() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|t| base64(t.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
        assert_eq!(base64(&[0xFB, 0xFF, 0xFE]), "+//+");
    }

    #[test]
    fn a_small_one() {
        let data = png(&[0xFF0000, 0x00FF00], 2, (2, 1));
        // The end is the same in every file.
        assert!(data.ends_with(b"\0\0\0\0IEND\xAE\x42\x60\x82"));
        assert_eq!(data[16..24], [0, 0, 0, 4, 0, 0, 0, 1]);
        let n = u32::from_be_bytes(data[33..37].try_into().unwrap()) as usize;
        let lines = miniz_oxide::inflate::decompress_to_vec_zlib(&data[41..41 + n]).unwrap();
        assert_eq!(lines, [0, 255, 0, 0, 255, 0, 0, 0, 255, 0, 0, 255, 0]);
    }
}
