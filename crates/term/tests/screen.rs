//! What a page needs: everything can be hit, and drawing only the lines that changed gives the same as drawing all.

use luneo_beam_home::{ACTIONS, Actions, Block, Cell, Cells, Icon, Ink, Item, Letters, Page, Part, Picture, Place, Row, Span, Transcript, grid_columns};
use luneo_beam_proto::Mode;
use luneo_beam_term::{Faces, GROUND, Screen, sample};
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
        let letters: Vec<char> = "abc defg hij Äß€ é~|m".chars().collect();
        (0..self.roll(most + 1)).map(|_| letters[self.roll(letters.len())]).collect()
    }

    fn line(&mut self) -> Vec<Span> {
        (0..self.roll(4)).map(|_| Span { ink: [Ink::Shade, Ink::Dim, Ink::Normal, Ink::Bright][self.roll(4)], text: self.text(60) }).collect()
    }

    fn lines(&mut self) -> Vec<Vec<Span>> {
        (0..self.roll(5)).map(|_| self.line()).collect()
    }

    fn picture(&mut self) -> Option<Arc<Picture>> {
        let n = self.roll(8);
        (n < 4).then(|| Arc::new(sample::picture(n)))
    }

    fn cells(&mut self) -> Cells {
        let (columns, rows) = [(80, 25), (40, 25), (132, 50), (7, 3), (0, 4), (30, 0)][self.roll(6)];
        let cells = (0..self.roll(columns * rows + 200)).map(|_| Cell { letter: ['a', '█', '─', '╬', 'ß', '\u{81}', '\u{1F600}'][self.roll(7)], ink: self.roll(20) as u8, paper: self.roll(3) as u8, underline: self.roll(9) == 0, blink: self.roll(500) == 0 });
        let cells = cells.collect();
        let cursor = (self.roll(4) > 0).then(|| (self.roll(60), self.roll(140)));
        let letters = [Letters::Ansi, Letters::Petscii, Letters::Topaz][self.roll(3)];
        Cells { columns, rows, cells, colours: (0..self.roll(20)).map(|i| i as u32 * 0x1F_3A71).collect(), border: 0x33_2211, letters, cursor, status: self.lines(), open: self.roll(3) > 0 }
    }

    fn part(&mut self) -> Part {
        match self.roll(8) {
            0 | 1 => Part::Text(self.lines()),
            2 => {
                let large = self.roll(2) == 0;
                let items = (0..self.roll(9)).map(|_| Item { name: self.text(30), note: self.text(8), icon: [Icon::Folder, Icon::File, Icon::Game, Icon::Machine, Icon::Value][self.roll(5)], picture: self.picture() });
                Part::Items { items: items.collect(), large }
            }
            3 => Part::Slider { name: self.text(20), value: self.roll(200) as i32 - 50, min: 0, max: self.roll(120) as i32 },
            4 => Part::Buttons((0..self.roll(5)).map(|_| self.text(12)).collect()),
            5 => {
                let rows: Vec<Row> = (0..self.roll(12)).map(|n| Row { number: n * self.roll(200), line: self.line(), marked: self.roll(9)..self.roll(60), cut: (self.roll(2) == 0, self.roll(2) == 0) }).collect();
                let cursor = (self.roll(4) > 0).then(|| (self.roll(14), self.roll(90)));
                Part::Page(Page { rows, numbers: self.roll(5), status: self.lines(), cursor, open: self.roll(3) > 0, whole: self.roll(2) > 0 })
            }
            6 => Part::Cells(Arc::new(self.cells())),
            _ => Part::Guest { title: self.text(20), still: self.picture(), lines: self.lines() },
        }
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
        let mut live = Arc::new(sample::picture(0));
        let mut t = sample::transcript("guest");
        let mut now = 0;
        for i in 0..150 {
            match dice.roll(12) {
                0 | 1 => t.blocks.push(dice.block()),
                2 => t.typing = dice.text(100),
                3 => t.cursor = dice.roll(100),
                4 => t.hint = dice.text(20),
                5 | 6 => {
                    let all = places(&t);
                    t.actions = None;
                    t.focus = (!all.is_empty() && dice.roll(3) > 0).then(|| all[dice.roll(all.len())]);
                }
                7 => t.back = dice.roll(60),
                11 if t.focus.is_some_and(|f| f.part != ACTIONS) => {
                    let of = t.focus.unwrap();
                    t.actions = Some(Actions { of, names: (0..1 + dice.roll(5)).map(|_| dice.text(12)).collect() });
                    t.focus = Some(Place { block: of.block, part: ACTIONS, choice: 0 });
                }
                8 => screen.pointer = (dice.roll(4) > 0).then(|| (dice.roll(w + 20) as i32 - 10, dice.roll(h + 20) as i32 - 10)),
                9 => live = Arc::new(sample::picture(dice.roll(4))),
                10 if t.blocks.len() > 6 => (t.focus, t.actions, _) = (None, None, t.blocks.truncate(dice.roll(7))),
                _ => {}
            }
            t.version += 1;
            now += dice.roll(300_000) as u64;
            let all = places(&t);
            screen.hover = (!all.is_empty() && dice.roll(2) > 0).then(|| all[dice.roll(all.len())]);
            for _ in 0..1 + dice.roll(3) {
                screen.show(&t, Some((&live, i)), now);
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
    screen.show(&t, None, 0);
    let before = keys(&screen);
    screen.show(&t, None, 100_000);
    assert_eq!(keys(&screen), before, "nothing happened");
    let changed = |s: &Screen| before.iter().zip(keys(s)).filter(|(a, b)| **a != *b).count();
    t.typing.push('x');
    t.version += 1;
    screen.show(&t, None, 0);
    assert_eq!(changed(&screen), 16);
    t.typing.pop();
    t.version += 1;
    screen.show(&t, None, 600_000);
    assert_eq!(changed(&screen), 16, "the cursor blinks");
    screen.pointer = Some((300, 200));
    screen.show(&t, None, 0);
    assert_eq!(changed(&screen), 22);
}

#[test]
fn every_choice_can_be_hit() {
    let mut dice = Dice(3);
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        for large in [false, true] {
            for page in sample::NAMES.map(sample::transcript).into_iter().chain((0..12).map(|_| Transcript { blocks: vec![dice.block(), dice.block()], ..Transcript::default() })) {
                let mut t = page;
                // Each in its turn has the focus, so each has to come in sight, whole if it can.
                for place in places(&t) {
                    (t.focus, t.actions) = (Some(place), None);
                    t.version += 1;
                    let mut screen = Screen::new(mode, large, faces());
                    screen.show(&t, None, 0);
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
                        Part::Page(p) if p.open => assert!(rows.iter().all(|r| *r < p.rows.len()) && (rows.len() == p.rows.len() || p.rows.len() + 5 > screen.geometry().rows), "{name}: {rows:?}"),
                        Part::Cells(c) if c.open => assert!(rows.iter().all(|r| *r < c.rows), "{name}: {rows:?}"),
                        _ => assert!(rows.is_empty()),
                    }
                }
            }
        }
    }
}

