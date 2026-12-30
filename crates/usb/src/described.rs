//! Mice, the keys for media beside them, and keyboards by radio, that describe their reports themselves: of any width, with or without ids.

use crate::hid::{BUTTON, CONSTANT, DESKTOP, Field, Main, RELATIVE, Usages, VARIABLE, walk};
use alloc::vec::Vec;

const POINTER: u32 = DESKTOP | 1;
const MOUSE: u32 = DESKTOP | 2;
const X: u32 = DESKTOP | 0x30;
const Y: u32 = DESKTOP | 0x31;
const WHEEL: u32 = DESKTOP | 0x38;
/// Power down, sleep, wake up.
const SYSTEM: core::ops::RangeInclusive<u32> = DESKTOP | 0x81..=DESKTOP | 0x88;
const CONSUMER: u32 = 0x0C << 16;
const KEYBOARD: u32 = 7 << 16;
const LETTER_A: u32 = KEYBOARD | 4;

/// The simplest reports of a mouse, which every one that boots a PC can send: the example in appendix B.2 of the specification, and the wheel
/// that most have behind it.
pub const BOOT_MOUSE: &[u8] = &[
    0x05, 1, 0x09, 2, 0xA1, 1, 0x09, 1, 0xA1, 0, 0x05, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x95, 3, 0x75, 1, 0x81, 2, 0x95, 1, 0x75, 5, 0x81, 1, //
    0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 3, 0x81, 6, 0xC0, 0xC0,
];
/// As many remotes have it, for one that doesn't give its descriptor: 1 mouse, 2 media keys, 3 power.
const REMOTE: &[u8] = &[
    0x05, 1, 0x09, 2, 0xA1, 1, 0x85, 1, 0x05, 9, 0x19, 1, 0x29, 8, 0x15, 0, 0x25, 1, 0x95, 8, 0x75, 1, 0x81, 2, //
    0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 3, 0x81, 6, 0xC0, //
    0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 2, 0x19, 0, 0x2A, 0xFF, 3, 0x15, 0, 0x26, 0xFF, 3, 0x75, 16, 0x95, 1, 0x81, 0, 0xC0, //
    0x05, 1, 0x09, 0x80, 0xA1, 1, 0x85, 3, 0x19, 0x81, 0x29, 0x88, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0xC0,
];

/// Media keys that are down at once, in a report that lists them.
pub(crate) const LISTED: usize = 4;
/// Those with a bit of their own.
pub(crate) const BITS: usize = 32;

/// How far a mouse went. The wheel: up is positive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub x: i16,
    pub y: i16,
    pub wheel: i16,
}

/// A list of what is down, by places in `usages`.
#[derive(Clone, Copy, Debug, Default)]
struct List {
    first: Field,
    count: u8,
    usages: Usages,
}

impl List {
    /// `None`: another report, or too short. A place beyond the count is 0.
    fn read(&self, id: u8, data: &[u8]) -> Option<[u16; LISTED]> {
        let mut out = [0; LISTED];
        for (n, out) in out.iter_mut().enumerate().take(self.count.into()) {
            let field = Field { bit: self.first.bit.checked_add(n as u16 * self.first.size as u16)?, ..self.first };
            let value = field.read(id, data)?;
            let place = u32::try_from(value as i64 - self.first.min as i64).ok().filter(|_| value != 0);
            *out = place.and_then(|p| self.usages.listed(p)).map_or(0, |usage| usage as u16);
        }
        (self.count > 0).then_some(out)
    }
}

/// Keys that are down: a bit for each.
pub(crate) type Down = [u32; 8];
/// Fields for keys in one description. Few have more than three.
const MOST_TYPED: usize = 8;

/// Fields for keys that belong together: a bit for each, or a list of what is down.
#[derive(Clone, Debug)]
struct Typed {
    first: Field,
    count: u16,
    usages: Usages,
    is_list: bool,
}

