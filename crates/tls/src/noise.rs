//! Random numbers out of those that come with each question. What was given out can't be found again from what is here later, and what comes in
//! never makes it worse, not even if it can be guessed.

use ring::digest::{Context, SHA256};

use crate::lock::Lock;

/// `None`: nothing has come yet, and there are no numbers.
struct Noise(Lock<Option<[u8; 32]>>);
static NOISE: Noise = Noise(Lock::new(None));

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut context = Context::new(&SHA256);
    parts.iter().for_each(|p| context.update(p));
    let mut out = [0; 32];
    out.copy_from_slice(context.finish().as_ref());
    out
}

impl Noise {
    fn stir(&self, fresh: &[u8; 32]) {
        self.0.with(|state| *state = Some(hash(&[b"stir", &state.unwrap_or_default(), fresh])));
    }

    fn fill(&self, out: &mut [u8]) -> bool {
        self.0.with(|state| {
            let Some(key) = state else { return false };
            for (n, part) in out.chunks_mut(32).enumerate() {
                part.copy_from_slice(&hash(&[b"give", key, &(n as u64).to_le_bytes()])[..part.len()]);
            }
            *key = hash(&[b"next", key]);
            true
        })
    }
}

/// `fresh`: from a generator in the chip.
pub fn stir(fresh: &[u8; 32]) {
    NOISE.stir(fresh);
}

/// False: there are none.
#[must_use]
pub fn fill(out: &mut [u8]) -> bool {
    NOISE.fill(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_the_same_twice() {
        let (noise, mut out) = (Noise(Lock::new(None)), [0; 100]);
        assert!(!noise.fill(&mut out) && out == [0; 100]);
        let mut seen = std::collections::BTreeSet::new();
        for n in 0..200 {
            // Even if the chip only had one number.
            if n % 3 == 0 {
                noise.stir(&[1; 32]);
            }
            assert!(noise.fill(&mut out));
            assert!(out.as_chunks::<4>().0.iter().all(|c| seen.insert(*c)));
        }
        let ones: u32 = seen.iter().flatten().map(|b| b.count_ones()).sum();
        let all = seen.len() as u32 * 32;
        assert!(ones.abs_diff(all / 2) < all / 100, "{ones} of {all}");
    }
}
