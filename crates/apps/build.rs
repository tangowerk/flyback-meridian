/// Linked by small.ld, which says why. For those that were in the kernel: there they had nearly all of it, too.
const SMALL: [&str; 7] = ["amiga", "c64", "nes", "pc", "player", "ringlet", "viewer"];

fn main() {
    let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    for file in std::fs::read_dir(format!("{folder}/src/bin")).unwrap() {
        let file = file.unwrap().path();
        let name = file.file_stem().unwrap().to_str().unwrap();
        // It is an error to name one that isn't built.
        if name != "probe" || std::env::var_os("CARGO_FEATURE_PROBE").is_some() {
            println!("cargo:rustc-link-arg-bin={name}=-T{folder}/{}.ld", if SMALL.contains(&name) { "small" } else { "link" });
        }
    }
    ["link.ld", "small.ld", "src/bin"].iter().for_each(|f| println!("cargo:rerun-if-changed={f}"));
}
