//! What a program on a PC and Flyback say to each other to control it: the subsystem `control` of an SSH connection. The PC asks, Flyback answers
//! in the same order. Everything is a length (u32, without itself), a kind and its fields; numbers have their lowest byte first.
//!
//! `crates/remote` answers, `crates/mcp` asks. Plain computation on both sides.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod hands;
mod look;
mod pack;

use alloc::{string::{String, ToString}, vec::Vec};

pub use hands::{Hands, Held, PAUSE_US};
pub use look::{Look, TILES, Tiles, different};
pub use pack::{Packer, unpack};

/// Name of the subsystem.
pub const NAME: &str = "control";
/// Goes up when one side couldn't talk to the other any more.
pub const VERSION: u8 = 1;
/// Longest question: some thousand steps.
pub const LONGEST: usize = 24 << 10;
/// Longest time for all steps of one question, and for one `Wait`.
pub const MOST_MS: u32 = 60_000;

/// Something that happens at the keys, or a pause between two of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A key of a keyboard by its usage (page 7 of the HID usage tables).
    Key(u8, bool),
    /// Steps of a mouse to the right, down, and of its wheel up.
    Mouse(i8, i8, i8),
    /// Left, right, middle: 0 to 2.
    Button(u8, bool),
    /// All that is held on pad 0 or 1 from now on: bits as `flyback_usb::Buttons`.
    Pad(u8, u32),
    /// Milliseconds.
    Rest(u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    State,
    /// What is on the screen.
    Picture,
    /// One after the other. What is held at the end stays held.
    Act(Vec<Step>),
    /// Until the picture is another one, or (`still`) didn't change for so many milliseconds. Changes in up to `spare` of its `TILES`
    /// fields don't count: a cursor that blinks.
    Wait { still: Option<u32>, most: u32, spare: u8 },
    /// An open game to the front, by its number; 0: the shell.
    Bring(u32),
    /// Another disk for the game in front, from 0.
    Insert { drive: u8, disk: Option<u8> },
}

/// What has the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scene {
    /// The start screen: any key ends it.
    #[default]
    Start,
    Shell,
    Game,
    /// Pictures from a PC.
    Sender,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    pub id: u32,
    pub title: String,
    /// `/open/Galaga`
    pub folder: String,
    pub front: bool,
    /// Not only on the card.
    pub whole: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub scene: Scene,
    /// The menu is over it.
    pub menu: bool,
    /// Which keyboard the shell has: the number of its `Layout`. 0 is the German one, 1 the US one; before there were more it was whether it is a US one.
    pub keyboard: u8,
    /// So many milliseconds somebody at the TV set still has the keys for themselves.
    pub paused: u32,
    /// Folder of the system in front, frozen or not: `/c64`.
    pub system: String,
    pub frozen: bool,
    /// The one in the drive from 0, and how many there are; 0: nothing to change.
    pub disks: u8,
    /// Which one is in each of the drives, from 0.
    pub drives: Vec<Option<u8>>,
    pub games: Vec<Game>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    State(State),
    /// Width, height, and the pixels for `unpack`.
    Picture(u16, u16, Vec<u8>),
    Done,
    /// Somebody at the TV set has the keys for so many milliseconds more. So many steps were done before; nothing is held any more.
    Paused(u32, u16),
    /// Whether it happened, and after how many milliseconds.
    Waited(bool, u32),
    /// Why not, for people.
    No(String),
}

struct Writer(Vec<u8>);

impl Writer {
    fn new(kind: u8) -> Self {
        Self(alloc::vec![0, 0, 0, 0, kind])
    }

    fn byte(&mut self, n: u8) {
        self.0.push(n);
    }

    fn short(&mut self, n: u16) {
        self.0.extend(n.to_le_bytes());
    }

    fn number(&mut self, n: u32) {
        self.0.extend(n.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u32);
        self.0.extend(text.as_bytes());
    }

    fn done(mut self) -> Vec<u8> {
        let n = self.0.len() as u32 - 4;
        self.0[..4].copy_from_slice(&n.to_le_bytes());
        self.0
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (now, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(now)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    fn yes(&mut self) -> Option<bool> {
        self.byte().map(|b| b != 0)
    }

    fn short(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(2)?.try_into().ok()?))
    }

    fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn text(&mut self) -> Option<String> {
        let n = self.number()?;
        Some(core::str::from_utf8(self.bytes(n as usize)?).ok()?.to_string())
    }
}

/// Not of this protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nonsense;

