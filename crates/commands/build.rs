//! The manual comes along, for `ask`: Stan looks things up there instead of guessing.

use std::{env, fmt::Write, fs, path::Path};

/// Where the chapters are, and without them what says the most.
const MANUAL: &str = "../../site/manual";
const DOCS: [&str; 12] = ["shell", "games", "storage", "network", "controller", "screen", "programs", "classics", "get", "install", "updates", "stories"];

fn main() {
    let here = env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg-bins=-T{here}/link.ld");
    println!("cargo:rerun-if-changed=link.ld");
    println!("cargo:rerun-if-changed={MANUAL}");
    let mut all: Vec<_> = fs::read_dir(MANUAL).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "md")).collect();
    if all.is_empty() {
        all = DOCS.iter().map(|name| Path::new("../../docs").join(format!("{name}.md"))).collect();
    }
    // The same from every computer.
    all.sort();
    let mut books = String::from("&[\n");
    for path in all {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.file_stem().unwrap().to_str().unwrap();
        writeln!(books, "    ({name:?}, {:?}),", shorter(&fs::read_to_string(&path).unwrap())).unwrap();
    }
    books += "]\n";
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("books.rs"), books).unwrap();
}

/// Without pictures and where links lead: nobody can go there from here.
fn shorter(text: &str) -> String {
    let mut all = String::new();
    for line in text.lines().filter(|l| !l.starts_with("![") && !l.starts_with('<')) {
        let mut rest = line;
        while let Some((before, behind)) = rest.split_once("](") {
            let Some((_, after)) = behind.split_once(')') else { break };
            let (start, words) = before.rsplit_once('[').unwrap_or((before, ""));
            all += start;
            all += words;
            rest = after;
        }
        all += rest;
        all.push('\n');
    }
    all
}
