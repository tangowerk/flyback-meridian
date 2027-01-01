//! Pictures of two fields: a program of our own (`amiga::laced`) says on the picture which lines belong to which field, and here is looked at what
//! becomes of them on their way to the screen.

use luneo_beam_emu::answer::{Answer, Bytes, Report};
use luneo_beam_emu::ask::{Ask, Ran, Run, Start};
use luneo_beam_emu::desk::{Desk, Host};
use luneo_beam_emu::{Alone, Crew, Emulator, Field, Input, Pad, System, all};
use luneo_beam_emu_check::{amiga, roms};
use std::cell::{Cell, RefCell};

const RATE: u32 = 48_000;

fn load() -> Emulator {
    let mut e = Emulator::load(System::Amiga, "laced.adf", &amiga::laced(), &roms(), RATE, None).unwrap();
    // Until its first field.
    let begins = (0..600).position(|_| {
        e.run_frame(&Input::default(), &mut Vec::new());
        e.field().is_some()
    });
    assert!(begins.is_some(), "it never begins");
    (0..5).for_each(|_| e.run_frame(&Input::default(), &mut Vec::new()));
    e
}

fn picture(e: &Emulator) -> (usize, Vec<u32>) {
    let video = e.video();
    let mut pixels = vec![0; video.width * video.height];
    e.whole(&mut pixels, &Alone);
    (video.width, pixels)
}

/// Of the field that made this pixel, and the number of its picture.
fn mark(pixel: u32) -> Option<(Field, u32)> {
    let [_, r, g, b] = pixel.to_be_bytes().map(|b| b >> 4);
    match (r, g) {
        (15, 0) => Some((Field::Upper, b.into())),
        (0, 15) => Some((Field::Lower, b.into())),
        _ => None,
    }
}

fn mark_in(pixels: &[u32], width: usize, line: usize) -> Option<(Field, u32)> {
    mark(pixels[line * width + amiga::LACED_MARK.0])
}

#[test]
fn a_machine_says_which_lines_it_has_made() {
    let mut e = load();
    let mut before = None;
    for _ in 0..200 {
        e.run_frame(&Input::default(), &mut Vec::new());
        let (width, pixels) = picture(&e);
        let field = e.field().expect("a field");
        for line in amiga::LACED_MARK.1 {
            let (whose, n) = mark_in(&pixels, width, line).unwrap_or_else(|| panic!("no mark in line {line}"));
            assert_eq!(whose, field);
            if let Some((was, last)) = before.filter(|_| line == amiga::LACED_MARK.1.start) {
                assert!(was != field && n == (last + 1) % 16, "{was:?} {last}, {field:?} {n}");
            }
        }
        before = mark_in(&pixels, width, amiga::LACED_MARK.1.start);
        // The upper lines are light on the left, the lower ones dark.
        let light = pixels[150 * width + 200] & 0xFF > 128;
        assert_eq!(light, field == Field::Upper);
        // The long one is the upper one.
        assert_eq!(e.video().ticks, 227 * if field == Field::Upper { 313 } else { 312 });
    }
    // Fire: whole pictures.
    let fire = Input { pads: [Pad::FIRE, Pad(0)], ..Input::default() };
    (0..3).for_each(|_| e.run_frame(&fire, &mut Vec::new()));
    let ticks = e.video().ticks;
    for _ in 0..20 {
        e.run_frame(&fire, &mut Vec::new());
        assert_eq!((e.field(), e.video().ticks), (None, ticks));
    }
    (0..3).for_each(|_| e.run_frame(&Input::default(), &mut Vec::new()));
    assert!(e.field().is_some());
}

/// Two pictures of its own, as the kernel has them for a guest.
struct Room {
    sides: [RefCell<Vec<u32>>; 2],
    clock: Cell<u64>,
}

