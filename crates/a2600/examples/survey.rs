//! Runs cartridges, one after the other, and says what became of each: `survey [shots=FOLDER] [pictures=N] [press] FILE...` With `press` Reset is pressed after a second, and then
//! fire and directions are held in turns; eight run at the same time. A line for each: kind, lines of its pictures, how often these changed, colours in the last one, pictures that differ, and what is wrong.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use flyback_a2600::palette::{Colours, colours};
use flyback_a2600::{A2600, Config, Hold, Plug, look_at, tv};

/// One of them: what there is to say, and what to count it as.
fn run(file: &str, shots: Option<&str>, pictures: usize, press: bool) -> (String, Vec<String>) {
    let name = std::path::Path::new(file).file_stem().unwrap().to_string_lossy().into_owned();
    let data = std::fs::read(file).expect("a file");
    let found = match look_at(&data, 120) {
        Ok(found) => found,
        Err(why) => {
            return (format!("{name} | refused: {why}"), vec!["refused".to_string()]);
        }
    };
    let is_slow = tv::is_slow(found.lines as u32);
    let colour = if is_slow { Colours::Pal } else { Colours::Ntsc };
    let mut console = A2600::new(&data, found.way, Config { colours: colour, lines: found.lines });
    let (mut seen, mut lines, mut changes, mut sound) = (BTreeSet::new(), BTreeMap::new(), 0, Vec::new());
    let (mut last, mut loud) = (0, 0);
    let began = Instant::now();
    for i in 0..pictures {
        let mut hold = Hold::default();
        if press {
            hold.reset = (60..66).contains(&i);
            hold.plugs[0] = Plug::Joystick(if i < 90 { 0 } else { [16, 8, 24, 4, 20, 1, 17, 2][i / 20 % 8] });
        }
        console.hold(hold);
        console.run_picture(&mut sound);
        loud += sound.windows(2).filter(|w| w[0] != w[1]).count();
        sound.clear();
        let now = console.board.tv.lines;
        if i >= pictures / 3 {
            changes += (now != last) as u32;
            *lines.entry(now).or_insert(0) += 1;
        }
        last = now;
        seen.insert(console.board.tv.shown.iter().fold(0u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)));
    }
    let took = began.elapsed().as_secs_f64() * 1e3 / pictures as f64;
    let shown = &console.board.tv.shown;
    let used: BTreeSet<u8> = shown.iter().copied().collect();
    let mut wrong = Vec::new();
    if console.cpu.jammed { wrong.push("jammed") }
    if used.len() < 2 { wrong.push("empty") }
    if changes > 0 { wrong.push("lines change") }
    if lines.keys().any(|l| !(240..=320).contains(l)) { wrong.push("odd lines") }
    let mut kinds: Vec<String> = if wrong.is_empty() { vec!["good"] } else { wrong.clone() }.into_iter().map(str::to_string).collect();
    kinds.push(format!("kind {}", console.board.cart.name()));
    // As long as nobody has touched anything: that is what the guess goes by.
    let asked = found.asked;
    let line = format!("{name} | {} | {lines:?} x{changes} | {} colours | {} pictures | {loud} | {took:.2} ms | {asked:?} | {}", console.board.cart.name(), used.len(), seen.len(), wrong.join(", "));
    if let Some(folder) = shots {
        let look = colours(colour);
        let mut out = format!("P6\n320 {}\n255\n", shown.len() / 160).into_bytes();
        for dot in shown {
            let [_, r, g, b] = look[*dot as usize & 127].to_be_bytes();
            out.extend([r, g, b, r, g, b]);
        }
        std::fs::create_dir_all(folder).expect("a folder");
        std::fs::write(format!("{folder}/{name}.ppm"), out).expect("written");
    }
    (line, kinds)
}

fn main() {
    let (mut shots, mut pictures, mut press, mut files) = (None, 600, false, Vec::new());
    for word in std::env::args().skip(1) {
        match word.split_once('=') {
            Some(("shots", folder)) => shots = Some(folder.to_string()),
            Some(("pictures", n)) => pictures = n.parse().expect("a number"),
            _ if word == "press" => press = true,
            _ => files.push(word),
        }
    }
    let (counts, next) = (Mutex::new(BTreeMap::new()), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, Relaxed)) {
                    let (line, kinds) = run(file, shots.as_deref(), pictures, press);
                    println!("{line}");
                    let mut counts = counts.lock().unwrap();
                    kinds.into_iter().for_each(|k| *counts.entry(k).or_insert(0) += 1);
                }
            });
        }
    });
    eprintln!("{} files: {:#?}", files.len(), counts.lock().unwrap());
}
