//! The two interrupt controllers (8259): lines 0 to 7 at the first, 8 to 15 at the second, which hangs on line 2 of the first.

use luneo_beam_pc486::kept;

#[derive(Clone, Default)]
struct Controller {
    /// Asked for, being served, not wanted.
    asked: u8,
    served: u8,
    masked: u8,
    /// The lines as they are: only a rising one asks, and only for as long as it is up.
    lines: u8,
    vector: u8,
    /// Which of its four words of setting up comes next; 0: none.
    setup: u8,
    fourth: bool,
    by_itself: bool,
    special_mask: bool,
    read_served: bool,
    /// The line with the highest priority.
    first: u8,
}

impl Controller {
    fn line(&mut self, line: u8, up: bool) {
        let bit = 1 << line;
        if up && self.lines & bit == 0 {
            self.asked |= bit;
        }
        if up {
            self.lines |= bit;
        } else {
            // Nobody took it, and it is over: whoever reads a device with its line masked must not be interrupted for that afterwards.
            self.lines &= !bit;
            self.asked &= !bit;
        }
    }

    /// The line that would interrupt now.
    fn next(&self) -> Option<u8> {
        let wanted = self.asked & !self.masked;
        if wanted == 0 || self.setup != 0 {
            return None;
        }
        for i in 0..8 {
            let line = (self.first + i) & 7;
            if self.served & 1 << line != 0 && !self.special_mask {
                return None;
            }
            if wanted & !self.served & 1 << line != 0 {
                return Some(line);
            }
        }
        None
    }

    fn acknowledge(&mut self, line: u8) {
        self.asked &= !(1 << line);
        if !self.by_itself {
            self.served |= 1 << line;
        }
    }

    fn write(&mut self, second: bool, v: u8) {
        match (second, self.setup) {
            (false, _) if v & 0x10 != 0 => {
                *self = Self { lines: self.lines, setup: 2, fourth: v & 1 != 0, ..Self::default() };
                // Bit 1: there is only one controller, no third word. Nobody has that in a PC.
            }
            (false, _) if v & 8 != 0 => {
                if v & 0x40 != 0 {
                    self.special_mask = v & 0x20 != 0;
                }
                if v & 2 != 0 {
                    self.read_served = v & 1 != 0;
                }
            }
            (false, _) => {
                let line = if v & 0x40 != 0 {
                    Some(v & 7)
                } else {
                    (0..8).map(|i| (self.first + i) & 7).find(|l| self.served & 1 << l != 0)
                };
                if v & 0x20 != 0
                    && let Some(line) = line
                {
                    self.served &= !(1 << line);
                }
                if v & 0x80 != 0
                    && let Some(line) = line
                {
                    self.first = (line + 1) & 7;
                }
            }
            (true, 0) => self.masked = v,
            (true, 2) => (self.vector, self.setup) = (v & 0xF8, 3),
            (true, 3) => self.setup = if self.fourth { 4 } else { 0 },
            (true, _) => (self.by_itself, self.setup) = (v & 2 != 0, 0),
        }
    }

    fn read(&self, second: bool) -> u8 {
        match second {
            true => self.masked,
            false if self.read_served => self.served,
            false => self.asked,
        }
    }
}

kept!(Controller { asked served masked lines vector setup fourth by_itself special_mask read_served first });

#[derive(Clone, Default)]
pub struct Interrupts {
    both: [Controller; 2],
}

kept!(Interrupts { both });

impl Interrupts {
    pub fn line(&mut self, line: u8, up: bool) {
        self.both[(line >> 3 & 1) as usize].line(line & 7, up);
        self.cascade();
    }

    /// Up and down again, for something that has no line to look at.
    pub fn pulse(&mut self, line: u8) {
        self.line(line, false);
        self.line(line, true);
    }

    fn cascade(&mut self) {
        let up = self.both[1].next().is_some();
        self.both[0].line(2, up);
    }

    pub fn wanted(&self) -> bool {
        self.both[0].next().is_some()
    }

    /// The number of the interrupt that the processor is to serve.
    pub fn acknowledge(&mut self) -> u8 {
        let Some(line) = self.both[0].next() else { return self.both[0].vector | 7 };
        self.both[0].acknowledge(line);
        if line != 2 {
            return self.both[0].vector | line;
        }
        let vector = self.both[1].vector;
        let Some(line) = self.both[1].next() else { return vector | 7 };
        self.both[1].acknowledge(line);
        // Line 2 falls, and rises again if there is more.
        self.both[0].line(2, false);
        self.cascade();
        vector | line
    }

    pub fn write(&mut self, port: u16, v: u8) {
        self.both[(port >> 7 & 1) as usize].write(port & 1 != 0, v);
        // The second one may have the next line ready.
        self.both[0].line(2, false);
        self.cascade();
    }

    pub fn read(&self, port: u16) -> u8 {
        self.both[(port >> 7 & 1) as usize].read(port & 1 != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_up() -> Interrupts {
        let mut i = Interrupts::default();
        for (port, words) in [(0x20, [0x11, 8, 4, 1]), (0xA0, [0x11, 0x70, 2, 1])] {
            i.write(port, words[0]);
            words[1..].iter().for_each(|w| i.write(port + 1, *w));
        }
        i
    }

    #[test]
    fn the_lower_line_comes_first_and_the_others_wait() {
        let mut i = set_up();
        i.pulse(1);
        i.pulse(0);
        assert_eq!(i.acknowledge(), 8);
        assert!(!i.wanted());
        i.write(0x20, 0x20);
        assert!(i.wanted());
        assert_eq!(i.acknowledge(), 9);
        // The timer may interrupt the keyboard.
        i.pulse(0);
        assert_eq!(i.acknowledge(), 8);
        i.write(0x20, 0x20);
        i.write(0x20, 0x20);
        assert!(!i.wanted());
    }

    #[test]
    fn the_second_one_comes_through_the_first() {
        let mut i = set_up();
        i.write(0xA1, 0x10);
        i.pulse(12);
        assert!(!i.wanted());
        i.pulse(14);
        i.pulse(8);
        assert_eq!(i.acknowledge(), 0x70);
        i.write(0xA0, 0x20);
        assert!(!i.wanted());
        i.write(0x20, 0x20);
        assert_eq!(i.acknowledge(), 0x76);
        i.write(0xA0, 0x20);
        i.write(0x20, 0x20);
        assert!(!i.wanted());
        i.write(0xA1, 0);
        assert_eq!(i.acknowledge(), 0x74);
    }

    /// There are drivers that ask the keyboard for something with its line masked, and take an interrupt with nothing behind it for a broken one.
    #[test]
    fn what_is_over_does_not_interrupt() {
        let mut i = set_up();
        i.write(0x21, 2);
        i.write(0xA1, 0x10);
        for line in [1, 12] {
            i.line(line, true);
            i.line(line, false);
        }
        i.write(0x21, 0);
        i.write(0xA1, 0);
        assert!(!i.wanted());
        // Still up when it is no longer masked: that is one.
        i.write(0x21, 2);
        i.line(1, true);
        i.write(0x21, 0);
        assert_eq!(i.acknowledge(), 9);
    }
}