impl Host for Room {
    fn canvas(&self, side: usize, pixels: usize) -> Option<&'static mut [u32]> {
        let mut canvas = self.sides[side].borrow_mut();
        // SAFETY: the vectors never move, live as long as the test's desk, and the desk only looks at the one side while it draws the other.
        (pixels <= canvas.len()).then(|| unsafe { std::slice::from_raw_parts_mut(canvas.as_mut_ptr(), pixels) })
    }

    fn micros(&self) -> u64 {
        self.clock.set(self.clock.get() + 1000);
        self.clock.get()
    }

    fn used(&self) -> usize {
        0
    }

    fn free(&self) -> usize {
        64 << 20
    }

    fn crew(&self) -> &dyn Crew {
        &Alone
    }
}

/// The kernel's side of it.
struct Guest {
    desk: Desk,
    room: Room,
    side: usize,
    size: (usize, usize),
}

impl Guest {
    fn new() -> Self {
        let (disk, roms) = (amiga::laced(), roms());
        let options = System::Amiga.standard().collect();
        let start = Start { system: System::Amiga, name: "laced.adf", disks: vec![&disk], first: 0, options, roms: roms.iter().collect(), state: None, changes: None, words: "" };
        let room = Room { sides: [0; 2].map(|_| RefCell::new(vec![0; 2 << 18])), clock: Cell::new(0) };
        let mut guest = Self { desk: Desk::new(all), room, side: 0, size: (0, 0) };
        guest.say(&Ask::Load(start));
        // It runs fast until it has begun.
        for _ in 0..600 {
            guest.run(Run::default());
        }
        guest
    }

    fn say(&mut self, ask: &Ask) -> Vec<u8> {
        let (mut told, mut out) = (Vec::new(), Vec::new());
        ask.put(&mut told);
        self.desk.answer(&told, &self.room, &mut out);
        out
    }

    fn run(&mut self, run: Run) -> (Report, Ran) {
        let bytes = self.say(&Ask::Run(Run { rate: RATE, time: 60_000, side: 1 - self.side, ..run }));
        let mut from = Bytes::new(&bytes);
        let (report, ran) = (Report::get(&mut from).unwrap(), Ran::get(&mut from).unwrap());
        self.side = 1 - self.side;
        self.size = report.video.map(|v| (v.width, v.height)).unwrap();
        (report, ran)
    }

    /// Of these lines of the side: which field made them, and when.
    fn marks(&self, side: usize) -> [(Field, u32); 2] {
        assert_eq!(self.size.1, 570);
        let pixels = self.room.sides[side].borrow();
        let of = |line: usize| {
            let first = mark_in(&pixels, self.size.0, line);
            assert!(amiga::LACED_MARK.1.step_by(2).all(|l| mark_in(&pixels, self.size.0, 2 * (l - amiga::LACED_MARK.1.start) + line) == first));
            first.expect("no mark")
        };
        let first = 2 * amiga::LACED_MARK.1.start;
        [of(first), of(first + 1)]
    }
}

/// As the kernel asks for them while the signal has two fields.
fn whole() -> Run {
    Run { marks: true, weave: true, ..Run::default() }
}

/// The picture has the newest lines of both fields, each in its place.
fn is_whole(guest: &Guest, ran: &Ran) {
    let [upper, lower] = guest.marks(guest.side);
    assert_eq!((upper.0, lower.0), (Field::Upper, Field::Lower));
    let (new, old) = if ran.field == Some(Field::Upper) { (upper.1, lower.1) } else { (lower.1, upper.1) };
    assert_eq!(new, (old + 1) % 16);
}

/// It only has the lines of its own field.
fn is_alone(guest: &Guest, ran: &Ran) {
    let [upper, lower] = guest.marks(guest.side);
    assert!(upper == lower && Some(upper.0) == ran.field);
}

