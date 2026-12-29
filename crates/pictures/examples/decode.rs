//! Reads pictures and says how long it took: `cargo run --release -p luneo-beam-pictures --example decode [--fine] [--out DIR] FILE...`

use std::sync::Arc;
use std::time::{Duration, Instant};

use luneo_beam_pictures::{Decoder, Goal};

fn main() {
    let (mut goal, mut out, mut args) = (Goal::Screen, None, std::env::args().skip(1));
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fine" => goal = Goal::Fine,
            "--out" => out = args.next(),
            _ => one(&arg, goal, out.as_deref()),
        }
    }
}

fn one(file: &str, goal: Goal, out: Option<&str>) {
    let data = Arc::new(std::fs::read(file).expect(file));
    let begin = Instant::now();
    let mut decoder = match Decoder::new(data, goal, 12 << 20) {
        Ok(decoder) => decoder,
        Err(why) => return println!("{file}: {why}"),
    };
    let (mut longest, mut steps) = (begin.elapsed(), 0);
    loop {
        let step = Instant::now();
        let done = decoder.step();
        (longest, steps) = (longest.max(step.elapsed()), steps + 1);
        if done {
            break;
        }
    }
    let last = Instant::now();
    let picture = match decoder.finish() {
        Ok(picture) => picture,
        Err(why) => return println!("{file}: {why}"),
    };
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "{file}: {:?} -> {}x{}{}{}, {:.1} ms in {steps} steps, longest {:.2}, last {:.2}", picture.head, picture.width, picture.height, if picture.art { ", art" } else { "" },
        if picture.damaged { ", damaged" } else { "" }, ms(begin.elapsed()), ms(longest), ms(last.elapsed())
    );
    if let Some(out) = out {
        let name = std::path::Path::new(file).file_name().unwrap().to_string_lossy();
        let mut ppm = format!("P6\n{} {}\n255\n", picture.width, picture.height).into_bytes();
        ppm.extend(picture.pixels.iter().flatten());
        std::fs::write(format!("{out}/{name}.ppm"), ppm).expect("the folder is there");
    }
}
