//! What a page needs: everything can be hit, and drawing only the lines that changed gives the same as drawing all.

use flyback_home::{Bar, BarSpot, Block, Cell, Cells, Ink, Item, Letters, Limit, Page, Part, Place, Playing, Point, Row, Span, Stands, Status, StatusSpot, Transcript, bar::{Entry, Hanging, Kind}, grid_columns};
use flyback_proto::Mode;
use flyback_term::{Faces, GROUND, Screen, Strip, sample};
use std::{collections::HashSet, sync::{Arc, LazyLock}};

const MODES: [&str; 8] = ["576i50", "480i60", "288p50", "240p60", "240p60-256", "240p60-320", "720p50", "160x200@60"];

/// The same numbers every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        ((self.0 >> 33) as usize) % sides
    }

    fn text(&mut self, most: usize) -> String {
        let letters: Vec<char> = "abc defg hij Äß€ é~|m\n".chars().collect();
        (0..self.roll(most + 1)).map(|_| letters[self.roll(letters.len())]).collect()
    }

    fn line(&mut self) -> Vec<Span> {
        (0..self.roll(4)).map(|_| Span { ink: [Ink::Shade, Ink::Dim, Ink::Normal, Ink::Bright][self.roll(4)], text: self.text(60) }).collect()
    }

    fn lines(&mut self) -> Vec<Vec<Span>> {
        (0..self.roll(5)).map(|_| self.line()).collect()
    }

    fn cells(&mut self) -> Cells {
        let (columns, rows) = [(80, 25), (40, 25), (132, 50), (7, 3), (0, 4), (30, 0)][self.roll(6)];
        let cells = (0..self.roll(columns * rows + 200)).map(|_| Cell { letter: ['a', '█', '─', '╬', 'ß', '\u{81}', '\u{1F600}'][self.roll(7)], ink: self.roll(20) as u8, paper: self.roll(3) as u8, underline: self.roll(9) == 0, blink: self.roll(500) == 0 });
        let cells = cells.collect();
        let cursor = (self.roll(4) > 0).then(|| (self.roll(60), self.roll(140)));
        let letters = [Letters::Ansi, Letters::Petscii, Letters::Topaz][self.roll(3)];
        Cells { columns, rows, cells, colours: (0..self.roll(20)).map(|i| i as u32 * 0x1F_3A71).collect(), border: 0x33_2211, framed: self.roll(2) == 0, letters, cursor, status: self.lines(), open: self.roll(3) > 0, photo: None }
    }

    fn part(&mut self) -> Part {
        match self.roll(8) {
            0 | 1 => Part::Text(self.lines()),
            2 => {
                Part::Items((0..self.roll(9)).map(|_| Item { name: self.text(30), note: self.text(8), is_folder: self.roll(3) == 0 }).collect())
            }
            3 => Part::Slider { name: self.text(20), value: self.roll(200) as i32 - 50, min: 0, max: self.roll(120) as i32 },
            4 => Part::Buttons((0..self.roll(5)).map(|_| self.text(12)).collect()),
            5 => {
                let rows: Vec<Row> = (0..self.roll(12)).map(|n| Row { number: n * self.roll(200), line: self.line(), marked: self.roll(9)..self.roll(60), cut: (self.roll(2) == 0, self.roll(2) == 0) }).collect();
                let cursor = (self.roll(4) > 0).then(|| (self.roll(14), self.roll(90)));
                Part::Page(Page { rows, numbers: self.roll(5), status: self.lines(), cursor, whole: self.roll(2) > 0 })
            }
            6 => Part::Cells(Arc::new(self.cells())),
            _ => Part::Guest { title: self.text(20), stands: [Stands::Here, Stands::Open, Stands::Ended, Stands::Gone][self.roll(4)], lines: self.lines() },
        }
    }

    fn point(&mut self) -> Point {
        Point { block: if self.roll(4) == 0 { Point::TYPING } else { self.roll(7) }, part: self.roll(4), line: self.roll(5), at: self.roll(60) }
    }

    fn bar(&mut self) -> Bar {
        let mut bar = sample::bar((self.roll(2) == 0).then_some("Giana Sisters"));
        bar.clock = self.text(6);
        bar.called = self.roll(2) == 0;
        let entries: Vec<Entry> = (0..self.roll(40)).map(|_| Entry { name: self.text(30), note: self.text(9), kind: [Kind::Choice, Kind::Dim, Kind::Rule][self.roll(3)], is_on: self.roll(9) == 0, ..Entry::default() }).collect();
        bar.open = (self.roll(3) > 0).then(|| Hanging { title: self.roll(7), mark: (self.roll(3) > 0).then(|| self.roll(entries.len() + 1)), entries });
        bar
    }

    fn status(&mut self) -> Status {
        let playing = (self.roll(2) > 0).then(|| Playing { title: self.text(40), paused: self.roll(3) == 0, at: self.roll(500) as u32, all: self.roll(400) as u32 });
        let folder = ["", "/", "~", "~/games", "/usb/STICK/music/modules/1992", "/a name without any end as it seems/and another one"][self.roll(6)];
        Status { folder: folder.into(), playing, notes: (0..self.roll(4)).map(|_| self.text(12)).collect(), clock: self.text(6) }
    }

    fn block(&mut self) -> Block {
        Block { folder: "~".into(), typed: (self.roll(5) > 0).then(|| self.text(50)), parts: (0..self.roll(4)).map(|_| self.part()).collect(), busy: self.roll(6) == 0 }
    }
}

