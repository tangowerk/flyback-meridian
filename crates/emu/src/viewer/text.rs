//! A few lines of text over the picture, in the letters and colours of the shell.

use alloc::{sync::Arc, vec::Vec};

use luneo_beam_home::Ink;
use luneo_beam_term::{DOTS, GROUND, colour, letter, letters};

pub type Letters = Arc<Vec<[u8; DOTS]>>;

pub fn load() -> Letters {
    Arc::new(letters().to_vec())
}

/// Lines of a letter and what is between two of them, in dots.
const LINE: usize = 11;

/// Lies at the lower edge, away from what a TV set hides.
#[derive(Clone, Default)]
pub struct Text {
    lines: Vec<(Vec<u8>, u32)>,
}

impl Text {
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// What is too long for the narrowest screen ends in dots.
    pub fn add(&mut self, ink: Ink, text: &str) {
        const MOST: usize = 34;
        let mut line: Vec<u8> = text.chars().take(MOST + 1).map(letter).collect();
        if line.len() > MOST {
            line.truncate(MOST - 1);
            line.push(letter('…'));
        }
        self.lines.push((line, colour(ink)));
    }

    pub fn draw(&self, letters: &Letters, (width, height): (usize, usize), y: usize, out: &mut [u32]) {
        if self.lines.is_empty() {
            return;
        }
        // No line of a letter is a single one of an interlaced picture.
        let dot = (if width >= 640 { width / 320 } else { 1 }, (height / 240).max(1));
        let (columns, rows) = (width / dot.0, height / dot.1);
        let longest = self.lines.iter().map(|l| l.0.len()).max().unwrap_or(0) * DOTS;
        let (left, top) = (columns * 7 / 100, rows * 92 / 100 - self.lines.len() * LINE);
        let Some(row) = (y / dot.1 + 4).checked_sub(top).filter(|row| *row < self.lines.len() * LINE + 5) else { return };
        let panel = (left - 5) * dot.0..((left + longest + 5) * dot.0).min(out.len());
        for p in &mut out[panel] {
            *p = ((*p >> 2) & 0x3F_3F3F) + (GROUND >> 1 & 0x7F_7F7F);
        }
        let Some((line, row)) = row.checked_sub(4).map(|row| (row / LINE, row % LINE)).filter(|(_, row)| *row < DOTS) else { return };
        let Some((text, colour)) = self.lines.get(line) else { return };
        for (i, c) in text.iter().enumerate() {
            let bits = letters.get(*c as usize).map_or(0, |l| l[row]);
            for bit in (0..DOTS).filter(|bit| bits >> bit & 1 != 0) {
                let x = (left + i * DOTS + bit) * dot.0;
                if let Some(dots) = out.get_mut(x..x + dot.0) {
                    dots.fill(*colour);
                }
            }
        }
    }
}
