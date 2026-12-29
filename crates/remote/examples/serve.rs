//! The shell in a made-up world, for the real `ssh` of this PC: `cargo run -p luneo-beam-remote --example serve -- 2222 [LINE ...]`.
//! The lines are typed at the device first, e.g. `ssh pair`; whoever asks is let in. Prints the transcript when it changes with `-v`.
#[path = "../../shell/tests/common/mod.rs"]
mod common;

use common::Fake;
use luneo_beam_home::World;
use luneo_beam_remote::{LINES, Remote, Scene, Stage, Step, Wire};
use luneo_beam_shell::{Button, Layout, Shell};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// A screen that shows the line that is typed as stripes, and what was pressed.
#[derive(Default)]
struct Desk {
    page: usize,
    stripes: Vec<u8>,
    typed: Vec<(u8, bool)>,
    held: Vec<u8>,
    paused: Option<Instant>,
}

impl Stage for Desk {
    fn scene(&self) -> Scene {
        Scene::Shell
    }

    fn menu(&self) -> bool {
        false
    }

    fn us(&self) -> bool {
        false
    }

    fn size(&self) -> (usize, usize) {
        (720, 288)
    }

    fn page(&self) -> usize {
        self.page
    }

    fn line(&mut self, y: usize, out: &mut [u32]) {
        out.fill(self.stripes.get(y / 8).map_or(0, |b| *b as u32 * 0x01_0101));
    }

    fn act(&mut self, step: Step) {
        if let Step::Key(usage, down) = step {
            self.typed.push((usage, down));
            self.held.retain(|u| *u != usage);
            self.held.extend(down.then_some(usage));
        }
    }

    fn holds(&self) -> bool {
        !self.held.is_empty()
    }

    fn release(&mut self) {
        self.typed.extend(self.held.drain(..).map(|u| (u, false)));
    }

    fn paused(&self) -> Option<u64> {
        let left = PAUSE.checked_sub(self.paused?.elapsed())?;
        Some(left.as_micros() as u64)
    }
}

/// How long somebody at the device keeps the keys: `brightness 13` stands for them.
const PAUSE: Duration = Duration::from_secs(2);

struct Net<'a> {
    listener: &'a TcpListener,
    stream: &'a mut Option<TcpStream>,
    ended: &'a mut bool,
    buffer: &'a mut Vec<u8>,
}

impl Wire for Net<'_> {
    fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    fn from(&self) -> String {
        self.stream.as_ref().and_then(|s| s.peer_addr().ok()).map_or(String::new(), |a| a.ip().to_string())
    }

    fn listen(&mut self, on: bool) {
        if let (true, Ok((stream, _))) = (on, self.listener.accept()) {
            stream.set_nonblocking(true).unwrap();
            stream.set_nodelay(true).unwrap();
            (*self.stream, *self.ended) = (Some(stream), false);
            self.buffer.clear();
        }
    }

    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize) {
        let mut data = [0; 4096];
        if self.buffer.len() < 16384 {
            match self.stream.as_mut().unwrap().read(&mut data) {
                Ok(0) => *self.ended = true,
                Ok(n) => self.buffer.extend(&data[..n]),
                Err(e) => *self.ended |= e.kind() != ErrorKind::WouldBlock,
            }
        }
        // In pieces, as they come from a network.
        let n = self.buffer.len().min(1 + std::time::UNIX_EPOCH.elapsed().unwrap().subsec_nanos() as usize / 100 % 700);
        let used = take(&self.buffer[..n]);
        self.buffer.drain(..used);
    }

    fn send(&mut self, bytes: &[u8]) -> usize {
        self.stream.as_mut().unwrap().write(bytes).unwrap_or(0)
    }

    fn has_ended(&self) -> bool {
        *self.ended
    }

    fn close(&mut self) {
        *self.stream = None;
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().map_or(2222, |p| p.parse().expect("a port"));
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (mut world, mut shell, mut remote) = (Fake::new(), Shell::new(Layout::German, "/"), Remote::default());
    world.door().ready = false;
    let begin = Instant::now();
    let clock = || begin.elapsed().as_micros() as u64;
    // Every look at it takes so long that a turn is over after one or two steps: things that happen between turns happen here.
    let slow = || {
        let end = clock() + 300;
        while clock() < end {}
        clock()
    };
    let mut wires: [(Option<TcpStream>, bool, Vec<u8>); LINES] = Default::default();
    let mut lines = args.collect::<Vec<_>>().into_iter();
    let mut asked = false;
    let mut desk = Desk::default();
    loop {
        let now = clock();
        shell.time(now);
        for (i, (stream, ended, buffer)) in wires.iter_mut().enumerate() {
            remote.wire(i, &mut Net { listener: &listener, stream, ended, buffer }, world.door(), &slow);
        }
        remote.poll(&mut shell, &mut world, 80, now);
        remote.files(&mut world);
        remote.control(&mut world, &mut desk, &clock);
        desk.typed.drain(..).for_each(|(usage, down)| shell.key(usage, down));
        if world.values.get("brightness").is_some_and(|v| v.value == 13) {
            world.values.get_mut("brightness").unwrap().value = 14;
            desk.paused = Some(Instant::now());
            desk.release();
        }
        let stripes = shell.transcript().typing.as_bytes();
        if desk.stripes != stripes {
            (desk.stripes, desk.page) = (stripes.to_vec(), desk.page + 1);
        }
        shell.turn(&mut world, remote.size().map_or(80, |s| s.0.min(80)));
        remote.log.drain(..).for_each(|l| eprintln!("{l}"));
        if world.door().ready && !shell.is_busy()
            && let Some(line) = lines.next()
        {
            shell.text(&format!("{line}\n"));
        }
        let asks = world.door().asks.is_some();
        if asks && shell.transcript().focus.is_some() && !asked {
            shell.button(Button::Ok, true);
            shell.button(Button::Ok, false);
        }
        asked = asks && shell.transcript().focus.is_some();
    }
}
