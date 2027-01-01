//! `sign_app SEED FILE NAME BUILD PACKAGE`: an app in a package as it is, also one that `flyback update` wouldn't take. For tests; the key's file has the seed.

use luneo_beam_update::{Action, SigningKey, Update};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [seed, file, name, build, package] = &args[..] else { return Err("sign_app SEED FILE NAME BUILD PACKAGE".into()) };
    // As a public key is written.
    let key = SigningKey::from_bytes(&luneo_beam_update::public_key(&std::fs::read(seed)?).ok_or("no key")?);
    let file = std::fs::read(file)?;
    let update = Update { action: Action::App, build: build.parse()?, start: None, kernel: &file, config: name.as_bytes() };
    let mut out = vec![0; update.package_len()];
    update.write(&key, &mut out);
    Ok(std::fs::write(package, out)?)
}
