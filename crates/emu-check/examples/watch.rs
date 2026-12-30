//! Plays a game without a window and lays its pictures side by side: `watch ROM 'DISK[|DISK...]' SECONDS OUT.ppm [PLAN] [NAME=VALUE...]`.
//!
//! The image of a hard disk goes first and is written to; the disks behind it are beside it. `NAME=VALUE`: a setting of the system. `disk2` in the plan puts the second disk into the first drive, `disk2in1` into the second one, `disk0`
//! only takes it out; `?cpu` prints what is in the machine's folder, `shot/FILE.ppm` writes a
//! picture, `type/dir+df0;!` types `dir df0:` and Return, `save/FILE` and `load/FILE` a state. `restart` switches off and on again with what was written to the disks; `fast`: an Amiga's disks don't take their time.
//!
//! PLAN: `12:fire,14.5:click,20:disk2,25:key28,30:right`: from this second on for a fifth of one, `right*3` for three seconds, `2fire` on the second joystick, `rclick`,
//! `mouse/-3/1` so far with every picture. Without a
//! plan fire and the mouse button are pressed in turn, every two seconds.

use std::{env, fs, io::{Read, Seek, SeekFrom, Write}, path::Path, task::Poll, time::Instant};

use luneo_beam_emu::{Emulator, Game, Input, Pad, JOURNAL, Roms, System, Told, Wish};
use luneo_beam_systems::has_ending;

const ACROSS: usize = 6;
const SMALL: usize = 2;

fn hold(input: &mut Input, what: &str) {
    // `2fire`: on the second joystick.
    let (pad, name) = what.strip_prefix('2').map_or((0, what), |name| (1, name));
    let button = match name {
        "fire" => Pad::FIRE,
        "up" => Pad::UP,
        "down" => Pad::DOWN,
        "left" => Pad::LEFT,
        "right" => Pad::RIGHT,
        "b" => Pad::EAST,
        "start" => Pad::START,
        "select" => Pad::SELECT,
        "click" => return input.mouse.left = true,
        "rclick" => return input.mouse.right = true,
        _ if what.starts_with("mouse/") => {
            let (x, y) = what[6..].split_once('/').expect("mouse/X/Y");
            return (input.mouse.x, input.mouse.y) = (x.parse().unwrap(), y.parse().unwrap());
        }
        _ => return input.keys.set(u8::from_str_radix(what.trim_start_matches("key"), 16).expect("a key's usage"), true),
    };
    input.pads[pad] = input.pads[pad] | button;
}

fn write_ppm(file: &str, width: usize, picture: &[u32]) {
    let mut ppm = format!("P6 {width} {} 255\n", picture.len() / width).into_bytes();
    ppm.extend(picture.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    fs::write(file, ppm).unwrap();
}

/// The key for a letter on an American keyboard, and whether with shift. `+` is a space, `;` a colon, `!` Return, `'` a quotation mark.
fn key(letter: char) -> (u8, bool) {
    let at = |list: &str, from: u8| list.find(letter).map(|i| from + i as u8);
    match letter {
        '+' => (0x2C, false),
        ';' => (0x33, true),
        '!' => (0x28, false),
        '\'' => (0x34, true),
        '-' => (0x2D, false),
        '.' => (0x37, false),
        '/' => (0x38, false),
        _ => (at("abcdefghijklmnopqrstuvwxyz1234567890", 4).unwrap_or_else(|| panic!("can't type {letter}")), false),
    }
}

/// What the kernel does with the card.
fn answer(game: &Path, wish: &Wish) -> Told {
    let folder = game.parent().unwrap();
    let place = |file: &str| if file == JOURNAL { game.with_extension("journal") } else { folder.join(file) };
    let done = || -> std::io::Result<Told> {
        Ok(match wish {
            Wish::Names => Told::Names(fs::read_dir(if folder == Path::new("") { Path::new(".") } else { folder })?.flatten().filter_map(|f| Some((f.file_name().into_string().ok()?, f.metadata().ok()?.len()))).collect()),
            // Beside the image.
            Wish::Journal => {
                let journal = fs::File::options().read(true).write(true).create(true).truncate(false).open(game.with_extension("journal"))?;
                if journal.metadata()?.len() == 0 {
                    journal.set_len(8 << 20)?;
                }
                Told::Journal { size: journal.metadata()?.len(), whose: 1, seed: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |t| t.as_nanos() as u64), note: String::new() }
            }
            Wish::Read { file, from, len } => {
                let mut data = Vec::new();
                let mut file = fs::File::open(place(file))?;
                file.seek(SeekFrom::Start(*from))?;
                file.take(*len as u64).read_to_end(&mut data)?;
                Told::Read(data)
            }
            Wish::Write { file, from, data } => {
                let mut file = fs::File::options().write(true).open(place(file))?;
                file.seek(SeekFrom::Start(*from))?;
                file.write_all(data)?;
                Told::Written
            }
            _ => Told::Failed("only files".to_string()),
        })
    };
    done().unwrap_or_else(|e| Told::Failed(e.to_string()))
}

