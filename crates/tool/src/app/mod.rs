//! Apps for Flyback by anybody (docs/apps.md): a folder to begin with, the program for the Pi, the file, and a look at a file.
//!
//! `HELP` has the words.

mod pack;
mod program;
mod trial;

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use flyback_package::{App, BLOCK, Head, SMALL, about::{self, About}};

use crate::me;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const TARGET: &str = "aarch64-unknown-none";
const LINK: &str = include_str!("../../../flyback-app/link.ld");
/// The folder to begin with: `examples/hello-app`.
const HELLO: [(&str, &str); 5] = [
    ("Cargo.toml", include_str!("../../../../examples/hello-app/Cargo.toml")), ("app.txt", include_str!("../../../../examples/hello-app/app.txt")),
    ("src/main.rs", include_str!("../../../../examples/hello-app/src/main.rs")), (".gitignore", include_str!("../../../../examples/hello-app/.gitignore")),
    ("LICENSE", include_str!("../../../../examples/hello-app/LICENSE")),
];

pub const HELP: &str = "usage: {me} WORD ...

Apps for Flyback, and programs for its shell (docs/apps.md, docs/tools.md):

  new FOLDER            a small app to begin with, called like the folder
  new --c FOLDER        a program for the shell instead, in C; --rust: in Rust
  build [FOLDER]        makes the file for the Pi: NAME.app, or NAME
  check FILE            what Flyback thinks of a file. With qemu-aarch64 an app is
                        started, too
  pack FOLDER PROGRAM   makes an app of what something else has built: an ELF file,
                        linked with link.ld
  link                  prints link.ld
  cc ...                a C compiler for the shell's programs, with the words of
                        every other one: make CC=\"{me} cc\"

  --out FILE            build, pack: another name for what is made
  --data FILE           build, pack: a file of any size behind the program, which
                        the app reads in pieces
  --shots FOLDER N,N    check: writes these of its pictures
  --local KIT           new: takes the crate flyback-app from this folder and not
                        from the release: crates/flyback-app of Flyback's source

Apps need Rust, programs in C a compiler for ARM; FLYBACK_CC names another one.";

/// What it ends with.
pub fn main(args: Vec<OsString>) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{}: {why}", me());
            1
        }
    }
}

fn run(args: Vec<OsString>) -> Result<()> {
    if args.first().is_some_and(|a| a == "cc") {
        return program::cc(args.into_iter().skip(1).collect());
    }
    let mut args = crate::texts(args);
    let mut take = |name: &str, n: usize| -> Result<Option<Vec<String>>> {
        let Some(at) = args.iter().position(|a| a == name) else { return Ok(None) };
        if args.len() < at + 1 + n {
            return Err(format!("{name}: something is missing behind it").into());
        }
        Ok(Some(args.drain(at..at + 1 + n).skip(1).collect()))
    };
    let (out, data, shots, local) = (take("--out", 1)?, take("--data", 1)?, take("--shots", 2)?, take("--local", 1)?);
    let path = |of: &Option<Vec<String>>| of.as_ref().map(|v| PathBuf::from(&v[0]));
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new", how @ ("--c" | "--rust"), folder] => program::new(Path::new(folder), how == "--rust"),
        ["new", folder] => new(Path::new(folder), path(&local)),
        ["build"] => build(Path::new("."), path(&out), path(&data)),
        ["build", folder] => build(Path::new(folder), path(&out), path(&data)),
        ["pack", folder, program] => pack::pack(Path::new(folder), &[Path::new(program).into()], path(&out), path(&data)).map(drop),
        ["link"] => {
            print!("{LINK}");
            Ok(())
        }
        ["check", file] => check(Path::new(file), shots),
        _ => Err(format!("usage: {} new [--c|--rust] FOLDER | build [FOLDER] [--out FILE] [--data FILE] | pack FOLDER PROGRAM [--out FILE] [--data FILE] | link | \
                          check FILE [--shots FOLDER N,N,...] | cc ...", me()).into()),
    }
}