/// Takes a whole message from the beginning of what came: kind and fields. `Ok(None)`: more has to come; `Err`: longer than `most`.
pub fn take(input: &mut Vec<u8>, most: usize) -> Result<Option<Vec<u8>>, Nonsense> {
    let Some(head) = input.first_chunk() else { return Ok(None) };
    let n = u32::from_le_bytes(*head) as usize;
    if n == 0 || n > most {
        return Err(Nonsense);
    }
    if input.len() < 4 + n {
        return Ok(None);
    }
    let rest = input.split_off(4 + n);
    let mut message = core::mem::replace(input, rest);
    message.drain(..4);
    Ok(Some(message))
}

impl Step {
    fn write(self, w: &mut Writer) {
        match self {
            Step::Key(usage, down) => [1, usage, down as u8].iter().for_each(|b| w.byte(*b)),
            Step::Mouse(x, y, wheel) => [2, x as u8, y as u8, wheel as u8].iter().for_each(|b| w.byte(*b)),
            Step::Button(button, down) => [3, button, down as u8].iter().for_each(|b| w.byte(*b)),
            Step::Pad(player, held) => {
                w.byte(4);
                w.byte(player);
                w.number(held);
            }
            Step::Rest(ms) => {
                w.byte(5);
                w.short(ms);
            }
        }
    }

    fn read(r: &mut Reader) -> Option<Self> {
        Some(match r.byte()? {
            1 => Step::Key(r.byte()?, r.yes()?),
            2 => Step::Mouse(r.byte()? as i8, r.byte()? as i8, r.byte()? as i8),
            3 => Step::Button(r.byte().filter(|b| *b < 3)?, r.yes()?),
            4 => Step::Pad(r.byte().filter(|p| *p < 2)?, r.number()?),
            5 => Step::Rest(r.short()?),
            _ => return None,
        })
    }
}

impl Ask {
    pub fn write(&self) -> Vec<u8> {
        let mut w = Writer::new(match self {
            Ask::State => 1,
            Ask::Picture => 2,
            Ask::Act(_) => 3,
            Ask::Wait { .. } => 4,
            Ask::Bring(_) => 5,
            Ask::Insert { .. } => 6,
        });
        match self {
            Ask::State | Ask::Picture => {}
            Ask::Act(steps) => steps.iter().for_each(|s| s.write(&mut w)),
            Ask::Wait { still, most, spare } => {
                w.byte(still.is_some() as u8);
                w.number(still.unwrap_or(0));
                w.number(*most);
                w.byte(*spare);
            }
            Ask::Bring(id) => w.number(*id),
            Ask::Insert { drive, disk } => {
                w.byte(*drive);
                w.byte(or_none(*disk));
            }
        }
        w.done()
    }

    /// What `take` gave.
    pub fn read(message: &[u8]) -> Option<Self> {
        let mut r = Reader(message);
        let ask = match r.byte()? {
            1 => Ask::State,
            2 => Ask::Picture,
            3 => {
                let mut steps = Vec::new();
                while !r.0.is_empty() {
                    steps.push(Step::read(&mut r)?);
                }
                Ask::Act(steps)
            }
            4 => {
                let (still, quiet) = (r.yes()?, r.number()?);
                Ask::Wait { still: still.then_some(quiet), most: r.number()?, spare: r.byte()? }
            }
            5 => Ask::Bring(r.number()?),
            6 => Ask::Insert { drive: r.byte()?, disk: some(r.byte()?) },
            _ => return None,
        };
        r.0.is_empty().then_some(ask)
    }
}

/// No disk.
const NONE: u8 = 255;

fn or_none(disk: Option<u8>) -> u8 {
    disk.unwrap_or(NONE)
}

fn some(disk: u8) -> Option<u8> {
    (disk != NONE).then_some(disk)
}

impl State {
    fn write(&self, w: &mut Writer) {
        let scene = match self.scene {
            Scene::Start => 0,
            Scene::Shell => 1,
            Scene::Game => 2,
            Scene::Sender => 3,
        };
        [VERSION, scene, self.menu as u8, self.keyboard, self.frozen as u8, self.disks, self.drives.len() as u8].iter().for_each(|b| w.byte(*b));
        self.drives.iter().for_each(|d| w.byte(or_none(*d)));
        w.number(self.paused);
        w.text(&self.system);
        for g in &self.games {
            w.number(g.id);
            w.byte(g.front as u8);
            w.byte(g.whole as u8);
            w.text(&g.title);
            w.text(&g.folder);
        }
    }

