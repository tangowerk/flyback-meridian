//! Controllers that describe their reports themselves: the report descriptor of the USB HID specification 1.11, as far as
//! gamepads and joysticks use it. The numbers of the usages are from the HID usage tables.

use crate::{Buttons, Pad, Stick};

// Usage pages, in the upper half of a usage
pub(crate) const DESKTOP: u32 = 1 << 16;
const SIMULATION: u32 = 2 << 16;
pub(crate) const BUTTON: u32 = 9 << 16;

const JOYSTICK: u32 = DESKTOP | 4;
const GAMEPAD: u32 = DESKTOP | 5;
const MULTI_AXIS: u32 = DESKTOP | 8;
const HAT: u32 = DESKTOP | 0x39;
const CROSS: core::ops::RangeInclusive<u32> = DESKTOP | 0x90..=DESKTOP | 0x93;
/// As the usages of the cross are numbered.
const CROSS_BUTTONS: [Buttons; 4] = [Buttons::UP, Buttons::DOWN, Buttons::RIGHT, Buttons::LEFT];

// Tag and type of an item, without its length
const INPUT: u8 = 0x80;
const COLLECTION: u8 = 0xA0;
const END_COLLECTION: u8 = 0xC0;
const USAGE_PAGE: u8 = 0x04;
const LOGICAL_MIN: u8 = 0x14;
const LOGICAL_MAX: u8 = 0x24;
const REPORT_SIZE: u8 = 0x74;
const REPORT_ID: u8 = 0x84;
const REPORT_COUNT: u8 = 0x94;
const PUSH: u8 = 0xA4;
const POP: u8 = 0xB4;
const USAGE: u8 = 0x08;
const USAGE_MIN: u8 = 0x18;
const USAGE_MAX: u8 = 0x28;
const LONG: u8 = 0xFE;

const APPLICATION: u32 = 1;
pub(crate) const CONSTANT: u32 = 1;
pub(crate) const VARIABLE: u32 = 1 << 1;
pub(crate) const RELATIVE: u32 = 1 << 2;

/// One item: tag and type, its value, and the value with its sign.
struct Item {
    tag: u8,
    len: usize,
    value: u32,
    signed: i32,
}

/// Ends where something is cut off.
fn items(mut data: &[u8]) -> impl Iterator<Item = Item> {
    core::iter::from_fn(move || {
        let (&first, rest) = data.split_first()?;
        if first == LONG {
            let skip = 2 + *rest.first()? as usize;
            data = rest.get(skip..)?;
            return Some(Item { tag: LONG, len: 0, value: 0, signed: 0 });
        }
        let len = [0, 1, 2, 4][first as usize & 3];
        let (bytes, rest) = rest.split_at_checked(len)?;
        data = rest;
        let value = bytes.iter().rev().fold(0, |value, &b| value << 8 | b as u32);
        let signed = match len {
            1 => value as i8 as i32,
            2 => value as i16 as i32,
            _ => value as i32,
        };
        Some(Item { tag: first & !3, len, value, signed })
    })
}

/// Whether a keyboard's reports are those of the boot protocol anyway: 8 bytes without an id.
pub fn is_boot_keyboard(descriptor: &[u8]) -> bool {
    let (mut size, mut count, mut bits) = (0u32, 0u32, 0u32);
    for item in items(descriptor) {
        match item.tag {
            REPORT_ID => return false,
            REPORT_SIZE => size = item.value,
            REPORT_COUNT => count = item.value,
            INPUT => bits = bits.saturating_add(size.saturating_mul(count)),
            _ => {}
        }
    }
    bits == 64
}

/// What a descriptor says about the reports, in its order.
pub(crate) enum Main<'a> {
    Collection { usage: Option<u32>, application: bool },
    End,
    /// Fields that begin at bit `start`; `flags` as the specification has them.
    Input { global: &'a Global, usages: &'a Usages, start: u32, flags: u32 },
}

