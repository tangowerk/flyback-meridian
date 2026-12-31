//! The play on a PC, faster or slower than it is, without a window.
//!   film sheet FILE.ppm FROM TO COUNT [COLUMNS]   pictures in a row, times in bars
//!   film raw FROM TO RATE                         pictures as they are, to a pipe: rgb24, 720 x 576
use badapple::{play::Play, score::BAR};
use luneo_beam_shadow::Hands;
use std::io::Write;
use std::sync::Mutex;

struct All;
impl Hands for All {
    fn work(&self, jobs: &mut [&mut (dyn FnMut() + Send)]) {
        let jobs = Mutex::new(jobs.iter_mut());
        let next = || jobs.lock().unwrap().next();
        std::thread::scope(|s| (0..4).for_each(|_| drop(s.spawn(|| while let Some(job) = next() { job() }))));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize| args[i].parse::<f32>().unwrap();
    let mut out = vec![0u32; 720 * 576];
    let mut play = Play::new(720, 576);
    match &*args[0] {
        "sheet" => {
            let (from, to, count) = (number(2) * BAR, number(3) * BAR, number(4) as usize);
            let columns = args.get(5).map_or(4, |c| c.parse().unwrap());
            const S: usize = 2;
            let (w, h) = (720 / S + 4, 576 * 16 / 15 / S * 15 / 16 + 4);
            let rows = count.div_ceil(columns);
            let mut all = vec![[90u8, 90, 200]; w * columns * h * rows];
            let mut t = from;
            play.go(t);
            for i in 0..count {
                let until = from + (to - from) * i as f32 / (count.max(2) - 1) as f32;
                while t + 0.02 < until {
                    t += 0.02;
                    play.go(t);
                }
                play.draw(&mut out, &All);
                for y in 0..576 / S {
                    for x in 0..720 / S {
                        let mut sum = [0u32; 3];
                        for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                            let c = out[(y * S + dy) * 720 + x * S + dx];
                            sum = [sum[0] + (c >> 16), sum[1] + (c >> 8 & 255), sum[2] + (c & 255)];
                        }
                        all[(i / columns * h + y) * w * columns + i % columns * w + x] = sum.map(|c| (c / 4) as u8);
                    }
                }
            }
            let mut file = format!("P6 {} {} 255\n", w * columns, h * rows).into_bytes();
            file.extend(all.as_flattened());
            std::fs::write(&args[1], file).unwrap();
        }
        _ => {
            let (from, to, rate) = (number(1) * BAR, number(2) * BAR, number(3));
            let mut pipe = std::io::stdout().lock();
            for n in 0..((to - from) * rate) as usize {
                play.go(from + n as f32 / rate);
                play.draw(&mut out, &All);
                let bytes: Vec<u8> = out.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]).collect();
                pipe.write_all(&bytes).unwrap();
            }
        }
    }
}
