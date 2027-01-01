//! The Atari 2600 of `crates/a2600`: which console a cartridge wants, what is plugged into it, and its switches.

mod values;

use alloc::{boxed::Box, vec::Vec};

use flyback_a2600::palette::{Colours, colours};
use flyback_a2600::tia::WIDTH;
use flyback_a2600::{A2600 as Core, Asked, Config, Found, Hold, Plug, clock, look_at, stick};

use crate::neogeo::sound::Rate;
use crate::state::{self, Reader};
use crate::{Error, Game, Input, Inside, Keys, Machine, Pad, Progress, System, Video, sum};

const STATE: &[u8; 4] = b"LBT1";

/// Places of `System::A2600.options()`.
const REGION: usize = 0;
const CONTROLLERS: usize = 1;
const PADDLE_SPEED: usize = 2;
const PICTURE: usize = 3;
const LEFT: usize = 4;
const RIGHT: usize = 5;

/// Each dot is there twice: of 160 in a line only 20 letters of the menu would fit over a game.
const TWICE: usize = 2;

/// So many pictures of a cartridge are made before it starts, to see what it is like.
const LOOKS: usize = 120;

/// Keys that put a switch somewhere, by the option and its value: F3 to F8.
const SWITCHES: [(u8, usize, usize); 6] = [(0x3C, PICTURE, 0), (0x3D, PICTURE, 1), (0x3E, LEFT, 1), (0x3F, LEFT, 0), (0x40, RIGHT, 1), (0x41, RIGHT, 0)];
/// F1 and F2 as well as Tab and Enter: Select and Reset.
const SELECT: [u8; 3] = [0x3A, 0x2B, 0xE5];
const RESET: [u8; 2] = [0x3B, 0x28];
/// The keypads lie on the keyboard as they are, one on the left and one on the right.
const KEYPADS: [[u8; 12]; 2] = [
    [0x1E, 0x1F, 0x20, 0x14, 0x1A, 0x08, 0x04, 0x16, 0x07, 0x1D, 0x1B, 0x06],
    [0x25, 0x26, 0x27, 0x0C, 0x12, 0x13, 0x0E, 0x0F, 0x33, 0x36, 0x37, 0x38],
];

/// Steps of a paddle from one end to the other, and how many of them a mouse's step is and the end of a stick in a picture.
const TURN: i32 = 255 << 8;
const MOUSE: [i32; 3] = [60, 120, 240];
const PUSHED: [i32; 3] = [500, 900, 1600];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Joystick,
    Paddles,
    Keypad,
    Wheel,
}

#[derive(Clone)]
pub struct A2600 {
    core: Core,
    id: u64,
    colours: Box<[u32; 128]>,
    plugs: [Kind; 2],
    /// How far both players' paddles are turned to the left, and their wheels.
    turned: [i32; 2],
    wheels: [u8; 2],
    speed: usize,
    /// Of the options what the three switches are at.
    switches: [usize; 3],
    rate: u32,
    waits: Vec<[i16; 2]>,
    resampler: Rate,
}

/// What a program wants, by what it asks for before anybody has touched something: nothing in its file says so.
fn wanted(asked: &Asked) -> [Kind; 2] {
    const PICTURES: u32 = LOOKS as u32;
    // Of a keypad three lines are read, by a few programs one in each picture. Beside one there may be a joystick, whose button is a line, too.
    let keys = asked.keys;
    let is_keypad = |side: usize| keys[side] >= 2 * PICTURES || (keys[side] >= PICTURES / 2 && keys[1 - side] < 2 * PICTURES);
    if is_keypad(0) || is_keypad(1) {
        return [0, 1].map(|side| if is_keypad(side) { Kind::Keypad } else { Kind::Joystick });
    }
    // How long a paddle takes is counted in lines. Some that want joysticks look, too: but for these, and for the buttons that only joysticks have.
    let many = if asked.sticks > PICTURES / 2 { 60 } else { 20 };
    if asked.paddles >= many * PICTURES && asked.emptied >= PICTURES / 2 && asked.fires[0] < PICTURES / 3 { [Kind::Paddles; 2] } else { [Kind::Joystick; 2] }
}

