//! The shell in a made-up world, for the real `ssh` of this PC: `cargo run -p luneo-beam-remote --example serve -- 2222 [LINE ...]`.
//! The lines are typed at the device first, e.g. `ssh pair`; whoever asks is let in. Prints the transcript when it changes with `-v`.
#[path = "../../shell/tests/common/mod.rs"]
mod common;

use common::Fake;
use luneo_beam_home::World;
use luneo_beam_remote::{LINES, Remote, Wire};
use luneo_beam_shell::{Button, Layout, Shell};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Instant;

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
    loop {
        let now = clock();
        shell.time(now);
        for (i, (stream, ended, buffer)) in wires.iter_mut().enumerate() {
            remote.wire(i, &mut Net { listener: &listener, stream, ended, buffer }, world.door(), &slow);
        }
        remote.poll(&mut shell, &mut world, 80, now);
        remote.files(&mut world);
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
