//! Everything that is tried. An input of several parts is taken apart by `Input`: whatever the bytes are, they are some.

use crate::Target;

mod bluetooth;
mod catalog;
mod classic;
mod disks;
mod files;
mod floppy;
mod media;
mod net;
mod online;
mod play;
mod shell;
mod smb;
mod ssh;
mod story;
mod terms;
mod tool;
mod usb;
mod wifi;

const KB: usize = 1 << 10;
const MB: usize = 1 << 20;

pub static ALL: &[&[Target]] = &[usb::ALL, disks::ALL, files::ALL, floppy::ALL, smb::ALL, ssh::ALL, net::ALL, terms::ALL, media::ALL, shell::ALL, bluetooth::ALL, wifi::ALL, play::ALL, online::ALL, story::ALL, classic::ALL, catalog::ALL, tool::ALL];

pub fn all() -> impl Iterator<Item = &'static Target> {
    ALL.iter().flat_map(|a| a.iter())
}

/// Takes an input apart, from the front. At its end there are only zeros.
pub struct Input<'a>(pub &'a [u8]);

impl<'a> Input<'a> {
    pub fn byte(&mut self) -> u8 {
        self.0.split_off_first().copied().unwrap_or(0)
    }

    pub fn word(&mut self) -> u16 {
        u16::from_le_bytes([self.byte(), self.byte()])
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn take(&mut self, n: usize) -> &'a [u8] {
        self.0.split_off(..n.min(self.0.len())).unwrap_or_default()
    }

    /// Its length in two bytes, then as many as there are.
    pub fn piece(&mut self) -> &'a [u8] {
        let n = self.word();
        self.take(n.into())
    }
}

/// What `Input::piece` takes apart.
pub fn pieces(all: &[&[u8]]) -> Vec<u8> {
    all.iter().flat_map(|p| [&(p.len() as u16).to_le_bytes(), *p].concat()).collect()
}
