//! The ZX Spectrum of `crates/spectrum`: which of the two a file wants, its keyboard under that of a PC, joysticks, and tapes that start by themselves.

mod values;

use alloc::{boxed::Box, format, vec::Vec};

use flyback_spectrum::keys::{CAPS, ENTER, Matrix, SYMBOL, key, red};
use flyback_spectrum::tape::{self, Tape};
use flyback_spectrum::{HEIGHT, Hold, Model, Spectrum as Core, WIDTH, snapshot, stick, ula};
use flyback_systems::{Rom, has_ending};

use crate::input::Layout;
use crate::state::{self, Reader};
use crate::{Error, Game, Input, Inside, Keys, Machine, Pad, Progress, Roms, System, Told, Video, Wish, sum};

const STATE: &[u8; 4] = b"LBZ1";

/// Places of `System::Spectrum.options()`.
const MODEL: usize = 0;
const JOYSTICK: usize = 1;
const LOADING: usize = 2;
const KEYBOARD: usize = 3;

/// Places of its ROMs: that of a 48K, that of a 128K, and the same in two halves.
const ROM_48: usize = 0;
const ROM_128: usize = 1;
const HALVES: [usize; 2] = [2, 3];

/// F1 and F2 are the recorder's: start and stop, and back to the beginning.
const PLAY: u8 = 0x3A;
const REWIND: u8 = 0x3B;

/// So many pictures after a program has last asked for a Kempston joystick it is still taken for one that has it.
const ASKED: u8 = 100;
/// Loading runs as quickly as it can, as long as somebody has listened to the tape so many pictures ago.
const LISTENS: u8 = 3;

/// The first key is pressed in this picture, when the ROM has looked at all of its memory; each for so many, and the next one after as many again.
const FIRST: [u16; 2] = [100, 130];
const PRESS: u16 = 4;
/// LOAD "": J is the whole word, and both quotes are at the P. The menu of a 128K begins with its tape loader.
const TYPED: [&[&[char]]; 2] = [&[&['j'], &[SYMBOL, 'p'], &[SYMBOL, 'p'], &[ENTER]], &[&[ENTER]]];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Joystick {
    /// A Kempston for whoever asks for it, or else Sinclair's; where the ROM itself looks at the keys, as in BASIC, those that move the cursor.
    Auto,
    Kempston,
    Sinclair,
    Cursor,
}

/// Left, right, down, up, fire, by the keys that they press.
const SINCLAIR: [[char; 5]; 2] = [['6', '7', '8', '9', '0'], ['1', '2', '3', '4', '5']];
const CURSOR: [char; 5] = ['5', '8', '6', '7', '0'];
/// The same in BASIC and in the menus of a 128K, with Caps Shift but for the last one.
const EDITOR: [char; 5] = ['5', '8', '6', '7', ENTER];

#[derive(Clone)]
pub struct Spectrum {
    core: Core,
    id: u64,
    colours: [u32; 16],
    joystick: Joystick,
    fast: bool,
    layout: Layout,
    /// Somebody has still to say which one it is.
    asks: bool,
    /// Pictures since it was switched on, as long as there is something to type; 0: nothing any more.
    types: u16,
    /// F1 and F2 as they were.
    held: [bool; 2],
}

/// What the name says, as the archives have it: "(128K)", "(48K-128K)". The larger one has the better sound.
fn by_name(name: &str) -> Option<Model> {
    let has = |what: &str| name.as_bytes().windows(what.len()).any(|w| w.eq_ignore_ascii_case(what.as_bytes()));
    if has("128K)") || has("(128K") || has("[128K]") { Some(Model::K128) } else if has("(48K") || has("[48K]") { Some(Model::K48) } else { None }
}

fn rom(roms: &Roms, model: Model) -> Option<alloc::sync::Arc<[u8]>> {
    let all: &'static [Rom] = System::Spectrum.roms();
    let get = |i: usize| all.get(i).and_then(|r| roms.get(r));
    match model {
        Model::K48 => get(ROM_48).map(Into::into),
        Model::K128 => get(ROM_128).map(Into::into).or_else(|| Some([get(HALVES[0])?, get(HALVES[1])?].concat().into())),
    }
}

/// A joystick or a cross, and which ways it has: never two that are each other's contrary.
fn ways(pad: Pad) -> [bool; 5] {
    let has = |b: Pad| pad.has(b);
    let (left, right, up, down) = (has(Pad::LEFT), has(Pad::RIGHT), has(Pad::UP), has(Pad::DOWN));
    [left && !right, right && !left, down && !up, up && !down, has(Pad::FIRE)]
}

