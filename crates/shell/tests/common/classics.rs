//! The made-up servers of `scripts/fake_classics.py`, on real sockets of this computer.

use super::{common::{Desk, Fake}, sockets::Sockets};
use flyback_home::Part;
use flyback_tty::{MouseAct, MouseButton};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

pub struct Servers {
    child: Child,
    ports: BTreeMap<String, u16>,
}

impl Servers {
    pub fn start() -> Self {
        Self::of("fake_classics.py")
    }

    /// Of another script that says the same about itself.
    pub fn of(script: &str) -> Self {
        let script = format!("{}/../../scripts/{script}", env!("CARGO_MANIFEST_DIR"));
        let mut child = Command::new("python3").arg(script).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("python3");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        // {"ftp": 1234, "gopher": 1235}
        let ports = line.trim().trim_matches(['{', '}']).split(',').map(|p| p.split_once(':').unwrap()).map(|(n, p)| (n.trim().trim_matches('"').into(), p.trim().parse().unwrap())).collect();
        Self { child, ports }
    }

    pub fn port(&self, name: &str) -> u16 {
        self.ports[name]
    }
}

impl Drop for Servers {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn desk(columns: usize) -> Desk {
    let mut world = Fake::new();
    world.net = Box::new(Sockets::default());
    Desk::new(world, "/home", columns)
}

/// Turns until `done`; servers take their time.
pub fn until(d: &mut Desk, what: &str, done: impl Fn(&Desk) -> bool) {
    for _ in 0..400_000 {
        d.turn();
        if done(d) {
            return;
        }
    }
    panic!("{what}: never; {}", d.last());
}

/// Types a line and waits until its command is done.
pub fn run(d: &mut Desk, line: &str) -> String {
    d.shell.text(line);
    d.shell.text("\n");
    until(d, line, |d| !d.shell.is_busy());
    d.settle();
    d.last()
}

/// The whole screen that a command has, row by row; nothing if none has it.
pub fn screen(d: &Desk) -> Vec<String> {
    let t = d.shell.transcript();
    let cells = t.blocks.iter().flat_map(|b| &b.parts).filter_map(|p| if let Part::Cells(c) = p { Some(c) } else { None }).next_back();
    cells.filter(|c| c.open).map_or(Vec::new(), |c| (0..c.rows).map(|r| c.text(r)).collect())
}

/// Until these words are on it.
pub fn shows(d: &mut Desk, words: &str) {
    for _ in 0..100_000 {
        d.turn();
        if screen(d).iter().any(|l| l.contains(words)) {
            return;
        }
    }
    panic!("{words}: never\n{}\n{}", screen(d).join("\n"), d.last());
}

/// On the row with these words.
pub fn click(d: &mut Desk, words: &str) {
    shows(d, words);
    let row = screen(d).iter().position(|l| l.contains(words)).unwrap();
    let place = d.shell.transcript().focus.unwrap();
    assert!(d.shell.mouse_there(place, (row, 5), MouseAct::Down(MouseButton::Left)));
    d.turn();
}

/// With `PICTURES=folder` the screen as the TV set has it, as `NAME-COLUMNS.ppm`.
pub fn picture(d: &Desk, name: &str) {
    let Some(folder) = std::env::var_os("PICTURES") else { return };
    let mode = flyback_proto::Mode::from_name("576i50").unwrap();
    let mut screen = flyback_term::Screen::new(mode, d.columns < 60, Default::default());
    screen.show(d.shell.transcript(), 0);
    let (width, height, wide, tall) = (mode.width(), mode.height(), 1280, 960);
    let mut pixels = vec![0u32; width * height];
    pixels.chunks_mut(width).enumerate().for_each(|(y, line)| screen.draw(y, line));
    let mut out = format!("P6\n{wide} {tall}\n255\n").into_bytes();
    out.extend((0..wide * tall).flat_map(|i| pixels[i / wide * height / tall * width + i % wide * width / wide].to_be_bytes()[1..].to_vec()));
    std::fs::write(std::path::Path::new(&folder).join(format!("{name}-{}.ppm", d.columns)), out).unwrap();
}
