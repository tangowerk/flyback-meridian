//! Runs test programs and says what they say: `verdict [pal|dendy] [frames=N] FILE...`. Those that tell it in their memory (a status at $6000 and a text
//! behind it) are waited for; of the others the screen is read, if its tiles are letters. `log=FILE`: compares with the log of nestest. `shot=FILE.ppm`: the last picture.

use std::{env, fs};

use luneo_beam_nes::{Config, Nes, Region, palette};

/// The text on the screen: most test programs have their letters at the places of ASCII.
fn screen(nes: &Nes) -> String {
    let mut out = String::new();
    for row in 0..30u16 {
        let line: String = (0..32u16).map(|x| nes.cart.ppu_read(0x2000 | row << 5 | x)).map(|b| if (0x20..0x7F).contains(&b) { b as char } else { ' ' }).collect();
        if !line.trim().is_empty() {
            out += line.trim();
            out += " | ";
        }
    }
    out
}

fn text(nes: &Nes) -> String {
    (0x6004..0x7000).map(|at| nes.peek(at)).take_while(|b| *b != 0).map(|b| b as char).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn verdict(file: &str, region: Region, frames: u32, shot: Option<&str>) -> String {
    let data = fs::read(file).unwrap();
    let mut nes = match Nes::new(&data, Config { region, ..Config::default() }) {
        Ok(nes) => nes,
        Err(why) => return format!("not loaded: {why}"),
    };
    let mut wait = 0;
    let mut result = None;
    for _ in 0..frames {
        nes.run_picture(&mut Vec::new());
        if [0x6001, 0x6002, 0x6003].map(|at| nes.peek(at)) == [0xDE, 0xB0, 0x61] {
            match nes.peek(0x6000) {
                0x80 => {}
                0x81 => {
                    // It wants the button pressed, after a moment.
                    wait += 1;
                    if wait == 12 {
                        nes.reset();
                        wait = 0;
                    }
                }
                n => {
                    result = Some(format!("{} {}", if n == 0 { "ok    " } else { "FAILED" }, text(&nes)));
                    break;
                }
            }
        }
    }
    if let Some(shot) = shot {
        let colours = palette::colours(region, palette::Look::Neutral);
        let mut ppm = b"P6 256 240 255\n".to_vec();
        ppm.extend(nes.ppu.frame.iter().flat_map(|p| colours[*p as usize & 511].to_be_bytes()[1..].to_vec()));
        fs::write(shot, ppm).unwrap();
    }
    result.unwrap_or_else(|| {
        let text = screen(&nes);
        let small = text.to_lowercase();
        let good = small.contains("pass") || small.contains("$01") || small.contains("all tests ok");
        format!("{} {text}", if small.contains("fail") || small.contains("error") { "FAILED" } else if good { "ok    " } else { "?     " })
    })
}

/// Every instruction from $C000 on, with the registers and the cycles before it.
fn compare(file: &str, log: &str) {
    let mut nes = Nes::new(&fs::read(file).unwrap(), Config::default()).unwrap();
    nes.cpu.pc = 0xC000;
    let first = nes.cycle;
    for (i, line) in fs::read_to_string(log).unwrap().lines().enumerate() {
        let c = &nes.cpu;
        let now = format!("{:04X} A:{:02X} X:{:02X} Y:{:02X} P:{:02X} SP:{:02X} CYC:{}", c.pc, c.a, c.x, c.y, c.flags(), c.s, nes.cycle - first + 7);
        let field = |name: &str| line.split_once(name).unwrap().1.split(' ').next().unwrap().to_string();
        let wanted = format!("{} A:{} X:{} Y:{} P:{} SP:{} CYC:{}", &line[..4], field(" A:"), field(" X:"), field(" Y:"), field(" P:"), field(" SP:"), field("CYC:"));
        if now != wanted {
            return println!("FAILED line {}:\n  is     {now}\n  wanted {wanted}\n  {line}", i + 1);
        }
        nes.one_instruction();
    }
    println!("ok     {file}: as the log");
}

fn main() {
    let (mut region, mut frames, mut shot, mut log, mut files) = (Region::Ntsc, 1800, None, None, Vec::new());
    for arg in env::args().skip(1) {
        match arg.split_once('=') {
            Some(("frames", n)) => frames = n.parse().unwrap(),
            Some(("shot", to)) => shot = Some(to.to_string()),
            Some(("log", from)) => log = Some(from.to_string()),
            _ if arg == "pal" => region = Region::Pal,
            _ if arg == "dendy" => region = Region::Dendy,
            _ => files.push(arg),
        }
    }
    if let Some(log) = log {
        return compare(&files[0], &log);
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let said = std::sync::Mutex::new(vec![String::new(); files.len()]);
    std::thread::scope(|s| {
        for _ in 0..4.min(files.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(file) = files.get(i) else { break };
                    let says = std::panic::catch_unwind(|| verdict(file, region, frames, shot.as_deref())).unwrap_or_else(|_| "PANIC ".into());
                    said.lock().unwrap()[i] = says;
                }
            });
        }
    });
    let said = said.into_inner().unwrap();
    files.iter().zip(&said).for_each(|(file, says)| println!("{} {file}: {}", &says[..6], says[6..].trim()));
    println!("{} of {} pass", said.iter().filter(|s| s.starts_with("ok")).count(), said.len());
}
