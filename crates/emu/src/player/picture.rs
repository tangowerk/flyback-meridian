//! What the player shows: the title, one of three views, the bars of the music, and where in the song it is.
//!
//! A picture is a short list of things with their places, made once; every line is drawn from it. 720 x 288 on a TV set: a pixel is about half as
//! wide as high. Nothing important is in the outer 6 %, and all of it wanders a little, as tubes burn in.

use alloc::{format, string::String, vec::Vec};

use badline_core::c64::sid::Voice;
use luneo_beam_term::font::{self, Font};
use luneo_beam_tune::{BARS, Cell, SINE};

use super::music::Music;
use super::sid::Sid;
use super::{DARK, HEIGHT, LIST, Player, WIDTH};

/// Waves, notes or the sound chips of a SID file, names.
pub const VIEWS: u8 = 3;

const LEFT: i32 = 44;
const RIGHT: i32 = WIDTH as i32 - LEFT;
/// Lines of the view in the middle.
const TOP: i32 = 58;
const BOTTOM: i32 = 198;
const MIDDLE: i32 = (TOP + BOTTOM) / 2;

const TEXT: u32 = 0xD8_D8F0;
const DIM: u32 = 0x80_78A8;
const FAINT: u32 = 0x40_3860;
const WARM: u32 = 0xFF_C040;
/// Of the channels, in turn.
const COLOURS: [u32; 8] = [0xFF_D040, 0xFF_8038, 0xFF_5078, 0xE060F0, 0x9080FF, 0x50A8FF, 0x40E0D0, 0x90F060];

/// Letters in the sizes there are. All are 8 lines high but the largest.
pub struct Fonts([Font; 4]);

#[derive(Clone, Copy, PartialEq)]
enum Size {
    /// 6 pixels wide.
    Tiny,
    /// 12.
    Small,
    /// 16.
    Wide,
    /// 24, and 16 lines.
    Large,
}

impl Size {
    fn width(self) -> i32 {
        [6, 12, 16, 24][self as usize]
    }

    fn height(self) -> i32 {
        if self == Size::Large { 16 } else { 8 }
    }
}

impl Fonts {
    pub fn new() -> Self {
        Self([Font::new(6, 1), Font::new(12, 1), Font::new(16, 1), Font::new(24, 2)])
    }
}

#[derive(Clone, Copy)]
enum What {
    /// The place of its letters in `letters`, and how many.
    Text(Size, usize, usize),
    /// The same in the colours of the evening, that run.
    Title(Size, usize, usize),
    Box,
    /// Mixed with what is behind it, of 256.
    Glass(u32),
    /// The place of its columns in `columns`.
    Wave(usize),
}

#[derive(Clone, Copy)]
struct Thing {
    what: What,
    x: i32,
    y: i32,
    width: i32,
    /// The lines that are seen of it.
    from: i32,
    to: i32,
    colour: u32,
}

/// Of a wave: its highest and lowest line in one column, and how bright it is there, as the beam is faster where it is steep.
#[derive(Clone, Copy)]
struct Column {
    high: i16,
    low: i16,
    light: u8,
}

#[derive(Clone, Default)]
pub struct Scene {
    things: Vec<Thing>,
    letters: Vec<u8>,
    columns: Vec<Column>,
    pictures: u32,
    /// Lines that are seen of what is added now.
    seen: (i32, i32),
    /// All wanders by this.
    shift: i32,
    /// How loud the bass is.
    glow: i32,
    dark: bool,
}

/// `amplitude` * sine of `angle`/256 turns.
fn sine(angle: u32, amplitude: i32) -> i32 {
    SINE[(angle & 255) as usize] as i32 * amplitude / 127
}

/// From `a` to `b` by `part`/`of`.
fn mix(a: u32, b: u32, part: i32, of: i32) -> u32 {
    let part = (part.clamp(0, of) * 256 / of.max(1)) as u32;
    // Two colours at once in a word, 256 steps.
    let two = |shift: u32| {
        let (a, b) = (a >> shift & 0xFF_00FF, b >> shift & 0xFF_00FF);
        ((a * (256 - part) + b * part) >> 8 & 0xFF_00FF) << shift
    };
    two(0) | two(8) & 0x00_FF00
}

