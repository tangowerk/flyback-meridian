//! The two DMA controllers (8237): channels 0 to 3 move bytes, 5 to 7 words. Here they only know where; who moves something asks [`Dma::next`].

use luneo_beam_pc486::kept;

#[derive(Clone, Copy, Default)]
struct Channel {
    base: [u16; 2],
    /// Address and count, as they are now.
    now: [u16; 2],
    page: u8,
    mode: u8,
    masked: bool,
    done: bool,
}

#[derive(Clone, Default)]
pub struct Dma {
    channels: [Channel; 8],
    upper: [bool; 2],
}

kept!(Channel { base now page mode masked done });
kept!(Dma { channels upper });

/// Channels of the page registers 80h to 8Fh.
const PAGES: [u8; 16] = [8, 2, 3, 1, 8, 8, 8, 0, 8, 6, 7, 5, 8, 8, 8, 4];

impl Dma {
    /// Which half of a number comes now: always the other one.
    fn turn(&mut self, second: bool) -> bool {
        let upper = &mut self.upper[second as usize];
        *upper = !*upper;
        !*upper
    }

    pub fn write(&mut self, port: u16, v: u8) {
        if port & 0xF0 == 0x80 {
            if let Some(c) = self.channels.get_mut(PAGES[(port & 15) as usize] as usize) {
                c.page = v;
            }
            return;
        }
        let second = port >= 0xC0;
        let (at, first) = if second { (port >> 1 & 15, 4) } else { (port & 15, 0) };
        let channel = first + (v & 3) as usize;
        match at {
            0..=7 => {
                let upper = self.turn(second);
                let c = &mut self.channels[first + (at >> 1) as usize];
                let i = (at & 1) as usize;
                c.base[i] = if upper { c.base[i] & 0xFF | (v as u16) << 8 } else { c.base[i] & 0xFF00 | v as u16 };
                c.now[i] = c.base[i];
            }
            10 => self.channels[channel].masked = v & 4 != 0,
            11 => self.channels[channel].mode = v,
            12 => self.upper[second as usize] = false,
            13 => {
                self.upper[second as usize] = false;
                self.channels[first..first + 4].iter_mut().for_each(|c| (c.masked, c.done) = (true, false));
            }
            14 => self.channels[first..first + 4].iter_mut().for_each(|c| c.masked = false),
            15 => self.channels[first..first + 4].iter_mut().enumerate().for_each(|(i, c)| c.masked = v & 1 << i != 0),
            _ => {}
        }
    }

    pub fn read(&mut self, port: u16) -> u8 {
        if port & 0xF0 == 0x80 {
            return self.channels.get(PAGES[(port & 15) as usize] as usize).map_or(0, |c| c.page);
        }
        let second = port >= 0xC0;
        let (at, first) = if second { (port >> 1 & 15, 4) } else { (port & 15, 0) };
        match at {
            0..=7 => {
                let upper = self.turn(second);
                let v = self.channels[first + (at >> 1) as usize].now[(at & 1) as usize];
                (if upper { v >> 8 } else { v }) as u8
            }
            8 => {
                let done = self.channels[first..first + 4].iter_mut().enumerate();
                done.fold(0, |all, (i, c)| all | (core::mem::take(&mut c.done) as u8) << i)
            }
            _ => 0,
        }
    }

    /// Where the next byte or word of this channel goes to or comes from, and whether it is the last one. `None`: it is switched off.
    pub fn next(&mut self, channel: usize) -> Option<(u32, bool)> {
        let c = &mut self.channels[channel & 7];
        if c.masked {
            return None;
        }
        let at = if channel < 4 { (c.page as u32) << 16 | c.now[0] as u32 } else { (c.page as u32 & 0xFE) << 16 | (c.now[0] as u32) << 1 };
        c.now[0] = if c.mode & 0x20 != 0 { c.now[0].wrapping_sub(1) } else { c.now[0].wrapping_add(1) };
        c.now[1] = c.now[1].wrapping_sub(1);
        let last = c.now[1] == 0xFFFF;
        if last {
            c.done = true;
            // It begins again by itself, or it is over.
            if c.mode & 0x10 != 0 { c.now = c.base } else { c.masked = true }
        }
        Some((at, last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring() {
        let mut d = Dma::default();
        for (port, v) in [(0x0C, 0), (0x0B, 0x59), (2, 0xFE), (2, 0x12), (3, 1), (3, 0), (0x83, 5), (0x0A, 1)] {
            d.write(port, v);
        }
        assert_eq!([d.next(1), d.next(1), d.next(1)], [Some((0x512FE, false)), Some((0x512FF, true)), Some((0x512FE, false))]);
        assert_eq!((d.read(8), d.read(8)), (2, 0));
        for (port, v) in [(0xD8, 0), (0xD6, 0x49), (0xC4, 0), (0xC4, 0x80), (0xC6, 0), (0xC6, 0), (0x8B, 3), (0xD4, 1)] {
            d.write(port, v);
        }
        assert_eq!([d.next(5), d.next(5)], [Some((0x30000, true)), None]);
    }
}
