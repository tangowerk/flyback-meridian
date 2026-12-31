//! Makes the file of one of Beam's own apps: `app FOLDER VERSION BUILD PROGRAM FILE [DATA] [chip|small]`, see scripts/apps.sh. Or that of a helper. DATA: a file that it reads while it runs. Name and title are those of the system, and
//! its picture is what it shows by itself. One that draws with the graphics chip shows nothing here: its picture is `crates/apps/FOLDER.ppm`. chip: says that it draws, although
//! its system doesn't. small: it also runs on a Pi with 1 GB, where none can draw with the chip.

use std::io::{Seek, Write};

use luneo_beam_app::{App, CHIP, COMMANDS, DIAL, HELPER, HELPERS, Head, Parts, SECURE, SMALL, elf, write};
use luneo_beam_emu::{Emulator, Input, Roms, System};

const LICENCE: &str = "GPL-3.0-only\nCopyright (C) 2026 tangowerk\nSource and licence: https://github.com/tangowerk/luneo-beam\n";
/// Pixels, at most, and pictures until something is to be seen.
const SIDE: usize = 128;
const WAIT: usize = 150;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ([folder, version, build, program, file], more) = args.split_first_chunk().ok_or("app FOLDER VERSION BUILD PROGRAM FILE [DATA] [chip|small]")?;
    let says = |word: &str| more.iter().any(|a| a == word);
    let own = more.iter().find(|a| !["chip", "small"].contains(&a.as_str())).map(std::fs::File::open).transpose()?;
    if HELPERS.contains(&folder.as_str()) {
        let elf = std::fs::read(program)?;
        let title = format!("Helper for {folder}");
        let name = folder.to_uppercase();
        if folder == COMMANDS {
            // The shell runs it like programs that people bring (crates/process): as it is, where others have constants.
            luneo_beam_process::check(&elf)?;
            let out = write(&Parts { name: &name, title: "Commands of the shell", version, build: build.parse()?, licence: LICENCE, needs: HELPER, code: &[0; 4], constants: &elf, ..Parts::default() })?;
            println!("{folder} {version}: {} KB", out.len().div_ceil(1024));
            return Ok(std::fs::write(file, &out)?);
        }
        let parts = elf::parts(&elf, Parts { name: &name, title: &title, version, build: build.parse()?, licence: LICENCE, needs: HELPER, ..Parts::default() })?;
        let out = write(&parts)?;
        let app = App::read(&out)?;
        if !app.plan.fits_helper() {
            return Err("it is too large for the room of a helper".into());
        }
        println!("{folder} {version}: {} KB, code {}, constants {}, data {}", out.len().div_ceil(1024), app.parts.code.len(), app.parts.constants.len(), app.parts.data.len() + app.parts.zeros);
        return Ok(std::fs::write(file, &out)?);
    }
    let system = System::ALL.iter().copied().find(|s| s.folder() == folder).ok_or("there is no such system")?;
    let chip = system.about().draws || more.iter().any(|a| a == "chip");
    let (picture, picture_size) = picture(system)?;
    let elf = std::fs::read(program)?;
    let name = system.about().name.to_uppercase();
    let needs = match (chip, says("small")) {
        (true, true) => return Err("no small room for one that draws with the graphics chip".into()),
        (true, false) => CHIP,
        (false, true) => SMALL,
        (false, false) => 0,
    } | if system.may_call() { SECURE } else { 0 } | if system.has_modem() { DIAL } else { 0 };
    let parts = elf::parts(&elf, Parts { name: &name, title: system.about().title, version, build: build.parse()?, picture: &picture, picture_size, licence: LICENCE, makes_code: system.about().makes_code, needs, own: own.as_ref().map_or(Ok(0), |f| f.metadata().map(|m| m.len()))?, ..Parts::default() })?;
    let out = write(&parts)?;
    let App { parts, plan } = App::read(&out)?;
    println!(
        "{name} {version}: {} KB, code {}, constants {}, data {}, picture {}x{}, {} MB left for it{}", out.len().div_ceil(1024), parts.code.len(), parts.constants.len(), parts.data.len() + parts.zeros,
        picture_size.0, picture_size.1, (plan.made().start * luneo_beam_app::BLOCK - plan.heap) >> 20,
        if needs & SMALL != 0 { format!(", {} KB in a small room", (plan.small_end() - plan.heap) >> 10) } else { String::new() },
    );
    let mut to = std::fs::File::create(file)?;
    to.write_all(&out)?;
    if let Some(mut own) = own {
        to.seek(std::io::SeekFrom::Start(Head::read(&out)?.own_at()))?;
        std::io::copy(&mut own, &mut to)?;
    }
    Ok(())
}

/// Of its first pictures, smaller: each pixel is the mean of what was there.
fn picture(system: System) -> Result<(Vec<u8>, (u16, u16)), luneo_beam_emu::Error> {
    // What a machine shows is its ROM's, which isn't here.
    if !system.about().alone || !system.roms().is_empty() {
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