impl Typed {
    /// `None`: another report, or too short, or more are down than it can say.
    fn read(&self, id: u8, data: &[u8]) -> Option<Down> {
        let mut down = Down::default();
        for n in 0..self.count {
            let field = Field { bit: self.first.bit.checked_add(n.checked_mul(self.first.size.into())?)?, ..self.first };
            let value = field.read(id, data)?;
            let usage = match self.is_list {
                _ if value == 0 => None,
                false => self.usages.get(n.into()),
                true => u32::try_from(value as i64 - self.first.min as i64).ok().and_then(|place| self.usages.listed(place)),
            };
            match usage.and_then(|u| u.checked_sub(KEYBOARD)) {
                Some(1..=3) if self.is_list => return None,
                Some(usage @ 4..=0xE7) => down[usage as usize / 32] |= 1 << (usage % 32),
                _ => {}
            }
        }
        Some(down)
    }
}

/// The fields of the reports of one interface.
#[derive(Clone, Debug)]
pub(crate) struct Reports {
    ids: bool,
    len: usize,
    way: [Field; 3],
    buttons: [Field; 8],
    listed: List,
    media: [(Field, u16); BITS],
    system: [Field; 8],
    system_list: List,
    typed: Vec<Typed>,
}

/// What a report says; `None`: nothing about this.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Said {
    pub moved: Option<Moved>,
    /// Bits, and which of them the report is about.
    pub buttons: Option<(u8, u8)>,
    pub listed: Option<[u16; LISTED]>,
    pub media: Option<(u32, u32)>,
    pub system: Option<(u8, u8)>,
}

impl Reports {
    /// An empty descriptor: as `REMOTE`. `types`: its keys count, too. By cable they come in the simple reports.
    pub fn new(descriptor: &[u8], types: bool) -> Self {
        let descriptor = if descriptor.is_empty() { REMOTE } else { descriptor };
        let mut r = Self {
            ids: false, len: 0, way: Default::default(), buttons: Default::default(), listed: List::default(), media: [Default::default(); BITS],
            system: Default::default(), system_list: List::default(), typed: Vec::new(),
        };
        let (mut level, mut mouse) = (0u32, None);
        let mut media = 0;
        (r.ids, r.len) = walk(descriptor, |main| match main {
            Main::Collection { usage, application } => {
                level += 1;
                if application && mouse.is_none() && matches!(usage, Some(MOUSE | POINTER)) {
                    mouse = Some(level);
                }
            }
            Main::End => {
                mouse = mouse.filter(|&m| m != level);
                level = level.saturating_sub(1);
            }
            Main::Input { flags, .. } if flags & CONSTANT != 0 => {}
            Main::Input { global, usages, start, flags } if usages.get(0).is_some_and(|u| u & 0xFFFF_0000 == KEYBOARD) => {
                if let Some(first) = global.field(start, 0).filter(|_| types && r.typed.len() < MOST_TYPED) {
                    r.typed.push(Typed { first, count: global.count.min(256) as u16, usages: *usages, is_list: flags & VARIABLE == 0 });
                }
            }
            Main::Input { global, usages, start, flags } if flags & VARIABLE == 0 => {
                let (Some(first), Some(usage)) = (global.field(start, 0), usages.get(0)) else { return };
                let list = List { first, count: global.count.min(LISTED as u32) as u8, usages: *usages };
                if usage & 0xFFFF_0000 == CONSUMER && r.listed.count == 0 {
                    r.listed = list;
                } else if SYSTEM.contains(&usage) && r.system_list.count == 0 {
                    r.system_list = list;
                }
            }
            Main::Input { global, usages, start, flags } => {
                // More than fit into a report are not worth a look.
                for number in 0..global.count.min(1024) {
                    let (Some(field), Some(usage)) = (global.field(start, number), usages.get(number)) else { return };
                    let goes = flags & RELATIVE != 0;
                    let place = match usage {
                        // One that says where it is, not how far it went, is a tablet.
                        X if goes && mouse.is_some() => Some(&mut r.way[0]),
                        Y if goes && mouse.is_some() => Some(&mut r.way[1]),
                        WHEEL if goes && mouse.is_some() => Some(&mut r.way[2]),
                        _ if usage & 0xFFFF_0000 == BUTTON && mouse.is_some() => (usage as u16 as usize).checked_sub(1).and_then(|n| r.buttons.get_mut(n)),
                        _ if SYSTEM.contains(&usage) => r.system.get_mut((usage - SYSTEM.start()) as usize),
                        // Wider ones are knobs, and the wheel to the side.
                        _ if usage & 0xFFFF_0000 == CONSUMER && usage & 0xFFFF != 0 && field.size == 1 && media < BITS => {
                            r.media[media] = (field, usage as u16);
                            media += 1;
                            None
                        }
                        _ => None,
                    };
                    // The first one counts, if there are several mice in one.
                    if let Some(place) = place.filter(|p| p.size == 0) {
                        *place = field;
                    }
                }
            }
        });
        r
    }

