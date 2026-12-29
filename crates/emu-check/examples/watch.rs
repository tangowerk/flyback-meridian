//! Plays a game without a window and lays its pictures side by side: `watch ROM 'DISK[|DISK...]' SECONDS OUT.ppm [PLAN] [NAME=VALUE...]`.
//!
//! `NAME=VALUE`: a setting of the system. `disk2` in the plan puts the second disk into the first drive, `disk2in1` into the second one, `disk0`
//! only takes it out; `?cpu` prints what is in the machine's folder, `shot/FILE.ppm` writes a
//! picture, `save/FILE` and `load/FILE` a state. `restart` switches off and on again with what was written to the disks; `fast`: an Amiga's disks don't take their time.
//!
//! PLAN: `12:fire,14.5:click,20:disk2,25:key28,30:right`: from this second on for a fifth of one, `right*3` for three seconds, `mouse/-3/1` so far with every picture. Without a
//! plan fire and the mouse button are pressed in turn, every two seconds.

use std::{env, fs, path::Path, task::Poll, time::Instant};

use luneo_beam_emu::{Emulator, Game, Input, Pad, Roms, System};

const ACROSS: usize = 6;
const SMALL: usize = 2;

fn hold(input: &mut Input, what: &str) {
    match what {
        "fire" => input.pads[0] = input.pads[0] | Pad::FIRE,
        "up" => input.pads[0] = input.pads[0] | Pad::UP,
        "down" => input.pads[0] = input.pads[0] | Pad::DOWN,
        "left" => input.pads[0] = input.pads[0] | Pad::LEFT,
        "right" => input.pads[0] = input.pads[0] | Pad::RIGHT,
        "click" => input.mouse.left = true,
        _ if what.starts_with("mouse/") => {
            let (x, y) = what[6..].split_once('/').expect("mouse/X/Y");
            (input.mouse.x, input.mouse.y) = (x.parse().unwrap(), y.parse().unwrap());
        }
        _ => input.keys.set(u8::from_str_radix(what.trim_start_matches("key"), 16).expect("a key's usage"), true),
    }
}

fn write_ppm(file: &str, width: usize, picture: &[u32]) {
    let mut ppm = format!("P6 {width} {} 255\n", picture.len() / width).into_bytes();
    ppm.extend(picture.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    fs::write(file, ppm).unwrap();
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
    for rom in rom.split(',') {
        assert!(roms.add(Path::new(rom).file_name().unwrap().to_str().unwrap(), &fs::read(rom).unwrap()), "{rom} isn't known");
    }
    let data: Vec<Vec<u8>> = names.iter().map(|n| fs::read(n).unwrap()).collect();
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
                        all.chunks_mut(video.width).enumerate().for_each(|(y, line)| e.line(y, line));
                        write_ppm(&what[5..], video.width, &all);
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
        longest = longest.max(start.elapsed().as_secs_f64());
        loudest = loudest.max(sound.iter().flatten().map(|s| s.unsigned_abs()).max().unwrap_or(0));
        if (i + 1) % (pictures / shots) == 0 && (i + 1) / (pictures / shots) <= shots {
            let n = ((i + 1) / (pictures / shots) - 1) as usize;
            let mut line = vec![0; e.video().width];
            for y in 0..height {
                e.line(y, &mut line);
                let to = (n / ACROSS * height + y) * width * ACROSS + n % ACROSS * width;
                line.as_chunks::<SMALL>().0.iter().zip(&mut sheet[to..to + width]).for_each(|(p, out)| *out = (p[0] >> 1 & 0x7F_7F7F) + (p[1] >> 1 & 0x7F_7F7F));
            }
        }
    }
    println!("{:.2} ms a picture, longest {:.2}, loudest {loudest}: {}", begun.elapsed().as_secs_f64() * 1e3 / pictures as f64, longest * 1e3, names[0]);
    write_ppm(out, width * ACROSS, &sheet);
}
