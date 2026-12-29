//! A share from this PC, for tests with a real server: `cargo run -p luneo-beam-smb --example nas -- 127.0.0.1:4445 //SERVER/SHARE [USER PASSWORD]`.
//! Takes lines from its input: `ls /`, `get /a.bin FILE`, `put FILE /a.bin`, `rm /a`, `mv /a /b`, `over /a /b`, `mkdir /a`, `df`, `patch FILE /a AT`,
//! `append FILE /a`, `settle /`, `find /a`, `hold N` (seconds in which nobody asks anything), `leave`. An answer is a line that begins with `ok` or `no`.
use luneo_beam_home::Answer;
use luneo_beam_smb::{Goal, Link, Share, Wire, Who, hash};
use std::io::{BufRead, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::task::Poll;
use std::time::{Duration, Instant, UNIX_EPOCH};

struct Net {
    to: String,
    stream: Option<TcpStream>,
    ended: Option<&'static str>,
    buffer: Vec<u8>,
}

impl Wire for Net {
    fn call(&mut self) {
        self.buffer.clear();
        self.stream = TcpStream::connect(&self.to).ok();
        self.ended = self.stream.is_none().then_some("refused");
        if let Some(s) = &self.stream {
            s.set_nonblocking(true).unwrap();
            s.set_nodelay(true).unwrap();
        }
    }

    fn state(&self) -> Link {
        self.ended.map_or(if self.stream.is_some() { Link::Open } else { Link::Calling }, Link::Closed)
    }

    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize) {
        let Some(s) = &mut self.stream else { return };
        let mut data = vec![0; 128 << 10];
        if self.buffer.len() < 128 << 10 {
            match s.read(&mut data) {
                Ok(0) => self.ended = Some("the server hung up"),
                Ok(n) => self.buffer.extend(&data[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => self.ended = Some("the connection is broken"),
            }
        }
        if !self.buffer.is_empty() {
            let n = take(&self.buffer);
            self.buffer.drain(..n);
        }
    }

    fn send(&mut self, bytes: &[u8]) -> usize {
        self.stream.as_mut().map_or(0, |s| s.write(bytes).unwrap_or(0))
    }

    fn hang_up(&mut self) {
        (self.stream, self.ended) = (None, Some("hung up"));
    }
}

struct Pc {
    share: Share,
    net: Net,
    begin: Instant,
}

impl Pc {
    fn turn(&mut self) {
        let begin = self.begin;
        let clock = || begin.elapsed().as_micros() as u64;
        self.share.poll(&mut self.net, &clock, clock() + 1000, UNIX_EPOCH.elapsed().unwrap().as_secs());
        self.share.take_log().iter().for_each(|l| eprintln!("{l}"));
    }

    fn wait<T>(&mut self, mut ask: impl FnMut(&mut Share) -> Answer<T>) -> Result<T, String> {
        loop {
            self.turn();
            if let Poll::Ready(done) = ask(&mut self.share) {
                return done.map_err(|f| f.to_string());
            }
            if self.net.buffer.is_empty() {
                std::thread::sleep(Duration::from_micros(20));
            }
        }
    }

    fn run(&mut self, words: &[&str]) -> Result<String, String> {
        const LARGE: usize = 512 << 10;
        let done = |()| String::new();
        match *words {
            ["ready"] => self.wait(|s| s.ready(1)).map(done),
            ["ls", path] => {
                let all = self.wait(|s| s.list(1, path))?;
                Ok(all.iter().map(|f| format!("{}:{:?}:{}:{}", f.entry.name, f.entry.kind, f.entry.size, f.entry.time)).collect::<Vec<_>>().join("|"))
            }
            ["find", path] => self.wait(|s| s.find(1, path)).map(|f| format!("{}:{:?}:{}", f.entry.name, f.entry.kind, f.entry.size)),
            ["stamp", path] => self.wait(|s| s.find(1, path)).map(|f| f.stamp.to_string()),
            ["get", path, to] => {
                let (mut all, mut buffer) = (Vec::new(), vec![0; LARGE]);
                loop {
                    match self.wait(|s| s.read(1, path, all.len() as u64, &mut buffer))? {
                        0 => break,
                        n => all.extend(&buffer[..n]),
                    }
                }
                std::fs::write(to, &all).unwrap();
                Ok(all.len().to_string())
            }
            // Pieces of any size at any place, compared with the same file here.
            ["pieces", path, file] => {
                let (want, mut n) = (std::fs::read(file).unwrap(), 7usize);
                for _ in 0..300 {
                    n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    let (mut from, len) = ((n >> 20) % (want.len() + 1), 1 + (n >> 40) % 300_000);
                    for _ in 0..1 + n % 3 {
                        let mut buffer = vec![0; len];
                        let got = self.wait(|s| s.read(1 + (n >> 9 & 1) as u32, path, from as u64, &mut buffer))?;
                        let end = (from + len).min(want.len()).max(from);
                        if buffer[..got] != want[from.min(want.len())..end] {
                            return Err(format!("{got} wrong bytes at {from}"));
                        }
                        from += got;
                    }
                }
                Ok(String::new())
            }
            ["put" | "append", file, path] => {
                let data = std::fs::read(file).unwrap();
                let mut at = if words[0] == "append" { self.wait(|s| s.find(1, path))?.entry.size } else { 0 };
                if data.is_empty() {
                    self.wait(|s| s.write(1, path, at, &[]))?;
                }
                for piece in data.chunks(LARGE) {
                    self.wait(|s| s.write(1, path, at, piece))?;
                    at += piece.len() as u64;
                }
                Ok(at.to_string())
            }
            ["patch", file, path, at] => self.wait(|s| s.patch(1, path, at.parse().unwrap(), &std::fs::read(file).unwrap())).map(done),
            ["settle", path] => self.wait(|s| s.settle(1, path)).map(done),
            ["rm", path] => self.wait(|s| s.remove(1, path)).map(done),
            ["mkdir", path] => self.wait(|s| s.make_folder(1, path)).map(done),
            ["mv", from, to] => self.wait(|s| s.rename(1, from, to, false)).map(done),
            ["over", from, to] => self.wait(|s| s.rename(1, from, to, true)).map(done),
            ["df"] => self.wait(|s| s.room(1)).map(|r| format!("{} {}", r.free, r.all)),
            ["hold", n] => {
                let end = Instant::now() + Duration::from_secs_f32(n.parse().unwrap());
                while Instant::now() < end {
                    self.turn();
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(String::new())
            }
            ["state"] => Ok(format!("{:?}", self.share.state())),
            ["leave"] => self.wait(|s| s.leave()).map(done),
            _ => Err("what?".into()),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (server, share) = args[1].trim_start_matches('/').split_once('/').expect("//SERVER/SHARE");
    let who = args.get(2).map(|user| Who { user: user.clone(), secret: hash(args.get(3).map_or("", |p| p)) });
    let goal = Goal { server: server.into(), share: share.into(), who };
    let net = Net { to: args[0].clone(), stream: None, ended: Some("not called yet"), buffer: Vec::new() };
    let mut pc = Pc { share: Share::new(goal), net, begin: Instant::now() };
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let begin = Instant::now();
        let done = pc.run(&line.split('\t').collect::<Vec<_>>());
        let ms = begin.elapsed().as_millis();
        println!("{}", match done {
            Ok(words) => format!("ok\t{ms}\t{words}"),
            Err(why) => format!("no\t{ms}\t{why}"),
        });
    }
}