fn add(a: u32, b: u32) -> u32 {
    [16, 8, 0].iter().fold(0, |all, shift| all | ((a >> shift & 255) + (b >> shift & 255)).min(255) << shift)
}

/// A round of warm colours, 256 steps, as on the start screen.
fn sunset(at: i32) -> u32 {
    const COLORS: [u32; 4] = [0xFF_F060, 0xFF_8020, 0xF0_2080, 0xB0_50FF];
    let at = at & 255;
    let i = at as usize / 64;
    mix(COLORS[i], COLORS[(i + 1) % 4], at % 64, 64)
}

fn clock(micros: u64) -> String {
    let seconds = micros / 1_000_000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Without its octave, from 1.
fn note_name(note: u8) -> &'static str {
    ["C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-"][(note as usize - 1) % 12]
}

/// The nearest note of a frequency.
fn note_at(hertz: f32) -> String {
    // A quarter below the lowest C.
    let (mut edge, mut note) = (15.89, 0u8);
    while hertz > edge && note < 108 {
        (edge, note) = (edge * 1.059_463_1, note + 1);
    }
    if note == 0 { "···".into() } else { format!("{}{}", note_name(note), (note - 1) / 12) }
}

/// What a voice sounds like, in a word.
fn wave_name(voice: &Voice) -> &'static str {
    match voice.ctrl >> 4 {
        0 => "",
        1 => "TRIANGLE",
        2 => "SAWTOOTH",
        4 => "PULSE",
        8.. => "NOISE",
        _ => "MIXED",
    }
}

fn note(cell: &Cell) -> String {
    match cell.note {
        0 => "···".into(),
        1..=96 => format!("{}{}", note_name(cell.note), (cell.note - 1) / 12),
        _ => "===".into(),
    }
}

impl Scene {
    fn add(&mut self, what: What, x: i32, y: i32, (width, height): (i32, i32), colour: u32) {
        let (from, to) = (y.max(self.seen.0), (y + height).min(self.seen.1));
        if from < to && width > 0 {
            self.things.push(Thing { what, x: x + self.shift, y, width, from, to, colour });
        }
    }

    fn put(&mut self, x: i32, y: i32, width: i32, height: i32, colour: u32) {
        self.add(What::Box, x, y, (width, height), colour);
    }

    /// Returns where it ends. What goes over `most` pixels is cut off.
    fn text(&mut self, size: Size, x: i32, y: i32, most: i32, text: &str, colour: u32) -> i32 {
        let first = self.letters.len();
        self.letters.extend(text.chars().take((most / size.width()).max(0) as usize).map(font::index));
        let count = self.letters.len() - first;
        self.add(What::Text(size, first, count), x, y, (count as i32 * size.width(), size.height()), colour);
        x + count as i32 * size.width()
    }

    fn text_right(&mut self, size: Size, right: i32, y: i32, text: &str, colour: u32) {
        let width = text.chars().count() as i32 * size.width();
        self.text(size, right - width, y, width, text, colour);
    }

    pub fn draw(&mut self, player: &Player) {
        self.things.clear();
        self.letters.clear();
        self.columns.clear();
        let desk = &player.desk;
        self.pictures = desk.pictures;
        self.seen = (0, HEIGHT as i32);
        self.shift = sine(desk.pictures / 24, 6);
        self.glow = desk.bars[..5].iter().map(|b| b.now as i32).sum::<i32>() / 5;
        self.dark = desk.idle > DARK;
        self.head(player);
        self.seen = (TOP, BOTTOM);
        match desk.view {
            0 => self.waves(player),
            1 => match player.tune.sid() {
                Some(sid) => self.chips(player, sid),
                None => self.notes(player),
            },
            _ => self.names(player),
        }
        if desk.list > 0 {
            self.list(player);
        }
        self.seen = (0, HEIGHT as i32);
        self.bars(player);
        self.foot(player);
    }

