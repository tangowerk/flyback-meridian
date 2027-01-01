//! Writes our cartridges for the Super Nintendo into a folder, to play them elsewhere: `cargo run -p luneo-beam-emu-check --example snes FOLDER`

fn main() -> std::io::Result<()> {
    let folder = std::env::args().nth(1).unwrap_or(".".into());
    for (name, data) in luneo_beam_emu_check::samples(luneo_beam_emu::System::Snes) {
        std::fs::write(std::path::Path::new(&folder).join(name), data)?;
    }
    Ok(())
}
