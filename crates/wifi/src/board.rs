//! The file that says how the board around the chip is made: lines of `name=value` for people. The chip wants them without comments, each with a zero behind it.

use alloc::vec::Vec;

/// More than any board has.
const MOST: usize = 16 << 10;

/// As the chip takes it: in whole words, and a word that says how many at the end. `None`: that is no such file.
pub fn pack(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for line in text.split(|b| matches!(b, b'\n' | b'\r' | 0)) {
        let line = line.trim_ascii();
        let line = line.split(|b| *b == b'#').next().unwrap_or(&[]).trim_ascii();
        let Some(equals) = line.iter().position(|b| *b == b'=') else { continue };
        if equals == 0 || !line.iter().all(|b| (b' '..=b'~').contains(b)) {
            return None;
        }
        out.extend_from_slice(line);
        out.push(0);
        if out.len() > MOST {
            return None;
        }
    }
    if out.is_empty() {
        return None;
    }
    // One more ends the list.
    out.push(0);
    out.resize(out.len().next_multiple_of(4), 0);
    let words = (out.len() / 4) as u32;
    out.extend_from_slice(&(!words << 16 | words).to_le_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs() {
        let packed = pack(b"# a board\nvendid=0x14e4\r\n\n  boardrev=0x1304 # of 2018\nnonsense\n").unwrap();
        let text = b"vendid=0x14e4\0boardrev=0x1304\0\0";
        assert_eq!(packed[..text.len()], *text);
        assert_eq!(packed.len() % 4, 0);
        let words = (packed.len() as u32 - 4) / 4;
        assert_eq!(packed[packed.len() - 4..], ((words ^ 0xFFFF) << 16 | words).to_le_bytes());
        assert!(pack(b"").is_none() && pack(b"# nothing").is_none() && pack(b"=3").is_none() && pack(b"a=\x01").is_none());
        assert!(pack(&b"a=0123456789\n".repeat(2000)).is_none());
    }
}
