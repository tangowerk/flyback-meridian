//! Lets the pilot play and writes pictures and sound: `watch DIR [SEED [LEVEL]]`. The pictures are PPM, sheet.ppm has many at once.
use luneo_beam_ringlet::{Canvas, FIRE, Game, HEIGHT, Held, UP, WIDTH, world::OVER};
use std::{env::args, fs, path::Path, time::Instant};

const RATE: u32 = 48_000;

fn ppm(file: &Path, width: usize, pixels: &[u32]) {
    let mut out = format!("P6 {width} {} 255\n", pixels.len() / width).into_bytes();
    out.extend(pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    fs::write(file, out).unwrap();
}

/// Nine pictures in one.
fn sheet(file: &Path, all: &[Vec<u32>]) {
    let mut out = vec![0x40_4040; WIDTH * 3 * HEIGHT * all.len().div_ceil(3)];
    for (i, picture) in all.iter().enumerate() {
        for (y, line) in picture.chunks(WIDTH).enumerate() {
            out[(i / 3 * HEIGHT + y) * WIDTH * 3 + i % 3 * WIDTH..][..WIDTH].copy_from_slice(line);
        }
    }
    ppm(file, WIDTH * 3, &out);
}

fn main() {
    let args: Vec<String> = args().collect();
    let dir = Path::new(args.get(1).expect("a folder"));
    let number = |i: usize, or: u32| args.get(i).map_or(or, |a| a.parse().unwrap());
    fs::create_dir_all(dir).unwrap();
    let (mut game, mut canvas, mut sound) = (Game::new(), Canvas::new(), Vec::new());
    let (mut drawn, mut longest, mut ran) = (0, 0, 0);
    let mut run = |game: &mut Game, held: Held, sound: &mut Vec<[i16; 2]>| {
        let begin = Instant::now();
        game.run(held, RATE, sound);
        ran += begin.elapsed().as_nanos();
        let begin = Instant::now();
        game.draw(&mut canvas);
        let time = begin.elapsed().as_nanos();
        (drawn, longest) = (drawn + time, longest.max(time));
        canvas.pixels.clone()
    };
    let mut pictures = 0;
    let mut titles = Vec::new();
    for i in 0..840 {
        let picture = run(&mut game, Held::default(), &mut sound);
        pictures += 1;
        if [30, 70, 180, 300, 500, 800].contains(&i) {
            titles.push(picture);
        }
    }
    sheet(&dir.join("title.ppm"), &titles);
    ppm(&dir.join("title-one.ppm"), WIDTH, &titles[3]);
    game.seed = number(2, 1);
    game.start(number(3, 1) as i32);
    game.pilot = 1;
    let (mut row, mut catches, mut last) = (Vec::new(), Vec::new(), 0);
    for i in 0..20_000 {
        let picture = run(&mut game, Held::default(), &mut sound);
        pictures += 1;
        if i % 97 == 40 && row.len() < 27 {
            row.push(picture.clone());
        }
        let age = game.world.rings.last().map_or(99, |r| r.age);
        if age == 6 && catches.len() < 9 {
            catches.push(picture.clone());
        }
        if game.world.now.phase == OVER && game.playing() {
            last += 1;
            if last == 5 || last == 100 {
                catches.push(picture);
            }
            if last == 120 {
                break;
            }
        }
    }
    row.chunks(9).enumerate().for_each(|(i, r)| sheet(&dir.join(format!("game{i}.ppm")), r));
    sheet(&dir.join("rings.ppm"), &catches);
    println!("{} points, night {}", game.world.now.score, game.world.now.level);
    // A name in the table.
    game.pilot = 0;
    game.world.now.score = game.world.now.score.max(4000);
    game.world.now.ticks = 230;
    let mut names = Vec::new();
    for i in 0..300 {
        let picture = run(&mut game, Held { buttons: if i % 40 == 39 { FIRE } else if i % 20 == 5 { UP } else { 0 }, letter: 0 }, &mut sound);
        pictures += 1;
        if [70, 110, 250].contains(&i) {
            names.push(picture);
        }
    }
    sheet(&dir.join("names.ppm"), &names);
    println!("{pictures} pictures: {} us to run, {} us to draw, longest {} us", ran / 1000 / pictures, drawn / 1000 / pictures, longest / 1000);
    let bytes = sound.len() as u32 * 4;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 4).to_le_bytes());
    wav.extend(b"\x04\0\x10\0data");
    wav.extend(bytes.to_le_bytes());
    wav.extend(sound.iter().flatten().flat_map(|s| s.to_le_bytes()));
    fs::write(dir.join("ringlet.wav"), wav).unwrap();
}
