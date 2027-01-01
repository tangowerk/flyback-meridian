//! Programs for Flyback's shell (docs/tools.md), in C or Rust: static programs for 64 bit ARM as Linux has them. A C compiler that is there already does the
//! work; here is what it has to be told, and a small curses.

use super::Result;
use crate::me;
use std::collections::hash_map::DefaultHasher;
use std::ffi::OsString;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

const CURSES: [(&str, &str); 2] = [("curses.h", include_str!("../../kit/curses.h")), ("curses.c", include_str!("../../kit/curses.c"))];
const RUST: &str = "aarch64-unknown-linux-musl";
/// The folders to begin with: `examples/hello-c`, `examples/hello-rust`.
const HELLO_C: [(&str, &str); 3] =
    [("hello.c", include_str!("../../../../examples/hello-c/hello.c")), (".gitignore", include_str!("../../../../examples/hello-c/.gitignore")), ("LICENSE", include_str!("../../../../examples/hello-c/LICENSE"))];
const HELLO_RUST: [(&str, &str); 4] = [
    ("src/main.rs", include_str!("../../../../examples/hello-rust/src/main.rs")), ("Cargo.toml", include_str!("../../../../examples/hello-rust/Cargo.toml")),
    (".gitignore", include_str!("../../../../examples/hello-rust/.gitignore")), ("LICENSE", include_str!("../../../../examples/hello-rust/LICENSE")),
];

/// A small program to begin with.
pub fn new(folder: &Path, rust: bool) -> Result<()> {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let is_right = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.len() <= 32 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
    if !is_right {
        return Err(format!("\"{name}\" is no name for a program here: small letters and digits, a letter first").into());
    }
    fs::create_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for (file, text) in if rust { &HELLO_RUST[..] } else { &HELLO_C[..] } {
        // The word greets, too: only names change.
        let text = match *file {
            "LICENSE" => text.to_string(),
            "Cargo.toml" => text.replace("name = \"hello\"", &format!("name = \"{name}\"")),
            ".gitignore" => text.replace("/hello", &format!("/{name}")),
            _ => text.replace("     hello ", &format!("     {name} ")).replace("| hello ", &format!("| {name} ")),
        };
        let file = folder.join(file.replace("hello.c", &format!("{name}.c")));
        fs::create_dir_all(file.parent().unwrap_or(folder))?;
        fs::write(file, text)?;
    }
    println!("{0} is there. Make the program for Flyback:  {1} build {0}", folder.display(), me());
    Ok(())
}

/// Whether a folder has a program and no app.
pub fn is_one(folder: &Path) -> bool {
    !folder.join("app.txt").exists() && (folder.join("Cargo.toml").is_file() || sources(folder).is_ok_and(|s| !s.is_empty()))
}

fn sources(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut all = fs::read_dir(folder)?.map(|e| Ok(e?.path())).collect::<Result<Vec<_>>>()?;
    all.retain(|p| p.extension().is_some_and(|e| e == "c"));
    all.sort();
    Ok(all)
}

pub fn build(folder: &Path, out: Option<PathBuf>) -> Result<()> {
    let whole = fs::canonicalize(folder)?;
    let name = whole.file_name().ok_or("the folder has no name")?.to_owned();
    let out = out.unwrap_or_else(|| folder.join(&name));
    if folder.join("Cargo.toml").is_file() {
        rust(folder, &out)?;
    } else {
        let mut args: Vec<OsString> = vec!["-Wall".into(), "-I".into(), folder.into(), "-o".into(), out.clone().into()];
        // Whatever else the compiler is to be told, as others have it in a makefile.
        let flags = fs::read_to_string(folder.join("flags.txt")).unwrap_or_default();
        args.extend(flags.split_whitespace().map(OsString::from));
        let sources = sources(folder)?;
        let uses = |word: &str| sources.iter().any(|s| fs::read(s).is_ok_and(|text| String::from_utf8_lossy(&text).contains(word)));
        args.extend(sources.iter().map(|s| s.clone().into()));
        if uses("curses.h>") && !flags.contains("curses") {
            args.push("-lcurses".into());
        }
        args.push("-lm".into());
        cc(args)?;
    }
    check(&out)?;
    println!("Bring it to Flyback:  scp {} flyback:/home/bin/", out.display());
    Ok(())
}

/// What Flyback would say to this file.
pub fn check(file: &Path) -> Result<()> {
    let bytes = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    flyback_process::check(&bytes).map_err(|why| format!("{}: {why}", file.display()))?;
    println!("{}: a program for Flyback's shell, {} KB", file.display(), bytes.len().div_ceil(1024));
    Ok(())
}