    fn head(&mut self, player: &Player) {
        let song = &player.record.source.song;
        let title = if song.title.trim().is_empty() { &player.record.name } else { &song.title };
        let letters = title.chars().count() as i32;
        let size = [Size::Large, Size::Wide].into_iter().find(|s| letters * s.width() <= RIGHT - LEFT).unwrap_or(Size::Small);
        let y = 20 + (16 - size.height()) / 2;
        self.text(size, LEFT + 4, y + 1, RIGHT - LEFT, title, 0x30_0838);
        let first = self.letters.len();
        self.letters.extend(title.chars().take(((RIGHT - LEFT) / size.width()) as usize).map(font::index));
        let count = self.letters.len() - first;
        self.add(What::Title(size, first, count), LEFT, y, (count as i32 * size.width(), size.height()), 0);

        let y = 42;
        let songs = player.songs().len();
        let mut right = RIGHT;
        if songs > 1 {
            let place = format!("{}/{songs}", player.playing() + 1);
            self.text_right(Size::Small, RIGHT, y, &place, DIM);
            right -= (place.len() as i32 + 2) * 12;
        }
        let coming = player.wanted.and_then(|(i, _)| player.songs().get(i)).map(|s| &s.0).or(player.resume.as_ref().map(|r| &r.name));
        match (&player.message, coming) {
            (Some((what, _)), _) => _ = self.text(Size::Small, LEFT, y, right - LEFT, what, WARM),
            (_, Some(name)) => _ = self.text(Size::Small, LEFT, y, right - LEFT, &format!("Loading {name} …"), WARM),
            _ => {
                let x = self.text(Size::Small, LEFT, y, right - LEFT, &player.record.name, TEXT);
                self.text(Size::Small, x + 24, y, right - x - 24, &song.tracker, DIM);
            }
        }
    }

    /// Every channel as on an oscilloscope.
    fn waves(&mut self, player: &Player) {
        const GAP: (i32, i32) = (8, 4);
        let song = &player.record.source.song;
        let channels = song.channels as i32;
        let across = match channels {
            0 => return,
            1..=3 => 1,
            4..=8 => 2,
            9..=12 => 3,
            _ => 4,
        };
        let down = (channels + across - 1) / across;
        let (width, height) = ((RIGHT - LEFT + GAP.0) / across - GAP.0, (BOTTOM - TOP + GAP.1) / down - GAP.1);
        for i in 0..channels {
            let (x, y) = (LEFT + i % across * (width + GAP.0), TOP + i / across * (height + GAP.1));
            let colour = COLOURS[i as usize % 8];
            let (muted, lamp) = (player.tune.muted() >> i & 1 != 0, player.desk.lamps[i as usize] as i32);
            self.add(What::Glass(150), x, y, (width, height), mix(0x10_0828, colour, lamp, 127 * 9));
            // How loud it is.
            let high = height * lamp / 127;
            self.put(x, y + height - high, 6, high, mix(FAINT, colour, 3, 4));
            let ink = if muted { FAINT } else { mix(DIM, colour, lamp + 40, 127) };
            // The name has a line of its own where there is room for one.
            let above = if height >= 28 { 10 } else { 0 };
            let end = self.text(Size::Small, x + 12, y + 1, 24, &format!("{}", i + 1), ink);
            if muted {
                self.text(Size::Small, end + 12, y + 1, 48, "MUTE", DIM);
            } else if above > 0 {
                self.text(Size::Small, end + 12, y + 1, x + width - end - 12, player.tune.module().map_or_else(|| player.tune.sid().and_then(|s| s.voice(i as usize)).map_or("", wave_name), |m| song.name(m.sounds(i as usize)).trim_start()), ink);
            }
            let left = if above > 0 { 10 } else { 40 };
            let columns = self.columns.len();
            self.wave(player.waves.of(i as usize), width - left - 2, height - above - 1);
            self.add(What::Wave(columns), x + left, y + above, (width - left - 2, height - above), if muted || lamp == 0 { mix(0, colour, 1, 3) } else { colour });
        }
    }