#[test]
fn buttons_are_below_their_thing() {
    let mut dice = Dice(5);
    let mut version = 0;
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        let mut screen = Screen::new(mode, false, faces());
        screen.smooth = false;
        let all = |screen: &Screen, place: Place| (0..mode.height() as i32).flat_map(|y| (0..mode.width() as i32).step_by(3).map(move |x| (x, y))).filter(|&(x, y)| screen.hit(x, y).is_some_and(|h| h.place == place)).map(|p| p.1).collect::<Vec<_>>();
        for page in ["files", "guest", "states"].map(sample::transcript).into_iter().chain((0..5).map(|_| Transcript { blocks: vec![dice.block(), dice.block()], ..Transcript::default() })) {
            for of in places(&page).into_iter().step_by(3) {
                if matches!(page.blocks[of.block].parts[of.part], Part::Cells(_) | Part::Page(_)) {
                    continue;
                }
                for choice in 0..2 {
                    let focus = Place { block: of.block, part: ACTIONS, choice };
                    let t = Transcript { version: { version += 1; version }, actions: Some(Actions { of, names: vec!["Open".into(), "End".into()] }), focus: Some(focus), ..page.clone() };
                    screen.show(&t, None, 0);
                    let (thing, button) = (all(&screen, of), all(&screen, focus));
                    assert!(!button.is_empty() && thing.last() < button.first(), "{name}: {of:?}");
                    assert!(button[0] - thing.last().unwrap_or(&button[0]) < 3 * screen.geometry().pitch as i32, "{name}: {of:?}");
                }
            }
        }
    }
}

