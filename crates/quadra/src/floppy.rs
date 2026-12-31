//! The chip for the floppy drive (SWIM 2), so far without a drive: its registers, and nothing at the lines.

#[derive(Clone, Debug, Default)]
pub struct Floppy {
    /// Read and written one after the other.
    parameters: [u8; 4],
    at: u8,
    phases: u8,
    setup: u8,
    mode: u8,
}

impl Floppy {
    pub fn read(&mut self, reg: u8) -> u8 {
        match reg & 7 {
            3 => self.parameters[self.next()],
            4 => self.phases,
            5 => self.setup,
            // The older chip could be told by this bit to behave like its forerunner; this one can't.
            6 => self.mode | 0x40,
            // The drive's line is high, as nobody is there.
            7 => 0x0C,
            _ => 0,
        }
    }

    fn next(&mut self) -> usize {
        let at = self.at as usize & 3;
        self.at = self.at.wrapping_add(1);
        at
    }

    pub fn write(&mut self, reg: u8, v: u8) {
        match reg & 7 {
            3 => {
                let at = self.next();
                self.parameters[at] = v;
            }
            4 => self.phases = v,
            5 => self.setup = v,
            // The mode's bits, to be cleared and to be set.
            6 => {
                self.mode &= !v;
                self.at = 0;
            }
            7 => self.mode |= v,
            _ => {}
        }
    }
}
