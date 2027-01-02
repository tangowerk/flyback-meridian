//! The manual comes along, for `man` and for Stan (crates/manual).

use std::{env, fs, path::Path};

fn main() {
    let here = env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg-bins=-T{here}/link.ld");
    println!("cargo:rerun-if-changed=link.ld");
    println!("cargo:rerun-if-changed=../../site/manual");
    println!("cargo:rerun-if-changed=../../docs");
    let pages = flyback_manual::pages(Path::new("../.."));
    let books: String = pages.iter().map(|p| format!("    Book {{ name: {:?}, title: {:?}, part: {:?}, about: {:?}, text: {:?} }},\n", p.name, p.title, p.part, p.about, p.text)).collect();
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("books.rs"), format!("&[\n{books}]\n")).unwrap();
}