fn faces() -> Arc<Faces> {
    static FACES: LazyLock<Arc<Faces>> = LazyLock::new(Default::default);
    FACES.clone()
}

fn places(t: &Transcript) -> Vec<Place> {
    let parts = t.blocks.iter().enumerate().flat_map(|(block, b)| b.parts.iter().enumerate().map(move |(part, p)| (block, part, p.choices())));
    parts.flat_map(|(block, part, n)| (0..n).map(move |choice| Place { block, part, choice })).collect()
}

fn draw(screen: &Screen, width: usize, y: usize) -> Vec<u32> {
    let mut line = vec![0; width];
    screen.draw(y, &mut line);
    line
}

#[test]
fn changed_lines_are_enough() {
    let mut dice = Dice(7);
    let mut skipped = 0;
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        let (w, h) = (mode.width(), mode.height());
        let mut screen = Screen::new(mode, dice.roll(2) == 0, faces());
        // As in the receiver: pages take turns, each with keys of its own.
        let mut pages = vec![(vec![0u64; h], vec![vec![0u32; w]; h]); 3];
        let mut t = sample::transcript("guest");
        let mut now = 0;
        for i in 0..150 {
            match dice.roll(14) {
                0 | 1 => t.blocks.push(dice.block()),
                2 => t.typing = dice.text(100),
                3 => t.cursor = dice.roll(100),
                4 => t.hint = dice.text(20),
                5 | 6 => {
                    let all = places(&t);
                    t.focus = (!all.is_empty() && dice.roll(3) > 0).then(|| all[dice.roll(all.len())]);
                }
                7 => t.back = dice.roll(60),
                11 => t.bar = dice.bar(),
                13 => t.status = dice.status(),
                12 => {
                    let (a, b) = (dice.point(), dice.point());
                    t.marked = (dice.roll(4) > 0).then_some((a.min(b), a.max(b)));
                }
                8 => screen.pointer = (dice.roll(4) > 0).then(|| (dice.roll(w + 20) as i32 - 10, dice.roll(h + 20) as i32 - 10)),
                10 if t.blocks.len() > 6 => (t.focus, _) = (None, t.blocks.truncate(dice.roll(7))),
                _ => {}
            }
            t.version += 1;
            now += dice.roll(300_000) as u64;
            let all = places(&t);
            screen.hover = (!all.is_empty() && dice.roll(2) > 0).then(|| all[dice.roll(all.len())]);
            for _ in 0..1 + dice.roll(3) {
                screen.show(&t, now);
                let (keys, page) = &mut pages[dice.roll(3)];
                for y in 0..h {
                    let line = draw(&screen, w, y);
                    if keys[y] == screen.key(y) {
                        skipped += 1;
                        assert!(page[y] == line, "{name}: line {y} changed without its key, step {i}");
                    }
                    (keys[y], page[y]) = (screen.key(y), line);
                }
            }
        }
    }
    assert!(skipped > 100_000, "{skipped}");
}

