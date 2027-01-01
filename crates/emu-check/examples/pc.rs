//! A PC as Flyback has it, with the image of a hard disk (which stays as it is): what would be on the TV set.
//!
//! `pc IMAGE [do ...]`; one after the other: `@N` wait N pictures, `=text` type it (`~` is Enter), `+XX` press the key with this USB usage, `mX,Y` move the mouse so far and click,
//! `!file.ppm` write the picture, `wfile.wav` write the sound since the last one, `s` go on from a state in a new machine, `?` tell signal, times and size of a state.
//! `SPEED=0` to `3` in the environment: the first choice of its settings.

use std::io::Write;
use std::time::{Duration, Instant};

use flyback_emu::{Emulator, Game, Input, JOURNAL, Roms, System, Told, Wish};

struct Player {
    e: Emulator,
    image: Vec<u8>,
    journal: Vec<u8>,
    times: Vec<Duration>,
    sound: Vec<[i16; 2]>,
}

fn start() -> Emulator {
    let options: Vec<usize> = std::env::var("SPEED").iter().map(|s| s.parse().unwrap()).collect();
    Emulator::load_game(System::Pc, &Game { name: "a.img", disks: &[&[]], first: 0, options: &options }, &Roms::default(), 48_000, None).unwrap()
}

impl Player {
    fn picture(&mut self, input: &Input) {
        let begin = Instant::now();
        self.e.run_frame(input, &mut self.sound);
        self.times.push(begin.elapsed());
        let Some(wish) = self.e.wants() else { return };
        let answer = match wish {
            Wish::Names => Told::Names(vec![("a.img".into(), self.image.len() as u64)]),
            Wish::Journal => Told::Journal { size: self.journal.len() as u64, whose: 1, seed: 1, note: String::new() },
            Wish::Read { file, from, len } => Told::Read(self.file(&file)[from as usize..][..len].to_vec()),
            Wish::Write { file, from, data } => {
                self.file(&file)[from as usize..][..data.len()].copy_from_slice(&data);
                Told::Written
            }
            other => panic!("a PC doesn't ask for {other:?}"),
        };
        self.e.told(&answer);
    }

    fn file(&mut self, name: &str) -> &mut Vec<u8> {
        if name == JOURNAL { &mut self.journal } else { &mut self.image }
    }

    fn wait(&mut self, pictures: u32) {
        (0..pictures).for_each(|_| self.picture(&Input::default()));
    }

    fn press(&mut self, usage: u8) {
        let mut input = Input::default();
        input.keys.set(usage, true);
        (0..4).for_each(|_| self.picture(&input));
        self.wait(4);
    }

    fn click(&mut self, x: i16, y: i16) {
        let mut input = Input::default();
        (input.mouse.x, input.mouse.y) = (x, y);
        self.picture(&input);
        self.wait(4);
        (input.mouse.x, input.mouse.y, input.mouse.left) = (0, 0, true);
        (0..6).for_each(|_| self.picture(&input));
        self.wait(4);
    }

    fn write_sound(&mut self, name: &str) {
        let data: Vec<u8> = std::mem::take(&mut self.sound).into_iter().flatten().flat_map(i16::to_le_bytes).collect();
        let size = data.len() as u32;
        let mut file = std::fs::File::create(name).unwrap();
        file.write_all(b"RIFF").unwrap();
        file.write_all(&(size + 36).to_le_bytes()).unwrap();
        file.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x02\0").unwrap();
        [48_000u32, 192_000].iter().for_each(|n| file.write_all(&n.to_le_bytes()).unwrap());
        file.write_all(b"\x04\0\x10\0data").unwrap();
        file.write_all(&size.to_le_bytes()).unwrap();
        file.write_all(&data).unwrap();
    }

    fn write(&self, name: &str) {
        let video = self.e.video();
        let mut file = std::io::BufWriter::new(std::fs::File::create(name).unwrap());
        writeln!(file, "P6 {} {} 255", video.width, video.height).unwrap();
        let mut line = vec![0u32; video.width];
        for y in 0..video.height {
            self.e.line(y, &mut line);
            line.iter().for_each(|p| file.write_all(&p.to_be_bytes()[1..]).unwrap());
        }
    }
}

fn usage(c: char) -> u8 {
    match c {
        'a'..='z' => c as u8 - b'a' + 4,
        '1'..='9' => c as u8 - b'1' + 0x1E,
        '0' => 0x27,
        '~' => 0x28,
        ' ' => 0x2C,
        '\\' => 0x31,
        '.' => 0x37,
        _ => panic!("no key for {c}"),
    }
}

fn main() {
    let mut words = std::env::args().skip(1);
    let image = std::fs::read(words.next().expect("an image")).unwrap();
    let mut p = Player { e: start(), image, journal: vec![0; 16 << 20], times: Vec::new(), sound: Vec::new() };
    for word in words {
        let (what, rest) = word.split_at(1);
        match what {
            "@" => p.wait(rest.parse().unwrap()),
            "=" => rest.chars().for_each(|c| p.press(usage(c))),
            "+" => p.press(u8::from_str_radix(rest, 16).unwrap()),
            "!" => p.write(rest),
            "m" => {
                let (x, y) = rest.split_once(',').unwrap();
                p.click(x.parse().unwrap(), y.parse().unwrap());
            }
            "w" => p.write_sound(rest),
            "s" => {
                let state = p.e.save_state();
                p.e = start();
                p.e.load_state(&state).unwrap();
            }
            "?" => {
                let begin = Instant::now();
                let size = p.e.save_state().len();
                let took = begin.elapsed();
                let mut times = std::mem::take(&mut p.times);
                times.sort();
                let sum: Duration = times.iter().sum();
                println!("{:?} {:?}: {} pictures, {:?} each, worst {:?}; a state has {} KB, {took:?}", p.e.screen(), p.e.progress(), times.len(), sum / times.len().max(1) as u32, times.last(), size >> 10);
            }
            _ => panic!("{word}?"),
        }
    }
}