fn kempston(pad: Pad) -> u8 {
    [stick::LEFT, stick::RIGHT, stick::DOWN, stick::UP, stick::FIRE].into_iter().zip(ways(pad)).fold(0, |all, (bit, is)| if is { all | bit } else { all })
}

/// The keyboard of a PC over that of a Spectrum: letters and digits are where they are printed, signs are typed as on the PC and become what Symbol Shift makes of a
/// key, and what a later Spectrum had keys of its own for is what it was with Caps Shift.
fn typed(keys: &Keys, layout: Layout) -> Matrix {
    let mut all = Matrix::default();
    let any = |of: &[u8]| of.iter().any(|k| keys.has(*k));
    let (shift, symbol) = (any(&[0xE1, 0xE5]), any(&[0xE0, 0xE4]));
    // Whether Shift only made another sign of a key.
    let (mut is_spent, mut is_used) = (false, false);
    const WHOLE: [(u8, &[char]); 13] = [
        (0x28, &[ENTER]), (0x58, &[ENTER]), (0x2C, &[' ']), (0x2A, &[CAPS, '0']), (0x4C, &[CAPS, '0']), (0x29, &[CAPS, ' ']), (0x2B, &[CAPS, SYMBOL]), (0x39, &[CAPS, '2']),
        (0x50, &[CAPS, '5']), (0x51, &[CAPS, '6']), (0x52, &[CAPS, '7']), (0x4F, &[CAPS, '8']), (0x49, &[CAPS, '1']),
    ];
    for (_, what) in WHOLE.iter().filter(|(usage, _)| keys.has(*usage)) {
        all.press_all(what);
        is_used = true;
    }
    let plain = Keys::default();
    for usage in (0x04..0x28).chain(0x2D..0x39).chain(0x54..0x58).chain(0x59..0x65).filter(|k| keys.has(*k)) {
        // With Ctrl it is the key itself that counts, which may have a sign in red that no PC has.
        let c = layout.letter(usage, if symbol { &plain } else { keys });
        let Some(c) = c.map(|c| c.to_ascii_lowercase()) else { continue };
        if let Some(k) = key(c) {
            all.press(k);
            is_used = true;
        } else if let Some(k) = red(c) {
            all.press(k);
            all.press_all(&[SYMBOL]);
            is_spent |= shift;
        }
    }
    if shift && (!is_spent || is_used) {
        all.press_all(&[CAPS]);
    }
    if symbol {
        all.press_all(&[SYMBOL]);
    }
    all
}

impl Spectrum {
    pub fn load(game: &Game, roms: &Roms) -> Result<Self, Error> {
        let all = System::Spectrum.roms();
        let option = |i: usize| game.option(System::Spectrum, i);
        let find = |model: Model| {
            rom(roms, model).ok_or_else(|| match model {
                Model::K48 => Error::Roms(alloc::vec![&all[ROM_48]]),
                Model::K128 => {
                    let r = &all[ROM_128];
                    Error::Game(format!("this needs a 128K, and the {} isn't included with Flyback: copy it to /roms/{}/{} ({} bytes)", r.name, System::Spectrum.folder(), r.file(), r.size))
                }
            })
        };
        let data = game.data();
        let is_sna = has_ending(game.name, "sna");
        let is_tape = !game.name.is_empty() && (tape::is_one(data) || !is_sna && !has_ending(game.name, "z80"));
        let set = [None, Some(Model::K48), Some(Model::K128)][option(MODEL).min(2)];
        let core = if game.name.is_empty() || is_tape {
            let tape = if is_tape { Some(Tape::new(data).map_err(Error::Game)?) } else { None };
            let wants = tape.as_ref().and_then(|t| t.wants).or_else(|| by_name(game.name));
            let model = match (set, wants) {
                (Some(model), _) => model,
                // Many that know a 128K run on a 48K as well: the program says if it doesn't.
                (None, Some(Model::K128)) if rom(roms, Model::K128).is_some() => Model::K128,
                (None, Some(Model::K128)) if !game.name.contains("48K") => return Err(find(Model::K128).err().unwrap_or(Error::Ending)),
                _ => Model::K48,
            };
            let mut core = Core::new(model, find(model)?, option(KEYBOARD) != 0);
            core.board.tape = tape;
            core
        } else {
            let mut from = snapshot::open(data, is_sna).map_err(Error::Game)?;
            from.issue2 |= option(KEYBOARD) != 0;
            let mut core = Core::of(&from, find(from.model)?);
            // It was made somewhere in a picture: what is left of that one nobody sees.
            core.run_picture(&mut Vec::new());
            core
        };
        let joystick = [Joystick::Auto, Joystick::Kempston, Joystick::Sinclair, Joystick::Cursor][option(JOYSTICK).min(3)];
        let mut new = Self { core, id: sum(data), colours: ula::colours(), joystick, fast: option(LOADING) == 0, layout: Layout::default(), asks: true, types: is_tape as u16, held: [false; 2] };
        new.core.quick = new.fast;
        Ok(new)
    }