/// A text made for a larger terminal: the part with the cursor is in sight, and a click finds its letters.
#[test]
fn a_text_has_the_whole_screen() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut screen = Screen::new(mode, true, faces());
    let g = *screen.geometry();
    let row = |n: usize| Row { number: n + 1, line: vec![Span { ink: Ink::Normal, text: "abcdefghij".repeat(10) }], ..Row::default() };
    let page = Page { rows: (0..60).map(row).collect(), numbers: 3, status: vec![vec![Span { ink: Ink::Bright, text: "x".into() }]], cursor: Some((0, 0)), open: true, whole: true };
    let mut t = Transcript { blocks: sample::transcript("long").blocks, ..Transcript::default() };
    t.blocks.push(Block { parts: vec![Part::Page(page.clone())], ..Block::default() });
    t.focus = Some(Place { block: t.blocks.len() - 1, part: 0, choice: 0 });
    let at = |screen: &Screen, row: usize, column: usize| screen.hit((g.left + column * g.cell + 3) as i32, (g.top + row * g.pitch + 3) as i32).and_then(|h| h.letter);
    screen.show(&t, None, 0);
    assert_eq!((at(&screen, 0, 4), at(&screen, g.rows - 2, 9), at(&screen, g.rows - 1, 4)), (Some((0, 0)), Some((g.rows - 2, 5)), None));
    // 36 letters beside the numbers.
    let mut far = page;
    far.cursor = Some((59, 99));
    t.blocks.last_mut().unwrap().parts = vec![Part::Page(far)];
    t.version += 1;
    screen.show(&t, None, 0);
    assert_eq!((at(&screen, g.rows - 2, 39), at(&screen, 0, 4)), (Some((59, 99)), Some((61 - g.rows, 64))));
    // Closed the answers are back.
    t.focus = None;
    t.version += 1;
    screen.show(&t, None, 0);
    assert!((0..g.height as i32).any(|y| screen.letter(g.left as i32, y).is_some()));
}

#[test]
fn the_line_can_be_hit() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut screen = Screen::new(mode, true, faces());
    let mut t = Transcript { folder: "~/x".into(), typing: "a".repeat(60), blocks: sample::transcript("long").blocks, ..Transcript::default() };
    screen.show(&t, None, 0);
    let g = *screen.geometry();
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
    screen.show(&t, None, 0);
    assert!((0..g.height as i32).all(|y| screen.letter(100, y).is_none()));
}

#[test]
fn what_is_under_the_pointer_is_marked() {
    let mode = Mode::from_name("576i50").unwrap();
    let mut screen = Screen::new(mode, false, faces());
    let t = sample::transcript("files");
    screen.show(&t, None, 0);
    let page = |s: &Screen| (0..576).map(|y| draw(s, 720, y)).collect::<Vec<_>>();
    let before = page(&screen);
    for place in places(&t) {
        screen.hover = Some(place);
        screen.show(&t, None, 0);
        // What has the focus is marked enough.
        assert_eq!(page(&screen) == before, t.focus == Some(place), "{place:?}");
    }
    screen.hover = None;
    screen.show(&t, None, 0);
    assert!(page(&screen) == before);
}