#[test]
fn little_is_drawn_for_a_letter() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut screen = Screen::new(mode, false, faces());
    let mut t = sample::transcript("long");
    let keys = |s: &Screen| (0..576).map(|y| s.key(y)).collect::<Vec<_>>();
    screen.show(&t, 0);
    let before = keys(&screen);
    screen.show(&t, 100_000);
    assert_eq!(keys(&screen), before, "nothing happened");
    let changed = |s: &Screen| before.iter().zip(keys(s)).filter(|(a, b)| **a != *b).count();
    t.typing.push('x');
    t.version += 1;
    screen.show(&t, 0);
    assert_eq!(changed(&screen), 16);
    t.typing.pop();
    t.version += 1;
    screen.show(&t, 600_000);
    assert_eq!(changed(&screen), 16, "the cursor blinks");
    screen.pointer = Some((300, 200));
    screen.show(&t, 0);
    assert_eq!(changed(&screen), 22);
}

#[test]
fn every_choice_can_be_hit() {
    let mut dice = Dice(3);
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        for large in [false, true] {
            for page in sample::NAMES.map(sample::transcript).into_iter().chain((0..12).map(|_| Transcript { blocks: vec![dice.block(), dice.block()], bar: sample::bar(None), ..Transcript::default() })) {
                let mut t = page;
                // Each in its turn has the focus, so each has to come in sight, whole if it can.
                for place in places(&t) {
                    (t.focus, t.bar.open) = (Some(place), None);
                    t.version += 1;
                    let mut screen = Screen::new(mode, large, faces());
                    screen.show(&t, 0);
                    let (w, h) = (mode.width() as i32, mode.height() as i32);
                    let hits: Vec<(i32, i32)> = (0..h).step_by(3).flat_map(|y| (0..w).step_by(3).map(move |x| (x, y))).filter(|&(x, y)| screen.hit(x, y).is_some_and(|hit| hit.place == place)).collect();
                    assert!(!hits.is_empty(), "{name} {large}: {place:?} is nowhere");
                    // One rectangle: nothing lies over another.
                    let (xs, ys): (HashSet<i32>, HashSet<i32>) = hits.iter().copied().unzip();
                    assert_eq!(hits.len(), xs.len() * ys.len(), "{name}: {place:?}");
                    let slider = matches!(t.blocks[place.block].parts[place.part], Part::Slider { .. });
                    assert_eq!(screen.hit(hits[0].0, hits[0].1).unwrap().value.is_some(), slider);
                    assert_eq!(screen.slide(place, 0).is_some(), slider);
                    // A text tells every row of it.
                    let rows: HashSet<usize> = hits.iter().filter_map(|&(x, y)| screen.hit(x, y).unwrap().letter).map(|l| l.0).collect();
                    match &t.blocks[place.block].parts[place.part] {
                        Part::Page(p) => assert!(rows.iter().all(|r| *r < p.rows.len()) && (rows.len() == p.rows.len() || p.rows.len() + 5 > screen.bare().rows), "{name}: {rows:?}"),
                        Part::Cells(c) if c.open => assert!(rows.iter().all(|r| *r < c.rows), "{name}: {rows:?}"),
                        _ => assert!(rows.is_empty()),
                    }
                }
            }
        }
    }
}

