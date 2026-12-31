//! Runs a Quadra with a ROM from QUADRA_ROM or its usual place: try [MILLISECONDS] [PICTURE.ppm]
use luneo_beam_quadra::*;
use std::os::unix::fs::FileExt;
fn main() {
    let rom = std::fs::read(std::env::var("QUADRA_ROM").unwrap_or_else(|_| std::env::var("HOME").unwrap() + "/.local/share/luneo-beam/mac/roms/quadra800-F1ACAD13.rom")).unwrap();
    let args: Vec<String> = std::env::args().collect();
    let ms: u64 = args.get(1).map_or(1000, |s| s.parse().unwrap());
    let mut q = Quadra::new(&rom, 32 << 20, 40).unwrap();
    println!("begins at {:08x} after {}", q.cpu.pc(), q.cpu.count);
    // CD=FILE, DISK=FILE: drives 3 and 0. A disk is only changed in memory.
    let mut files: [Option<std::fs::File>; 7] = Default::default();
    let mut changed = std::collections::HashMap::<(u8, u64), Vec<u8>>::new();
    for (name, number) in [("DISK", 0), ("CD", 3)] {
        if let Ok(f) = std::env::var(name) {
            let file = std::fs::File::open(f).unwrap();
            q.attach(number, number == 3, file.metadata().unwrap().len() / 512);
            files[number] = Some(file);
        }
    }
    let mut serve = |q: &mut Quadra| {
        while let Some((drive, asked)) = q.asked() {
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
    // MEM=FILE: all memory as it is now.
    if let Ok(f) = std::env::var("MEM") {
        std::fs::write(f, &q.cpu.mem).unwrap();
    }
    if let Some(f) = args.get(2) {
        let (w, h, p) = q.picture();
        let mut d = format!("P6 {w} {h} 255\n").into_bytes();
        for c in p { d.extend([(c >> 16) as u8, (c >> 8) as u8, c as u8]); }
        std::fs::write(f, d).unwrap();
    }
}
