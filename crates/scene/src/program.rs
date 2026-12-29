//! The programs that tools/scene/make.py makes of the shaders, with all that Mesa's compiler found out about them.
//!
//! 32 bit words, little endian. Twelve lengths: flags of the flat varyings (packet 98), the packet for the vertex cache (71), attributes,
//! numbers, patches, bytes of names, then bytes of code and words of uniforms of the fragment, the vertex and the coordinate shader. Then the
//! shader state record (36 bytes) and those of the attributes (16 each) as Mesa wrote them, without addresses; the names; the patches: which shader, which of its
//! uniforms, which number; the code; the uniforms.

use crate::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Name {
    Solid,
    Shade,
    Sky,
    Water,
    Air,
    Glow,
}

impl Name {
    pub const ALL: [Name; 6] = [Name::Solid, Name::Shade, Name::Sky, Name::Water, Name::Air, Name::Glow];

    pub fn of(kind: Kind) -> Self {
        match kind {
            Kind::Sky => Name::Sky,
            Kind::Water => Name::Water,
            Kind::Air => Name::Air,
            Kind::Glow => Name::Glow,
        }
    }

    pub fn program(self) -> Program {
        Program {
            data: match self {
                Name::Solid => include_bytes!("../programs/solid.bin"),
                Name::Shade => include_bytes!("../programs/shade.bin"),
                Name::Sky => include_bytes!("../programs/sky.bin"),
                Name::Water => include_bytes!("../programs/water.bin"),
                Name::Air => include_bytes!("../programs/air.bin"),
                Name::Glow => include_bytes!("../programs/glow.bin"),
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Program {
    data: &'static [u8],
}

const HEAD: usize = 48;
pub(crate) const RECORD: usize = 36;
pub(crate) const ATTRIBUTE: usize = 16;

impl Program {
    fn word(&self, at: usize) -> u32 {
        self.data[at..].first_chunk().map_or(0, |b| u32::from_le_bytes(*b))
    }

    fn part(&self, start: usize, len: usize) -> &'static [u8] {
        &self.data[start..start + len]
    }

    pub fn flat(&self) -> u32 {
        self.word(0)
    }

    pub fn cache(&self) -> u8 {
        self.word(4) as u8
    }

    pub fn attributes(&self) -> usize {
        self.word(8) as usize
    }

    /// How many numbers it takes; the last four are about the screen.
    pub fn numbers(&self) -> usize {
        self.word(12) as usize
    }

    pub fn record(&self) -> &'static [u8] {
        self.part(HEAD, RECORD + self.attributes() * ATTRIBUTE)
    }

    fn names_at(&self) -> usize {
        HEAD + RECORD + self.attributes() * ATTRIBUTE
    }

    #[cfg(test)]
    pub fn names(&self) -> &'static str {
        core::str::from_utf8(self.part(self.names_at(), self.word(20) as usize)).unwrap().trim_end_matches('\0')
    }

    fn patches_at(&self) -> usize {
        self.names_at() + self.word(20) as usize
    }

    pub fn code(&self, shader: usize) -> &'static [u8] {
        let before: u32 = (0..shader).map(|i| self.word(24 + i * 4)).sum();
        self.part(self.patches_at() + self.word(16) as usize * 12 + before as usize, self.word(24 + shader * 4) as usize)
    }

    /// The words of a shader's uniforms, with the numbers put in.
    pub fn uniforms<'a>(&'a self, shader: usize, numbers: &'a [f32]) -> impl Iterator<Item = u32> + 'a {
        let codes: u32 = (0..3).map(|i| self.word(24 + i * 4)).sum();
        let before: u32 = (0..shader).map(|i| self.word(36 + i * 4)).sum();
        let at = self.patches_at() + self.word(16) as usize * 12 + codes as usize + before as usize * 4;
        // They are in the order of the shaders and in it of the uniforms.
        let mut patches = (0..self.word(16) as usize).map(|i| self.patches_at() + i * 12).filter(move |&p| self.word(p) == shader as u32).peekable();
        (0..self.word(36 + shader * 4)).map(move |i| match patches.next_if(|&p| self.word(p + 4) == i) {
            Some(p) => numbers[self.word(p + 8) as usize].to_bits(),
            None => self.word(at + i as usize * 4),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{SHADE, SKY, SOLID, WATER};

    /// After a change of a shader: tools/scene/make.py.
    #[test]
    fn programs_are_those_of_the_shaders() {
        let sources = [
            include_str!("../shaders/air.frag"), include_str!("../shaders/glow.frag"), include_str!("../shaders/quad.vert"), include_str!("../shaders/shade.frag"),
            include_str!("../shaders/shade.vert"), include_str!("../shaders/sky.frag"), include_str!("../shaders/solid.frag"), include_str!("../shaders/solid.vert"),
            include_str!("../shaders/water.frag"),
        ];
        let hash = sources.iter().flat_map(|s| s.bytes()).fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
        assert_eq!(format!("{hash:#x}"), include_str!("../programs/sources").trim_end());
    }

    #[test]
    fn numbers_are_in_the_order_of_frame_rs() {
        const SCREEN: &str = "half_width half_height depth_scale depth_offset";
        let names = Name::ALL.map(|n| n.program().names());
        assert_eq!(names[0], format!("to_x:4 to_y:4 to_w:4 up:4 eye:4 sun:4 sunlight:3 skylight:3 near:1 away:3 towards:3 {SCREEN}"));
        assert_eq!(names[1], format!("to_x:4 to_y:4 to_w:4 more:2 {SCREEN}"));
        assert_eq!(names[2], format!("sun:4 zenith:3 away:3 towards:3 {SCREEN}"));
        assert_eq!(names[3], format!("sun:4 towards:3 move:3 {SCREEN}"));
        assert_eq!([names[4], names[5]], [SCREEN; 2]);
        assert_eq!(Name::ALL.map(|n| n.program().numbers() - 4), [SOLID, SHADE, SKY, WATER, 0, 0]);
    }

    #[test]
    fn every_number_gets_to_its_shader() {
        for name in Name::ALL {
            let program = name.program();
            let numbers: Vec<f32> = (0..program.numbers()).map(|i| 5000.5 + i as f32).collect();
            let mut seen: Vec<u32> = (0..3).flat_map(|s| program.uniforms(s, &numbers).collect::<Vec<_>>()).filter(|w| numbers.iter().any(|n| n.to_bits() == *w)).collect();
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), numbers.len(), "{name:?}");
            assert!((0..3).all(|s| program.code(s).len() % 8 == 0 && program.code(s).len() >= 48), "{name:?}");
            assert_eq!(program.record().len(), RECORD + if name == Name::Shade { 1 } else { 3 } * ATTRIBUTE);
        }
    }
}
