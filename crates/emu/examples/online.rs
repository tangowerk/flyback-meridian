//! What the TV set shows of an app that uses the network: `cargo run --release -p luneo-beam-emu --example online APP OUT.ppm [KEYS]`
//!
//! KEYS are pressed one after the other: `L R U D` arrows, `O` OK, `B` back, `E` escape, `T` tab, small letters and digits themselves; `.` waits a second. All calls go to
//! `SERVER` (127.0.0.1:8099, scripts/fake_web.py), whatever they name. `NOTES` is a file with its notes. With `SOUND` what is heard is written there, 16 bits, stereo, 48 kHz.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime};

use luneo_beam_emu::{Calling, Emulator, Input, PIECE, Progress, Roms, System, Told, Wish};

struct Tv {
    app: Emulator,
    calls: Vec<Option<TcpStream>>,
    notes: Option<String>,
    sound: Vec<[i16; 2]>,
    took: Vec<Duration>,
    told: Option<Told>,
    start: Instant,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, out, keys @ ..] = &args[..] else { panic!("APP OUT.ppm [KEYS]") };
    let system = System::alone(name).expect("an app that starts without a file");
    let app = Emulator::load(system, "", &[], &Roms::default(), 48_000, None).expect(name);
    let mut tv = Tv { app, calls: Vec::new(), notes: std::env::var("NOTES").ok(), sound: Vec::new(), took: Vec::new(), told: None, start: Instant::now() };
    tv.wait(40);
    for key in keys.iter().flat_map(|k| k.chars()) {
        let usage = match key {
            'L' => 0x50,
            'R' => 0x4F,
            'U' => 0x52,
            'D' => 0x51,
            'O' => 0x28,
            'B' => 0x2A,
            'E' => 0x29,
            'T' => 0x2B,
            ' ' => 0x2C,
            '+' => 0x57,
            '-' => 0x56,
            'y' => 0x1D,
            'z' => 0x1C,
            'a'..='x' => key as u8 - b'a' + 4,
            '1'..='9' => key as u8 - b'1' + 0x1E,
            '0' => 0x27,
            _ => 0,
        };
        let mut input = Input::default();
        input.keys.set(usage, usage > 0);
        (0..2).for_each(|_| tv.run(&input));
        tv.wait(if key == '.' { 50 } else { 3 });
    }
    let video = tv.app.video();
    let mut ppm = format!("P6 {} {} 255\n", video.width, video.height).into_bytes();
    let mut line = vec![0; video.width];
    for y in 0..video.height {
        tv.app.line(y, &mut line);
        ppm.extend(line.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
    }
    std::fs::write(out, ppm).expect(out);
    if let Ok(path) = std::env::var("SOUND") {
        std::fs::write(&path, tv.sound.iter().flatten().flat_map(|s| s.to_le_bytes()).collect::<Vec<_>>()).expect(&path);
    }
    let most = tv.took.iter().max().unwrap();
    println!("{} pictures, {:?} each, {most:?} the longest; over: {}", tv.took.len(), tv.took.iter().sum::<Duration>() / tv.took.len() as u32, *tv.app.progress() == Progress::Over);
}

impl Tv {
    fn wait(&mut self, pictures: usize) {
        (0..pictures).for_each(|_| self.run(&Input::default()));
    }

    /// As the kernel does it, and as fast as there.
    fn run(&mut self, input: &Input) {
        let begin = Instant::now();
        if let Some(told) = self.told.take() {
            self.app.told(&told);
        }
        self.app.run_frame(input, &mut self.sound);
        self.took.push(begin.elapsed());
        self.told = self.app.wants().map(|wish| self.answer(wish));
        let due = self.start + Duration::from_micros(19_968) * self.took.len() as u32;
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }

    fn answer(&mut self, wish: Wish) -> Told {
        match wish {
            Wish::Time => Told::Time { now: SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs(), zone: 3600 },
            Wish::Notes => Told::Notes(self.notes.as_ref().and_then(|n| std::fs::read_to_string(n).ok()).unwrap_or_default()),
            Wish::Note(text) => {
                self.notes.as_ref().map(|n| std::fs::write(n, text));
                Told::Written
            }
            Wish::Call { host, port } | Wish::Secure { host, port } => {
                println!("call {host}:{port}");
                let server = std::env::var("SERVER").unwrap_or("127.0.0.1:8099".into());
                let call = TcpStream::connect(server).ok().inspect(|c| c.set_nonblocking(true).unwrap());
                self.calls.push(call);
                Told::Call(self.calls.len() as u32 - 1)
            }
            Wish::Say { call, data } => Told::Said(self.calls[call as usize].as_mut().and_then(|c| c.write(&data).ok()).unwrap_or(0)),
            Wish::Take { call, len } => {
                let Some(line) = &mut self.calls[call as usize] else { return Told::Taken(vec![], Calling::Failed("nobody is there".into())) };
                let mut data = vec![0; len.min(PIECE)];
                match line.read(&mut data) {
                    _ if len == 0 => Told::Taken(vec![], Calling::Open),
                    Ok(0) => Told::Taken(vec![], Calling::Ended),
                    Ok(n) => Told::Taken(data[..n].to_vec(), Calling::Open),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => Told::Taken(vec![], Calling::Open),
                    Err(e) => Told::Taken(vec![], Calling::Failed(e.to_string())),
                }
            }
            Wish::HangUp(call) => {
                self.calls[call as usize] = None;
                Told::HungUp
            }
            _ => Told::Failed("it has no files".into()),
        }
    }
}
