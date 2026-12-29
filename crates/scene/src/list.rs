//! Writes control lists of the chip: packets of a code and some bits, as Mesa's `src/broadcom/cle/v3d_packet.xml` has them.

/// Memory that is filled from the beginning.
pub(crate) struct Writer<'a> {
    pub memory: &'a mut [u8],
    pub base: u32,
    pub at: usize,
    pub full: bool,
}

impl Writer<'_> {
    pub fn here(&self) -> u32 {
        self.base + self.at as u32
    }

    pub fn align(&mut self, to: usize) -> u32 {
        self.at = self.at.next_multiple_of(to);
        self.here()
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        match self.memory.get_mut(self.at..self.at + bytes.len()) {
            Some(to) => {
                to.copy_from_slice(bytes);
                self.at += bytes.len();
            }
            None => self.full = true,
        }
    }

    pub fn word(&mut self, word: u32) {
        self.bytes(&word.to_le_bytes());
    }

    pub fn packet<const N: usize>(&mut self, code: u8, fields: [Bits; N], len: usize) {
        let all = fields.iter().fold(0u128, |all, &Bits(start, value)| all | u128::from(value) << start);
        self.bytes(&[code]);
        self.bytes(&all.to_le_bytes()[..len]);
    }

    pub fn plain(&mut self, code: u8) {
        self.bytes(&[code]);
    }
}

/// First bit of a field behind the packet's code, and what is in it.
pub(crate) struct Bits(u32, u64);

pub(crate) fn bits(start: u32, value: impl Into<u64>) -> Bits {
    Bits(start, value.into())
}

pub(crate) fn float(start: u32, value: f32) -> Bits {
    Bits(start, value.to_bits().into())
}

pub(crate) const FLUSH: u8 = 4;
pub(crate) const START_BINNING: u8 = 6;
pub(crate) const END_RENDERING: u8 = 13;
pub(crate) const RETURN: u8 = 18;
pub(crate) const FLUSH_VCD: u8 = 19;
pub(crate) const GENERIC_LIST: u8 = 20;
pub(crate) const IMPLICIT_LIST: u8 = 21;
pub(crate) const SUPERTILE: u8 = 23;
pub(crate) const CLEAR: u8 = 25;
pub(crate) const END_LOADS: u8 = 26;
pub(crate) const END_TILE: u8 = 27;
pub(crate) const STORE: u8 = 29;
pub(crate) const INDEXED: u8 = 32;
pub(crate) const INDEXED_INSTANCES: u8 = 34;
pub(crate) const PLAIN: u8 = 36;
pub(crate) const PLAIN_INSTANCES: u8 = 38;
pub(crate) const BASE: u8 = 43;
pub(crate) const INDICES: u8 = 44;
pub(crate) const INSTANCE: u8 = 54;
pub(crate) const LIST_FORMAT: u8 = 56;
pub(crate) const SHADER: u8 = 64;
pub(crate) const CACHE: u8 = 71;
pub(crate) const NO_FEEDBACK: u8 = 74;
pub(crate) const STENCIL: u8 = 80;
pub(crate) const BLENDS: u8 = 83;
pub(crate) const BLEND: u8 = 84;
pub(crate) const BLEND_COLOUR: u8 = 86;
pub(crate) const WRITE_MASKS: u8 = 87;
pub(crate) const NO_CENTROIDS: u8 = 88;
pub(crate) const SAMPLES: u8 = 91;
pub(crate) const OCCLUSION: u8 = 92;
pub(crate) const CONFIG: u8 = 96;
pub(crate) const FLAT: u8 = 98;
pub(crate) const ALL_PERSPECTIVE: u8 = 99;
pub(crate) const DEPTH_OFFSET: u8 = 106;
pub(crate) const CLIP: u8 = 107;
pub(crate) const OFFSET: u8 = 108;
pub(crate) const CLIP_Z: u8 = 109;
pub(crate) const SCALE_XY: u8 = 110;
pub(crate) const SCALE_Z: u8 = 111;
pub(crate) const LAYERS: u8 = 119;
pub(crate) const BINNING: u8 = 120;
pub(crate) const RENDERING: u8 = 121;
pub(crate) const SUPERTILES: u8 = 122;
pub(crate) const LISTS: u8 = 123;
pub(crate) const TILE: u8 = 124;
pub(crate) const IMPLICIT_TILE: u8 = 125;
pub(crate) const FIRST_BLOCK: u8 = 126;