fn rust(folder: &Path, out: &Path) -> Result<()> {
    let libraries = Command::new("rustc").current_dir(folder).args(["--print", "target-libdir", "--target", RUST]).output().map_err(|_| "Rust isn't installed: https://rustup.rs")?;
    if !Path::new(String::from_utf8_lossy(&libraries.stdout).trim()).is_dir() {
        return Err(format!("Rust can't build for Flyback yet:  rustup target add {RUST}").into());
    }
    let meta = super::pack::metadata(folder)?;
    let target = PathBuf::from(meta["target_directory"].as_str().ok_or("cargo doesn't say where it builds")?);
    // Rust links nothing that can be anywhere for this target, so it goes where Flyback has its programs.
    let mut flags = vec!["-Clinker=rust-lld".to_string(), "-Clink-self-contained=yes".into(), "-Ctarget-feature=+crt-static".into(), "-Crelocation-model=static".into()];
    let place = flyback_process::PLACE;
    // The second one nobody reads, but it is looked for within 4 GB of the program.
    flags.extend([format!("-Clink-arg=--image-base={place:#x}"), format!("-Clink-arg=--defsym=_DYNAMIC={place:#x}")]);
    // Not a word of who has built it.
    flags.extend(std::env::var("HOME").ok().filter(|h| h.len() > 1).map(|h| format!("--remap-path-prefix={h}=/home/user")));
    let done = super::cargo(folder).args(["build", "--release", "--target", RUST]).env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f")).env("CARGO_TARGET_DIR", &target).status()?;
    if !done.success() {
        return Err("it wasn't built".into());
    }
    let programs = super::pack::programs(&meta, folder)?;
    let [program] = &programs[..] else { return Err(format!("one program is wanted, and here are {}", programs.len()).into()) };
    fs::copy(target.join(RUST).join("release").join(program), out)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Zig,
    /// With musl or glibc for Linux on ARM.
    Gcc,
    /// Whoever has set it knows what it needs.
    Own,
}

/// The first one that is there. `FLYBACK_CC` goes first: a compiler and what it always needs.
fn compiler() -> Result<(Kind, Vec<String>)> {
    if let Some((name, own)) = crate::variable("CC") {
        let words: Vec<String> = own.split_whitespace().map(String::from).collect();
        let kind = match words.first() {
            None => return Err(format!("{name} is empty").into()),
            Some(w) if w.ends_with("zig") => return Ok((Kind::Zig, words)),
            Some(w) if w.ends_with("gcc") => Kind::Gcc,
            _ => Kind::Own,
        };
        return Ok((kind, words));
    }
    let is_there = |name: &str| std::env::var_os("PATH").is_some_and(|all| std::env::split_paths(&all).any(|p| p.join(name).is_file()));
    [("zig", Kind::Zig), ("aarch64-linux-musl-gcc", Kind::Gcc), ("aarch64-linux-gnu-gcc", Kind::Gcc)].into_iter().find(|(name, _)| is_there(name)).map(|(name, kind)| (kind, vec![name.into()])).ok_or_else(|| {
        "there is no C compiler for 64 bit ARM here. One of these packages is enough: zig, or gcc-aarch64-linux-gnu (Debian, Ubuntu), aarch64-linux-gnu-gcc (Arch), gcc-aarch64-linux-gnu and its glibc (Fedora)".into()
    })
}

/// Where curses.h lies for the compiler. The same place each time, so that the compiler knows again what it has built.
fn kit() -> Result<PathBuf> {
    let mut sum = DefaultHasher::new();
    CURSES.hash(&mut sum);
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache"))).unwrap_or_else(std::env::temp_dir);
    let folder = cache.join("flyback-app").join(format!("kit-{:016x}", sum.finish()));
    if !CURSES.iter().all(|(name, text)| fs::read(folder.join(name)).is_ok_and(|t| t == text.as_bytes())) {
        fs::create_dir_all(&folder)?;
        for (name, text) in CURSES {
            // Somebody else may be reading it.
            let new = folder.join(format!("{name}.{}", std::process::id()));
            fs::write(&new, text)?;
            fs::rename(&new, folder.join(name))?;
        }
        // As others call it.
        fs::write(folder.join("ncurses.h"), "#include \"curses.h\"\n")?;
    }
    Ok(folder)
}

/// A C compiler for programs that run on Flyback, with the words of every other one: `make CC="flyback app cc"`.
pub fn cc(args: Vec<OsString>) -> Result<()> {
    let (kind, words) = compiler()?;
    let kit = kit()?;
    let is = |what: &str| args.iter().any(|a| a == what);
    let begins = |what: &str| args.iter().any(|a| a.to_string_lossy().starts_with(what));
    // Nothing is linked: then there is nothing to be said about it.
    let links = !["-c", "-S", "-E", "-M", "-MM", "-fsyntax-only"].iter().any(|a| is(a));
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]);
    if kind == Kind::Zig {
        // Zig stops programs at what C leaves open, and old ones do a lot of that.
        command.args(["cc", "-target", "aarch64-linux-musl", "-fno-sanitize=undefined"]);
    }
    command.arg("-fPIE");
    if !begins("-O") {
        command.arg("-O2");
    }
    if links {
        match kind {
            Kind::Zig => command.args(["-static", "-pie"]),
            _ => command.arg("-static-pie"),
        };
        if !begins("-g") {
            command.arg("-s");
        }
    }
    command.arg("-idirafter").arg(&kit);
    let curses = |a: &OsString| a == "-lcurses" || a == "-lncurses" || a == "-ltinfo";
    let wants = args.iter().any(curses);
    command.args(args.iter().filter(|a| !curses(a)));
    if links && wants {
        command.arg("-x").arg("c").arg(kit.join("curses.c")).args(["-x", "none"]);
    }
    let done = command.status().map_err(|e| format!("{}: {e}", words[0]))?;
    if done.success() { Ok(()) } else { Err("it wasn't built".into()) }
}
