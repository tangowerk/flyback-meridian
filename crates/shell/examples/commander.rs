//! Writes pictures of the commander with a made-up card, as a display shows them: `cargo run -p luneo-beam-shell --example commander DIR [MODE...]`.
#[path = "../tests/common/mod.rs"]
mod common;

use common::{Desk, Fake, NOW};
use luneo_beam_home::Kind;
use luneo_beam_proto::Mode;
use luneo_beam_term::Screen;
use std::{io::Write, path::Path, sync::Arc};

/// Name, size in KB and days ago; those without a size are folders.
const HERE: [(&str, usize, u64); 17] = [
    ("demos", 0, 3), ("maps", 0, 40), ("saves", 0, 1), ("Ein Brief.txt", 3, 12), ("Lanterns.d64", 171, 2), ("Lighthouse Keeper (final version).d64", 171, 90), ("Orbit.d64", 171, 8),
    ("autoexec.sh", 1, 5), ("back-up of the old card.zip", 880, 200), ("harbour at night.jpg", 412, 33), ("letters.tgz", 96, 61), ("maze.crt", 80, 7), ("moonrise.xm", 233, 19), ("my-ship.nes", 40, 4),
    ("notes.txt", 2, 0), ("ringlet.app", 310, 11), ("todo.txt", 1, 0),
];
const THERE: [(&str, usize, u64); 6] = [("music", 0, 14), ("pictures", 0, 70), ("Orbit.d64", 171, 30), ("evening walk.jpg", 377, 71), ("piano piece no 4.xm", 188, 25), ("words.txt", 5, 9)];

fn world() -> Fake {
    let mut world = Fake::empty();
    world.room = 11 << 30;
    world.put("/home", Kind::Folder, b"");
    world.plug("STICK");
    for (folder, all) in [("/home", &HERE[..]), ("/usb/STICK", &THERE[..])] {
        for (name, size, days) in all {
            let path = format!("{folder}/{name}");
            let kind = match name.rsplit_once('.') {
                None => Kind::Folder,
                Some((_, "d64" | "crt" | "nes" | "app" | "xm" | "jpg")) => Kind::Game,
                Some(_) => Kind::File,
            };
            world.put(&path, kind, &vec![0; size * 1000]);
            if kind == Kind::Folder {
                world.put(&format!("{path}/something.bin"), Kind::File, &vec![0; 37_000 * name.len() * name.len()]);
            }
            world.nodes.get_mut(&path.to_lowercase()).unwrap().time = NOW - days * 86_400;
        }
    }
    world
}

fn turns(d: &mut Desk, n: usize) {
    (0..n).for_each(|_| d.turn());
}

fn keys(d: &mut Desk, all: &[u8]) {
    for usage in all {
        d.shell.key(*usage, true);
        d.shell.key(*usage, false);
        turns(d, 300);
    }
}

fn save(d: &Desk, mode: Mode, large: bool, path: &Path) {
    let mut screen = Screen::new(mode, large, Arc::default());
    screen.show(d.shell.transcript(), 0);
    let (w, h) = (mode.width(), mode.height());
    let mut pixels = vec![0u32; w * h];
    pixels.chunks_mut(w).enumerate().for_each(|(y, line)| screen.draw(y, line));
    // As wide and high as the display makes it, 4:3 or 16:9.
    let tall = 960;
    let wide = if mode.is_scart() { tall * 4 / 3 } else { tall * 16 / 9 };
    let bytes: Vec<u8> = (0..tall * wide).map(|i| pixels[i / wide * h / tall * w + i % wide * w / wide]).flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect();
    let mut file = std::fs::File::create(path).expect("a file");
    writeln!(file, "P6\n{wide} {tall}\n255").and_then(|_| file.write_all(&bytes)).expect("written");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(args.first().expect("a directory"));
    let modes = if args.len() > 1 { args[1..].to_vec() } else { vec!["576i50".into(), "288p50".into()] };
    for name in modes {
        let mode = Mode::from_name(&name).expect("a mode");
        for large in [false, true] {
            let probe = Screen::new(mode, large, Arc::default());
            let columns = probe.bare().columns;
            let mut d = Desk::new(world(), "/home", columns);
            d.shell.set_screen(columns);
            d.shell.text("mc /home /usb/STICK\n");
            turns(&mut d, 3000);
            let shot = |d: &Desk, what: &str| save(d, mode, large, &dir.join(format!("mc-{name}-{columns}-{what}.ppm")));
            keys(&mut d, &[0x51, 0x51, 0x51, 0x51, 0x51]);
            shot(&d, "panes");
            keys(&mut d, &[0x2C, 0x2C, 0x2C, 0x42]);
            shot(&d, "menu");
            // On to a file that is there already.
            keys(&mut d, &[0x29, 0x51, 0x51, 0x51, 0x51, 0x51, 0x51, 0x2C, 0x3E]);
            shot(&d, "copy");
            d.world.slow = 300;
            keys(&mut d, &[0x28]);
            for _ in 0..20_000 {
                turns(&mut d, 1);
                if d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).any(|p| matches!(p, luneo_beam_home::Part::Cells(c) if (0..c.rows).any(|r| c.text(r).contains("Replace it")))) {
                    break;
                }
            }
            shot(&d, "asks");
        }
    }
}