/// Goes through a descriptor. Returns whether the reports begin with an id, and the bytes of the longest one.
pub(crate) fn walk(descriptor: &[u8], mut tell: impl FnMut(Main)) -> (bool, usize) {
    let (mut global, mut stack, mut depth) = (Global::default(), [Global::default(); 4], 0);
    let mut usages = Usages::default();
    // Bits so far in the reports of each id.
    let mut used = [(0u8, 0u32); 16];
    let mut reports = 1;
    let (mut ids, mut len) = (false, 0);
    for item in items(descriptor) {
        // Usages of 4 bytes bring their page along.
        let usage = if item.len == 4 { item.value } else { global.page << 16 | item.value };
        match item.tag {
            USAGE_PAGE => global.page = item.value & 0xFFFF,
            LOGICAL_MIN => global.min = item.signed,
            LOGICAL_MAX => global.max = (item.value, item.signed),
            REPORT_SIZE => global.size = item.value,
            REPORT_COUNT => global.count = item.value,
            REPORT_ID => {
                ids = true;
                global.id = item.value as u8;
                if !used[..reports].iter().any(|r| r.0 == global.id) && reports < used.len() {
                    used[reports].0 = global.id;
                    reports += 1;
                }
            }
            PUSH if depth < stack.len() => {
                stack[depth] = global;
                depth += 1;
            }
            POP if depth > 0 => {
                depth -= 1;
                global = stack[depth];
            }
            USAGE => usages.add(usage, usage),
            USAGE_MIN => usages.min = usage,
            USAGE_MAX => usages.add(usages.min, usage),
            COLLECTION => tell(Main::Collection { usage: usages.get(0), application: item.value == APPLICATION }),
            END_COLLECTION => tell(Main::End),
            INPUT => {
                let bits = global.size.saturating_mul(global.count);
                if let Some((_, start)) = used[..reports].iter_mut().find(|r| r.0 == global.id) {
                    tell(Main::Input { global: &global, usages: &usages, start: *start, flags: item.value });
                    *start = start.saturating_add(bits);
                    len = len.max((*start as usize).div_ceil(8) + ids as usize);
                }
            }
            _ => {}
        }
        if item.tag & 0x0C == 0 {
            usages = Usages::default(); // they are for one main item
        }
    }
    (ids, len)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Global {
    page: u32,
    min: i32,
    /// Meant with a sign only if the minimum is negative: many say 0 to 255 in one byte.
    max: (u32, i32),
    pub size: u32,
    pub count: u32,
    id: u8,
}

impl Global {
    /// Number `number` of the fields that begin at bit `start`.
    pub fn field(&self, start: u32, number: u32) -> Option<Field> {
        let max = if self.min < 0 { self.max.1 } else { self.max.0.min(i32::MAX as u32) as i32 };
        let size = u8::try_from(self.size).ok().filter(|s| (1..=32).contains(s))?;
        let bit = u16::try_from(start.checked_add(number.checked_mul(self.size)?)?).ok()?;
        Some(Field { id: self.id, size, bit, min: self.min, max })
    }
}

/// Usages in the order they were named, as ranges.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Usages {
    ranges: [(u32, u32); 32],
    len: usize,
    min: u32,
}

impl Usages {
    fn add(&mut self, first: u32, last: u32) {
        // A descriptor with more has the rest without a name.
        if let Some(range) = self.ranges.get_mut(self.len).filter(|_| first <= last) {
            *range = (first, last);
            self.len += 1;
        }
    }

    /// Of place `number` in a list of what is down. Of one range some send more than they said they would.
    pub fn listed(&self, number: u32) -> Option<u32> {
        match &self.ranges[..self.len] {
            [(first, _)] => first.checked_add(number),
            all => {
                let count = all.iter().fold(0u32, |n, (first, last)| n.saturating_add((last - first).saturating_add(1)));
                self.get(number).filter(|_| number < count)
            }
        }
    }

    pub fn has(&self, usage: u32) -> bool {
        self.ranges[..self.len].iter().any(|(first, last)| (*first..=*last).contains(&usage))
    }

    /// Of the control with this number; the last one is for all that follow.
    pub fn get(&self, mut number: u32) -> Option<u32> {
        let ranges = &self.ranges[..self.len];
        for &(first, last) in ranges {
            if number <= last - first {
                return Some(first + number);
            }
            number -= (last - first).saturating_add(1);
        }
        ranges.last().map(|r| r.1)
    }
}

/// Where a value is in the reports.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Field {
    pub id: u8,
    /// 1 to 32; 0: there is no such field.
    pub size: u8,
    /// Its first bit, after the id.
    pub bit: u16,
    pub min: i32,
    pub max: i32,
}

impl Field {
    /// None if the report is another one, or too short.
    pub fn read(&self, id: u8, data: &[u8]) -> Option<i32> {
        if self.size == 0 || self.id != id {
            return None;
        }
        let (first, shift) = (self.bit as usize / 8, self.bit as usize % 8);
        let bytes = data.get(first..first + (shift + self.size as usize).div_ceil(8))?;
        let all = bytes.iter().rev().fold(0u64, |all, &b| all << 8 | b as u64) >> shift;
        let unused = 32 - self.size as u32;
        let value = (all as u32) << unused;
        Some(if self.min < 0 { value as i32 >> unused } else { (value >> unused).min(i32::MAX as u32) as i32 })
    }

    /// From 0 to 65535; the middle if it has no range.
    fn scaled(&self, value: i32) -> u16 {
        let range = self.max as i64 - self.min as i64;
        if range <= 0 {
            return 0x8000;
        }
        let value = value.clamp(self.min, self.max) as i64 - self.min as i64;
        ((value * 65535 + range / 2) / range) as u16
    }
}

