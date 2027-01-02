//! What tools/shaders/make.py writes: everything the graphics chip needs for a picture, as buffers at fixed addresses.
//!
//! 32 bit words, little endian: width and height of the screen, 10 registers (as the submit call of Linux's v3d driver has them), the
//! address of the word with the target's address, that of the texture, the number of patches and of buffers. Then the patches:
//! an address and which of `VALUES` goes there. Then the buffers: address, size, stored bytes, and these; the rest is zero.

use crate::{Effect, VALUES};
use alloc::{sync::Arc, vec::Vec};
use flyback_zip::inflate::{Inflate, Source};

#[derive(Clone)]
pub struct Job {
    all: Arc<Vec<u8>>,
    at: usize,
    len: usize,
}

/// Four bytes to write, at any address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patch {
    pub address: usize,
    pub bytes: [u8; 4],
}

const HEAD: usize = 16 * 4;

/// What build.rs has packed: the length of each, effect by effect with all sizes of a screen, then the jobs.
static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/jobs"));
const SIZE: usize = match usize::from_str_radix(env!("JOBS_SIZE"), 10) {
    Ok(n) => n,
    Err(_) => panic!(),
};
const EFFECTS: [Effect; 4] = [Effect::Tube, Effect::Monitor, Effect::Scanlines, Effect::Soft];
const SCREENS: usize = 3;

/// All of them, unpacked. Whoever draws keeps this.
pub struct Jobs(Arc<Vec<u8>>);

impl Default for Jobs {
    /// It takes about a millisecond.
    fn default() -> Self {
        let mut packed = Source { data: PACKED, at: 0, end: PACKED.len() };
        Self(Arc::new(Inflate::raw().take(SIZE, &mut packed).map(Vec::from).unwrap_or_default()))
    }
}

impl Jobs {
    /// `None` for `Off` and for screens nobody recorded jobs for.
    pub fn get(&self, effect: Effect, screen: (usize, usize)) -> Option<Job> {
        let first = EFFECTS.iter().position(|e| *e == effect)? * SCREENS;
        let length = |i: usize| self.0.get(i * 4..)?.first_chunk().map(|b| u32::from_le_bytes(*b) as usize);
        let mut at = EFFECTS.len() * SCREENS * 4;
        for i in 0..first + SCREENS {
            let len = length(i)?;
            let job = Job { all: self.0.clone(), at, len };
            if i >= first && (job.word(0) as usize, job.word(1) as usize) == screen {
                return Some(job);
            }
            at += len;
        }
        None
    }
}

impl Job {
    fn data(&self) -> &[u8] {
        &self.all[self.at..self.at + self.len]
    }

    fn word(&self, i: usize) -> u32 {
        self.word_at(i * 4)
    }

    fn word_at(&self, at: usize) -> u32 {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&self.data()[at..at + 4]);
        u32::from_le_bytes(bytes)
    }

    /// First and last command of binning, then of rendering.
    pub fn commands(&self) -> [u32; 4] {
        core::array::from_fn(|i| self.word(2 + i))
    }

    /// Address and size of the memory for the lists of tiles, address of their state.
    pub fn tiles(&self) -> [u32; 3] {
        core::array::from_fn(|i| self.word(9 + i))
    }

    pub fn texture(&self) -> usize {
        self.word(13) as usize
    }

    /// Where the picture goes, lines of `pitch` bytes.
    pub fn target(&self, address: usize, pitch: usize) -> [Patch; 2] {
        let store = self.word(12) as usize;
        // The packet has the length of a line 5 bytes before the address: 20 bits, above 4 others that are 0 here. The
        // byte behind them belongs to the packet too and is 0.
        [
            Patch { address: store - 5, bytes: ((pitch as u32) << 4).to_le_bytes() },
            Patch { address: store, bytes: (address as u32).to_le_bytes() },
        ]
    }

    pub fn controls(&self, values: [f32; VALUES]) -> impl Iterator<Item = Patch> + '_ {
        (0..self.word(14) as usize).map(move |i| {
            let at = HEAD + i * 8;
            Patch { address: self.word_at(at) as usize, bytes: values[self.word_at(at + 4) as usize].to_le_bytes() }
        })
    }

    /// Address, size and content of each buffer.
    pub fn buffers(&self) -> impl Iterator<Item = (usize, usize, &[u8])> + '_ {
        let mut at = HEAD + self.word(14) as usize * 8;
        (0..self.word(15)).map(move |_| {
            let (address, size, len) = (self.word_at(at) as usize, self.word_at(at + 4) as usize, self.word_at(at + 8) as usize);
            at += 12 + len;
            (address, size, &self.data()[at - len..at])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles;

    /// After a change of a shader: tools/shaders/make.py.
    #[test]
    fn jobs_are_those_of_the_shaders() {
        let sources = [
            include_str!("../shaders/full.vert"), include_str!("../shaders/common.glsl"), include_str!("../shaders/tube.frag"),
            include_str!("../shaders/monitor.frag"), include_str!("../shaders/scanlines.frag"), include_str!("../shaders/soft.frag"),
        ];
        let hash = sources.iter().flat_map(|s| s.bytes()).fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
        assert_eq!(format!("{hash:#x}"), include_str!("../jobs/sources").trim_end());
    }

    #[test]
    fn packed_and_back() {
        let (jobs, mut n) = (Jobs::default(), 0);
        for (effect, name) in [(Effect::Tube, "tube"), (Effect::Monitor, "monitor"), (Effect::Scanlines, "scanlines"), (Effect::Soft, "soft")] {
            for screen in [(720, 480), (720, 576), (1280, 720)] {
                let file = std::fs::read(format!("jobs/{name}-{}.job", screen.1)).unwrap();
                assert!(jobs.get(effect, screen).unwrap().data() == file, "{name} {screen:?}");
                n += file.len() + 4;
            }
        }
        assert_eq!(n, SIZE);
    }

    /// Every address a job writes to lies in one of its buffers, and none of them reaches into another or the texture.
    #[test]
    fn jobs_stay_in_their_memory() {
        let jobs = Jobs::default();
        for effect in Effect::ALL.into_iter().skip(1) {
            for screen in [(720, 480), (720, 576), (1280, 720)] {
                let job = jobs.get(effect, screen).unwrap();
                let mut memory: Vec<_> = job.buffers().map(|(address, size, content)| (address, size.max(content.len()))).collect();
                let holds = |p: Patch| memory.iter().any(|&(a, len)| (a..a + len - 3).contains(&p.address));
                assert!(job.target(0x1000_0000, 5120).into_iter().all(holds));
                assert!(job.controls([0.5; VALUES]).all(holds));
                assert!(job.controls([0.5; VALUES]).count() >= 6);
                assert!(job.commands().into_iter().all(|c| memory.iter().any(|&(a, len)| (a..=a + len).contains(&(c as usize)))));
                assert_eq!(job.tiles().map(|t| t == 0), [false; 3]);
                memory.push((job.texture(), tiles::LEN * 4));
                memory.sort();
                assert!(memory.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0), "{effect:?} {screen:?}");
                assert!(memory[0].0 >= 0x2000_0000 && memory.iter().all(|&(a, len)| a + len <= 0x2100_0000));
            }
        }
        assert!(jobs.get(Effect::Off, (1280, 720)).is_none() && jobs.get(Effect::Tube, (720, 240)).is_none());
    }
}
