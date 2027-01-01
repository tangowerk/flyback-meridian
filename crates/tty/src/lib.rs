//! A terminal: bytes from the other side become a screen of letters, keys become bytes for it. It knows nothing of networks or
//! pictures. `telnet` is the protocol below it.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod ansi;
pub mod letters;
mod palette;
mod petscii;
mod screen;
pub mod telnet;
pub mod transfer;

pub use palette::{C64, VGA, xterm};
pub use screen::{Cell, Screen};

use alloc::{boxed::Box, string::String, vec::Vec};

/// Who is on the other side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// BBS systems on PCs: the letters of the IBM PC, 16 colours, a line that is full goes on in the next at once.
    #[default]
    Ansi,
    /// Unix programs of today, as xterm has it: UTF-8, 256 colours.
    Xterm,
    /// The C64: 40 columns, its own codes, letters and colours.
    Petscii,
    /// ANSI with the letters of the Amiga (Latin-1).
    Amiga,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// For whoever asks something: what was held already is no answer.
    pub how: How,
}

/// How a key was pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    Anew,
    /// It only repeats.
    Held,
    /// One or the other, which is seen a moment later: in a terminal elsewhere nobody hears that a key is let go.
    Perhaps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAct {
    Down(MouseButton),
    Up(MouseButton),
    /// To another cell, perhaps with a button held.
    Move(Option<MouseButton>),
    Wheel { up: bool },
}

/// What a mouse did on the cell in this row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub row: usize,
    pub column: usize,
    pub act: MouseAct,
    pub held: Held,
}

enum Speech {
    Ansi(Box<ansi::Ansi>),
    Petscii(petscii::Petscii),
}

pub struct Terminal {
    kind: Kind,
    screen: Screen,
    speech: Speech,
    said: Said,
}

/// What a terminal has to say besides its picture.
#[derive(Default)]
pub(crate) struct Said {
    /// Answers for the other side.
    pub back: Vec<u8>,
    pub bell: bool,
    pub title: Option<String>,
}

impl Terminal {
    /// At least one column and row.
    pub fn new(kind: Kind, columns: usize, rows: usize) -> Self {
        let (ink, speech) = match kind {
            Kind::Petscii => (petscii::INK, Speech::Petscii(petscii::Petscii::default())),
            _ => (7, Speech::Ansi(Box::new(ansi::Ansi::new(kind)))),
        };
        Self { kind, screen: Screen::new(columns, rows, ink), speech, said: Said::default() }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// What it calls itself (`TERM`).
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Ansi => "ansi-bbs",
            Kind::Xterm => "xterm-256color",
            Kind::Petscii => "petscii",
            Kind::Amiga => "amiga",
        }
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// The rows that have left it at its upper edge since the last time.
    pub fn take_gone(&mut self) -> Vec<Vec<Cell>> {
        self.screen.take_gone()
    }

    /// Red, green and blue of every colour that a cell may have.
    pub fn colours(&self) -> Vec<u32> {
        match self.kind {
            Kind::Petscii => C64.into(),
            Kind::Xterm => (0..=255).map(xterm).collect(),
            _ => VGA.into(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for b in bytes {
            match &mut self.speech {
                Speech::Ansi(a) => a.byte(*b, &mut self.screen, &mut self.said),
                Speech::Petscii(p) => p.byte(*b, &mut self.screen, &mut self.said),
            }
        }
    }

    /// Bytes for the other side: answers to its questions.
    pub fn answers(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.said.back)
    }

    pub fn has_rung(&mut self) -> bool {
        core::mem::take(&mut self.said.bell)
    }

    /// If it has a new one.
    pub fn title(&mut self) -> Option<String> {
        self.said.title.take()
    }

    /// Row and column of the cursor, also if it is hidden. The column is their number if the line is full.
    pub fn place(&self) -> (usize, usize) {
        (self.screen.row, self.screen.column)
    }

    /// What a key says to the other side.
    pub fn key(&self, key: Key, held: Held) -> Vec<u8> {
        match &self.speech {
            Speech::Ansi(a) => a.key(key, held),
            Speech::Petscii(_) => petscii::key(key, held),
        }
    }

    /// The other side wants to know what the mouse does.
    pub fn wants_mouse(&self) -> bool {
        matches!(&self.speech, Speech::Ansi(a) if a.wants_mouse())
    }

    /// What it says to the other side, if that wants to know. The wheel is good for something in most programs that fill the screen.
    pub fn mouse(&self, mouse: Mouse) -> Vec<u8> {
        match &self.speech {
            Speech::Ansi(a) => a.mouse(mouse, (self.screen.columns(), self.screen.rows())),
            Speech::Petscii(_) => Vec::new(),
        }
    }

    /// A text that was in the clipboard.
    pub fn paste(&self, text: &str) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        for c in text.chars().filter(|c| !matches!(c, '\r' | '\x1B')) {
            out.extend(self.key(if c == '\n' { Key::Enter } else { Key::Char(c) }, Held::default()));
        }
        match &self.speech {
            Speech::Ansi(a) if a.brackets => [b"\x1B[200~", &out[..], b"\x1B[201~"].concat(),
            _ => out,
        }
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        self.screen.resize(columns, rows);
    }
}
