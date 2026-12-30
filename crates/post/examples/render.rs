//! The self test with made-up devices as pictures, as they look on the display, and as text: render DIR

use luneo_beam_post::{Link, Memory, Row, card_name, fit, functions, processor, section};
use luneo_beam_proto::Mode;
use luneo_beam_shell::{Layout, Shell};
use luneo_beam_term::Screen;
use std::{io::Write, path::Path, sync::Arc};

fn disk(link: Link, name: &str, cells: [&str; 3], marks: &[&'static str]) -> Row {
    Row { link, name: name.into(), cells: cells.map(String::from).into(), words: String::new(), marks: marks.into(), short: cells[0].into(), good: true }
}

fn hand(link: Link, name: &str, words: &str, short: &str) -> Row {
    Row { link, name: name.into(), cells: vec![], words: words.into(), marks: vec![], short: short.into(), good: true }
}

/// Devices of storage, and for hands.
fn devices(which: &str) -> (Vec<Row>, Vec<Row>) {
    // SanDisk, by the number of the maker; the serial number is made up.
    let card = card_name([0x0012_3456, 0x4780_0000, 0x5343_3634, 0x0003_5344]);
    let bad = |row: Row, why: &str| Row { words: why.into(), good: false, short: format!("{} {why}", row.cells[1]).trim().into(), ..row };
    let keyboard = functions(true, false, false);
    match which {
        "one" => (vec![disk(Link::Sd, &card, ["64 GB", "FAT32", "51 GB free"], &["boot", "home"])], vec![hand(Link::Usb(false), "Apple Magic Keyboard", &keyboard, "keyboard")]),
        "usual" => (
            vec![disk(Link::Sd, &card, ["64 GB", "FAT32", "51 GB free"], &["boot"]), disk(Link::Usb3, "Samsung PSSD T7", ["2 TB", "exFAT", "1.2 TB free"], &["home"])],
            vec![hand(Link::Receiver, "Logitech USB Receiver", &functions(true, true, false), "keyboard"), hand(Link::Usb(false), "8BitDo Ultimate 2C Wireless Controller", "gamepad, player 1, XInput", "player 1")],
        ),
        "none" => (vec![bad(disk(Link::Sd, "", ["", "", ""], &[]), "no card")], vec![Row { good: false, ..hand(Link::None, "", "no keyboard", "") }]),
        _ => (
            vec![
                disk(Link::Sd, &card, ["64 GB", "FAT32", "51 GB free"], &["boot"]), disk(Link::Usb3, "Samsung Portable SSD T7 Shield", ["2 TB", "exFAT", "1.2 TB free"], &["home"]), disk(Link::Usb2(true), "SanDisk Cruzer Blade", ["7.8 GB", "FAT32", "640 MB free"], &["read only"]),
                bad(disk(Link::Usb2(false), "Kingston DataTraveler 3.0", ["16 GB", "NTFS", ""], &[]), "can't be read yet"),
            ],
            vec![
                hand(Link::Usb(false), "Cherry GmbH CHERRY Corded Device", &keyboard, "keyboard"), hand(Link::Receiver, "Logitech USB Receiver", &functions(false, true, false), "mouse"),
                hand(Link::Usb(true), "8BitDo Ultimate 2C Wireless Controller", "gamepad, player 1, XInput", "player 1"), hand(Link::Bluetooth, "Xbox Wireless Controller", "paired, not connected", "paired"),
            ],
        ),
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("a directory");
    for name in ["one", "usual", "many", "none"] {
        for (mode, large) in [("576i50", false), ("576i50", true), ("480i60", true), ("240p60-320", false), ("720p50", true)] {
            let of = Mode::from_name(mode).expect("a mode");
            let mut screen = Screen::new(of, large, Arc::default());
            let (columns, rows) = (screen.bare().columns, screen.bare().below_bar().rows);
            let width = columns - Shell::REPORTED;
            let mut shell = Shell::new(Layout::German, "/");
            shell.wait();
            let texts = |all: &[&str]| fit(&all.iter().map(|t| t.to_string()).collect::<Vec<_>>(), width);
            shell.report("Beam", &texts(&["0.1.0 \"Mostly Harmless\"", "2026-12-30 14:05"]), true);
            shell.report("CPU", &fit(&processor(1500, 47, None), width), true);
            let memory = Memory { size: 4096, free: 3456, tested: 3456, errors: 0 };
            shell.report("Memory", &fit(&memory.pieces(), width), memory.is_good());
            shell.report("Display", &texts(&["SD PAL", "SCART", "720x576i", "50.00 Hz"]), true);
            let (disks, hands) = devices(name);
            for (name, all, after) in [("Storage", &disks, hands.len() + 4), ("HID", &hands, 4)] {
                let used = shell.transcript().blocks[0].parts.iter().map(|p| if let luneo_beam_home::Part::Text(lines) = p { lines.len() } else { 0 }).sum::<usize>();
                for (i, text) in section(all, width, rows.saturating_sub(used + after)).iter().enumerate() {
                    shell.report(if i == 0 { name } else { "" }, text, all.get(i).is_none_or(|r| r.good));
                }
            }
            shell.report("Network", &texts(&["192.0.2.17 (DHCP)", "1000 Mbit/s"]), true);
            shell.report("Clock", "2026-12-30 14:07 CET", true);
            if mode == "576i50" {
                println!("--- {name}, {columns} columns, {rows} rows");
                for part in &shell.transcript().blocks[0].parts {
                    let luneo_beam_home::Part::Text(lines) = part else { continue };
                    lines.iter().for_each(|l| println!("{}", l.iter().map(|s| s.text.as_str()).collect::<String>()));
                }
            }
            screen.show(shell.transcript(), None, 0);
            let (w, h) = (of.width(), of.height());
            let mut pixels = vec![0; w * h];
            pixels.chunks_mut(w).enumerate().for_each(|(y, line)| screen.draw(y, line));
            // As wide and high as the display makes it.
            let tall = 960;
            let wide = if of.is_scart() { tall * 4 / 3 } else { tall * 16 / 9 };
            let bytes: Vec<u8> = (0..tall * wide).map(|i| pixels[i / wide * h / tall * w + i % wide * w / wide]).flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect();
            let mut file = std::fs::File::create(Path::new(&dir).join(format!("{name}-{mode}-{columns}.ppm"))).expect("a file");
            writeln!(file, "P6\n{wide} {tall}\n255").and_then(|_| file.write_all(&bytes)).expect("written");
        }
    }
}
