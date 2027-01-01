//! A made-up Greaseweazle with a drive and a disk, behind a port of this computer, for tests without the real one:
//! `greaseweazle 3.5hd|5.25hd|5.25dd [IMAGE]` prints its port, and serves until its input ends. Opening the line anew is for it what a changed speed is for the real one.
//! The disk stays from one line to the next. `IMAGE`: .adf, .d64, .img, by its size.

use flyback_floppy::{Code, FORMATS, Kind, sim::{HZ, Sim}};
use std::{io::{ErrorKind, Read, Write}, net::TcpListener, thread::sleep, time::Duration};

fn main() {
    let mut args = std::env::args().skip(1);
    let kind = args.next().and_then(|w| Kind::of(&w)).expect("3.5hd, 5.25hd or 5.25dd");
    let mut sim = Sim::new(kind);
    if let Some(path) = args.next() {
        let data = std::fs::read(&path).unwrap();
        let code = if path.ends_with("adf") { Code::Amiga } else if path.ends_with("d64") { Code::Commodore } else { Code::Ibm };
        let f = FORMATS.iter().find(|f| f.code == code && f.bytes() == data.len()).expect("no disk of this size");
        for (cylinder, head) in (0..f.cylinders).flat_map(|c| (0..f.heads).map(move |h| (c, h))) {
            let bits = f.lay(cylinder, head, &data[f.place(cylinder, head)], *b"FB");
            sim.put((cylinder * if f.wide { 2 } else { 1 }, head), &f.turn(&bits, cylinder, HZ / 5, HZ));
        }
    }
    std::thread::spawn(|| {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        std::process::exit(0);
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    println!("{}", listener.local_addr().unwrap().port());
    for line in listener.incoming() {
        let Ok(mut line) = line else { continue };
        sim.clear();
        line.set_nonblocking(true).unwrap();
        let (mut data, mut out) = (vec![0; 65536], Vec::new());
        loop {
            let mut idle = true;
            match line.read(&mut data) {
                Ok(0) => break,
                Ok(n) => {
                    sim.take(&data[..n]);
                    idle = false;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                Err(_) => break,
            }
            if out.is_empty() {
                out = sim.give(16384);
            }
            match line.write(&out) {
                Ok(n) => {
                    idle &= n == 0;
                    out.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                Err(_) => break,
            }
            if idle {
                sleep(Duration::from_micros(300));
            }
        }
    }
}