    /// Half of the samples of a picture, from where the wave rises, so that it stands still.
    fn wave(&mut self, samples: &[i8], width: i32, height: i32) {
        const SEEN: usize = 240;
        let (mut start, mut deepest, mut lowest) = (0, 0, 0);
        for (i, two) in samples.windows(2).enumerate().take(samples.len().saturating_sub(SEEN)) {
            lowest = lowest.min(two[0]);
            if two[0] < 0 && two[1] >= 0 {
                if lowest < deepest {
                    (start, deepest) = (i, lowest);
                }
                lowest = 0;
            }
        }
        let samples = &samples[start.min(samples.len())..];
        let middle = height / 2;
        let line = |s: i8| (middle - s as i32 * middle * 5 / (127 * 4)).clamp(0, height - 1);
        for x in 0..width {
            let place = |x: i32| x as usize * SEEN / width as usize;
            let part = samples.get(place(x)..=place(x + 1).max(place(x) + 1)).unwrap_or(&[0]);
            let (high, low) = part.iter().map(|s| line(*s)).fold((height, 0), |(high, low), y| (high.min(y), low.max(y)));
            self.columns.push(Column { high: high as i16, low: low as i16, light: (80 + 700 / (low - high + 4)).min(255) as u8 });
        }
    }

    /// The registers of the sound chips, side by side: what each voice does, and the filter.
    fn chips(&mut self, player: &Player, sid: &Sid) {
        const PITCH: i32 = 38;
        let count = player.record.source.song.channels as i32 / 3;
        let width = (RIGHT - LEFT + 8) / count - 8;
        let roomy = count == 1;
        for (c, chip) in (0..).zip(sid.chips()) {
            let left = LEFT + c * (width + 8);
            for (i, voice) in (0..).zip(&chip.voices) {
                let (n, y) = (c * 3 + i, TOP + i * PITCH);
                let muted = player.tune.muted() >> n & 1 != 0;
                let colour = if muted { FAINT } else { COLOURS[n as usize % 8] };
                let (env, sounds) = (voice.env as i32, voice.ctrl & 0xF0 != 0);
                self.add(What::Glass(150), left, y, (width, PITCH - 3), mix(0x10_0828, colour, env, 255 * 6));
                let high = (PITCH - 3) * env / 255;
                self.put(left, y + PITCH - 3 - high, 6, high, colour);
                let ink = mix(DIM, colour, env + 60, 255);
                self.text(Size::Wide, left + 12, y + 3, 48, &if sounds { note_at(sid.hertz(voice)) } else { "···".into() }, ink);
                // The four waves, and what else is on.
                let mut x = left + 72;
                for (bit, long, short) in [(4, "TRI", "T"), (5, "SAW", "S"), (6, "PUL", "P"), (7, "NOI", "N"), (1, "SYNC", "Y"), (2, "RING", "R")] {
                    let on = voice.ctrl >> bit & 1 != 0;
                    x = self.text(Size::Small, x, y + 3, 48, if roomy { long } else { short }, if on { ink } else { FAINT }) + if roomy { 12 } else { 4 };
                }
                // How wide the pulse is: one of them, high for this part of it.
                let pulse = if voice.ctrl & 0x40 != 0 { ink } else { FAINT };
                let (from, wide) = (left + 48, if roomy { 240 } else { width - 56 });
                self.text(Size::Small, left + 12, y + 14, 24, "PW", pulse);
                let part = wide * voice.pw as i32 / 4096;
                self.put(from, y + 15, part, 2, pulse);
                self.put(from + part, y + 15, 2, 6, pulse);
                self.put(from + part, y + 20, wide - part, 2, pulse);
                let [a, d, s, r] = [voice.ad >> 4, voice.ad & 15, voice.sr >> 4, voice.sr & 15].map(i32::from);
                let words = if roomy { format!("ATTACK {a:X} DECAY {d:X} SUSTAIN {s:X} RELEASE {r:X}") } else { format!("ADSR {a:X}{d:X}{s:X}{r:X}") };
                self.text(Size::Small, left + 12, y + 25, width - 16, &words, if env > 0 { ink } else { DIM });
                if roomy {
                    self.envelope(RIGHT - 184, y + 3, (180, PITCH - 10), [a, d, s, r], if muted { FAINT } else { mix(0, colour, env + 90, 345) });
                }
            }
            // The filter: what goes through it, how far it is open, and the volume.
            let y = TOP + 3 * PITCH + 2;
            let (mode, routed) = (chip.mode_vol, chip.res_filt);
            let lit = |on: bool| if on { WARM } else { FAINT };
            let mut x = left;
            for i in 0..3 {
                let on = routed >> i & 1 != 0;
                x = self.text(Size::Small, x, y, 12, &format!("{}", c * 3 + i + 1), if on { COLOURS[(c * 3 + i) as usize % 8] } else { FAINT });
            }
            x += 12;
            for (bit, long, short) in [(4, "LOW", "L"), (5, "BAND", "B"), (6, "HIGH", "H")] {
                x = self.text(Size::Small, x, y, 48, if roomy { long } else { short }, lit(mode >> bit & 1 != 0 && routed & 7 != 0)) + if roomy { 12 } else { 0 };
            }
            let words = if roomy { format!("RESONANCE {:X}  VOLUME {:X}", routed >> 4, mode & 15) } else { format!("R{:X} V{:X}", routed >> 4, mode & 15) };
            self.text_right(Size::Small, left + width, y, &words, DIM);
            self.put(left, y + 12, width, 6, 0x28_1848);
            self.put(left, y + 12, width * chip.fc as i32 / 2047, 6, lit(routed & 7 != 0));
        }
    }