/// Whatever is marked from one place on the screen to another is what lies between them, and looks like it.
#[test]
fn text_can_be_marked() {
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        let (w, h) = (mode.width() as i32, mode.height() as i32);
        for large in [false, true] {
            let mut t = sample::transcript("marked");
            t.marked = None;
            let mut screen = Screen::new(mode, large, faces());
            screen.show(&t, 0);
            let plain: Vec<_> = (0..h as usize).map(|y| draw(&screen, w as usize, y)).collect();
            let mut last = screen.touch(0, 0).expect("some text").edge;
            let mut lines = HashSet::new();
            for y in 0..h {
                let (from, to) = (screen.touch(0, y).unwrap().edge, screen.touch(w - 1, y).unwrap().edge);
                assert!(last.start() <= from.start() && from <= to, "{name} {large}: {last:?} {from:?} {to:?}");
                let long = t.line_at(to).unwrap().chars().count();
                assert!(to.at <= long && screen.touch(w - 1, y).unwrap().letter <= to.at, "{to:?} of {long}");
                lines.insert(to.start());
                last = from;
            }
            assert!(lines.len() > 6, "{lines:?}");
            // From the first letter in sight to the last one: every row of text looks different then.
            let (from, to) = (screen.touch(0, 0).unwrap().edge, screen.touch(w - 1, h - 1).unwrap().edge);
            assert_eq!(to.block, Point::TYPING);
            assert_eq!(screen.beyond(h - 1), 1);
            assert_eq!(screen.beyond(h / 2), 0);
            t.marked = Some((from, to));
            t.version += 1;
            screen.show(&t, 0);
            let changed = (0..h as usize).filter(|y| draw(&screen, w as usize, *y) != plain[*y]).count();
            assert!(changed > h as usize / 3, "{name} {large}: {changed}");
            assert!(t.marked_text(screen.bare().columns, 1 << 20).0.ends_with("\n  echo $i\ndone"));
        }
    }
}

/// In a line with breaks a click finds the letter below it, and the cursor is where it says.
#[test]
fn a_line_with_breaks() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut t = Transcript { folder: "~".into(), typing: "ab\ncde\n\nf".into(), ..Transcript::default() };
    let mut found = HashSet::new();
    let mut screen = Screen::new(mode, false, faces());
    for cursor in 0..=t.typing.len() {
        t.cursor = cursor;
        t.version += 1;
        screen.show(&t, 0);
        let all = (0..576).step_by(4).flat_map(|y| (0..720).step_by(4).map(move |x| (x, y)));
        found.extend(all.filter_map(|(x, y)| screen.letter(x, y)));
    }
    assert_eq!(found, (0..=t.typing.len()).collect());
}

/// A text made for a larger terminal: the part with the cursor is in sight, and a click finds its letters.
#[test]
fn a_text_has_the_whole_screen() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut screen = Screen::new(mode, true, faces());
    let g = *screen.bare();
    let row = |n: usize| Row { number: n + 1, line: vec![Span { ink: Ink::Normal, text: "abcdefghij".repeat(10) }], ..Row::default() };
    let page = Page { rows: (0..60).map(row).collect(), numbers: 3, status: vec![vec![Span { ink: Ink::Bright, text: "x".into() }]], cursor: Some((0, 0)), whole: true };
    let mut t = Transcript { blocks: sample::transcript("long").blocks, ..Transcript::default() };
    t.blocks.push(Block { parts: vec![Part::Page(page.clone())], ..Block::default() });
    t.focus = Some(Place { block: t.blocks.len() - 1, part: 0, choice: 0 });
    let at = |screen: &Screen, row: usize, column: usize| screen.hit((g.left + column * g.cell + 3) as i32, (g.top + row * g.pitch + 3) as i32).and_then(|h| h.letter);
    screen.show(&t, 0);
    assert_eq!((at(&screen, 0, 4), at(&screen, g.rows - 2, 9), at(&screen, g.rows - 1, 4)), (Some((0, 0)), Some((g.rows - 2, 5)), None));
    // 36 letters beside the numbers.
    let mut far = page;
    far.cursor = Some((59, 99));
    t.blocks.last_mut().unwrap().parts = vec![Part::Page(far)];
    t.version += 1;
    screen.show(&t, 0);
    assert_eq!((at(&screen, g.rows - 2, 39), at(&screen, 0, 4)), (Some((59, 99)), Some((61 - g.rows, 64))));
    // Closed the answers are back.
    t.focus = None;
    t.version += 1;
    screen.show(&t, 0);
    assert!((0..g.height as i32).any(|y| screen.letter(g.left as i32, y).is_some()));
}

