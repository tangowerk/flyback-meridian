//! Writes the moments of `joshua` as pictures, as they look on the display: joshua DIR [MODE ...]
#[path = "../tests/common/mod.rs"]
mod common;

use common::{Desk, Fake};
use luneo_beam_proto::Mode;
use luneo_beam_shell::Key;
use luneo_beam_term::Screen;
use std::{io::Write, path::Path, sync::Arc};

/// What is typed at each question, and what is waited for, with the name of its picture.
const COURSE: [(&str, &str, &str); 10] = [
    ("list games", "GLOBAL THERMONUCLEAR WAR", "1-door"),
    ("joshua", "WERE YOU FAR AWAY?", ""),
    ("yes", "SHALL WE PLAY A GAME?", "2-talk"),
    ("war", "STILL THE WAR?", ""),
    ("yes", "WHO ARE YOU?", "3-side"),
    ("1", "NAME A CITY", ""),
    ("leningrad", "AND ANOTHER", ""),
    ("moscow", "MINUTE 22", "4-war"),
    ("stop", "HAS WON", "6-code"),
    ("tic-tac-toe", "HOW MANY PLAYERS", ""),
];

fn save(dir: &Path, name: &str, mode: Mode, large: bool, desk: &Desk) {
    let mut screen = Screen::new(mode, large, Arc::default());
    screen.show(desk.shell.transcript(), 0);
    let (w, h, tall) = (mode.width(), mode.height(), 960);
    let wide = if mode.is_scart() { tall * 4 / 3 } else { tall * 16 / 9 };
    let mut pixels = vec![0; w * h];
    pixels.chunks_mut(w).enumerate().for_each(|(y, line)| screen.draw(y, line));
    let bytes: Vec<u8> = (0..tall * wide).map(|i| pixels[i / wide * h / tall * w + i % wide * w / wide]).flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect();
    let mut file = std::fs::File::create(dir.join(format!("{}-{}-{name}.ppm", mode.name().unwrap_or("mode"), if large { 40 } else { 80 }))).expect("a file");
    writeln!(file, "P6\n{wide} {tall}\n255").and_then(|_| file.write_all(&bytes)).expect("written");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(args.first().expect("a directory"));
    let modes = if args.len() > 1 { &args[1..] } else { &["576i50", "480i60", "240p60-256"].map(String::from)[..] };
    for mode in modes {
        let mode = Mode::from_name(mode).expect("a mode");
        for large in [false, true] {
            let screen = Screen::new(mode, large, Arc::default());
            let mut desk = Desk::new(Fake::new(), "/home", screen.bare().columns);
            desk.shell.set_rows(screen.bare().rows, screen.bare().rows);
            desk.shell.text("wopr\n");
            let shown = |d: &Desk| d.shell.transcript().whole_page().map_or(String::new(), |(_, p)| p.rows.iter().flat_map(|r| r.line.iter().map(|s| s.text.as_str()).chain([" "])).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "));
            let until = |d: &mut Desk, words: &str| {
                let end = d.now + 200_000_000;
                while !shown(d).contains(words) {
                    assert!(d.now < end, "no {words} in {}", shown(d));
                    d.turn();
                }
            };
            for (typed, words, name) in COURSE {
                while desk.shell.is_busy() || shown(&desk).is_empty() {
                    assert!(desk.now < 600_000_000, "before {typed}: {}", shown(&desk));
                    desk.turn();
                }
                desk.shell.text(typed);
                desk.shell.press_key(Key::Enter, false, false, false);
                until(&mut desk, words);
                if !name.is_empty() {
                    save(dir, name, mode, large, &desk);
                }
                let more: &[(&str, &str)] = match (typed, name) {
                    (_, "4-war") => &[("NOBODY IS LEFT", "5-over"), ("CODE", "")],
                    ("tic-tac-toe", _) => &[("GAME 9", "7-alone"), ("GEESE", "8-plans"), ("NOT TO PLAY.", "9-strange"), ("OF CHESS?", "10-chess")],
                    _ => &[],
                };
                for (words, name) in more {
                    if *words == "GAME 9" {
                        while desk.shell.is_busy() {
                            desk.turn();
                        }
                        desk.shell.text("0");
                        desk.shell.press_key(Key::Enter, false, false, false);
                    }
                    until(&mut desk, words);
                    save(dir, name, mode, large, &desk);
                }
            }
        }
    }
}