/// A list of the buttons that are down, in place of a bit for each.
#[derive(Clone, Copy, Debug, Default)]
struct Array {
    first: Field,
    count: u8,
    /// Button number of the lowest value.
    button: u32,
}

// Places in `axes`
const X: usize = 0;
const Y: usize = 1;
const Z: usize = 2;
const RX: usize = 3;
const RY: usize = 4;
const RZ: usize = 5;
const GAS: usize = 6;
const BRAKE: usize = 7;

fn axis(usage: u32) -> Option<usize> {
    const FIRST: u32 = DESKTOP | 0x30;
    const LAST: u32 = DESKTOP | 0x35;
    const ACCELERATOR: u32 = SIMULATION | 0xC4;
    const BRAKE_PEDAL: u32 = SIMULATION | 0xC5;
    match usage {
        FIRST..=LAST => Some((usage - FIRST) as usize),
        ACCELERATOR => Some(GAS),
        BRAKE_PEDAL => Some(BRAKE),
        _ => None,
    }
}

/// On the page of a remote's keys: for recording, and what those for Android have in place of the guide and back buttons.
const REMOTE: [u32; 3] = [0xC_00B2, 0xC_0223, 0xC_0224];
const REMOTE_BUTTONS: [Buttons; 3] = [Buttons::SHARE, Buttons::GUIDE, Buttons::BACK];
const BUTTONS: usize = 24;

/// What the buttons mean, from number 1 on. The specification leaves that open; these orders are the common ones, by the
/// place on the controller (from the list of SDL's community, SDL_GameControllerDB).
type Order = &'static [Buttons];

const fn order<const N: usize>(buttons: [Buttons; N]) -> [Buttons; N] {
    buttons
}

use Buttons as B;
/// Most: Logitech, PlayStation 4 and 5, those for the Switch.
const COMMON: Order = &order([
    B::X, B::A, B::B, B::Y, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::LEFT_TRIGGER, B::RIGHT_TRIGGER, B::BACK, B::START, B::LEFT_STICK,
    B::RIGHT_STICK, B::GUIDE,
]);
/// Joysticks with few buttons (THEC64, Competition Pro): the first one fires.
const FEW: Order = &order([B::A, B::B, B::X, B::Y, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::BACK, B::START]);
const FOUR: Order = &order([B::A, B::B, B::BACK, B::START]);
/// As Android numbers them.
const ANDROID: Order = &order([
    B::A, B::B, B::GUIDE, B::X, B::Y, B::NONE, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::LEFT_TRIGGER, B::RIGHT_TRIGGER, B::BACK, B::START,
    B::GUIDE, B::LEFT_STICK, B::RIGHT_STICK,
]);
/// The same by the letters on them, where those are Nintendo's: A is the right one, X the upper one.
const LETTERS: Order = &order([
    B::B, B::A, B::GUIDE, B::Y, B::X, B::NONE, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::LEFT_TRIGGER, B::RIGHT_TRIGGER, B::BACK, B::START,
    B::GUIDE, B::LEFT_STICK, B::RIGHT_STICK,
]);
/// Many without a name and in the shape of old consoles' controllers.
const TOP_FIRST: Order = &order([
    B::Y, B::B, B::A, B::X, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::LEFT_TRIGGER, B::RIGHT_TRIGGER, B::BACK, B::START, B::LEFT_STICK,
    B::RIGHT_STICK, B::GUIDE,
]);
const TOP_FIRST_TRIGGERS_FIRST: Order = &order([
    B::Y, B::B, B::A, B::X, B::LEFT_TRIGGER, B::RIGHT_TRIGGER, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::BACK, B::START, B::LEFT_STICK,
    B::RIGHT_STICK, B::GUIDE,
]);
const TOP_FIRST_FEW: Order = &order([B::Y, B::B, B::A, B::X, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::BACK, B::START]);
const RIGHT_FIRST_FEW: Order = &order([B::B, B::A, B::Y, B::X, B::LEFT_SHOULDER, B::RIGHT_SHOULDER, B::BACK, B::START]);

const MICROSOFT: u16 = 0x045E;
/// 8BitDo, whose controllers name 15 buttons, also those that they don't have (with their switch at D or A, or held B while switched on).
const EIGHT_BIT_DO: u16 = 0x2DC8;
/// Of these the letters are where Xbox has them; on all others where Nintendo has them.
const LIKE_XBOX: [u16; 20] = [
    0x2101, 0x2869, 0x3011, 0x3012, 0x3013, 0x3015, 0x3016, 0x3017, 0x3019, 0x301B, 0x301D, 0x3100, 0x5006, 0x5101, 0x5107, 0x5108, 0x6012, 0x6728, 0x901B, 0x9025,
];

