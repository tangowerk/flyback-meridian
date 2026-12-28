//! For tools/shaders/preview.py: `texture FILE` writes the demo picture as a texture, `texture values EFFECT WIDTH HEIGHT
//! [CONTROLS...]` prints what the shader gets.

use luneo_beam_gpu::{Effect, demo, tiles};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] != "values" {
        let mut pixels = vec![0u32; tiles::WIDTH * tiles::HEIGHT];
        for y in 0..demo::HEIGHT {
            demo::line(y, &mut pixels[(y + tiles::BORDER) * tiles::WIDTH + tiles::BORDER..][..demo::WIDTH]);
        }
        // Red is the first byte there.
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        return std::fs::write(&args[0], bytes).expect("written");
    }
    let mut look = Effect::from_name(&args[1]).expect("an effect").standard();
    for (control, value) in look.controls.iter_mut().zip(&args[4..]) {
        *control = value.parse().expect("percent");
    }
    for v in look.values((demo::WIDTH, demo::HEIGHT), (args[2].parse().expect("width"), args[3].parse().expect("height"))) {
        print!("{v} ");
    }
}
