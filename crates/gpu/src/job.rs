//! What tools/shaders/make.py writes: everything the graphics chip needs for a picture, as buffers at fixed addresses.
//!
//! 32 bit words, little endian: width and height of the screen, 10 registers (as the submit call of Linux's v3d driver has them), the
//! address of the word with the target's address, that of the texture, the number of patches and of buffers. Then the patches:
//! an address and which of `VALUES` goes there. Then the buffers: address, size, stored bytes, and these; the rest is zero.

use crate::{Effect, VALUES};

#[derive(Clone, Copy)]
pub struct Job {
    data: &'static [u8],
}

/// Four bytes to write, at any address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patch {
    pub address: usize,
    pub bytes: [u8; 4],
}

const HEAD: usize = 16 * 4;

macro_rules! jobs {
    ($($effect:ident $name:literal),*) => {
        &[$((Effect::$effect, [
            include_bytes!(concat!("../jobs/", $name, "-480.job")),
            include_bytes!(concat!("../jobs/", $name, "-576.job")),
            include_bytes!(concat!("../jobs/", $name, "-720.job")),
        ])),*]
    };
}

static JOBS: &[(Effect, [&[u8]; 3])] = jobs!(Tube "tube", Monitor "monitor", Scanlines "scanlines", Soft "soft");

impl Job {
    /// `None` for `Off` and for screens nobody recorded jobs for.
    pub fn new(effect: Effect, screen: (usize, usize)) -> Option<Self> {
        let (_, sizes) = JOBS.iter().find(|(e, _)| *e == effect)?;
        sizes.iter().map(|data| Self { data }).find(|j| (j.word(0) as usize, j.word(1) as usize) == screen)
    }

    fn word(&self, i: usize) -> u32 {
        self.word_at(i * 4)
    }

    fn word_at(&self, at: usize) -> u32 {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&self.data[at..at + 4]);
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
    pub fn buffers(&self) -> impl Iterator<Item = (usize, usize, &'static [u8])> + '_ {
        let mut at = HEAD + self.word(14) as usize * 8;
        (0..self.word(15)).map(move |_| {
            let (address, size, len) = (self.word_at(at) as usize, self.word_at(at + 4) as usize, self.word_at(at + 8) as usize);
            at += 12 + len;
            (address, size, &self.data[at - len..at])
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

    /// Every address a job writes to lies in one of its buffers, and none of them reaches into another or the texture.
    #[test]
    fn jobs_stay_in_their_memory() {
        for effect in Effect::ALL.into_iter().skip(1) {
            for screen in [(720, 480), (720, 576), (1280, 720)] {
                let job = Job::new(effect, screen).unwrap();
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
        assert!(Job::new(Effect::Off, (1280, 720)).is_none() && Job::new(Effect::Tube, (720, 240)).is_none());
    }
}