    /// The four numbers of an envelope as a line: up, down to where it stays, and away.
    fn envelope(&mut self, x: i32, y: i32, (width, height): (i32, i32), [a, d, s, r]: [i32; 4], colour: u32) {
        let (top, floor) = (0, height - 2);
        let stays = floor - floor * s / 15;
        // Corners; the longer it takes the wider.
        let up = 2 + a * width / 60;
        let down = up + 2 + d * width / 60;
        let away = down + width / 5;
        let corners = [(0, floor), (up, top), (down, stays), (away, stays), (away + 2 + r * width / 60, floor), (width, floor)];
        let first = self.columns.len();
        for x in 0..width {
            let i = corners.iter().position(|c| c.0 > x).unwrap_or(5).max(1);
            let ((x0, y0), (x1, y1)) = (corners[i - 1], corners[i]);
            let at = |x: i32| (y0 + (y1 - y0) * (x - x0) / (x1 - x0).max(1)).clamp(0, floor);
            let (p, q) = (at(x), at(x + 1));
            self.columns.push(Column { high: p.min(q) as i16, low: p.max(q) as i16, light: 255 });
        }
        self.add(What::Wave(first), x, y, (width, height), colour);
    }

    /// The notes of the pattern, that come up from below as they are played.
    fn notes(&mut self, player: &Player) {
        const PITCH: i32 = 10;
        let Some(tune) = player.tune.module() else { return };
        let (song, (order, row)) = (&player.record.source.song, tune.now());
        let pattern = song.orders.get(order).copied().unwrap_or(0) as usize;
        let rows = song.pattern_rows(pattern) as i32;
        let channels = song.channels as i32;
        if channels == 0 {
            return;
        }
        let first = LEFT + 36;
        // As much of a cell as there is room for: note and instrument and effect, note and instrument, the note.
        let room = (RIGHT - first) / channels;
        let (size, letters) = match room {
            120.. => (Size::Small, 10),
            72.. => (Size::Small, 6),
            48.. => (Size::Small, 3),
            _ => (Size::Tiny, 3),
        };
        let room = room.min(letters * size.width() + 60);
        let left = first + (RIGHT - first - room * channels) / 2;
        for i in 0..channels {
            // How loud each is, behind the notes.
            let (colour, lamp) = (COLOURS[i as usize % 8], player.desk.lamps[i as usize] as i32);
            let high = (MIDDLE - TOP - 6) * lamp / 127;
            self.add(What::Glass(70), left + i * room - 4, MIDDLE - 5 - high, ((letters * size.width() + 8).min(room - 2), high), colour);
        }
        self.add(What::Glass(110), LEFT - 8, MIDDLE - 6, (RIGHT - LEFT + 16, 12), mix(0x50_3090, 0xA0_60E0, self.glow, 255));
        // Half of its way it comes to the middle.
        let on = (tune.part() * PITCH as f32) as i32 - PITCH / 2;
        for r in row as i32 - 8..=row as i32 + 8 {
            let y = MIDDLE - 4 + (r - row as i32) * PITCH - on;
            if !(0..rows).contains(&r) || y >= BOTTOM || y + 8 <= TOP {
                continue;
            }
            let away = (y + 4 - MIDDLE).abs();
            let now = r == row as i32;
            let ink = |colour: u32| if now { mix(colour, 0xFF_FFFF, 1, 2) } else { mix(colour, 0x10_0828, away + 10, 110) };
            self.text(Size::Small, LEFT, y, 24, &format!("{r:02}"), ink(if r % 4 == 0 { TEXT } else { DIM }));
            for i in 0..channels {
                let cell = song.cell(pattern, r as u16, i as usize);
                let (x, muted) = (left + i * room, player.tune.muted() >> i & 1 != 0);
                let colour = if muted || cell.note == 0 { FAINT } else { COLOURS[i as usize % 8] };
                let mut x = self.text(size, x, y, room, &note(&cell), ink(colour)) + size.width() / 2;
                if letters >= 6 && cell.instrument > 0 {
                    self.text(size, x, y, 24, &format!("{:02}", cell.instrument), ink(if muted { FAINT } else { DIM }));
                }
                x += size.width() * 5 / 2;
                if letters >= 10 {
                    let letter = |n: u8| if n < 10 { (b'0' + n) as char } else { (b'A' - 10 + n.min(35)) as char };
                    let text = match cell {
                        Cell { effect: 0, value: 0, volume: 0, .. } => continue,
                        Cell { effect: 0, value: 0, volume, .. } => format!("v{volume:02X}"),
                        Cell { effect, value, .. } => format!("{}{value:02X}", letter(effect)),
                    };
                    self.text(size, x, y, 36, &text, ink(if muted { FAINT } else { 0x60_90C0 }));
                }
            }
        }
    }

