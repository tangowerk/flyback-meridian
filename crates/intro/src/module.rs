//! A song in a file, for the start screen in place of its own tune.

use alloc::sync::Arc;
use luneo_beam_tune::{Player, Song};

use crate::VOICES;

const RATE: u32 = 48_000;

/// Silent until `load`.
pub struct Module {
    player: Option<Player>,
    low: f32,
    beat: f32,
}

impl Module {
    pub const fn new() -> Self {
        Self { player: None, low: 0.0, beat: 0.0 }
    }

    /// Reads the file and begins at its start. `None`: not a module that can be played, it stays silent.
    pub fn load(&mut self, file: &[u8]) -> Option<()> {
        *self = Self::new();
        let mut song = Song::read(file.into()).ok()?;
        while !song.unpack(usize::MAX) {}
        self.player = Some(Player::new(Arc::new(song), RATE));
        Some(())
    }

    /// For the picture: the bass and the beat, in place of single voices.
    pub fn levels(&self) -> [u8; VOICES] {
        let beat = (self.beat * 900.0) as u8;
        [beat; VOICES]
    }

    /// Left and right.
    pub fn sample(&mut self) -> [i16; 2] {
        let Some(player) = &mut self.player else { return [0; 2] };
        let mut sum = [[0.0f32; 2]];
        player.play(&mut sum, None, false);
        let [sum] = sum;
        // Up to about 150 Hz.
        self.low += ((sum[0] + sum[1]) * 0.5 * Player::LOUDNESS - self.low) * 0.02;
        self.beat = (self.beat * 0.9998).max(self.low);
        sum.map(|s| (s * Player::LOUDNESS * 32767.0) as i16)
    }
}

impl Default for Module {
    fn default() -> Self {
        Self::new()
    }
}
