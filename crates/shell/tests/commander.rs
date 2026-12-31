//! The commander: its two panes, what it does with files, and what happens when that goes wrong in the middle.

mod common;

use common::{Desk, Fake};
use luneo_beam_home::*;
use luneo_beam_shell::{Button, MouseAct, MouseButton};
use std::sync::Arc;

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const BACK: u8 = 0x2A;
const TAB: u8 = 0x2B;
const SPACE: u8 = 0x2C;
const INSERT: u8 = 0x49;
const DOWN: u8 = 0x51;
const LEFT: u8 = 0x50;
const END: u8 = 0x4D;
const HOME: u8 = 0x4A;

/// F1 is 1.
fn f(n: u8) -> u8 {
    0x39 + n
}

fn turns(d: &mut Desk, n: usize) {
    (0..n).for_each(|_| d.turn());
}

/// Until nothing changes on the screen any more.
fn rest(d: &mut Desk) {
    let mut last = text(d);
    let mut same = 0;
    for _ in 0..4000 {
        turns(d, 60);
        let now = text(d);
        same = if now == last { same + 1 } else { 0 };
        if same == 4 {
            return;
        }
        last = now;
    }
    panic!("it never rests:\n{last}");
}

fn desk(world: Fake, columns: usize) -> Desk {
    let mut d = Desk::new(world, "/home", columns);
    d.shell.set_screen(columns);
    d
}

fn begin(d: &mut Desk, line: &str) {
    d.shell.text(line);
    d.shell.text("\n");
    turns(d, 200);
    rest(d);
}

fn try_screen(d: &Desk) -> Option<Arc<Cells>> {
    let find = |p: &Part| if let Part::Cells(c) = p { Some(c.clone()) } else { None };
    d.shell.transcript().blocks.iter().rev().find_map(|b| b.parts.iter().find_map(find))
}

fn screen(d: &Desk) -> Arc<Cells> {
    try_screen(d).unwrap_or_else(|| panic!("no screen: {}", d.last()))
}

fn text(d: &Desk) -> String {
    try_screen(d).map_or(String::new(), |s| (0..s.rows).map(|r| s.text(r).trim_end().to_string() + "\n").collect())
}

fn press(d: &mut Desk, usage: u8) {
    d.shell.key(usage, true);
    d.shell.key(usage, false);
    rest(d);
}

fn with(d: &mut Desk, modifier: u8, usage: u8) {
    d.shell.key(modifier, true);
    press(d, usage);
    d.shell.key(modifier, false);
}

fn types(d: &mut Desk, text: &str) {
    d.shell.text(text);
    rest(d);
}

/// The row that has the bar of the pane in front.
fn bar(d: &Desk) -> String {
    let s = screen(d);
    let row = (2..s.rows - 4).find(|r| (0..s.columns).any(|c| s.colour(s.cell(*r, c).paper) == AMBER)).expect("no bar");
    let from = (0..s.columns).find(|c| s.colour(s.cell(row, *c).paper) == AMBER).unwrap();
    let to = (from..s.columns).find(|c| s.colour(s.cell(row, *c).paper) != AMBER).unwrap_or(s.columns);
    (from..to).map(|c| s.cell(row, c).letter).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

const AMBER: u32 = 0xFF_C040;

/// Below the panes.
fn note(d: &Desk) -> String {
    let s = screen(d);
    s.text(s.rows - 2).trim().into()
}

fn is_over(d: &mut Desk) {
    d.settle();
    assert!(!d.shell.is_busy() && !d.shell.is_writing(), "{}", text(d));
}

#[test]
fn looks() {
    let mut d = desk(Fake::new(), 80);
    begin(&mut d, "mc /home /games/c64");
    println!("{}", text(&d));
    press(&mut d, f(9));
    println!("{}", text(&d));
    press(&mut d, ESCAPE);
    press(&mut d, f(5));
    println!("{}", text(&d));
    let mut d = desk(Fake::new(), 38);
    begin(&mut d, "mc /home /games/c64");
    println!("{}", text(&d));
    press(&mut d, f(5));
    println!("{}", text(&d));
}