    /// What the musician wrote in place of the names of the instruments: often a letter to the listener.
    fn names(&mut self, player: &Player) {
        const PITCH: i32 = 9;
        let song = &player.record.source.song;
        let used = (1..=song.instruments.len()).rev().find(|i| !song.name(*i).is_empty()).unwrap_or(song.instruments.len());
        // The words of a SID file are long ones.
        let across = if player.tune.sid().is_some() { 1 } else { 2 };
        let rows = used.div_ceil(across) as i32;
        // Too many go around slowly.
        let (all, fits) = ((rows + 2) * PITCH, rows * PITCH <= BOTTOM - TOP);
        let way = if fits { 0 } else { (player.desk.pictures / 4) as i32 % all };
        let first = if fits { MIDDLE - rows * PITCH / 2 } else { TOP };
        let mut loud = [0u8; 129];
        let mut whose = [0u8; 129];
        for i in 0..song.channels {
            let (n, lamp) = (player.tune.module().map_or(0, |m| m.sounds(i)).min(128), player.desk.lamps[i]);
            if n > 0 && lamp >= loud[n] {
                (loud[n], whose[n]) = (lamp, i as u8);
            }
        }
        for i in 1..=used {
            let (column, row) = ((i as i32 - 1) / rows, (i as i32 - 1) % rows);
            let (x, y) = (LEFT + column * 320, first + row * PITCH - way);
            let y = if y + PITCH <= TOP { y + all } else { y };
            let colour = COLOURS[whose[i.min(128)] as usize % 8];
            let lamp = loud[i.min(128)] as i32;
            if lamp > 0 {
                self.add(What::Glass(40 + lamp as u32), x - 4, y, (320 - 8, 8), mix(0x10_0828, colour, 1, 2));
            }
            if across == 2 {
                self.text(Size::Small, x, y, 36, &format!("{i:02}"), mix(FAINT, colour, lamp, 60));
            }
            self.text(Size::Small, x + 36, y, if across == 2 { 22 * 12 } else { RIGHT - x - 36 }, song.name(i), mix(0xA8_A0C8, 0xFF_FFFF, lamp, 60));
        }
    }

