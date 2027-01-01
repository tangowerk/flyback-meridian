/// `FLYBACK_SONG`: an XM module to play instead of the start screen's own, `FLYBACK_SONG_CREDIT`: what the scroller says
/// about it.
fn main() {
    println!("cargo:rerun-if-env-changed=FLYBACK_SONG");
    println!("cargo:rerun-if-env-changed=FLYBACK_SONG_CREDIT");
    let (path, credit) = match std::env::var("FLYBACK_SONG") {
        Ok(path) if !path.is_empty() => (path, std::env::var("FLYBACK_SONG_CREDIT").unwrap_or("A TRACKER MODULE".into())),
        _ => ("src/digital-rendezvous.xm".into(), "DIGITAL RENDEZVOUS BY DROZERIX".into()),
    };
    println!("cargo:rerun-if-changed={path}");
    std::fs::copy(&path, format!("{}/song.xm", std::env::var("OUT_DIR").unwrap())).unwrap_or_else(|e| panic!("{path}: {e}"));
    println!("cargo:rustc-env=MUSIC_CREDIT={}", credit.trim().to_uppercase());
}