    /// What is typed for the person right now. `None`: nothing is left.
    fn types(&mut self) -> Option<Matrix> {
        if self.types == 0 {
            return None;
        }
        let model = (self.core.board.model() == Model::K128) as usize;
        let mut all = Matrix::default();
        if let Some(since) = self.types.checked_sub(FIRST[model]) {
            match TYPED[model].get((since / (2 * PRESS)) as usize) {
                Some(keys) if since % (2 * PRESS) < PRESS => all.press_all(keys),
                Some(_) => {}
                None => {
                    self.types = 0;
                    return None;
                }
            }
        }
        self.types += 1;
        Some(all)
    }

    fn recorder(&mut self, keys: &Keys) {
        let now = [keys.has(PLAY), keys.has(REWIND)];
        let pressed = [0, 1].map(|i| now[i] && !self.held[i]);
        self.held = now;
        let board = &mut self.core.board;
        if pressed[1] {
            board.rewind();
        }
        if pressed[0] {
            if board.recorder.plays { board.stop() } else { board.play() }
        }
    }

    fn holds(&self, input: &Input) -> Hold {
        let mut keys = typed(&input.keys, self.layout);
        let asked = self.core.board.stick_asked < ASKED;
        let kind = match self.joystick {
            Joystick::Auto if asked => Joystick::Kempston,
            Joystick::Auto => Joystick::Sinclair,
            kind => kind,
        };
        if self.joystick == Joystick::Auto && !asked && self.core.board.keys_asked >= ASKED {
            for (c, _) in EDITOR.iter().zip(ways(input.pads[0] | input.pads[1])).filter(|(_, is)| *is) {
                keys.press_all(&[*c, if *c == ENTER { ENTER } else { CAPS }]);
            }
            return Hold { keys, kempston: Some(0) };
        }
        let mut press = |pad: Pad, as_keys: &[char; 5]| as_keys.iter().zip(ways(pad)).filter(|(_, is)| *is).for_each(|(c, _)| keys.press_all(&[*c]));
        match kind {
            // The other one has Sinclair's first then: nobody had two of Kempston's.
            Joystick::Kempston | Joystick::Auto => press(input.pads[1], &SINCLAIR[0]),
            Joystick::Sinclair => (0..2).for_each(|i| press(input.pads[i], &SINCLAIR[i])),
            Joystick::Cursor => press(input.pads[0] | input.pads[1], &CURSOR),
        }
        // It is plugged in as long as somebody may want it, and says nothing if it is another one that is held.
        let is_there = matches!(self.joystick, Joystick::Auto | Joystick::Kempston);
        Hold { keys, kempston: is_there.then(|| if kind == Joystick::Kempston { kempston(input.pads[0]) } else { 0 }) }
    }

    fn is_starting(&self) -> bool {
        let r = &self.core.board.recorder;
        self.types != 0 || self.fast && r.plays && r.quiet() < LISTENS
    }

    fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.types.to_le_bytes());
        out.extend(self.held.map(u8::from));
    }

    fn take(&mut self, state: &[u8], whole: bool) -> Result<(), Error> {
        let mut r = Reader(state);
        let types = u16::from_le_bytes([r.byte()?, r.byte()?]);
        let held = [r.byte()? != 0, r.byte()? != 0];
        // A machine that refuses is none any more.
        let mut core = self.core.clone();
        if !core.restore(r.0, whole) {
            return Err(Error::State);
        }
        (self.core, self.types, self.held) = (core, types, held);
        Ok(())
    }
}