/// Names of all that Flyback brings: nobody else's app can be called so.
fn ours() -> impl Iterator<Item = &'static str> {
    flyback_systems::System::ALL.iter().flat_map(|s| [s.folder(), s.about().name])
}

fn is_free(name: &str) -> bool {
    about::is_free(name, ours().map(str::to_lowercase).collect::<Vec<_>>().iter().map(String::as_str))
}

fn new(folder: &Path, local: Option<PathBuf>) -> Result<()> {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let hello = HELLO[1].1;
    let text = hello.replace("name: hello", &format!("name: {name}"));
    if About::read(&text).is_err() {
        return Err(format!("\"{name}\" can't be the name of an app: at most {} small letters and digits, a letter first", about::MOST_NAME).into());
    }
    if !is_free(&name) {
        return Err(format!("the name \"{name}\" belongs to Flyback, or looks like one that does").into());
    }
    fs::create_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    fs::create_dir(folder.join("src"))?;
    for (file, text) in HELLO {
        let mut text = text.replace("name: hello", &format!("name: {name}")).replace("name = \"hello\"", &format!("name = \"{name}\""));
        if let (Some(local), "Cargo.toml") = (&local, file) {
            // To try a change of flyback-app itself.
            let line = text.lines().find(|l| l.starts_with("flyback-app = ")).ok_or("no flyback-app in the template")?.to_string();
            text = text.replace(&line, &format!("flyback-app = {{ path = {:?} }}", fs::canonicalize(local)?));
        }
        fs::write(folder.join(file), text)?;
    }
    println!("{0} is there. Try it on this PC:  cd {0} && cargo run\nMake the file for the Pi:         {1} build {0}", folder.display(), me());
    Ok(())
}

/// Runs cargo in the folder of the app.
fn cargo(folder: &Path) -> Command {
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()));
    cargo.current_dir(folder);
    cargo
}

fn build(folder: &Path, out: Option<PathBuf>, data: Option<PathBuf>) -> Result<()> {
    if data.is_none() && program::is_one(folder) {
        return program::build(folder, out);
    }
    if !folder.join("app.txt").is_file() || !folder.join("Cargo.toml").is_file() {
        return Err(format!("{}: not the folder of an app or a program ({} new makes one)", folder.display(), me()).into());
    }
    let libraries = Command::new("rustc").current_dir(folder).args(["--print", "target-libdir", "--target", TARGET]).output().map_err(|_| "Rust isn't installed: https://rustup.rs")?;
    if !Path::new(String::from_utf8_lossy(&libraries.stdout).trim()).is_dir() {
        return Err(format!("Rust can't build for the Pi yet:  rustup target add {TARGET}").into());
    }
    let meta = pack::metadata(folder)?;
    let target = PathBuf::from(meta["target_directory"].as_str().ok_or("cargo doesn't say where it builds")?);
    fs::create_dir_all(&target)?;
    let link = target.join("flyback-app.ld");
    fs::write(&link, LINK)?;
    // Not a word of who has built it, and where.
    let root = fs::canonicalize(folder)?;
    let home = std::env::var("HOME").ok().filter(|h| h.len() > 1);
    let mut names = Vec::from_iter(home.map(|h| (h, "/home/user".to_string())));
    // A library may lie beside the app, outside of home.
    for package in meta["packages"].as_array().into_iter().flatten() {
        let folder = package["manifest_path"].as_str().and_then(|p| Path::new(p).parent()).ok_or("cargo doesn't say where a library is")?;
        names.push((folder.display().to_string(), format!("/{}", package["name"].as_str().unwrap_or_default())));
    }
    names.push((root.display().to_string(), "/app".into()));
    // Of several that fit the last one counts.
    names.sort_by_key(|(folder, _)| folder.len());
    let mut flags = vec!["-Ctarget-cpu=cortex-a72".to_string(), "-Ctarget-feature=-aes,-sha2".into(), format!("-Clink-arg=-T{}", link.display())];
    flags.extend(names.iter().map(|(folder, name)| format!("--remap-path-prefix={folder}={name}")));
    flags.extend(crate::variable("APP_RUSTFLAGS").iter().flat_map(|(_, f)| f.split_whitespace()).map(String::from));
    // The first of these that is set is the only one that counts.
    let done = cargo(folder).args(["build", "--release", "--target", TARGET]).env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f")).env("CARGO_TARGET_DIR", &target).status()?;
    if !done.success() {
        return Err("it wasn't built".into());
    }
    let programs = pack::programs(&meta, folder)?.into_iter().map(|p| target.join(TARGET).join("release").join(p)).collect::<Vec<_>>();
    let file = pack::pack(folder, &programs, out, data)?;
    check(&file, None)
}