/// What a joystick says. It can't be pushed to two sides at once: games do strange things then.
fn held(pad: Pad) -> u8 {
    let map = [(Pad::UP, stick::UP), (Pad::DOWN, stick::DOWN), (Pad::LEFT, stick::LEFT), (Pad::RIGHT, stick::RIGHT)];
    let mut all = map.iter().filter(|(from, _)| pad.has(*from)).fold(0, |all, (_, to)| all | to);
    for both in [stick::UP | stick::DOWN, stick::LEFT | stick::RIGHT] {
        if all & both == both {
            all &= !both;
        }
    }
    all | if fires(pad) { stick::FIRE } else { 0 }
}

/// Any of the four: there is only one button.
fn fires(pad: Pad) -> bool {
    [Pad::FIRE, Pad::EAST, Pad::WEST, Pad::NORTH].iter().any(|b| pad.has(*b))
}

fn any(keys: &Keys, of: &[u8]) -> bool {
    of.iter().any(|k| keys.has(*k))
}

impl A2600 {
    pub fn load(game: &Game) -> Result<Self, Error> {
        let data = game.data();
        let option = |i: usize| game.option(System::A2600, i);
        let Found { way, lines, asked, .. } = look_at(data, LOOKS).map_err(Error::Game)?;
        let of = match option(REGION) {
            1 => Colours::Ntsc,
            2 => Colours::Pal,
            3 => Colours::Secam,
            // As many lines as in Europe, or from there.
            _ if flyback_a2600::tv::is_slow(lines.into()) || crate::nes::by_name(game.name) == flyback_nes::Region::Pal => Colours::Pal,
            _ => Colours::Ntsc,
        };
        let plugs = match option(CONTROLLERS) {
            1 => [Kind::Joystick; 2],
            2 => [Kind::Paddles; 2],
            3 => [Kind::Keypad; 2],
            4 => [Kind::Wheel; 2],
            5 => [Kind::Keypad, Kind::Joystick],
            _ => wanted(&asked),
        };
        let mut core = Core::new(data, way, Config { colours: of, lines });
        core.settle();
        Ok(Self {
            core, id: sum(data), colours: Box::new(colours(of)), plugs, turned: [TURN / 2; 2], wheels: [0; 2], speed: option(PADDLE_SPEED).min(2), switches: [option(PICTURE), option(LEFT), option(RIGHT)], rate: 0, waits: Vec::new(),
            resampler: Rate::new((clock(of), flyback_a2600::tia::LINE as u32 / 2)),
        })
    }

    /// What is done with the controllers in this picture.
    fn plugged(&mut self, input: &Input) -> [Plug; 2] {
        let mut clicks = [false; 2];
        for (i, turned) in self.turned.iter_mut().enumerate() {
            let pad = input.pads[i];
            let pushed = match input.sticks[i][0] {
                0 => 127 * (pad.has(Pad::RIGHT) as i32 - pad.has(Pad::LEFT) as i32),
                // Slow near the middle.
                x => x as i32 * (x as i32).abs() / 127,
            };
            let mut by = pushed * PUSHED[self.speed] / 127;
            clicks[i] = fires(pad);
            if i == 0 {
                by += input.mouse.x as i32 * MOUSE[self.speed];
                clicks[i] |= input.mouse.left;
            }
            *turned = (*turned - by).clamp(0, TURN);
            // A wheel has sixteen places for each round, and none for an end.
            let way = (pad.has(Pad::RIGHT) as i32 - pad.has(Pad::LEFT) as i32) * 4 + if i == 0 { input.mouse.x.clamp(-8, 8) as i32 } else { 0 };
            self.wheels[i] = self.wheels[i].wrapping_add(way as u8);
        }
        let paddles = Plug::Paddles(self.turned.map(|t| (t >> 8) as u8), clicks[0] as u8 | (clicks[1] as u8) << 1);
        // Beside a keypad there is one joystick, whoever holds it.
        let is_alone = self.plugs[0] != self.plugs[1];
        [0, 1].map(|side| match self.plugs[side] {
            Kind::Joystick if is_alone => Plug::Joystick(held(input.pads[0] | input.pads[1])),
            Kind::Joystick => Plug::Joystick(held(input.pads[side])),
            // In both sockets the same two: a game for two has them in one or the other.
            Kind::Paddles => paddles,
            Kind::Keypad => Plug::Keypad(KEYPADS[side].iter().enumerate().filter(|(_, key)| input.keys.has(**key)).fold(0, |all, (i, _)| all | 1 << i)),
            Kind::Wheel => Plug::Wheel(self.wheels[side] >> 4, clicks[side]),
        })
    }