    /// Whether it can move a pointer.
    pub fn is_mouse(&self) -> bool {
        self.way[0].size > 0 && self.way[1].size > 0
    }

    /// Whether one can write with it.
    pub fn is_keyboard(&self) -> bool {
        self.typed.iter().any(|t| t.usages.has(LETTER_A))
    }

    /// Whether anything in it is of use.
    pub fn is_of_use(&self) -> bool {
        self.is_mouse() || !self.typed.is_empty() || self.listed.count > 0 || self.system_list.count > 0 || self.media[0].0.size > 0 || self.system.iter().any(|s| s.size > 0)
    }

    /// Changes in `down`, a set for each group of fields, what this report is about. False: nothing.
    pub fn typed(&self, data: &[u8], down: &mut Vec<Down>) -> bool {
        let Some((id, data)) = (if self.ids { data.split_first().map(|(&id, rest)| (id, rest)) } else { Some((0, data)) }) else { return false };
        down.resize(self.typed.len(), Down::default());
        let mut known = false;
        for (typed, down) in self.typed.iter().zip(down).filter(|(t, _)| t.first.id == id) {
            known = true;
            if let Some(new) = typed.read(id, data) {
                *down = new;
            }
        }
        known
    }

    /// Bytes of the longest report.
    pub fn len(&self) -> usize {
        self.len
    }

    /// The media key of a bit in `Said::media`.
    pub fn media(&self, bit: u8) -> u16 {
        self.media[bit as usize % BITS].1
    }

    /// `None`: nothing of it is known.
    pub fn read(&self, data: &[u8]) -> Option<Said> {
        let (id, data) = if self.ids { data.split_first().map(|(&id, rest)| (id, rest))? } else { (0, data) };
        let mut known = false;
        let mut bits = |fields: &mut dyn Iterator<Item = &Field>| {
            let mut all = (0u32, 0u32);
            for (n, value) in fields.enumerate().filter_map(|(n, f)| Some((n, f.read(id, data)?))) {
                all = (all.0 | ((value != 0) as u32) << n, all.1 | 1 << n);
            }
            known |= all.1 != 0;
            (all.1 != 0).then_some(all)
        };
        let small = |(down, about): (u32, u32)| (down as u8, about as u8);
        let buttons = bits(&mut self.buttons.iter()).map(small);
        let media = bits(&mut self.media.iter().map(|m| &m.0));
        let mut system = bits(&mut self.system.iter()).map(small);
        let way = self.way.map(|f| f.read(id, data));
        let moved = way.iter().any(Option::is_some).then(|| {
            let [x, y, wheel] = way.map(|v| v.unwrap_or(0).clamp(-0x7FFF, 0x7FFF) as i16);
            Moved { x, y, wheel }
        });
        if let Some(all) = self.system_list.read(id, data) {
            let bit = |usage: u16| (usage as u32 | DESKTOP).checked_sub(*SYSTEM.start()).filter(|b| *b < 8).map_or(0, |b| 1 << b);
            system = Some((all.into_iter().map(bit).fold(0, |a, b| a | b), 0xFF));
        }
        let listed = self.listed.read(id, data);
        (known || moved.is_some() || listed.is_some() || system.is_some()).then_some(Said { moved, buttons, listed, media, system })
    }
}

/// Whether a descriptor is that of something that moves a pointer.
pub fn is_mouse(descriptor: &[u8]) -> bool {
    !descriptor.is_empty() && Reports::new(descriptor, false).is_mouse()
}
