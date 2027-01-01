//! Runs snapshots and tapes, one after the other, and says what became of each: `survey roms=FOLDER [shots=FOLDER] [pictures=N] [press] [128] [type=KEYS] FILE...`
//! In the folder 48.rom has the ROM of a 48K, 128.rom both of a 128K. With `press` the fire button and some keys are held in turns, and with `128` tapes run on that. `type` presses keys from picture 600 on, one in two
//! seconds; `_` is Enter. Eight run at the same time. A line for each: the machine, colours in the last picture,
//! pictures that differ, whether it can be heard, time for a picture, and what is wrong.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use flyback_spectrum::keys::{ENTER, Matrix, SYMBOL};
use flyback_spectrum::tape::{self, Tape};
use flyback_spectrum::{HEIGHT, Hold, Model, Spectrum, WIDTH, snapshot, stick, ula};

type Roms = [Arc<[u8]>; 2];

/// What a person types to load a tape, one picture after the other: on a 128K Enter chooses it.
fn typed(model: Model, i: usize) -> Matrix {
    let mut keys = Matrix::default();
    let all: &[&[char]] = if model == Model::K128 { &[&[ENTER]] } else { &[&['j'], &[SYMBOL, 'p'], &[SYMBOL, 'p'], &[ENTER]] };
    if let Some(since) = i.checked_sub(150).filter(|s| s % 12 < 5) {
        all.get(since / 12).iter().for_each(|k| keys.press_all(k));
    }
    keys
}

fn run(file: &str, roms: &Roms, shots: Option<&str>, pictures: usize, press: bool, large: bool, types: &str) -> (String, Vec<String>) {
    let name = std::path::Path::new(file).file_stem().unwrap().to_string_lossy().into_owned();
    let data = std::fs::read(file).expect("a file");
    let ending = file.rsplit('.').next().unwrap().to_lowercase();
    let rom = |model| roms[(model == Model::K128) as usize].clone();
    let refused = |why: String| (format!("{name} | refused: {why}"), vec![format!("refused: {why}")]);
    let ending = if tape::is_one(&data) { "tap".to_string() } else { ending };
    let (mut machine, is_tape, mut kinds) = match ending.as_str() {
        "z80" | "sna" => match snapshot::open(&data, ending == "sna") {
            Ok(s) => {
                let mut kinds = vec![format!("{:?}", s.model)];
                kinds.extend(s.other.map(|o| format!("made on a {o}")));
                (Spectrum::of(&s, rom(s.model)), false, kinds)
            }
            Err(why) => return refused(why),
        },
        _ => match Tape::new(&data) {
            Ok(tape) => {
                let model = if large { Model::K128 } else { tape.wants.unwrap_or(Model::K48) };
                let mut machine = Spectrum::new(model, rom(model), false);
                (machine.board.tape, machine.quick) = (Some(tape), true);
                (machine, true, vec![format!("{model:?}")])
            }
            Err(why) => return refused(why),
        },
    };
    machine.set_sound_rate(48_000);
    let (mut seen, mut sound, mut loud, mut stopped) = (BTreeSet::new(), Vec::new(), 0, 0);
    let (began, mut longest) = (Instant::now(), 0.0f64);
    for i in 0..pictures {
        let mut hold = Hold { keys: Matrix::default(), kempston: Some(0) };
        if is_tape && i < 300 {
            hold.keys = typed(machine.board.model(), i);
        } else if let Some(c) = i.checked_sub(600).filter(|i| i % 100 < 6).and_then(|i| types.chars().nth(i / 100)) {
            hold.keys.press_all(&[if c == '_' { ENTER } else { c }]);
        } else if press {
            hold.kempston = Some([0, stick::FIRE, 0, stick::RIGHT, stick::FIRE, stick::LEFT, stick::UP, stick::DOWN][i / 15 % 8]);
            let keys: [&[char]; 12] = [&[], &[' '], &[], &[ENTER], &[], &['1'], &[], &['s'], &[], &['0'], &[], &['5']];
            hold.keys.press_all(keys[i / 20 % 12]);
        }
        machine.hold(hold);
        let now = Instant::now();
        machine.run_picture(&mut sound);
        longest = longest.max(now.elapsed().as_secs_f64() * 1e3);
        loud += sound.windows(2).filter(|w| w[0][0].abs_diff(w[1][0]) > 200).count();
        sound.clear();
        // Halted for good.
        stopped = if machine.cpu.halted && !machine.cpu.iff1 { stopped + 1 } else { 0 };
        seen.insert(machine.board.screen.dots.iter().fold(0u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)));
    }
    let took = began.elapsed().as_secs_f64() * 1e3 / pictures as f64;
    let dots = &machine.board.screen.dots;
    let used: BTreeSet<u8> = dots.iter().copied().collect();
    let mut wrong = Vec::new();
    if stopped > 0 { wrong.push("halted") }
    if used.len() < 2 { wrong.push("empty") }
    if seen.len() < 3 { wrong.push("stands still") }
    kinds.extend(if wrong.is_empty() { vec!["good"] } else { wrong.clone() }.into_iter().map(str::to_string));
    let tape = machine.board.tape.as_ref().map_or(String::new(), |t| format!(" | tape {}", t.told()));
    let line = format!("{name} | {:?} | {} colours | {} pictures | {loud} | {took:.2} ms, at most {longest:.2} | stick {}{tape} | {}", machine.board.model(), used.len(), seen.len(), machine.board.stick_asked < 100, wrong.join(", "));
    if let Some(folder) = shots {
        let look = ula::colours();
        let mut out = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
        for dot in dots {
            out.extend(&look[*dot as usize & 15].to_be_bytes()[1..]);
        }
        std::fs::create_dir_all(folder).expect("a folder");
        std::fs::write(format!("{folder}/{name}.ppm"), out).expect("written");
    }
    (line, kinds)
}

fn main() {
    let (mut shots, mut pictures, mut press, mut large, mut files, mut roms, mut types) = (None, 600, false, false, Vec::new(), None, String::new());
    for word in std::env::args().skip(1) {
        match word.split_once('=') {
            Some(("roms", folder)) => roms = Some(["48.rom", "128.rom"].map(|n| Arc::from(std::fs::read(format!("{folder}/{n}")).expect("a ROM")))),
            Some(("shots", folder)) => shots = Some(folder.to_string()),
            Some(("type", keys)) => types = keys.to_string(),
            Some(("pictures", n)) => pictures = n.parse().expect("a number"),
            _ if word == "press" => press = true,
            _ if word == "128" => large = true,
            _ => files.push(word),
        }
    }
    let roms: Roms = roms.expect("roms=FOLDER");
    let (counts, next) = (Mutex::new(BTreeMap::new()), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, Relaxed)) {
                    let (line, kinds) = run(file, &roms, shots.as_deref(), pictures, press, large, &types);
                    println!("{line}");
                    let mut counts = counts.lock().unwrap();
                    kinds.into_iter().for_each(|k| *counts.entry(k).or_insert(0) += 1);
                }
            });
        }
    });
    eprintln!("{} files: {:#?}", files.len(), counts.lock().unwrap());
}