/// Those that can't be told by their descriptor: vendor and product.
const KNOWN: [(u16, u16, Order); 25] = [
    (0x0079, 0x0006, TOP_FIRST),
    (0x0079, 0x0011, TOP_FIRST),
    (0x0079, 0x0126, TOP_FIRST),
    (0x0810, 0xE501, TOP_FIRST),
    (0x081F, 0xE401, TOP_FIRST),
    (0x0E8F, 0x0003, TOP_FIRST),
    (0x0E8F, 0x0008, TOP_FIRST),
    (0x12BD, 0xD015, TOP_FIRST),
    (0x2563, 0x0523, TOP_FIRST),
    (0x2563, 0x0575, TOP_FIRST),
    (0x0810, 0x0001, TOP_FIRST_TRIGGERS_FIRST),
    (0x0810, 0x0003, TOP_FIRST_TRIGGERS_FIRST),
    (0x054C, 0x0CDA, TOP_FIRST_TRIGGERS_FIRST),
    (0x0CA3, 0x0025, TOP_FIRST),
    (0x1C59, 0x0026, TOP_FIRST_FEW),
    (0x0583, 0x2060, RIGHT_FIRST_FEW),
    (0x0CA3, 0x0027, TOP_FIRST),
    (0x0CA3, 0x0028, TOP_FIRST),
    (0x11FF, 0x3331, TOP_FIRST),
    (0x2563, 0x0578, TOP_FIRST),
    (0x2563, 0x057A, TOP_FIRST),
    (0x0078, 0x0006, TOP_FIRST_TRIGGERS_FIRST),
    (0x0B43, 0x0003, TOP_FIRST_TRIGGERS_FIRST),
    (0x11FF, 0x3341, TOP_FIRST_TRIGGERS_FIRST),
    (0x1D79, 0x0301, TOP_FIRST_TRIGGERS_FIRST),
];

/// A controller with its report descriptor read, and its state: a report may have only a part of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hid {
    axes: [Field; 8],
    hat: Field,
    cross: [Field; 4],
    buttons: [Field; BUTTONS],
    /// A remote's keys, as in `REMOTE`.
    remote: [Field; 3],
    array: Array,
    order: Order,
    /// The axes of the right stick and of the triggers.
    right: Option<[usize; 2]>,
    triggers: Option<[usize; 2]>,
    ids: bool,
    /// Bytes of the longest report.
    len: usize,
    values: [i32; 8],
    held: u32,
    listed: u32,
    arrows: Buttons,
    pushed: Buttons,
}

impl Hid {
    /// None if it isn't a gamepad or joystick. `number`: which one from 0, if there are several.
    pub fn new(descriptor: &[u8], vendor: u16, product: u16, number: usize) -> Option<Self> {
        let mut pad = Self {
            axes: Default::default(), hat: Field::default(), cross: Default::default(), buttons: Default::default(), remote: Default::default(),
            array: Array::default(), order: COMMON, right: None, triggers: None, ids: false, len: 0, values: [0; 8], held: 0, listed: 0,
            arrows: Buttons::NONE, pushed: Buttons::NONE,
        };
        pad.read(descriptor, number);
        let has = |at: usize| pad.axes[at].size > 0;
        let count = pad.buttons.iter().filter(|b| b.size > 0).count();
        if count == 0 && pad.array.count == 0 {
            return None;
        }
        let known = KNOWN.iter().find(|k| (k.0, k.1) == (vendor, product));
        let named = |number: usize| pad.buttons[number - 1].size > 0;
        let order = match count {
            _ if let Some(known) = known => known.2,
            11.. if vendor == EIGHT_BIT_DO => if LIKE_XBOX.contains(&product) { ANDROID } else { LETTERS },
            // By radio; it has them all in its list.
            15 if vendor == MICROSOFT => ANDROID,
            // It leaves out the two that a controller doesn't have.
            6.. if named(1) && named(4) && named(5) && !named(3) && !named(6) => ANDROID,
            0 | 9.. => COMMON,
            1..=4 => FOUR,
            _ => FEW,
        };
        // Z and Rz are mostly the right stick, but on some the triggers: those look different from X.
        let like_x = |at: usize| {
            let (a, x) = (&pad.axes[at], &pad.axes[X]);
            (a.size, a.min, a.max) == (x.size, x.min, x.max)
        };
        let (z, r) = (has(Z) && has(RZ), has(RX) && has(RY));
        let (right, triggers) = match (z, r) {
            (true, true) if !like_x(Z) && like_x(RX) => (Some([RX, RY]), Some([Z, RZ])),
            (true, true) => (Some([Z, RZ]), Some([RX, RY])),
            (true, false) => (Some([Z, RZ]), None),
            (false, true) => (Some([RX, RY]), None),
            (false, false) => (None, None),
        };
        let triggers = if has(GAS) && has(BRAKE) { Some([BRAKE, GAS]) } else { triggers };
        // Until the first report: the sticks in their middle, the triggers let go.
        for (at, field) in pad.axes.iter().enumerate() {
            let rest = if triggers.is_some_and(|t| t.contains(&at)) { field.min as i64 } else { (field.min as i64 + field.max as i64 + 1) / 2 };
            pad.values[at] = rest as i32;
        }
        (pad.order, pad.right, pad.triggers) = (order, right, triggers);
        Some(pad)
    }