    fn put(&self, out: &mut Vec<u8>) {
        self.turned.iter().for_each(|t| out.extend(t.to_le_bytes()));
        out.extend(self.wheels);
        self.resampler.mark(&self.waits, out);
    }

    fn take(&mut self, state: &[u8], whole: bool) -> Result<(), Error> {
        let mut r = Reader(state);
        let turned = [r.number()? as i32, r.number()? as i32].map(|t| t.clamp(0, TURN));
        let wheels = [r.byte()?, r.byte()?];
        let (mut resampler, mut waits) = (self.resampler.clone(), Vec::new());
        resampler.back_to(&mut r, &mut waits)?;
        self.core = self.core.restored(r.0, whole).ok_or(Error::State)?;
        (self.turned, self.wheels, self.resampler, self.waits) = (turned, wheels, resampler, waits);
        Ok(())
    }
}

impl Machine for A2600 {
    fn video(&self) -> Video {
        Video { width: WIDTH * TWICE, height: self.core.board.tv.height(), clock: clock(self.core.config().colours), ticks: self.core.told().1 }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        for (_, option, value) in SWITCHES.iter().filter(|(key, ..)| input.keys.has(*key)) {
            self.switches[option - PICTURE] = *value;
        }
        let both = |button: Pad| input.pads.iter().any(|p| p.has(button));
        let plugs = self.plugged(input);
        let [picture, left, right] = self.switches;
        self.core.hold(Hold { plugs, reset: both(Pad::START) || any(&input.keys, &RESET), select: both(Pad::SELECT) || any(&input.keys, &SELECT), is_colour: picture == 0, hard: [left != 0, right != 0] });
        let mut made = Vec::with_capacity(700);
        self.core.run_picture(&mut made);
        self.waits.extend(made.into_iter().map(|s| [s; 2]));
        self.resampler.make(&mut self.waits, self.rate, sound);
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        let line = &self.core.board.tv.shown[y * WIDTH..][..WIDTH];
        out.as_chunks_mut::<TWICE>().0.iter_mut().zip(line).for_each(|(out, colour)| *out = [self.colours[*colour as usize & 127]; TWICE]);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.resampler.set(rate);
    }

    fn progress(&self) -> &Progress {
        &Progress::Running
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, self.id);
        self.put(&mut out);
        self.core.save(&mut out, true);
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        self.take(state::open(state, STATE, self.id)?, true)
    }

    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        self.put(out);
        self.core.save(out, false);
        true
    }

    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        self.take(mark, false)
    }

    /// The switches are a thing of the console, and can be put elsewhere by keys: they are kept as the settings that they are, and are in no state.
    fn option(&self, i: usize) -> Option<usize> {
        self.switches.get(i.checked_sub(PICTURE)?).copied()
    }

    fn set_option(&mut self, i: usize, value: usize) {
        if let Some(switch) = i.checked_sub(PICTURE).and_then(|i| self.switches.get_mut(i)) {
            *switch = value & 1;
        }
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stick_has_two_directions_at_most() {
        assert_eq!(held(Pad::LEFT | Pad::RIGHT | Pad::UP | Pad::EAST), stick::UP | stick::FIRE);
        assert_eq!(held(Pad::DOWN_LEFT), stick::DOWN | stick::LEFT);
    }

    #[test]
    fn controllers_by_what_is_asked() {
        let of = |paddles, sticks, fires, keys| wanted(&Asked { paddles, emptied: 120, keys, sticks, fires: [fires, 0] }).map(|k| k as u8);
        let [stick, paddles, keypad] = [Kind::Joystick, Kind::Paddles, Kind::Keypad].map(|k| k as u8);
        assert_eq!(of(0, 120, 120, [0; 2]), [stick; 2]);
        assert_eq!(of(190 * 120, 120, 0, [0; 2]), [paddles; 2]);
        assert_eq!(of(28 * 120, 0, 0, [0; 2]), [paddles; 2]);
        // They read the paddles by the way.
        assert_eq!(of(150 * 120, 120, 120, [0; 2]), [stick; 2]);
        assert_eq!(of(28 * 120, 120, 0, [0; 2]), [stick; 2]);
        assert_eq!(of(0, 0, 0, [3 * 120, 120]), [keypad, stick]);
        assert_eq!(of(0, 0, 0, [120, 120]), [keypad; 2]);
        assert_eq!(of(0, 0, 0, [6 * 120, 0]), [keypad, stick]);
    }
}