#[test]
fn the_line_can_be_hit() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut screen = Screen::new(mode, true, faces());
    let mut t = Transcript { folder: "~/x".into(), typing: "a".repeat(60), blocks: sample::transcript("long").blocks, ..Transcript::default() };
    screen.show(&t, 0);
    let g = *screen.bare();
    let bottom = (g.height - g.top - g.pitch / 2) as i32;
    let at = |screen: &Screen, column: usize, y: i32| screen.letter((g.left + column * g.cell + 3) as i32, y);
    // "~/x " and 36 letters, then 24.
    let above = bottom - g.pitch as i32;
    assert_eq!([at(&screen, 0, above), at(&screen, 4, above), at(&screen, 5, above), at(&screen, 39, above)], [Some(0), Some(0), Some(1), Some(35)]);
    assert_eq!([at(&screen, 0, bottom), at(&screen, 3, bottom), at(&screen, 0, above - g.pitch as i32)], [Some(36), Some(39), None]);
    assert_eq!(screen.letter(0, bottom), Some(36));
    // While the end isn't in sight it isn't either.
    t = Transcript { back: 30, version: 1, ..t };
    screen.smooth = false;
    screen.show(&t, 0);
    assert!((0..g.height as i32).all(|y| screen.letter(100, y).is_none()));
}

#[test]
fn what_is_under_the_pointer_is_marked() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut screen = Screen::new(mode, false, faces());
    let t = sample::transcript("files");
    screen.show(&t, 0);
    let page = |s: &Screen| (0..576).map(|y| draw(s, 720, y)).collect::<Vec<_>>();
    let before = page(&screen);
    for place in places(&t) {
        screen.hover = Some(place);
        screen.show(&t, 0);
        // What has the focus is marked enough.
        assert_eq!(page(&screen) == before, t.focus == Some(place), "{place:?}");
    }
    screen.hover = None;
    screen.show(&t, 0);
    assert!(page(&screen) == before);
}

#[test]
fn grids_are_as_the_shell_thinks() {
    // The last one is too small for all of them.
    for name in &MODES[..7] {
        let mode = Mode::from_name(name).unwrap();
        for large in [false, true] {
            for note in ["", "12k"] {
                let items: Vec<Item> = (0..7).map(|i| Item { name: format!("game {i}"), note: note.into(), is_folder: false }).collect();
                let mut screen = Screen::new(mode, large, faces());
                let columns = grid_columns(&items, screen.bare().columns);
                let t = Transcript { blocks: vec![Block { parts: vec![Part::Items(items)], ..Block::default() }], ..Transcript::default() };
                screen.show(&t, 0);
                let middle = |choice: usize| {
                    let all: Vec<(i32, i32)> = (0..mode.height() as i32).flat_map(|y| (0..mode.width() as i32).map(move |x| (x, y))).filter(|&(x, y)| screen.hit(x, y).is_some_and(|h| h.place.choice == choice)).collect();
                    (all[0].1, all[0].0)
                };
                for i in 1..7 {
                    assert_eq!(middle(i).0 == middle(i - 1).0, i % columns != 0, "{name}: {i} of {columns} in a row");
                }
            }
        }
    }
}

#[test]
fn back_ends_at_the_beginning() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut screen = Screen::new(mode, false, faces());
    screen.smooth = false;
    let mut t = sample::transcript("long");
    let most = screen.most_back(&t);
    let mut page = |back| {
        t.back = back;
        t.version += 1;
        screen.show(&t, 0);
        (0..576).map(|y| screen.key(y)).collect::<Vec<_>>()
    };
    assert!(most > 50);
    assert_eq!(page(most), page(usize::MAX));
    assert_ne!(page(most - 1), page(most));
    assert_ne!(page(1), page(0));
}