#[test]
fn grids_are_as_the_shell_thinks() {
    // The last one is too small for all of them.
    for name in &MODES[..7] {
        let mode = Mode::from_name(name).unwrap();
        for large in [false, true] {
            for tiles in [false, true] {
                let items: Vec<Item> = (0..7).map(|i| Item { name: format!("game {i}"), note: String::new(), icon: Icon::Game, picture: None }).collect();
                let mut screen = Screen::new(mode, large, faces());
                let columns = grid_columns(&items, tiles, screen.geometry().columns);
                let t = Transcript { blocks: vec![Block { parts: vec![Part::Items { items, large: tiles }], ..Block::default() }], ..Transcript::default() };
                screen.show(&t, None, 0);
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
        screen.show(&t, None, 0);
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
    screen.show(&t, None, 0);
    t.blocks.push(Block { typed: Some("ls".into()), parts: vec![Part::Text(vec![Vec::new(); 5])], ..Block::default() });
    t.version += 1;
    screen.show(&t, None, 0);
    assert!(screen.moves());
    let steps = (0..100).take_while(|_| { screen.show(&t, None, 0); screen.moves() }).count();
    assert!((3..25).contains(&steps), "{steps}");
    jump.show(&t, None, 0);
    assert!((0..576).all(|y| draw(&screen, 720, y) == draw(&jump, 720, y)));
}

/// Nothing here may end in a panic.
#[test]
fn absurd_input() {
    let long = "x".repeat(30_000);
    let bad = |width, height, n| Some(Arc::new(Picture { width, height, pixels: vec![1; n] }));
    let item = |name: &str, picture| Item { name: name.into(), note: long.clone(), icon: Icon::File, picture };
    let mut t = Transcript { folder: long.clone(), typing: long.clone(), cursor: usize::MAX, hint: long.clone(), focus: Some(Place { block: 9, part: 9, choice: 9 }), back: usize::MAX, ..Transcript::default() };
    t.blocks = vec![
        Block { folder: long.clone(), typed: Some(long.clone()), parts: vec![], busy: true },
        Block { parts: vec![
            Part::Text(vec![]), Part::Text(vec![vec![]; 5000]), Part::Text(vec![vec![Span { ink: Ink::Dim, text: "\n\t\u{7}\u{1F600}".repeat(99) }]]), Part::Items { items: vec![], large: true }, Part::Items { items: vec![], large: false },
            Part::Items { items: vec![item(&long, None), item("", bad(0, 0, 0)), item("", bad(9, 9, 3)), item("", bad(usize::MAX, usize::MAX, 1)), item("", bad(5000, 1, 5000)), item("", bad(1, 5000, 5000))], large: true },
            Part::Items { items: vec![item(&long, None)], large: false }, Part::Buttons(vec![]), Part::Buttons(vec![long.clone(), String::new()]), Part::Slider { name: long.clone(), value: i32::MAX, min: i32::MIN, max: i32::MAX },
            Part::Slider { name: String::new(), value: 5, min: 9, max: -9 }, Part::Guest { title: long.clone(), still: bad(7, 0, 0), lines: vec![vec![]; 3000] },
            Part::Page(Page { rows: vec![Row { number: usize::MAX, line: vec![Span { ink: Ink::Dim, text: long.clone() }], marked: 5..usize::MAX, cut: (true, true) }; 99], numbers: usize::MAX, status: vec![vec![]; 99], cursor: Some((50, usize::MAX)), open: true, whole: false }),
            Part::Page(Page { rows: vec![Row { number: usize::MAX, line: vec![Span { ink: Ink::Dim, text: long.clone() }], marked: 5..usize::MAX, cut: (true, true) }; 99], numbers: usize::MAX, status: vec![vec![]; 99], cursor: Some((usize::MAX, usize::MAX)), open: true, whole: true }),
            Part::Page(Page { rows: vec![], status: vec![vec![Span { ink: Ink::Dim, text: long.clone() }]; 99], cursor: Some((3, usize::MAX)), open: true, whole: true, ..Page::default() }),
            Part::Page(Page::default()),
        ], ..Block::default() },
    ];
    for name in MODES {
        let mode = Mode::from_name(name).unwrap();
        for large in [false, true] {
            let mut screen = Screen::new(mode, large, faces());
            let mut line = vec![0; mode.width()];
            for (back, focus) in places(&t).into_iter().step_by(3).map(|p| (0, Some(p))).chain([(usize::MAX, t.focus), (0, None), (7, None)]) {
                (t.back, t.focus) = (back, focus);
                t.version += 1;
                screen.pointer = Some((i32::MAX, i32::MIN));
                screen.show(&t, None, u64::MAX);
                (0..mode.height()).for_each(|y| screen.draw(y, &mut line));
                screen.draw(usize::MAX, &mut line);
                screen.draw(3, &mut line[..5]);
                let _ = (screen.key(usize::MAX), screen.hit(i32::MIN, i32::MAX), screen.most_back(&t));
            }
            screen.show(&Transcript { version: t.version + 1, ..Transcript::default() }, None, 0);
            screen.draw(0, &mut line);
            assert!(line.iter().all(|&p| p == GROUND));
        }
    }
}
