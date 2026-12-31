//! Pictures of a cartridge as a file: `shot BIOS CART|- OUT.ppm [FRAME ...]`. Buttons are pressed now and then.

use luneo_beam_vectrex::view::{ROWS, Tones, Turn, View};
use luneo_beam_vectrex::{Hold, Vectrex};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bios = std::fs::read(&args[0]).unwrap();
    let cart = if args[1] == "-" { Vec::new() } else { std::fs::read(&args[1]).unwrap() };
    let mut m = Vectrex::new(&bios, &cart).unwrap();
    m.set_sound_rate(48_000);
    let view = View { width: 720, height: 576, aspect: 0.9375, turn: Turn::Upright, lines: 548.0, beam: 2.2, glow: 0.02, after: (0.08, 30_000.0) };
    let tones = Tones::new([0.88, 0.96, 1.0]);
    let wanted: Vec<u32> = args[3..].iter().map(|a| a.parse().unwrap()).collect();
    let (mut sound, mut out, mut light) = (Vec::new(), vec![0u32; 720 * 576], Vec::new());
    let start = std::time::Instant::now();
    let last = *wanted.iter().max().unwrap();
    for frame in 1..=last {
        let buttons = if frame % 50 < 8 && frame > 300 { 8 >> (frame / 50 % 4) } else { 0 };
        let stick = if frame > 600 { [[(100.0 * (frame as f32 / 40.0).sin()) as i8, (90.0 * (frame as f32 / 77.0).cos()) as i8], [0; 2]] } else { [[0; 2]; 2] };
        m.hold(Hold { buttons, sticks: stick, pen: None });
        m.run(30_000, &mut sound);
        if wanted.contains(&frame) {
            let t = std::time::Instant::now();
            let plan = view.plan(&m, &tones, None);
            for (i, rows) in out.chunks_mut(720 * ROWS).enumerate() {
                plan.draw(i * ROWS, rows, &mut light);
            }
            eprintln!("frame {frame}: {} strokes, {:?} to draw, begins {:?}", m.trail().iter().count(), t.elapsed(), &m.board.begins()[..4.min(m.board.begins().len())]);
            let mut data = b"P6 720 576 255\n".to_vec();
            out.iter().for_each(|p| data.extend(&p.to_be_bytes()[1..]));
            std::fs::write(format!("{}-{frame:05}.ppm", args[2].trim_end_matches(".ppm")), data).unwrap();
        }
    }
    eprintln!("{:?} a picture, sound {}..{}", start.elapsed() / last, sound.iter().map(|s| s[0]).min().unwrap(), sound.iter().map(|s| s[0]).max().unwrap());
}