#[test]
fn scrolling_ends() {
    let mode = Mode::from_name("576i50").unwrap();
    let (mut screen, mut jump) = (Screen::new(mode, false, faces()), Screen::new(mode, false, faces()));
    jump.smooth = false;
    let mut t = sample::transcript("long");
    screen.show(&t, 0);
    t.blocks.push(Block { typed: Some("ls".into()), parts: vec![Part::Text(vec![Vec::new(); 5])], ..Block::default() });
    t.version += 1;
    screen.show(&t, 0);
    assert!(screen.moves());
    let steps = (0..100).take_while(|_| { screen.show(&t, 0); screen.moves() }).count();
    assert!((3..25).contains(&steps), "{steps}");
    jump.show(&t, 0);
    assert!((0..576).all(|y| draw(&screen, 720, y) == draw(&jump, 720, y)));
}

/// Nothing here may end in a panic.
#[test]
fn absurd_input() {
    let long = "x".repeat(30_000);
    let item = |name: &str| Item { name: name.into(), note: long.clone(), is_folder: false };
    let mut t = Transcript { folder: long.clone(), typing: long.clone(), cursor: usize::MAX, hint: long.clone(), focus: Some(Place { block: 9, part: 9, choice: 9 }), back: usize::MAX, ..Transcript::default() };
    t.blocks = vec![
        Block { folder: long.clone(), typed: Some(long.clone()), parts: vec![], busy: true },
        Block { parts: vec![
            Part::Text(vec![]), Part::Text(vec![vec![]; 5000]), Part::Text(vec![vec![Span { ink: Ink::Dim, text: "\n\t\u{7}\u{1F600}".repeat(99) }]]), Part::Items(vec![]),
            Part::Items(vec![item(&long), item("")]), Part::Buttons(vec![]), Part::Buttons(vec![long.clone(), String::new()]), Part::Slider { name: long.clone(), value: i32::MAX, min: i32::MIN, max: i32::MAX },
            Part::Slider { name: String::new(), value: 5, min: 9, max: -9 }, Part::Guest { title: long.clone(), stands: Stands::Gone, lines: vec![vec![]; 3000] },
            Part::Guest { title: String::new(), stands: Stands::Here, lines: vec![] },
            Part::Page(Page { rows: vec![Row { number: usize::MAX, line: vec![Span { ink: Ink::Dim, text: long.clone() }], marked: 5..usize::MAX, cut: (true, true) }; 99], numbers: usize::MAX, status: vec![vec![]; 99], cursor: Some((50, usize::MAX)), whole: false }),
            Part::Page(Page { rows: vec![Row { number: usize::MAX, line: vec![Span { ink: Ink::Dim, text: long.clone() }], marked: 5..usize::MAX, cut: (true, true) }; 99], numbers: usize::MAX, status: vec![vec![]; 99], cursor: Some((usize::MAX, usize::MAX)), whole: true }),
            Part::Page(Page { rows: vec![], status: vec![vec![Span { ink: Ink::Dim, text: long.clone() }]; 99], cursor: Some((3, usize::MAX)), whole: true, ..Page::default() }),
            Part::Page(Page::default()),
        ], ..Block::default() },
    ];
    let entries: Vec<Entry> = (0..300).map(|i| Entry { name: long.clone(), note: long.clone(), kind: if i % 7 == 0 { Kind::Rule } else { Kind::Choice }, is_on: true, ..Entry::default() }).collect();
    let bars = [
        Bar { titles: vec![long.clone(); 9], program: true, clock: long.clone(), open: Some(Hanging { title: 77, entries: entries.clone(), mark: Some(usize::MAX) }), called: true, ..Bar::default() },
        Bar { titles: vec![String::new()], program: true, clock: String::new(), open: Some(Hanging::default()), called: true, ..Bar::default() },
        Bar { titles: vec!["a".into(); 99], open: Some(Hanging { title: 98, entries, mark: Some(299) }), ..Bar::default() },
    ];
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        for large in [false, true] {
            let mut screen = Screen::new(mode, large, faces());
            let mut line = vec![0; mode.width()];
            for (back, focus) in places(&t).into_iter().step_by(3).map(|p| (0, Some(p))).chain([(usize::MAX, t.focus), (0, None), (7, None)]) {
                (t.back, t.focus, t.bar) = (back, focus, bars[t.version as usize % 3].clone());
                t.version += 1;
                screen.pointer = Some((i32::MAX, i32::MIN));
                screen.show(&t, u64::MAX);
                (0..mode.height()).for_each(|y| screen.draw(y, &mut line));
                screen.draw(usize::MAX, &mut line);
                screen.draw(3, &mut line[..5]);
                let _ = (screen.key(usize::MAX), screen.hit(i32::MIN, i32::MAX), screen.most_back(&t));
            }
            screen.show(&Transcript { version: t.version + 1, ..Transcript::default() }, 0);
            screen.draw(0, &mut line);
            assert!(line.iter().all(|&p| p == GROUND));
        }
    }
}