    /// The songs of the folder, over the view.
    fn list(&mut self, player: &Player) {
        const PITCH: i32 = 11;
        const ROWS: i32 = 11;
        let (songs, chosen, playing) = (player.songs(), player.desk.chosen as i32, player.playing() as i32);
        let (x, y) = (LEFT + 40, TOP + 5);
        let width = RIGHT - LEFT - 80;
        // It opens and closes quickly.
        let open = (LIST - player.desk.list + 1).min(player.desk.list).min(8) as i32;
        let half = (BOTTOM - TOP) / 2 * open / 8;
        self.seen = (MIDDLE - half, MIDDLE + half);
        self.add(What::Glass(225), x - 16, TOP, (width + 32, BOTTOM - TOP), 0x14_0830);
        self.put(x - 16, MIDDLE - half, width + 32, 2, WARM);
        self.put(x - 16, MIDDLE + half - 2, width + 32, 2, WARM);
        if songs.is_empty() {
            self.text(Size::Small, x, MIDDLE - 4, width, if player.names.is_some() { "No other songs here" } else { "Reading the folder …" }, TEXT);
            return;
        }
        let first = (chosen - ROWS / 2).clamp(0, (songs.len() as i32 - ROWS).max(0));
        for (i, (name, _)) in songs.iter().enumerate().skip(first as usize).take(ROWS as usize) {
            let (i, y) = (i as i32, y + 6 + (i as i32 - first) * PITCH);
            if i == chosen {
                self.put(x - 8, y - 1, width + 16, 10, 0x90_3098);
            }
            let ink = match () {
                _ if player.is_broken(i as usize) => FAINT,
                _ if i == playing => WARM,
                _ if i == chosen => 0xFF_FFFF,
                _ => 0xB0_A8D0,
            };
            self.text(Size::Small, x, y, 12, if i == playing { "→" } else { "" }, WARM);
            self.text(Size::Small, x + 24, y, width - 24, name, ink);
        }
    }

    /// The music from the low to the high notes, in rows of lamps.
    fn bars(&mut self, player: &Player) {
        const LAMPS: i32 = 9;
        const FLOOR: i32 = 235;
        let lamps = |level: u8| (level as i32 * LAMPS + 254) / 255;
        let edge = |i: i32| LEFT + i * (RIGHT - LEFT) / BARS as i32;
        for (i, bar) in (0..).zip(&player.desk.bars) {
            let (x, width) = (edge(i) + 2, edge(i + 1) - edge(i) - 4);
            for lamp in 0..lamps(bar.now).max(1) {
                let colour = mix(0xC0_2090, 0xFF_E040, lamp, LAMPS - 1);
                self.put(x, FLOOR - lamp * 3 - 2, width, 2, if bar.now == 0 { FAINT } else { colour });
            }
            if bar.peak > bar.now {
                let lamp = lamps(bar.peak) - 1;
                self.put(x, FLOOR - lamp * 3 - 2, width, 2, mix(0xC0_2090, 0xFF_FFFF, lamp + 4, LAMPS + 4));
            }
        }
    }

    /// Where it is.
    fn foot(&mut self, player: &Player) {
        let (song, tune, desk) = (&player.record.source.song, &player.tune, &player.desk);
        let y = 242;
        self.text(Size::Wide, LEFT, y, 96, &clock(tune.time()), TEXT);
        let length = if tune.sid().is_some() { player.limit() as u64 * 1_000_000 } else { song.length };
        self.text_right(Size::Wide, RIGHT, y, &if length > 0 { clock(length) } else { "-:--".into() }, DIM);
        let (from, to) = (LEFT + 96, RIGHT - 96);
        let way = if length > 0 { (tune.time() as f32 / length as f32).min(1.0) } else { 0.0 };
        let at = (way * (to - from) as f32) as i32;
        self.put(from, y + 2, to - from, 4, 0x28_1848);
        self.put(from, y + 2, at, 4, 0xD0_3890);
        self.put(from + at - 3, y, 8, 8, 0xFF_F0C0);

        let (order, row) = tune.now();
        let y = 256;
        let words = match tune {
            Music::Module(m) => format!("ORDER {order:02}/{:02}  ROW {row:02}  SPEED {}  {} BPM", song.orders.len() - 1, m.speed().0, m.speed().1),
            Music::Sid(s) => format!("TUNE {}/{}  {}", order + 1, song.orders.len(), s.about()),
        };
        self.text(Size::Small, LEFT, y, 480, &words, DIM);
        // Blinks, once a second.
        let (state, ink) = match () {
            _ if desk.paused => ("PAUSED", if desk.pictures % 50 < 30 { WARM } else { FAINT }),
            _ if desk.again => ("AGAIN", TEXT),
            _ => return,
        };
        self.text_right(Size::Small, RIGHT, y, state, ink);
    }

