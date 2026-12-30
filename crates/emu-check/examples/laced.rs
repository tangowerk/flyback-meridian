//! A picture of two fields for a TV set, see `amiga::laced`: the disk `laced.adf`, and as `laced.ppm` what it looks like when both are there. laced FOLDER
use luneo_beam_emu::{Alone, Emulator, Field, Input, System, lace::weave};
use luneo_beam_emu_check::{amiga, roms};

fn main() -> std::io::Result<()> {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let disk = amiga::laced();
    std::fs::write(folder.join("laced.adf"), &disk)?;
    let mut e = Emulator::load(System::Amiga, "laced.adf", &disk, &roms(), 48_000, None).expect("our own disk");
    let (width, height) = (e.video().width, e.video().height);
    let mut both = vec![0; 2 * width * height];
    for _ in 0..600 {
        e.run_frame(&Input::default(), &mut Vec::new());
        let before = both.clone();
        e.whole(&mut both[..width * height], &Alone);
        weave(&mut both, width, e.field().unwrap_or(Field::Upper), Some(&before));
    }
    let mut ppm = format!("P6 {width} {} 255\n", 2 * height).into_bytes();
    ppm.extend(both.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    std::fs::write(folder.join("laced.ppm"), ppm)
}
