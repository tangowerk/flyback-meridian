//! A word that jumps from side to side, and what an app for Flyback is made of. Copy this folder and begin.
#![cfg_attr(target_os = "none", no_std, no_main)]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use flyback_app::{App, Flyback, Canvas, Crew, Input, Pad, Size, Start, Told, Wish};

const SIZE: Size = Size::PAL;
const WORD: &str = "Hello";
/// Pixels of a dot of the word.
const DOT: i32 = 3;
const COLORS: [u32; 4] = [0xFF_C040, 0x60_D0FF, 0x80_F080, 0xFF_80B0];
/// Escape, space and Enter: places on a USB keyboard ("HID usage tables", page 7).
const ESCAPE: u8 = 0x29;
const SPACE: u8 = 0x2C;
const ENTER: u8 = 0x28;

struct Hello {
    x: i32,
    y: i32,
    /// Pixels to go in the next picture.
    way: (i32, i32),
    bounces: u32,
    /// The most there ever were: Flyback keeps that in the notes of this app.
    most: u32,
    pictures: u64,
    /// Samples left of the sound of a bounce.
    beep: u32,
    /// The button was held in the last picture, too.
    held: bool,
}

impl App for Hello {
    fn start(start: &Start, flyback: &mut Flyback) -> Result<Self, String> {
        // Flyback answers later, see `told`.
        flyback.ask(Wish::Notes);
        // The first option in app.txt: slow, normal, fast.
        let speed = [1, 2, 4][start.option(0).min(2)];
        Ok(Self { x: 20, y: 60, way: (speed, speed), bounces: 0, most: 0, pictures: 0, beep: 0, held: false })
    }

    fn size(&self) -> Size {
        SIZE
    }

    fn run(&mut self, input: &Input, flyback: &mut Flyback) {
        if input.keys.has(ESCAPE) {
            flyback.leave();
        }
        // A button of any controller, or a key: the word turns round.
        let held = input.pads.iter().any(|p| p.has(Pad::FIRE)) || input.keys.has(SPACE) || input.keys.has(ENTER);
        if held && !self.held {
            self.way.0 = -self.way.0;
        }
        self.held = held;

        let most = (SIZE.width as i32 - Canvas::wide(DOT, WORD), SIZE.height as i32 - 8 * DOT);
        let mut bounce = false;
        for (place, way, most) in [(&mut self.x, &mut self.way.0, most.0), (&mut self.y, &mut self.way.1, most.1)] {
            *place += *way;
            if *place < 0 || *place > most {
                (*place, *way) = ((*place).clamp(0, most), -*way);
                bounce = true;
            }
        }
        if bounce {
            self.bounces += 1;
            self.beep = flyback.rate() / 20;
            if self.bounces > self.most {
                self.most = self.bounces;
                flyback.ask(Wish::Note(format!("{}", self.most)));
            }
        }

        // As much sound as this picture lasts, also when there is nothing to be heard.
        for _ in 0..flyback.samples(SIZE, self.pictures) {
            let up = self.beep / 55 % 2 == 0;
            let loud = if self.beep > 0 && up { 3000 } else { 0 };
            flyback.sound().push([loud, loud]);
            self.beep = self.beep.saturating_sub(1);
        }
        self.pictures += 1;
    }

    fn draw(&mut self, picture: &mut [u32], _: &dyn Crew) {
        let mut canvas = Canvas::new(picture, SIZE.width);
        canvas.fill(0, 0, canvas.width(), canvas.height(), 0x10_1830);
        canvas.text(self.x, self.y, DOT, COLORS[self.bounces as usize % COLORS.len()], WORD);
        // Some TV sets hide what is near the border.
        canvas.text(24, SIZE.height as i32 - 32, 1, 0x80_90B0, &format!("{} bounces, at most {}", self.bounces, self.most));
    }

    fn told(&mut self, wish: Wish, told: Told, _: &mut Flyback) {
        if let (Wish::Notes, Told::Notes(text)) = (wish, told) {
            self.most = self.most.max(text.trim().parse().unwrap_or(0));
        }
    }

    /// Flyback keeps an app that isn't in front, and it goes on from there, even after the power was off.
    fn keep(&mut self) -> Vec<u8> {
        [self.x, self.y, self.way.0, self.way.1, self.bounces as i32, self.most as i32].iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    fn restore(&mut self, kept: &[u8], _: &mut Flyback) -> Result<(), ()> {
        let all: Vec<i32> = kept.as_chunks().0.iter().map(|n| i32::from_le_bytes(*n)).collect();
        let [x, y, right, down, bounces, most] = all[..] else { return Err(()) };
        (self.x, self.y, self.way, self.bounces, self.most) = (x, y, (right, down), bounces as u32, most as u32);
        Ok(())
    }

    /// `cat /hello/bounces` in the shell.
    fn values(&mut self) -> Vec<(&'static str, String)> {
        [("bounces", self.bounces), ("most", self.most)].map(|(name, n)| (name, format!("{n}"))).into()
    }

    fn set_value(&mut self, name: &str, text: &str) -> bool {
        name == "bounces" && text.parse().map(|n| self.bounces = n).is_ok()
    }
}

flyback_app::app!(Hello);
