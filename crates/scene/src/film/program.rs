//! The programs that tools/scene/film/make.py makes of the shaders, with all that Mesa's compiler found out about them.
//!
//! 32 bit words, little endian. Thirteen lengths: flags of the flat varyings (packet 98), the packet for the vertex cache (71), attributes, numbers, bytes of names,
//! textures read, patches, then bytes of code and words of uniforms of the fragment, the vertex and the coordinate shader. Then the shader state record (36 bytes); those
//! of the attributes (16 each), whose first word is an offset and, from bit 28 on, in what: 0 the corners, 1 the instances, 2 nothing; the names; for each read of a texture which
//! one and how (the chip's sampler state, 8 bytes); the patches: which shader, which of its uniforms, what belongs there; the code; the uniforms.

#[cfg(test)]
use alloc::vec::Vec;

macro_rules! programs {
    ($($name:ident $file:literal)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Name { $($name),* }

        impl Name {
            pub const ALL: &[Name] = &[$(Name::$name),*];

            pub(crate) fn program(self) -> Program {
                Program { data: match self { $(Name::$name => include_bytes!(concat!("../../film/programs/", $file, ".bin"))),* } }
            }
        }
    };
}

programs! {
    Far "far" FarFine "far_fine" FarEdge "far_edge" Near "near" NearFine "near_fine" NearEdge "near_edge" Ship "ship" Building "building" Plant "plant" Leaves "leaves"
    Water "water" Sky "sky" Lamp "lamp" Star "star" Puff "puff" Cast "cast" Still "still" Down "down" Up "up" Streak "streak" Last "last" Letter "letter"
    Dusk "dusk" DuskFine "dusk_fine" DuskEdge "dusk_edge" Planet "planet" Veiled "veiled"
}

/// In the order of tools/scene/film/textures.h.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Texture {
    Baked, BakedNight, Fine, FineNight, Facing, Mask, Near0, Near1, Near2, Near3, Atlas, Glow, ShipColour, ShipBump, ShipStuff, ShipGlow, Noise, Waves, Around, Table, Words, Towns,
    // Drawn for each picture.
    NearShadow, FarShadow, Mirrored, Scene, Soft, Bloom, Streaks,
}

impl Texture {
    pub const ALL: [Texture; 29] = {
        use Texture::*;
        [
            Baked, BakedNight, Fine, FineNight, Facing, Mask, Near0, Near1, Near2, Near3, Atlas, Glow, ShipColour, ShipBump, ShipStuff, ShipGlow, Noise, Waves, Around, Table, Words, Towns, NearShadow, FarShadow,
            Mirrored, Scene, Soft, Bloom, Streaks,
        ]
    };
}

/// What belongs into a uniform that isn't the same for every picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// Of the numbers in the order of `names`; behind them the four about the screen.
    Number(usize),
    /// The address of a texture's state, for this read of a texture.
    State(usize),
    /// The same of how it is read.
    Sampler(usize),
}

#[derive(Clone, Copy)]
pub(crate) struct Program {
    data: &'static [u8],
}

const HEAD: usize = 52;
pub(crate) const RECORD: usize = 36;
pub(crate) const ATTRIBUTE: usize = 16;
const READ: usize = 12;
const PATCH: usize = 12;
/// Patches from here on are about textures, as in make.py.
const TEXTURES: usize = 1000;

impl Program {
    fn word(&self, at: usize) -> u32 {
        self.data[at..].first_chunk().map_or(0, |b| u32::from_le_bytes(*b))
    }

    fn length(&self, i: usize) -> usize {
        self.word(i * 4) as usize
    }

    pub fn flat(&self) -> u32 {
        self.word(0)
    }

    pub fn cache(&self) -> u8 {
        self.word(4) as u8
    }

    pub fn attributes(&self) -> usize {
        self.length(2)
    }

    /// Without the four about the screen.
    pub fn numbers(&self) -> usize {
        self.length(3)
    }