    /// Finds the fields.
    fn read(&mut self, descriptor: &[u8], number: usize) {
        // How deep in collections, since where in the controller, and how many of them there were.
        let (mut level, mut inside, mut found) = (0u32, None, 0);
        (self.ids, self.len) = walk(descriptor, |main| match main {
            Main::Collection { usage, application } => {
                level += 1;
                if application && inside.is_none() && matches!(usage, Some(JOYSTICK | GAMEPAD | MULTI_AXIS)) {
                    inside = (found == number).then_some(level);
                    found += 1;
                }
            }
            Main::End => {
                inside = inside.filter(|&i| i != level);
                level = level.saturating_sub(1);
            }
            Main::Input { global, usages, start, flags } => {
                if inside.is_some() && flags & (CONSTANT | RELATIVE) == 0 {
                    self.add(global, usages, start, flags & VARIABLE != 0);
                }
            }
        });
    }

    /// Takes in the fields of one item, which begin at bit `start`.
    fn add(&mut self, global: &Global, usages: &Usages, start: u32, variable: bool) {
        if !variable {
            if let (Some(first), Some(usage)) = (global.field(start, 0), usages.get(0))
                && usage & 0xFFFF_0000 == BUTTON
                && self.array.count == 0
            {
                self.array = Array { first, count: global.count.min(32) as u8, button: usage & 0xFFFF };
            }
            return;
        }
        // More than fit into a report are not worth a look.
        for number in 0..global.count.min(1024) {
            let (Some(field), Some(usage)) = (global.field(start, number), usages.get(number)) else { return };
            let place = match usage {
                HAT => Some(&mut self.hat),
                _ if let Some(at) = REMOTE.iter().position(|r| *r == usage) => Some(&mut self.remote[at]),
                _ if CROSS.contains(&usage) => self.cross.get_mut((usage - CROSS.start()) as usize),
                _ if usage & 0xFFFF_0000 == BUTTON => (usage as u16 as usize).checked_sub(1).and_then(|n| self.buttons.get_mut(n)),
                _ => axis(usage).map(|a| &mut self.axes[a]),
            };
            // Some name an axis twice, and the second one is real; but another report is only another view.
            if let Some(place) = place.filter(|p| p.size == 0 || p.id == field.id) {
                *place = field;
            }
        }
    }

    /// Bytes to ask for: a report may come in several packets.
    pub fn report_len(&self) -> usize {
        self.len
    }

    /// The new state; None if nothing of it is in the report.
    pub fn report(&mut self, data: &[u8]) -> Option<Pad> {
        let (id, data) = if self.ids { data.split_first().map(|(&id, rest)| (id, rest))? } else { (0, data) };
        let mut known = false;
        for (field, value) in self.axes.iter().zip(&mut self.values) {
            if let Some(new) = field.read(id, data) {
                (*value, known) = (new, true);
            }
        }
        for (number, field) in self.buttons.iter().enumerate() {
            if let Some(value) = field.read(id, data) {
                // Some tell how hard a button is pressed.
                let down = if field.size == 1 { value != 0 } else { value != field.min && field.scaled(value) >= 0x4000 };
                self.held = self.held & !(1 << number) | (down as u32) << number;
                known = true;
            }
        }
        if let Some(listed) = self.listed(id, data) {
            (self.listed, known) = (listed, true);
        }
        if let Some(value) = self.hat.read(id, data) {
            (self.arrows, known) = (hat(&self.hat, value), true);
        }
        for (field, button) in self.cross.iter().zip(CROSS_BUTTONS).chain(self.remote.iter().zip(REMOTE_BUTTONS)) {
            if let Some(value) = field.read(id, data) {
                self.pushed = Buttons(self.pushed.0 & !button.0) | button.when(value != 0);
                known = true;
            }
        }
        known.then(|| self.pad())
    }

    fn listed(&self, id: u8, data: &[u8]) -> Option<u32> {
        let Array { first, count, button } = self.array;
        let mut all = 0;
        for number in 0..count as u16 {
            let field = Field { bit: first.bit.checked_add(number * first.size as u16)?, ..first };
            let value = field.read(id, data)?;
            // Outside of the range: no button.
            if (first.min..=first.max).contains(&value) {
                let number = (value as i64 - first.min as i64) + button as i64 - 1;
                if (0..BUTTONS as i64).contains(&number) {
                    all |= 1 << number;
                }
            }
        }
        (count > 0).then_some(all)
    }