    pub fn line(&self, y: usize, fonts: &Fonts, out: &mut [u32]) {
        let y = y as i32;
        self.sky(y, out);
        for thing in &self.things {
            if (thing.from..thing.to).contains(&y) {
                self.thing(thing, y, fonts, out);
            }
        }
        if self.dark {
            out.iter_mut().for_each(|p| *p = *p >> 1 & 0x7F_7F7F);
        }
    }

    /// Night, with a light behind the waves that comes and goes with the bass, and stars.
    fn sky(&self, y: i32, out: &mut [u32]) {
        let ground = mix(0x03_0110, 0x18_0830, y, HEIGHT as i32);
        // It wanders up and down.
        let away = (y - MIDDLE - sine(self.pictures / 5, 40)).abs();
        out.fill(add(ground, mix(mix(0x10_0838, 0x48_1860, self.glow, 255), 0, away, 100)));
        for i in 0..40u32 {
            let hash = (i + 1).wrapping_mul(2_654_435_761);
            if (hash >> 8) % HEIGHT as u32 != y as u32 {
                continue;
            }
            // The brighter ones are nearer and faster.
            let near = 1 + (hash >> 28) % 3;
            let x = ((hash >> 16) + self.pictures * near / 2) as usize % WIDTH;
            let light = [0x30_2850, 0x60_5890, 0xA0_98D0][near as usize - 1];
            out[x..(x + 2).min(WIDTH)].fill(light);
        }
    }

    fn thing(&self, thing: &Thing, y: i32, fonts: &Fonts, out: &mut [u32]) {
        let row = y - thing.y;
        let seen = |x: i32| x.clamp(0, out.len() as i32) as usize;
        let place = seen(thing.x)..seen(thing.x + thing.width);
        match thing.what {
            What::Box => out[place].fill(thing.colour),
            What::Glass(part) => out[place].iter_mut().for_each(|p| *p = mix(*p, thing.colour, part as i32, 256)),
            What::Text(size, first, count) => self.letters(size, first, count, thing.x, row, thing.colour, fonts, out),
            What::Title(size, first, count) => {
                let colour = sunset(row * 200 / size.height() - self.pictures as i32 / 2);
                self.letters(size, first, count, thing.x, row, colour, fonts, out);
            }
            What::Wave(first) => {
                let Some(columns) = self.columns.get(first..first + thing.width as usize) else { return };
                let to = &mut out[place];
                for (p, c) in to.iter_mut().zip(columns) {
                    let (above, below) = (c.high as i32 - row, row - c.low as i32);
                    // Two lines are lit, those beside them shine.
                    let light = match above.max(below - 1) {
                        ..=0 => c.light as i32,
                        1 => c.light as i32 / 4,
                        _ => continue,
                    };
                    *p = add(*p, mix(0, thing.colour, light, 255));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn letters(&self, size: Size, first: usize, count: usize, x: i32, row: i32, colour: u32, fonts: &Fonts, out: &mut [u32]) {
        let font = &fonts.0[size as usize];
        for (i, letter) in self.letters[first..first + count].iter().enumerate() {
            let mut mask = font.mask(*letter, row as usize);
            let x = x + i as i32 * size.width();
            while mask != 0 {
                let at = x + mask.trailing_zeros() as i32;
                mask &= mask - 1;
                if let Some(p) = out.get_mut(at as usize) {
                    *p = colour;
                }
            }
        }
    }
}