/// Prints a file or all of a folder of the machine; `memory@FC0000` some bytes from there on.
fn look(e: &mut Emulator, path: &str) {
    let (path, from) = path.split_once('@').map_or((path, 0), |(p, at)| (p, u64::from_str_radix(at, 16).unwrap()));
    let names = match e.inside().list(path) {
        Poll::Ready(Ok(list)) => list.into_iter().map(|entry| format!("{path}/{}", entry.name)).collect(),
        _ => vec![path.to_string()],
    };
    for name in names {
        let mut data = [0; 128];
        let Poll::Ready(Ok(n)) = e.inside().read(&name, from, &mut data) else { panic!("no {name}") };
        match std::str::from_utf8(&data[..n]) {
            Ok(text) if n < data.len() => print!("{name}={} ", text.trim()),
            _ => data.chunks(16).enumerate().for_each(|(i, c)| println!("{:06x} {}", from as usize + 16 * i, c.iter().map(|b| format!("{b:02x}")).collect::<String>())),
        }
    }
    println!();
}

fn main() {
    let (args, set): (Vec<String>, Vec<String>) = env::args().skip(1).partition(|a| !a.contains('=') || a.contains(['/', ':']));
    let [rom, disks, seconds, out, plan @ ..] = &args[..] else { return eprintln!("watch ROM 'DISK[|DISK...]' SECONDS OUT.ppm [PLAN]") };
    let names: Vec<&str> = disks.split('|').collect();
    let system = System::of_file(names[0]).expect("a file of a system");
    let mut options: Vec<usize> = system.standard().collect();
    for set in &set {
        let (name, value) = set.split_once('=').unwrap();
        let i = system.options().iter().position(|o| o.name == name).unwrap_or_else(|| panic!("no setting {name}"));
        options[i] = system.options()[i].values.iter().position(|v| *v == value).unwrap_or_else(|| panic!("{name} can't be {value}"));
    }
    let mut roms = Roms::default();
    for rom in rom.split(',').filter(|r| !r.is_empty()) {
        assert!(roms.add(Path::new(rom).file_name().unwrap().to_str().unwrap(), &fs::read(rom).unwrap()), "{rom} isn't known");
    }
    let whole = system.endings().iter().any(|e| e.whole && has_ending(names[0], e.name));
    let data: Vec<Vec<u8>> = names[!whole as usize..].iter().map(|n| fs::read(n).unwrap()).collect();
    let data: Vec<&[u8]> = data.iter().map(|d| &d[..]).collect();
    let start = |changes: Option<&[u8]>| Emulator::load_game(system, &Game { name: names[0], disks: &data, first: 0, options: &options }, &roms, 48_000, changes).unwrap();
    let mut e = start(None);
    let plan: Vec<(u32, u32, String)> = match plan.first() {
        Some(plan) => plan.split(',').map(|step| {
            let (at, what) = step.split_once(':').expect("SECOND:WHAT");
            let (what, long) = what.split_once('*').map_or((what, 0.2), |(w, l)| (w, l.parse().unwrap()));
            let at = at.parse::<f32>().unwrap() * 50.0;
            (at as u32, (at + long * 50.0) as u32, what.to_string())
        }).collect(),
        None => Vec::new(),
    };
    let pictures = seconds.parse::<u32>().unwrap() * 50;
    let shots = ACROSS as u32 * 4;
    let (width, height) = (e.video().width / SMALL, e.video().height);
    let mut sheet = vec![0u32; width * ACROSS * height * 4];
    let (mut sound, mut longest, mut loudest) = (Vec::new(), 0.0f64, 0);
    // The sum of the squares and how many: how loud it is on the whole.
    let mut power = (0.0f64, 0usize);
    let mut wishes = 0;
    let begun = Instant::now();
    for i in 0..pictures {
        let mut input = Input::default();
        for (from, to, what) in &plan {
            match what.strip_prefix("disk") {
                Some(n) if i == *from => {
                    let (drive, n) = n.split_once("in").map_or((0, n), |(n, drive)| (drive.parse().unwrap(), n));
                    assert!(e.insert(drive, n.parse::<usize>().unwrap().checked_sub(1)), "no disk {n}");
                }
                None if what == "restart" => {
                    if i == *from {
                        let changes = e.save_changes();
                        println!("{} bytes were written", changes.as_ref().map_or(0, Vec::len));
                        e = start(changes.as_deref());
                    }
                }
                None if what == "fast" => {
                    if i == *from {
                        assert_eq!(e.inside().write("drive/fast", 0, b"1"), Poll::Ready(Ok(())));
                    }
                }
                None if what.starts_with("save/") || what.starts_with("load/") => {
                    if i == *from {
                        let (way, file) = what.split_at(4);
                        if way == "save" {
                            let begin = Instant::now();
                            let state = e.save_state();
                            let took = begin.elapsed();
                            let changes = Emulator::changes_in(system, &state).map_or(0, <[u8]>::len);
                            println!("a state of {} KB, {} KB of them for the disks, in {took:?}", state.len() >> 10, changes >> 10);
                            fs::write(&file[1..], state).unwrap();
                        } else { e.load_state(&fs::read(&file[1..]).unwrap()).unwrap() }
                    }
                }
                None if what.starts_with("shot/") => {
                    if i == *from {
                        let video = e.video();
                        let mut all = vec![0; video.width * video.height];
                        e.whole(&mut all, &luneo_beam_emu::Alone);
                        write_ppm(&what[5..], video.width, &all);
                    }
                }
                None if what.starts_with("type/") => {
                    // Six pictures for each letter, the key down in three of them.
                    let n = i.saturating_sub(*from) as usize;
                    if let Some(letter) = what[5..].chars().nth(n / 6).filter(|_| i >= *from) {
                        let (key, shift) = key(letter);
                        input.keys.set(key, (2..5).contains(&(n % 6)));
                        input.keys.set(0xE1, shift);
                    }
                }
                None if what.starts_with('?') => {
                    if i == *from {
                        look(&mut e, &what[1..]);
                    }
                }
                None if (*from..*to).contains(&i) => hold(&mut input, what),
                _ => {}
            }
        }
        if plan.is_empty() && i % 100 < 10 {
            hold(&mut input, if i % 200 < 100 { "fire" } else { "click" });
        }
        let start = Instant::now();
        sound.clear();
        e.run_frame(&input, &mut sound);
        if let Some(wish) = e.wants() {
            let answer = answer(Path::new(names[0]), &wish);
            e.told(&answer);
            wishes += 1;
        }
        longest = longest.max(start.elapsed().as_secs_f64());
        power = sound.iter().flatten().fold(power, |(sum, n), s| (sum + (*s as f64).powi(2), n + 1));
        loudest = loudest.max(sound.iter().flatten().map(|s| s.unsigned_abs()).max().unwrap_or(0));
        if (i + 1) % (pictures / shots) == 0 && (i + 1) / (pictures / shots) <= shots {
            let n = ((i + 1) / (pictures / shots) - 1) as usize;
            let mut all = vec![0; e.video().width * e.video().height];
            e.whole(&mut all, &luneo_beam_emu::Alone);
            for (y, line) in all.chunks_exact(e.video().width).enumerate().take(height) {
                let to = (n / ACROSS * height + y) * width * ACROSS + n % ACROSS * width;
                line.as_chunks::<SMALL>().0.iter().zip(&mut sheet[to..to + width]).for_each(|(p, out)| *out = (p[0] >> 1 & 0x7F_7F7F) + (p[1] >> 1 & 0x7F_7F7F));
            }
        }
    }
    if wishes > 0 {
        println!("{wishes} wishes, {:?}", e.progress());
    }
    println!("{:.2} ms a picture, longest {:.2}, loudest {loudest}, on average {:.0}: {}", begun.elapsed().as_secs_f64() * 1e3 / pictures as f64, longest * 1e3, (power.0 / power.1.max(1) as f64).sqrt(), names[0]);
    write_ppm(out, width * ACROSS, &sheet);
}