/// Every title and every entry can be clicked, whatever fits; what is marked is in sight, and nothing is outside the margins.
#[test]
fn menus_hang_from_the_bar() {
    let entry = |i: usize| Entry { name: format!("Number {i}"), note: if i == 3 { "Ctrl+X".into() } else { String::new() }, kind: if i % 6 == 5 { Kind::Rule } else { Kind::Choice }, is_on: i == 1, ..Entry::default() };
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        let (w, h) = (mode.width() as i32, mode.height() as i32);
        for large in [false, true] {
            let mut screen = Screen::new(mode, large, faces());
            let g = *screen.bare();
            for (title, n) in [(0, 7), (4, 12), (5, 60)] {
                let mut bar = sample::bar(Some("Giana Sisters"));
                for mark in (0..n).step_by(if n > 20 { 9 } else { 4 }).chain([n - 1, 5]) {
                    bar.open = Some(Hanging { title, entries: (0..n).map(entry).collect(), mark: Some(mark) });
                    let t = Transcript { bar: bar.clone(), version: mark as u32, ..sample::transcript("files") };
                    screen.show(&t, 0);
                    let all: Vec<_> = (0..h).step_by(3).flat_map(|y| (0..w).step_by(3).map(move |x| (x, y))).filter_map(|(x, y)| Some((screen.bar(x, y)?, x, y))).collect();
                    let of = |spot| all.iter().filter(move |a| a.0 == spot);
                    assert!(of(BarSpot::Title(title)).next().is_some(), "{name}: {title}");
                    assert_eq!(of(BarSpot::Entry(mark)).next().is_some(), mark % 6 != 5, "{name}: {mark}");
                    assert!(of(BarSpot::Entry(mark)).all(|a| a.2 < h - g.top as i32 && a.2 >= g.bar() as i32), "{name}: {mark}");
                    assert!((0..n).all(|i| of(BarSpot::Entry(i)).all(|a| a.1 > g.left as i32 - 2 * g.cell as i32 && a.1 < w - g.left as i32 + 2 * g.cell as i32)));
                    if mark == 0 && n == 7 {
                        assert_eq!((0..n).filter(|i| of(BarSpot::Entry(*i)).next().is_some()).count(), 6);
                    }
                }
            }
        }
    }
}

/// Over another picture nothing is changed but where the bar is.
#[test]
fn the_bar_alone() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut strip = Strip::new(*Screen::new(mode, false, faces()).bare());
    let mut line = vec![0; mode.width()];
    strip.draw_over(None, 0, &mut line);
    assert!(strip.is_empty() && line.iter().all(|p| *p == 0));
    let t = sample::transcript("program");
    strip.show(Some(&t.bar));
    for y in 0..mode.height() {
        let mut line = vec![0; mode.width()];
        line[5] = 0x8012_3456;
        strip.draw_over(Some((300, 500)), y, &mut line);
        assert!(line.iter().all(|p| *p == 0 || p >> 24 == 0xFF || *p == 0x8012_3456));
        assert_eq!(line[5] == 0x8012_3456, y >= strip_height(&strip), "{y}");
        if y < strip_height(&strip) || y == 505 {
            assert!(line[301] != 0, "{y}");
        } else if !(498..520).contains(&y) && line[600] == 0 {
            // Right of the menu nothing is, and left of it only the pointer.
            assert_eq!(line[301], 0, "{y}");
        }
    }
    strip.show(None);
    assert!(strip.is_empty());
}