fn check(file: &Path, shots: Option<Vec<String>>) -> Result<()> {
    let bytes = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if flyback_process::is_program(&bytes) {
        return program::check(file);
    }
    let head = Head::read(&bytes)?;
    let App { parts, plan } = App::read(&bytes)?;
    let kb = |n: usize| n.div_ceil(1024);
    println!("{}: {} {} ({}), {} KB", file.display(), parts.title, parts.version, head.name.to_lowercase(), kb(bytes.len()));
    println!("  code {} KB, constants {} KB, data {} KB, picture {}x{}, licences {} KB", kb(parts.code.len()), kb(parts.constants.len()), kb(parts.data.len() + parts.zeros), parts.picture_size.0, parts.picture_size.1, kb(parts.licence.len()));
    if parts.own > 0 {
        println!("  data of its own: {} KB", parts.own.div_ceil(1024));
    }
    let end = if parts.needs & SMALL != 0 { plan.small_end() } else { plan.made().start * BLOCK };
    println!("  memory left for it: {} MB{}", (end - plan.heap) >> 20, if parts.needs & SMALL != 0 { ", of 32 on any Pi 4" } else { ", on a Pi with 2 GB or more" });
    if parts.about.is_empty() {
        println!("  it says nothing about itself: Flyback only knows it if it is one of its own");
    } else {
        let about = About::read(parts.about).map_err(|e| e.to_string())?;
        println!("  by {}, {}{}{}", about.author, about.licence, if about.source.is_empty() { "" } else { ", " }, about.source);
        let uses = [(about.uses.files, "your files"), (about.uses.internet, "the internet"), (about.uses.chip, "the graphics chip"), (about.uses.give, "to hand over files that it has loaded, each if you say yes"), (about.uses.colours, "the shell's colours")];
        let uses: Vec<&str> = uses.iter().filter(|u| u.0).map(|u| u.1).collect();
        println!("  wants: {}", if uses.is_empty() { "nothing but its own folder".into() } else { uses.join(", ") });
        if about.words {
            println!("  takes words behind its name{}", if about.opens.is_empty() { String::new() } else { format!(", and opens links: {}", about.opens.join(" ")) });
        }
    }
    let (folder, numbers) = match &shots {
        Some(shots) => (Some(PathBuf::from(&shots[0])), shots[1].split(',').map(str::parse).collect::<std::result::Result<Vec<u32>, _>>().map_err(|_| "which pictures? 1,50 for example")?),
        None => (None, vec![1, 50]),
    };
    if !trial::is_there() {
        println!("  not tried: there is no qemu-aarch64 here (package qemu-user)");
        return shots.map_or(Ok(()), |_| Err("without it there are no pictures".into()));
    }
    let ran = trial::run(&parts, &plan, &numbers)?;
    for (n, width, picture) in &ran.pictures {
        if let Some(folder) = &folder {
            fs::create_dir_all(folder)?;
            pack::write_ppm(&folder.join(format!("{n}.ppm")), picture, *width)?;
        }
    }
    println!("  tried as on a Pi: it starts, and made {} pictures{}{}", ran.count, if ran.waits { ", with nobody to answer what it asks for" } else { "" }, if ran.over { ", then it ended itself" } else { "" });
    Ok(())
}