#[test]
fn two_fields_become_a_whole_picture() {
    let mut guest = Guest::new();
    // As before, if nobody wants it.
    let (_, ran) = guest.run(Run { weave: false, ..whole() });
    assert!(guest.size == (720, 285) && ran.field.is_some());
    let (_, ran) = guest.run(whole());
    is_alone(&guest, &ran);
    for i in 0..400 {
        let (report, ran) = guest.run(whole());
        assert_eq!((report.count, guest.size), (1, (720, 570)));
        is_whole(&guest, &ran);
        if i % 50 == 7 {
            // A state and its picture: the machine only has the half of it.
            let side = 1 - guest.side;
            let bytes = guest.say(&Ask::Keep(side, false));
            let report = Report::get(&mut Bytes::new(&bytes)).unwrap();
            assert_eq!(report.video.map(|v| v.height), Some(570));
            assert_eq!(guest.marks(0), guest.marks(1));
            assert!(guest.room.sides[0] == guest.room.sides[1]);
        }
    }
    // Back, with one of each two pictures: never lines of another time.
    for _ in 0..60 {
        let (_, ran) = guest.run(Run { back: 2, ..whole() });
        assert!(ran.back > 0);
        is_alone(&guest, &ran);
    }
    for _ in 0..20 {
        let (_, ran) = guest.run(whole());
        is_whole(&guest, &ran);
    }
    // The same while pictures are left out.
    for _ in 0..30 {
        let (report, ran) = guest.run(Run { fast: true, ..whole() });
        if report.count > 1 { is_alone(&guest, &ran) } else { is_whole(&guest, &ran) }
    }
    let (_, ran) = guest.run(whole());
    is_whole(&guest, &ran);
    // From a state it begins with the lines that it has.
    let state = guest.say(&Ask::State);
    let state: Vec<u8> = Bytes::new(&state).whole::<Option<Vec<u8>>>().unwrap().unwrap();
    (0..7).for_each(|_| _ = guest.run(whole()));
    assert_eq!(Report::get(&mut Bytes::new(&guest.say(&Ask::Restore(&state)))).unwrap().done, Ok(false));
    let (_, ran) = guest.run(whole());
    is_alone(&guest, &ran);
    let (_, ran) = guest.run(whole());
    is_whole(&guest, &ran);
    // Whole pictures again.
    let fire = Input { pads: [Pad::FIRE, Pad(0)], ..Input::default() };
    (0..3).for_each(|_| _ = guest.run(Run { input: fire, ..whole() }));
    let (_, ran) = guest.run(Run { input: fire, ..whole() });
    assert_eq!((ran.field, guest.size), (None, (720, 285)));
}

/// The picture shown is of later and its machine goes back: field and lines are of what is shown, in the same order.
#[test]
fn a_picture_ahead_has_its_own_field() {
    let mut guest = Guest::new();
    let newest = |guest: &Guest, ran: &Ran| guest.marks(guest.side)[(ran.field == Some(Field::Lower)) as usize].1;
    for ahead in [1, 2, 0, 2, 1] {
        // One more or less is ahead: a field comes twice, or one is left out, and the lines are in their places all the time.
        let ahead = Run { ahead, time: 1 << 30, ..whole() };
        for _ in 0..4 {
            let (_, ran) = guest.run(ahead.clone());
            let [upper, lower] = guest.marks(guest.side);
            assert!(upper == lower || (upper.0, lower.0) == (Field::Upper, Field::Lower), "{ran:?}");
        }
        let mut before = None;
        for _ in 0..200 {
            let (report, ran) = guest.run(ahead.clone());
            assert_eq!((report.count, ran.ahead, ran.is_short), (1, ahead.ahead, false));
            is_whole(&guest, &ran);
            let (now, long) = (newest(&guest, &ran), ran.field == Some(Field::Upper));
            assert!(before.replace(now).is_none_or(|b| (b + 1) % 16 == now));
            assert_eq!(report.video.map(|v| v.ticks), Some(227 * (312 + long as u32)));
        }
        // Back, and on with whole ones.
        for _ in 0..10 {
            let (_, ran) = guest.run(Run { back: 2, ..ahead.clone() });
            is_alone(&guest, &ran);
        }
        (0..2).for_each(|_| _ = guest.run(ahead.clone()));
        let (_, ran) = guest.run(ahead);
        is_whole(&guest, &ran);
    }
}