    pub fn record(&self) -> &'static [u8] {
        &self.data[HEAD..self.names_at()]
    }

    fn names_at(&self) -> usize {
        HEAD + RECORD + self.attributes() * ATTRIBUTE
    }

    /// The uniforms and how many numbers each has.
    pub fn names(&self) -> impl Iterator<Item = (&'static str, usize)> + use<> {
        let at = self.names_at();
        let text = core::str::from_utf8(&self.data[at..at + self.length(4)]).unwrap_or("").trim_end_matches('\0');
        text.split_ascii_whitespace().filter_map(|n| n.split_once(':')).filter_map(|(name, count)| Some((name, count.parse().ok()?)))
    }

    fn reads_at(&self) -> usize {
        self.names_at() + self.length(4)
    }

    /// Which textures it reads, once for each time, and the sampler states for that.
    pub fn reads(&self) -> impl Iterator<Item = (Texture, &'static [u8])> + use<> {
        let at = self.reads_at();
        self.data[at..at + self.length(5) * READ].as_chunks::<READ>().0.iter().filter_map(|r| Some((*Texture::ALL.get(r[0] as usize)?, &r[4..])))
    }

    fn patches_at(&self) -> usize {
        self.reads_at() + self.length(5) * READ
    }

    fn code_at(&self, shader: usize) -> usize {
        self.patches_at() + self.length(6) * PATCH + (0..shader).map(|i| self.length(7 + i)).sum::<usize>()
    }

    pub fn code(&self, shader: usize) -> &'static [u8] {
        let at = self.code_at(shader);
        &self.data[at..at + self.length(7 + shader)]
    }

    /// The words of a shader's uniforms. What `value` gives for an address has its lowest bits 0: there the shader says how it wants to read.
    pub fn uniforms(self, shader: usize, value: impl Fn(Slot) -> u32) -> impl Iterator<Item = u32> {
        let at = self.code_at(3) + (0..shader).map(|i| self.length(10 + i)).sum::<usize>() * 4;
        // They are in the order of the shaders and in it of the uniforms.
        let mut patches = (0..self.length(6)).map(move |i| self.patches_at() + i * PATCH).filter(move |&p| self.word(p) == shader as u32).peekable();
        (0..self.length(10 + shader)).map(move |i| {
            let word = self.word(at + i * 4);
            word | patches.next_if(|&p| self.word(p + 4) == i as u32).map_or(0, |p| {
                value(match self.word(p + 8) as usize {
                    n if n < TEXTURES => Slot::Number(n),
                    n if n % 2 == 0 => Slot::State((n - TEXTURES) / 2),
                    n => Slot::Sampler((n - TEXTURES) / 2),
                })
            })
        })
    }

    #[cfg(test)]
    fn end(&self) -> usize {
        self.code_at(3) + (0..3).map(|i| self.length(10 + i)).sum::<usize>() * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// After a change of a shader: tools/scene/film/make.py.
    /// Where in a corner and in a thing the programs read; the second half is marked as the instances' buffer.
    #[test]
    fn things_are_read_where_the_file_has_them() {
        for name in [Name::Building, Name::Plant, Name::Leaves] {
            let record = name.program().record();
            let places: Vec<u32> = record[RECORD..].as_chunks::<ATTRIBUTE>().0.iter().map(|a| u32::from_le_bytes([a[0], a[1], a[2], a[3]])).collect();
            assert_eq!(places, [0, 12, 20, 1 << 28, 1 << 28 | 8, 1 << 28 | 12], "{name:?}");
        }
    }

    #[test]
    fn programs_are_those_of_the_shaders() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/film/shaders");
        let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).collect();
        files.sort();
        files.push(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/scene/film/textures.h").into());
        let hash = files.iter().flat_map(|f| std::fs::read(f).unwrap()).fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
        assert_eq!(format!("{hash:#x}"), include_str!("../../film/programs/sources").trim_end());
    }

    #[test]
    fn textures_are_in_the_order_of_the_tool() {
        let tool = include_str!("../../../../tools/scene/film/textures.h");
        let names: Vec<_> = tool.split("{\"").skip(1).map(|t| t.split('"').next().unwrap().replace('_', "")).collect();
        assert_eq!(names, Texture::ALL.map(|t| format!("{t:?}").to_lowercase()));
    }

    #[test]
    fn programs_are_whole() {
        for &name in Name::ALL {
            let p = name.program();
            assert_eq!(p.end(), p.data.len(), "{name:?}");
            assert_eq!(p.names().map(|(_, n)| n).sum::<usize>(), p.numbers(), "{name:?}");
            assert_eq!(p.reads().count(), p.length(5), "{name:?}");
            assert!((0..3).all(|s| p.code(s).len() % 8 == 0 && p.code(s).len() >= 48), "{name:?}");
            for a in p.record()[RECORD..].as_chunks::<ATTRIBUTE>().0 {
                assert!(a[3] >> 4 <= 2 && u32::from_le_bytes([a[0], a[1], a[2], a[3] & 15]) < 48, "{name:?}: {a:x?}");
            }
        }
    }

    #[test]
    fn everything_gets_to_its_shader() {
        for &name in Name::ALL {
            let p = name.program();
            let seen = core::cell::RefCell::new(Vec::new());
            for shader in 0..3 {
                let words = p.uniforms(shader, |slot| {
                    seen.borrow_mut().push(slot);
                    0
                });
                assert_eq!(words.count(), p.length(10 + shader));
            }
            let seen = seen.into_inner();
            assert_eq!(seen.len(), p.length(6), "{name:?}: every patch once");
            assert!(seen.iter().all(|s| match *s {
                Slot::Number(n) => n < p.numbers() + 4,
                Slot::State(n) | Slot::Sampler(n) => n < p.length(5),
            }));
            assert!((0..p.length(5)).all(|n| seen.contains(&Slot::State(n)) && seen.contains(&Slot::Sampler(n))), "{name:?}");
        }
    }
}