    fn read(r: &mut Reader) -> Option<Self> {
        r.byte().filter(|v| *v == VERSION)?;
        let scene = match r.byte()? {
            0 => Scene::Start,
            1 => Scene::Shell,
            2 => Scene::Game,
            3 => Scene::Sender,
            _ => return None,
        };
        let (menu, keyboard, frozen, disks) = (r.yes()?, r.byte()?, r.yes()?, r.byte()?);
        let drives = (0..r.byte()?).map(|_| r.byte().map(some)).collect::<Option<_>>()?;
        let mut state = State { scene, menu, keyboard, frozen, disks, drives, paused: r.number()?, system: r.text()?, games: Vec::new() };
        while !r.0.is_empty() {
            let (id, front, whole) = (r.number()?, r.yes()?, r.yes()?);
            state.games.push(Game { id, front, whole, title: r.text()?, folder: r.text()? });
        }
        Some(state)
    }
}

impl Answer {
    pub fn write(&self) -> Vec<u8> {
        let mut w = Writer::new(match self {
            Answer::State(_) => 1,
            Answer::Picture(..) => 2,
            Answer::Done => 3,
            Answer::Paused(..) => 4,
            Answer::Waited(..) => 5,
            Answer::No(_) => 6,
        });
        match self {
            Answer::State(state) => state.write(&mut w),
            Answer::Picture(width, height, data) => {
                w.short(*width);
                w.short(*height);
                w.0.extend(data);
            }
            Answer::Done => {}
            Answer::Paused(ms, done) => {
                w.number(*ms);
                w.short(*done);
            }
            Answer::Waited(happened, ms) => {
                w.byte(*happened as u8);
                w.number(*ms);
            }
            Answer::No(why) => w.text(why),
        }
        w.done()
    }

    pub fn read(message: &[u8]) -> Option<Self> {
        let mut r = Reader(message);
        let answer = match r.byte()? {
            1 => Answer::State(State::read(&mut r)?),
            2 => Answer::Picture(r.short()?, r.short()?, core::mem::take(&mut r.0).to_vec()),
            3 => Answer::Done,
            4 => Answer::Paused(r.number()?, r.short()?),
            5 => Answer::Waited(r.yes()?, r.number()?),
            6 => Answer::No(r.text()?),
            _ => return None,
        };
        r.0.is_empty().then_some(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn there_and_back() {
        let steps = vec![Step::Key(0xE1, true), Step::Mouse(-5, 127, -1), Step::Button(2, false), Step::Pad(1, 1 << 16), Step::Rest(60_000)];
        for ask in [Ask::State, Ask::Picture, Ask::Act(steps), Ask::Act(vec![]), Ask::Wait { still: Some(300), most: 9000, spare: 4 }, Ask::Wait { still: None, most: 1, spare: 0 }, Ask::Bring(7), Ask::Insert { drive: 1, disk: Some(1) }, Ask::Insert { drive: 0, disk: None }] {
            let mut data = ask.write();
            data.push(9);
            assert_eq!(Ask::read(&take(&mut data, LONGEST).unwrap().unwrap()), Some(ask));
            assert_eq!(data, [9]);
        }
        let game = |id, front| Game { id, title: "Größe".into(), folder: "/open/x".into(), front, whole: !front };
        let state = State { scene: Scene::Game, menu: true, keyboard: 3, paused: 4000, system: "/c64".into(), frozen: true, disks: 3, drives: vec![Some(1), None], games: vec![game(1, true), game(9, false)] };
        for answer in [Answer::State(state), Answer::State(State::default()), Answer::Picture(320, 200, vec![1, 2, 3]), Answer::Done, Answer::Paused(5, 6), Answer::Waited(true, 7), Answer::No("why".into())] {
            let mut data = answer.write();
            assert_eq!(Answer::read(&take(&mut data, 1 << 20).unwrap().unwrap()), Some(answer));
        }
    }

    #[test]
    fn nonsense_is_no_question() {
        let mut short = vec![5, 0, 0, 0, 1];
        assert_eq!(take(&mut short, 100), Ok(None));
        assert_eq!(take(&mut vec![200, 0, 0, 0, 1], 100), Err(Nonsense));
        assert_eq!(take(&mut vec![0; 4], 100), Err(Nonsense));
        for bad in [&[][..], &[0], &[1, 1], &[3, 1, 4], &[3, 9], &[3, 3, 3, 1], &[3, 4, 2, 0, 0, 0, 0], &[5, 1], &[6]] {
            assert_eq!(Ask::read(bad), None, "{bad:?}");
        }
    }
}
