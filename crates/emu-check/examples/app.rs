//! Makes the file of one of Beam's own apps: `app FOLDER VERSION BUILD PROGRAM FILE [chip]`, see scripts/apps.sh. Name and title are those of the system, and
//! its picture is what it shows by itself. One that draws with the graphics chip shows nothing here: its picture is `crates/apps/FOLDER.ppm`.

use luneo_beam_app::{App, Parts, elf, write};
use luneo_beam_emu::{Emulator, Input, Roms, System};

const LICENCE: &str = "GPL-3.0-only\nCopyright (C) 2026 tangowerk\nSource and licence: https://github.com/tangowerk/luneo-beam\n";
/// Pixels, at most, and pictures until something is to be seen.
const SIDE: usize = 128;
const WAIT: usize = 150;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `chip`: says that it draws, although its system doesn't.
    let (args, more) = args.split_at(args.len().min(5));
    let [folder, version, build, program, file] = args else { return Err("app FOLDER VERSION BUILD PROGRAM FILE [chip]".into()) };
    let system = System::ALL.iter().copied().find(|s| s.folder() == folder).ok_or("there is no such system")?;
    let (picture, picture_size) = picture(system)?;
    let elf = std::fs::read(program)?;
    let name = system.about().name.to_uppercase();
    let parts = elf::parts(&elf, Parts { name: &name, title: system.about().title, version, build: build.parse()?, picture: &picture, picture_size, licence: LICENCE, makes_code: system.about().makes_code, needs: if system.about().draws || more == ["chip"] { luneo_beam_app::CHIP } else { 0 }, ..Parts::default() })?;
    let out = write(&parts)?;
    let App { parts, plan } = App::read(&out)?;
    println!(
        "{name} {version}: {} KB, code {}, constants {}, data {}, picture {}x{}, {} MB left for it", out.len().div_ceil(1024), parts.code.len(), parts.constants.len(), parts.data.len() + parts.zeros,
        picture_size.0, picture_size.1, (plan.made().start * luneo_beam_app::BLOCK - plan.heap) >> 20,
    );
    Ok(std::fs::write(file, out)?)
}

/// Of its first pictures, smaller: each pixel is the mean of what was there.
fn picture(system: System) -> Result<(Vec<u8>, (u16, u16)), luneo_beam_emu::Error> {
    if !system.about().alone {
        return Ok((Vec::new(), (0, 0)));
    }
    if system.about().draws {
        let file = std::fs::read(format!("crates/apps/{}.ppm", system.folder())).unwrap_or_default();
        let (width, height) = (SIDE, SIDE * 3 / 4);
        let pixels = file.strip_prefix(format!("P6\n{width} {height}\n255\n").as_bytes()).filter(|p| p.len() == width * height * 3);
        return Ok((pixels.ok_or_else(|| luneo_beam_emu::Error::Game("its picture isn't one".into()))?.to_vec(), (width as u16, height as u16)));
    }
    let mut machine = Emulator::load(system, "", &[], &Roms::default(), 0, None)?;
    (0..WAIT).for_each(|_| machine.run_frame(&Input::default(), &mut Vec::new()));
    let video = machine.video();
    let lines: Vec<Vec<u32>> = (0..video.height).map(|y| {
        let mut line = vec![0; video.width];
        machine.line(y, &mut line);
        line
    }).collect();
    // A picture on a TV set is 4:3, whatever its pixels are.
    let (width, height) = (SIDE, SIDE * 3 / 4);
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (ys, xs) = (y * video.height / height..((y + 1) * video.height).div_ceil(height), x * video.width / width..((x + 1) * video.width).div_ceil(width));
            let n = (ys.len() * xs.len()) as u32;
            out.extend([16, 8, 0].map(|shift| (ys.clone().flat_map(|y| xs.clone().map(move |x| (y, x))).map(|(y, x)| lines[y][x] >> shift & 0xFF).sum::<u32>() / n) as u8));
        }
    }
    Ok((out, (width as u16, height as u16)))
}