impl Machine for Spectrum {
    fn video(&self) -> Video {
        let timing = self.core.board.timing();
        Video { width: WIDTH, height: HEIGHT, clock: timing.clock, ticks: timing.picture() as u32 }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.recorder(&input.keys);
        let hold = match self.types() {
            Some(keys) => Hold { keys, kempston: Some(0) },
            None => self.holds(input),
        };
        self.core.hold(hold);
        self.core.run_picture(sound);
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        let line = &self.core.board.screen.dots[y * WIDTH..][..WIDTH];
        out.iter_mut().zip(line).for_each(|(out, colour)| *out = self.colours[*colour as usize & 15]);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.core.set_sound_rate(rate);
    }

    fn progress(&self) -> &Progress {
        if self.is_starting() { &Progress::Starting } else { &Progress::Running }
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

    /// What is printed on the keys of the person's keyboard: once, and until somebody says it, it is a German one.
    fn wants(&mut self) -> Option<Wish> {
        core::mem::take(&mut self.asks).then_some(Wish::Layout)
    }

    fn told(&mut self, answer: &Told) {
        if let Told::Layout(layout) = answer {
            self.layout = *layout;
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

    fn held(usages: &[u8]) -> Matrix {
        let mut keys = Keys::default();
        usages.iter().for_each(|k| keys.set(*k, true));
        typed(&keys, Layout::German)
    }

    fn pressed(all: &[char]) -> Matrix {
        let mut m = Matrix::default();
        m.press_all(all);
        m
    }

    #[test]
    fn a_german_keyboard() {
        // Z is where it is printed.
        assert_eq!(held(&[0x1C]), pressed(&['z']));
        assert_eq!(held(&[0xE1, 0x04]), pressed(&[CAPS, 'a']));
        // Shift and 2 are quotes, and no Caps Shift.
        assert_eq!(held(&[0xE1, 0x1F]), pressed(&[SYMBOL, 'p']));
        assert_eq!(held(&[0x36]), pressed(&[SYMBOL, 'n']));
        assert_eq!(held(&[0xE0, 0x13]), pressed(&[SYMBOL, 'p']));
        assert_eq!(held(&[0xE1, 0xE0]), pressed(&[CAPS, SYMBOL]));
        assert_eq!((held(&[0x2A]), held(&[0x50]), held(&[0x28])), (pressed(&[CAPS, '0']), pressed(&[CAPS, '5']), pressed(&[ENTER])));
        // An umlaut is nothing.
        assert_eq!(held(&[0x34]), Matrix::default());
    }

    #[test]
    fn joysticks() {
        assert_eq!(kempston(Pad::LEFT | Pad::UP | Pad::FIRE), stick::LEFT | stick::UP | stick::FIRE);
        assert_eq!(kempston(Pad::LEFT | Pad::RIGHT), 0);
    }

    #[test]
    fn the_right_joystick_by_itself() {
        let core = Core::new(Model::K48, flyback_spectrum::made::rom(Model::K48).into(), false);
        let mut m = Spectrum { core, id: 0, colours: ula::colours(), joystick: Joystick::Auto, fast: true, layout: Layout::default(), asks: false, types: 0, held: [false; 2] };
        let input = Input { pads: [Pad::LEFT, Pad::default()], ..Input::default() };
        let fires = Input { pads: [Pad::FIRE, Pad::default()], ..Input::default() };
        let told = |m: &Spectrum, input: &Input| {
            let hold = m.holds(input);
            (hold.keys, hold.kempston)
        };
        // In BASIC.
        assert_eq!((told(&m, &input), told(&m, &fires)), ((pressed(&[CAPS, '5']), Some(0)), (pressed(&[ENTER]), Some(0))));
        // A program that looks at the keys, and one that asks for a joystick.
        m.core.board.keys_asked = 0;
        assert_eq!((told(&m, &input), told(&m, &fires)), ((pressed(&['6']), Some(0)), (pressed(&['0']), Some(0))));
        m.core.board.stick_asked = 0;
        assert_eq!(told(&m, &input), (Matrix::default(), Some(stick::LEFT)));
        m.joystick = Joystick::Cursor;
        assert_eq!(told(&m, &input), (pressed(&['5']), None));
    }

    #[test]
    fn models_by_name() {
        assert_eq!([by_name("A (128K).z80"), by_name("A (48K-128K).tap"), by_name("A (1984)(48K).tap"), by_name("A 128K.tap")], [Some(Model::K128), Some(Model::K128), Some(Model::K48), None]);
    }
}
