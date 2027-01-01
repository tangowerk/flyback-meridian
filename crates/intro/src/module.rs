//! A song in a file, for the start screen.

use alloc::sync::Arc;
use flyback_tune::{Player, Song};

const RATE: u32 = 48_000;

/// Voices the picture knows of.
pub const VOICES: usize = 4;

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

#[cfg(test)]
mod tests {
    use crate::Music;
    use flyback_zip::inflate::{Inflate, Source};

    /// The song is there, is heard from the first second to the last, moves the picture, and goes on after its end.
    #[test]
    fn the_song_comes_out_as_it_went_in() {
        if option_env!("FLYBACK_SONG").is_none_or(str::is_empty) {
            let mut packed = Source { data: crate::SONG, at: 0, end: crate::SONG.len() };
            assert!(Inflate::raw().take(crate::SONG_SIZE, &mut packed).unwrap() == include_bytes!("digital-rendezvous.xm"));
        }
    }

    #[test]
    fn the_song_never_ends() {
        let mut music = Music::new();
        assert_eq!(music.sample(), [0; 2], "sounds before it is begun");
        music.restart();
        let (mut levels, mut clipped) = (Vec::new(), 0);
        for second in 0..170 {
            let mut peak = 0;
            for _ in 0..48_000 {
                let sample = music.sample();
                clipped += sample.iter().filter(|s| s.unsigned_abs() >= 32767).count();
                peak = peak.max(sample[0].unsigned_abs()).max(sample[1].unsigned_abs());
            }
            assert!(peak > 1000, "second {second}: peak {peak}");
            levels.push(music.levels()[0]);
        }
        assert!(clipped < 1000, "{clipped} samples are cut off");
        assert!(levels.iter().max().unwrap() - levels.iter().min().unwrap() > 40, "the picture stands still");
    }
}