fn strip_height(strip: &Strip) -> usize {
    (0..).find(|y| strip.hit(5, *y).is_none()).unwrap() as usize
}

/// Letter by letter there is never less on the screen than before, nothing is where it won't be in the end, and any place is one it can stop at.
#[test]
fn a_transcript_that_comes_in() {
    for (name, large) in [("files", false), ("files", true), ("long", false), ("long", true), ("guest", false)] {
        let t = sample::transcript(name);
        let mode = Mode::from_name("576i50").unwrap();
        let mut screen = Screen::new(mode, large, Arc::default());
        screen.smooth = false;
        let mut count = |limit| {
            screen.limit = limit;
            screen.show(&t, 0);
            let mut line = vec![0; mode.width()];
            (0..mode.height()).map(|y| { screen.draw(y, &mut line); line.iter().filter(|p| **p != GROUND).count() }).sum::<usize>()
        };
        for (block, b) in t.blocks.iter().enumerate() {
            for (part, p) in b.parts.iter().enumerate() {
                let lines = match p {
                    Part::Text(lines) => lines.iter().map(|l| l.iter().map(|s| s.text.chars().count()).sum()).collect(),
                    Part::Items(items) => items.iter().map(|i| i.name.chars().count() + i.note.chars().count()).collect(),
                    _ => vec![0usize],
                };
                for (line, letters) in lines.into_iter().enumerate().rev().take(12) {
                    for letters in [0, 1, letters / 2, letters, letters + 1, usize::MAX] {
                        assert!(count(Some(Limit { block, part, line, letters })) > 0);
                    }
                }
            }
        }
        // Places that aren't there.
        for limit in [Limit { block: 99, part: 0, line: 0, letters: 0 }, Limit { block: 0, part: 99, line: usize::MAX, letters: 3 }] {
            count(Some(limit));
        }
        assert!(count(None) > 0);
    }
}

/// It is at the lower edge, takes its room from the text, and isn't there while something fills the screen.
#[test]
fn the_status_line_can_be_hit() {
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        let (w, h) = (mode.width(), mode.height());
        for large in [false, true] {
            let mut screen = Screen::new(mode, large, faces());
            let mut t = sample::transcript("status");
            screen.show(&t, 0);
            let spots: Vec<_> = (0..w).map(|x| screen.status(x as i32, h as i32 - 1)).collect();
            assert!(spots.iter().all(Option::is_some) && [StatusSpot::Pause, StatusSpot::Ground].map(Some).iter().all(|s| spots.contains(s)), "{name}");
            assert_eq!(screen.status(w as i32 / 2, h as i32 / 2), None);
            // Nothing of the text is behind it.
            let top = (0..h as i32).find(|y| screen.status(0, *y).is_some()).unwrap();
            assert!((top..h as i32).all(|y| screen.hit(w as i32 / 2, y).is_none()), "{name}");
            // Only its own lines change with it.
            let keys = |s: &Screen| (0..h).map(|y| s.key(y)).collect::<Vec<_>>();
            let before = keys(&screen);
            t.status.playing.as_mut().unwrap().paused = true;
            screen.show(&t, 0);
            assert!(keys(&screen)[..top as usize] == before[..top as usize] && keys(&screen) != before, "{name}");
            t.status = Status::default();
            screen.show(&t, 0);
            assert!((0..h as i32).all(|y| screen.status(0, y).is_none()), "{name}");
        }
    }
    let mut screen = Screen::new(Mode::from_name("576i50").unwrap(), false, faces());
    let mut t = sample::transcript("vi");
    t.status = sample::transcript("status").status;
    screen.show(&t, 0);
    assert_eq!(screen.status(300, 570), None);
}
