//! The made-up servers of `scripts/fake_classics.py`, on real sockets of this computer.

use super::{common::{Desk, Fake}, sockets::Sockets};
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
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/fake_classics.py");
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