    fn pad(&self) -> Pad {
        let value = |at: usize| if self.axes[at].size > 0 { self.axes[at].scaled(self.values[at]) } else { 0x8000 };
        let stick = |x, y| Stick { x: (value(x) ^ 0x8000) as i16, y: (value(y) ^ 0x8000) as i16 };
        let down = self.held | self.listed;
        let (mut buttons, mut unknown) = (self.arrows | self.pushed, down);
        for (number, &button) in self.order.iter().enumerate().filter(|(_, b)| **b != B::NONE) {
            buttons |= button.when(down >> number & 1 != 0);
            unknown &= !(1 << number);
        }
        let triggers = match self.triggers {
            Some([left, right]) => [(value(left) >> 8) as u8, (value(right) >> 8) as u8],
            None => [Buttons::LEFT_TRIGGER, Buttons::RIGHT_TRIGGER].map(|t| if buttons.has(t) { 255 } else { 0 }),
        };
        Pad { unknown, ..Pad::new(buttons, stick(X, Y), self.right.map_or(Stick::default(), |[x, y]| stick(x, y)), triggers) }
    }
}

/// The directions of a hat switch: clockwise from the top, in 4 or 8 steps. Outside of its range it is let go.
fn hat(field: &Field, value: i32) -> Buttons {
    use Buttons as B;
    const AROUND: [Buttons; 4] = [B::UP, B::RIGHT, B::DOWN, B::LEFT];
    if !(field.min..=field.max).contains(&value) {
        return B::NONE;
    }
    let step = value as i64 - field.min as i64;
    let eighth = if field.max as i64 - field.min as i64 == 3 { step * 2 } else { step };
    if eighth > 7 {
        return B::NONE;
    }
    let (at, between) = (eighth as usize / 2, eighth % 2 == 1);
    AROUND[at] | AROUND[(at + 1) % 4].when(between)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kind most cheap ones and the PlayStation 4's use: sticks of 8 bits, hat, 13 buttons, 2 triggers, with an id.
    const PAD: &[u8] = &[
        0x05, 1, 0x09, 5, 0xA1, 1, 0x85, 1, //
        0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 4, 0x81, 2, //
        0x09, 0x39, 0x15, 0, 0x25, 7, 0x75, 4, 0x95, 1, 0x81, 0x42, //
        0x05, 9, 0x19, 1, 0x29, 14, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 14, 0x81, 2, //
        0x06, 0, 0xFF, 0x09, 0x20, 0x75, 6, 0x95, 1, 0x81, 2, //
        0x05, 1, 0x09, 0x33, 0x09, 0x34, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 2, 0x81, 2, //
        0x85, 2, 0x06, 0, 0xFF, 0x09, 0x21, 0x95, 31, 0xB1, 2, 0xC0,
    ];

    /// THEC64 in kind: two axes and 8 buttons, no id.
    const JOY: &[u8] = &[
        0x05, 1, 0x09, 4, 0xA1, 1, 0xA1, 2, 0x75, 8, 0x95, 2, 0x15, 0, 0x26, 0xFF, 0, 0x09, 0x30, 0x09, 0x31, 0x81, 2, //
        0x05, 9, 0x19, 1, 0x29, 8, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0xC0, 0xC0,
    ];

    fn pad(descriptor: &[u8]) -> Hid {
        Hid::new(descriptor, 0, 0, 0).expect("a controller")
    }

    #[test]
    fn a_common_gamepad() {
        let mut p = pad(PAD);
        assert_eq!(p.report_len(), 10);
        let state = p.report(&[1, 128, 128, 128, 128, 8, 0, 0, 0, 0]).unwrap();
        assert_eq!((state.buttons, state.triggers), (B::NONE, [0, 0]));
        assert!([state.left, state.right].iter().all(|s| *s == Stick { x: 128, y: 128 }));
        // Hat up and right, the second button; the right trigger as an axis and a button.
        let state = p.report(&[1, 0, 255, 255, 0, 0x21, 0x08, 0, 0, 200]).unwrap();
        assert_eq!(state.buttons, B::UP | B::RIGHT | B::A | B::RIGHT_TRIGGER);
        assert_eq!((state.left, state.right), (Stick { x: -32768, y: 32767 }, Stick { x: 32767, y: -32768 }));
        assert_eq!(state.triggers, [0, 200]);
        // Button 13
        assert_eq!(p.report(&[1, 128, 128, 128, 128, 8, 0, 1, 0, 0]).unwrap().buttons, B::GUIDE);
        assert!(p.report(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert!(p.report(&[]).is_none());
    }

    #[test]
    fn a_short_report_keeps_the_rest() {
        let mut p = pad(PAD);
        p.report(&[1, 128, 128, 128, 128, 0x28, 0, 0, 0, 0]);
        let state = p.report(&[1, 0, 128]).unwrap();
        assert_eq!((state.left.x, state.buttons), (-32768, B::A));
    }

    #[test]
    fn a_joystick_fires_with_its_first_button() {
        let mut p = pad(JOY);
        assert_eq!(p.report_len(), 3);
        let state = p.report(&[0, 127, 0b0100_0001]).unwrap();
        assert_eq!((state.buttons, state.left.x), (B::A | B::BACK, -32768));
        assert_eq!(state.left.directions(B::NONE), B::LEFT);
        // The same descriptor from one that is known for another order.
        let mut p = Hid::new(JOY, 0x1C59, 0x26, 0).unwrap();
        assert_eq!(p.report(&[127, 127, 1]).unwrap().buttons, B::Y);
    }

    #[test]
    fn signed_values_of_odd_widths() {
        // X with 10 bits from -512 to 511, Y with 12 bits from 0 to 4095, 4 buttons
        let mut p = pad(&[
            0x05, 1, 0x09, 4, 0xA1, 1, 0x09, 0x30, 0x16, 0, 0xFE, 0x26, 0xFF, 1, 0x75, 10, 0x95, 1, 0x81, 2, //
            0x09, 0x31, 0x15, 0, 0x26, 0xFF, 0x0F, 0x75, 12, 0x81, 2, //
            0x05, 9, 0x19, 1, 0x29, 4, 0x25, 1, 0x75, 1, 0x95, 4, 0x81, 2, 0xC0,
        ]);
        let mut report = |x: i32, y: u32, buttons: u32| {
            let all = x as u32 & 0x3FF | y << 10 | buttons << 22;
            p.report(&all.to_le_bytes()).unwrap()
        };
        let state = report(-512, 4095, 0b1001);
        assert_eq!((state.left, state.buttons), (Stick { x: -32768, y: 32767 }, B::A | B::START));
        let state = report(511, 0, 0);
        assert_eq!(state.left, Stick { x: 32767, y: -32768 });
        assert!(report(0, 2048, 0).left.x.abs() < 100);
    }

    #[test]
    fn buttons_as_a_list_and_a_cross() {
        let mut p = pad(&[
            0x05, 1, 0x09, 5, 0xA1, 1, 0x05, 9, 0x19, 1, 0x29, 12, 0x15, 1, 0x25, 12, 0x75, 8, 0x95, 3, 0x81, 0, //
            0x05, 1, 0x09, 0x90, 0x09, 0x91, 0x09, 0x92, 0x09, 0x93, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 4, 0x81, 2, 0xC0,
        ]);
        assert_eq!(p.report(&[2, 10, 0, 0b0110]).unwrap().buttons, B::A | B::START | B::DOWN | B::RIGHT);
        assert_eq!(p.report(&[0, 0, 99, 0]).unwrap().buttons, B::NONE);
    }

    #[test]
    fn hats_of_all_kinds() {
        let field = |min, max| Field { min, max, size: 4, ..Field::default() };
        assert_eq!(hat(&field(0, 7), 7), B::LEFT | B::UP);
        assert_eq!(hat(&field(0, 7), 8), B::NONE);
        assert_eq!(hat(&field(1, 8), 1), B::UP);
        assert_eq!(hat(&field(1, 8), 0), B::NONE);
        assert_eq!(hat(&field(0, 3), 1), B::RIGHT);
        assert_eq!(hat(&field(0, 15), 15), B::NONE);
    }

    #[test]
    fn android_leaves_out_two_buttons() {
        // 1, 2, 4, 5, 7, 8 by name; brake and accelerator
        let mut p = pad(&[
            0x05, 1, 0x09, 5, 0xA1, 1, 0x05, 9, 0x09, 1, 0x09, 2, 0x09, 4, 0x09, 5, 0x09, 7, 0x09, 8, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, //
            0x05, 2, 0x09, 0xC5, 0x09, 0xC4, 0x26, 0xFF, 0, 0x75, 8, 0x95, 2, 0x81, 2, 0xC0,
        ]);
        let state = p.report(&[0b0000_1101, 0, 255]).unwrap();
        assert_eq!((state.buttons, state.triggers), (B::A | B::X | B::Y | B::RIGHT_TRIGGER, [0, 255]));
    }

    #[test]
    fn triggers_on_z_differ_from_the_sticks() {
        let mut p = pad(&[
            0x05, 1, 0x09, 5, 0xA1, 1, 0x09, 0x30, 0x09, 0x31, 0x09, 0x33, 0x09, 0x34, 0x27, 0xFF, 0xFF, 0, 0, 0x75, 16, 0x95, 4, 0x81, 2, //
            0x09, 0x32, 0x09, 0x35, 0x26, 0xFF, 3, 0x75, 16, 0x95, 2, 0x81, 2, 0x05, 9, 0x19, 1, 0x29, 10, 0x25, 1, 0x75, 1, 0x95, 10, 0x81, 2, 0xC0,
        ]);
        let state = p.report(&[0, 0x80, 0, 0x80, 0xFF, 0xFF, 0, 0x80, 0xFF, 3, 0, 0, 0, 0]).unwrap();
        assert_eq!((state.right.x, state.triggers), (32767, [255, 0]));
    }

    #[test]
    fn an_axis_named_twice_is_the_second() {
        let mut p = pad(&[
            0x05, 1, 0x09, 4, 0xA1, 1, 0x26, 0xFF, 0, 0x75, 8, 0x95, 5, //
            0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x32, 0x09, 0x35, 0x81, 2, 0x05, 9, 0x19, 1, 0x29, 8, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0xC0,
        ]);
        let state = p.report(&[127, 127, 0, 255, 0, 0]).unwrap();
        assert_eq!(state.right, Stick { x: 32767, y: -32768 });
    }

    #[test]
    fn others_are_no_controllers() {
        let mouse = [0x05, 1, 0x09, 2, 0xA1, 1, 0x05, 9, 0x19, 1, 0x29, 3, 0x25, 1, 0x75, 1, 0x95, 3, 0x81, 2, 0xC0];
        assert!(Hid::new(&mouse, 0, 0, 0).is_none());
        assert!(Hid::new(&[], 0, 0, 0).is_none());
        // After a mouse in the same descriptor, and before a second controller
        let mut both = mouse.to_vec();
        both.splice(6..6, [0x85, 7]);
        both.extend(PAD);
        both.extend([0x05, 1, 0x09, 4, 0xA1, 1, 0x85, 9, 0x05, 9, 0x09, 1, 0x75, 1, 0x95, 1, 0x81, 2, 0xC0]);
        let mut p = pad(&both);
        assert!(p.report(&[7, 1]).is_none() && p.report(&[9, 1]).is_none());
        assert!(p.report(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_some());
    }

    #[test]
    fn knows_the_boot_keyboard() {
        // The example in appendix B.1 of the specification
        let keyboard = [
            0x05, 1, 0x09, 6, 0xA1, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x95, 1, 0x75, 8, 0x81, 1, //
            0x95, 5, 0x75, 1, 0x05, 8, 0x19, 1, 0x29, 5, 0x91, 2, 0x95, 1, 0x75, 3, 0x91, 1, //
            0x95, 6, 0x75, 8, 0x15, 0, 0x25, 0x65, 0x05, 7, 0x19, 0, 0x29, 0x65, 0x81, 0, 0xC0,
        ];
        assert!(is_boot_keyboard(&keyboard));
        assert!(!is_boot_keyboard(PAD) && !is_boot_keyboard(&[]));
    }

    /// Not random in the end: the same bytes in every run.
    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn bytes(&mut self, len: usize) -> Vec<u8> {
            (0..len).map(|_| self.next() as u8).collect()
        }
    }

    fn feed(p: &mut Hid, noise: &mut Noise) {
        assert!(p.report_len() > 0);
        for len in 0..70 {
            let mut report = noise.bytes(len);
            if let Some(first) = report.first_mut().filter(|b| **b & 1 == 0) {
                *first = p.axes[0].id; // or hardly any would be known
            }
            p.report(&report);
        }
    }

    #[test]
    fn survives_any_bytes() {
        let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
        let mut controllers = 0;
        for round in 0..20_000 {
            // Half are nothing but noise in a controller's collection, half are good ones with wrong bytes.
            let mut descriptor = if round % 2 == 0 {
                let len = noise.next() as usize % 200;
                [&[0x05, 1, 0x09, 5, 0xA1, 1], &noise.bytes(len)[..]].concat()
            } else {
                [PAD, JOY][noise.next() as usize % 2].to_vec()
            };
            for _ in 0..noise.next() % 6 {
                let at = noise.next() as usize % descriptor.len();
                descriptor[at] = noise.next() as u8;
            }
            descriptor.truncate(noise.next() as usize % (descriptor.len() * 4));
            is_boot_keyboard(&descriptor);
            if let Some(mut p) = Hid::new(&descriptor, 0, 0, 0) {
                controllers += 1;
                feed(&mut p, &mut noise);
            }
        }
        assert!(controllers > 1000, "{controllers}");
        for len in 0..PAD.len() {
            Hid::new(&PAD[..len], 0, 0, 0);
        }
    }
}
