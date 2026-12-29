//! What one kernel leaves for the next in RAM that both leave alone: record from your first picture on, for this PC.

use crate::SECRET;

const MAGIC: [u8; 8] = *b"LB-REC 1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub secret: [u8; SECRET],
    /// The SSH key of the PC that asked: it still has to be let in.
    pub who: [u8; 32],
}

impl Note {
    pub const LEN: usize = 8 + SECRET + 32 + 8;

    pub fn write(&self) -> [u8; Self::LEN] {
        let mut out = [0; Self::LEN];
        out[..8].copy_from_slice(&MAGIC);
        out[8..8 + SECRET].copy_from_slice(&self.secret);
        out[8 + SECRET..Self::LEN - 8].copy_from_slice(&self.who);
        let sum = sum(&out[..Self::LEN - 8]);
        out[Self::LEN - 8..].copy_from_slice(&sum.to_le_bytes());
        out
    }

    /// `None`: there is none. After power on the RAM holds anything.
    pub fn read(bytes: &[u8; Self::LEN]) -> Option<Self> {
        let (body, end) = bytes.split_last_chunk()?;
        if !body.starts_with(&MAGIC) || sum(body) != u64::from_le_bytes(*end) {
            return None;
        }
        Some(Self { secret: body[8..8 + SECRET].try_into().ok()?, who: body[8 + SECRET..].try_into().ok()? })
    }
}

/// FNV-1a: bits that got lost in RAM without power, not somebody's work.
fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |s, b| (s ^ *b as u64).wrapping_mul(0x100_0000_01B3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_one_counts() {
        let note = Note { secret: core::array::from_fn(|i| i as u8), who: [9; 32] };
        let bytes = note.write();
        assert_eq!(Note::read(&bytes), Some(note));
        assert_eq!(Note::read(&[0; Note::LEN]), None);
        for i in 0..Note::LEN * 8 {
            let mut bad = bytes;
            bad[i / 8] ^= 1 << (i % 8);
            assert_eq!(Note::read(&bad), None, "bit {i}");
        }
    }
}
