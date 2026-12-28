//! Writes the pages of the menu as pictures: render DIR [MODE]

use luneo_beam_gpu::{demo, plain};
use luneo_beam_menu::{Button, Facts, Menu, Settings};
use luneo_beam_proto::{Mode, SceneNames};
use std::io::Write;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a directory");
    let mode = Mode::from_name(args.next().as_deref().unwrap_or("576i50")).expect("a mode");
    let size @ (w, h) = (mode.width(), mode.height());
    let details = "Mode\t576i50\nRate\t50.00 Hz\nLines\t15.625 kHz\nAddress\t192.0.2.7\nLink\t1000 Mbit/s\nSender\t192.0.2.1\nFrames\t50/s, 0 torn\n\
                   Lost\t0 packets\nSound\t0 missing\nLoop\t2.2 ms\nRemote\t1915:1025\nKernel\t2026-12-28 01:15\nRunning\t0d 01:02:03 52 C";
    let facts = Facts { mode, tv: true, sender: true, status: "576i50 50.00 Hz, 50/s, 0 lost", details, scenes: SceneNames::new(["Games", "", "", "", "", "", "", "", ""]), locked: false };
    use Button::*;
    let pages: &[(&str, &[Button])] = &[
        ("main", &[Main, Down]), ("mode", &[Main, Ok]), ("trial", &[Main, Ok, Digit(2)]), ("position", &[Main, Digit(2), Right, Right, Up]),
        ("shape", &[Main, Digit(3), Right, Right, Right, Down, Down, Down, Down, Right, Right, Right, Right, Right, Right, Right, Right]), ("scene", &[Digit(1)]), ("card", &[Main, Digit(4)]), ("bars", &[Main, Digit(4), Ok]), ("grid", &[Main, Digit(4), Digit(3)]), ("greys", &[Main, Digit(4), Digit(4)]),
        ("lines", &[Main, Digit(4), Digit(5)]), ("motion", &[Main, Digit(4), Left, Left]), ("size", &[Main, Digit(2), Ok, Left, Down]), ("edges", &[Main, Digit(4), Left]), ("sound", &[Main, Digit(5), Digit(4)]), ("lag", &[Main, Digit(6), Ok]),
        ("details", &[Home]), ("effects", &[Main, Digit(9), Right, Down]), ("system", &[Main, Digit(8)]), ("sure", &[Main, Digit(8), Digit(3)]), ("volume", &[VolumeDown, VolumeDown]), ("status", &[Status]),
    ];
    for (name, buttons) in pages {
        let mut menu = Menu::new(Settings::default());
        for &b in *buttons {
            menu.key(b, true, 1_000_000, &facts);
            menu.key(b, false, 1_000_000, &facts);
        }
        let view = menu.view(size, 1_900_000, 40, &facts);
        // Over something like a picture, stretched to 4:3.
        let (mut line, mut out) = (vec![0u32; w], Vec::new());
        let (scale, wide) = (1 + (h < 400) as usize, 768);
        for y in 0..h {
            // Without the effect, which only a graphics chip draws.
            if view.look.is_some() {
                plain((demo::WIDTH, demo::HEIGHT), size, y, &mut line, &mut [0; demo::WIDTH], demo::line);
            }
            view.draw(y, &mut line);
            let row: Vec<u8> = (0..wide).flat_map(|x| {
                let x = x * w / wide;
                let below = [60 + y * 60 / h, 120 + y * 60 / h, 200 - x * 80 / w];
                let (p, a) = (line[x], (line[x] >> 24) as usize);
                core::array::from_fn::<u8, 3, _>(|c| (((p >> (16 - c * 8) & 255) as usize * a + below[c] * (255 - a)) / 255) as u8)
            }).collect();
            (0..scale).for_each(|_| out.extend(&row));
        }
        let mut file = std::fs::File::create(format!("{dir}/{name}.ppm")).expect("a file");
        writeln!(file, "P6 {wide} {} 255", h * scale).and_then(|_| file.write_all(&out)).expect("written");
    }
}
