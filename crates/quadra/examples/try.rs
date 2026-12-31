//! Runs a Quadra with a ROM from QUADRA_ROM or its usual place: try [MILLISECONDS] [PICTURE.ppm]
use luneo_beam_quadra::*;
use std::os::unix::fs::FileExt;
fn shot(q: &Quadra, file: &str) {
    let (w, h, p) = q.picture();
    let mut d = format!("P6 {w} {h} 255\n").into_bytes();
    for c in p {
        d.extend([(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    std::fs::write(file, d).unwrap();
}

fn main() {
    let rom = std::fs::read(std::env::var("QUADRA_ROM").unwrap_or_else(|_| std::env::var("HOME").unwrap() + "/.local/share/luneo-beam/mac/roms/quadra800-F1ACAD13.rom")).unwrap();
    let args: Vec<String> = std::env::args().collect();
    let ms: u64 = args.get(1).map_or(1000, |s| s.parse().unwrap());
    // SPEED=N: instructions in a tick.
    let mut q = Quadra::new(&rom, 32 << 20, std::env::var("SPEED").map_or(40, |s| s.parse().unwrap())).unwrap();
    // INTERPRET=1: without. On other computers: qemu-aarch64, as scripts/arm-test.sh does.
    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    if std::env::var("INTERPRET").is_err() {
        q.translate_into(Zone::of_linux(1 << 20));
    }
    println!("begins at {:08x} after {}", q.cpu.pc(), q.cpu.count);
    // CD=FILE, CD2=FILE, DISK=FILE: drives 3, 4 and 0. The second CD isn't in its drive before "insert". A disk is only changed in memory, or with
    // KEEP=FILE written there in the end, all of it. ASKED=1 shows what is asked of the drives.
    let mut files: [Option<std::fs::File>; 7] = Default::default();
    let mut changed = std::collections::HashMap::<(u8, u64), Vec<u8>>::new();
    for (name, number) in [("DISK", 0), ("CD", 3), ("CD2", 4)] {
        if let Ok(f) = std::env::var(name) {
            let file = std::fs::File::open(f).unwrap();
            q.attach(number, number > 2, if number == 4 { 0 } else { file.metadata().unwrap().len() / 512 });
            files[number] = Some(file);
        }
    }
    let is_shown = std::env::var("ASKED").is_ok();
    let mut serve = |q: &mut Quadra| {
        while let Some((drive, asked)) = q.asked() {
            if is_shown {
                match asked {
                    Asked::Read { from, len } => println!("  drive {drive}: {} from {from}", len / 512),
                    Asked::Write { from, data } => println!("  drive {drive}: {} to {from}", data.len() / 512),
                }
            }
            let file = files[drive as usize].as_ref().unwrap();
            let data = match asked {
                Asked::Read { from, len } => {
                    let mut data = vec![0; *len];
                    file.read_exact_at(&mut data, from * 512).unwrap();
                    for (i, sector) in data.chunks_mut(512).enumerate() {
                        if let Some(new) = changed.get(&(drive, from + i as u64)) {
                            sector.copy_from_slice(new);
                        }
                    }
                    data
                }
                Asked::Write { from, data } => {
                    changed.extend(data.chunks(512).enumerate().map(|(i, s)| ((drive, from + i as u64), s.to_vec())));
                    vec![]
                }
            };
            q.answer(Some(data));
        }
    };
    let mut sound = std::env::var("SOUND").ok().map(|f| std::io::BufWriter::new(std::fs::File::create(f).unwrap()));
    // DO="AT:WHAT;...", in order, AT in ms: go X Y, push X Y, click, double, down, up, key NUMBER, press NUMBER, release NUMBER, insert, speed N, peek HEX COUNT, shot FILE.
    let todo = std::env::var("DO").unwrap_or_default();
    let mut todo: std::collections::VecDeque<(u64, &str)> = todo.split(';').filter_map(|s| s.trim().split_once(':')).map(|(at, what)| (at.parse().unwrap(), what)).collect();
    // STEP=COUNT: one by one from there on, for SPAN instructions. Shows every jump, or with BREAK=PC,PC... the last JUMPS before each.
    let number = |name: &str, or: u64| std::env::var(name).map_or(or, |s| s.parse().unwrap());
    let breaks: Vec<u32> = std::env::var("BREAK").map_or(vec![], |s| s.split(',').map(|p| u32::from_str_radix(p, 16).unwrap()).collect());
    let (step, span, jumps) = (number("STEP", u64::MAX), number("SPAN", 100_000), number("JUMPS", 0) as usize);
    let mut seen = 0;
    let show = |q: &Quadra| {
        let r = |f: &dyn Fn(usize) -> u32| (0..8).map(|i| format!("{:x}", f(i))).collect::<Vec<_>>().join(" ");
        format!("{:9} {:08x} sr {:04x} d {} a {}", q.cpu.count, q.cpu.pc(), q.cpu.sr(), r(&|i| q.cpu.d(i)), r(&|i| q.cpu.a(i)))
    };
    let mut ring = std::collections::VecDeque::new();
    for i in 0..ms {
        if q.cpu.count >= step {
            break;
        }
        while todo.front().is_some_and(|t| t.0 <= i) {
            let words: Vec<&str> = todo.pop_front().unwrap().1.split(' ').collect();
            let n = |i: usize| words[i].parse::<i32>().unwrap();
            let mut wait = |q: &mut Quadra, ms: u64| {
                for _ in 0..ms {
                    q.run(TICKS / 1000);
                    serve(q);
                }
            };
            match words[0] {
                "go" => {
                    // Where the system has the pointer: it goes further the faster it is moved.
                    for _ in 0..300 {
                        let at = |i: usize| i16::from_be_bytes([q.cpu.mem[i], q.cpu.mem[i + 1]]) as i32;
                        let (x, y) = (n(1) - at(0x82A), n(2) - at(0x828));
                        if x == 0 && y == 0 {
                            break;
                        }
                        q.cpu.bus.adb.mouse(x.signum() * (x.abs() + 3) / 4, y.signum() * (y.abs() + 3) / 4, words.len() > 3);
                        wait(&mut q, 30);
                    }
                }
                "click" | "double" => {
                    for down in [true, false, true, false].into_iter().take(if words[0] == "click" { 2 } else { 4 }) {
                        q.cpu.bus.adb.mouse(0, 0, down);
                        wait(&mut q, 60);
                    }
                }
                "push" => q.cpu.bus.adb.mouse(n(1), n(2), false),
                "down" | "up" => q.cpu.bus.adb.mouse(0, 0, words[0] == "down"),
                "press" | "release" => q.cpu.bus.adb.key(n(1) as u8, words[0] == "press"),
                "key" => {
                    q.cpu.bus.adb.key(n(1) as u8, true);
                    wait(&mut q, 50);
                    q.cpu.bus.adb.key(n(1) as u8, false);
                }
                "insert" => {
                    let sectors = std::fs::metadata(std::env::var("CD2").unwrap()).unwrap().len() / 512;
                    q.insert(4, sectors);
                }
                "peek" => println!("{} is {:02x?}", words[1], &q.cpu.mem[u32::from_str_radix(words[1], 16).unwrap() as usize..][..n(2) as usize]),
                "speed" => q.set_speed(n(1) as u32),
                "shot" => shot(&q, words[1]),
                _ => panic!("{words:?}"),
            }
        }
        // SOUND=FILE: all of it, 16 bits, two channels, 22257 Hz.
        if let Some(f) = &mut sound {
            use std::io::Write;
            for v in q.cpu.bus.sound.out.drain(..).flatten() {
                f.write_all(&v.to_le_bytes()).unwrap();
            }
        }
        for _ in 0..4 {
            q.run(TICKS / 4000);
            serve(&mut q);
        }
        if i % 100 == 0 && step == u64::MAX {
            println!("{i} ms: pc {:08x} sr {:04x} count {}", q.cpu.pc(), q.cpu.sr(), q.cpu.count);
        }
        for s in &q.cpu.bus.strange[seen..] {
            println!("  {} {:08x} {} {:x?}", q.cpu.count, s.0, 1 << s.1, s.2);
            seen += 1;
        }
    }
    let mut last = 0;
    while q.cpu.count >= step && q.cpu.count < step + span {
        let pc = q.cpu.pc();
        if !(last..=last + 14).contains(&pc) {
            ring.push_back(show(&q));
            if ring.len() > jumps {
                let line = ring.pop_front().unwrap();
                if breaks.is_empty() {
                    println!("{line}");
                }
            }
        }
        if breaks.contains(&pc) {
            ring.drain(..).for_each(|l| println!("{l}"));
            println!("AT {}", show(&q));
            // DUMP=ADDRESS,ADDRESS...: 64 bytes at each, sN for that place on the stack.
            for at in std::env::var("DUMP").iter().flat_map(|s| s.split(',')) {
                let at = match at.strip_prefix('s') {
                    Some(n) => q.cpu.a(7) + u32::from_str_radix(n, 16).unwrap(),
                    None => u32::from_str_radix(at, 16).unwrap(),
                };
                println!("   {at:08x}: {}", q.cpu.mem[at as usize..][..64].chunks(4).map(|c| format!("{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])).collect::<Vec<_>>().join(" "));
            }
        }
        last = pc;
        q.step();
        serve(&mut q);
    }
    println!("pc {:08x} halted {} strange {}", q.cpu.pc(), q.cpu.is_halted(), q.cpu.bus.strange.len());
    for i in 0..8 { print!("d{i} {:08x} a{i} {:08x}  ", q.cpu.d(i), q.cpu.a(i)); }
    println!();
    let kept = &q.cpu.bus.clock.kept;
    println!("kept {}", kept.iter().enumerate().filter(|b| *b.1 != 0).map(|(i, b)| format!("{i:x}:{b:x}")).collect::<Vec<_>>().join(" "));
    // MEM=FILE: all memory as it is now.
    if let Ok(f) = std::env::var("MEM") {
        std::fs::write(f, &q.cpu.mem).unwrap();
    }
    if let Some(f) = args.get(2) {
        shot(&q, f);
    }
    if let (Ok(f), Ok(disk)) = (std::env::var("KEEP"), std::env::var("DISK")) {
        std::fs::copy(disk, &f).unwrap();
        let file = std::fs::File::options().write(true).open(f).unwrap();
        for ((_, sector), data) in changed.iter().filter(|c| c.0.0 == 0) {
            file.write_all_at(data, sector * 512).unwrap();
        }
    }
}
