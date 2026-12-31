//! One file of all that belongs to an app.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use luneo_beam_app::{CHIP, Head, MOST_LICENCE, Parts, SMALL, about::About, elf, write};
use luneo_beam_pictures::{Decoder, Goal};
use serde_json::Value;

use super::{Result, TARGET, cargo, is_free};

/// Of the picture in the file: 4:3, as on a TV set.
const SIZE: (usize, usize) = (128, 96);
/// Without a picture of its own an app gets the one that it shows after three seconds.
const PICTURE_AT: u32 = 150;

pub fn metadata(folder: &Path) -> Result<Value> {
    let out = cargo(folder).args(["metadata", "--format-version", "1", "--filter-platform", TARGET]).output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string().into());
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

fn text<'a>(of: &'a Value, key: &str) -> &'a str {
    of[key].as_str().unwrap_or("")
}

fn list<'a>(of: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    of[key].as_array().into_iter().flatten()
}

/// The package in this folder.
fn package<'a>(meta: &'a Value, folder: &Path) -> Result<&'a Value> {
    let file = fs::canonicalize(folder.join("Cargo.toml"))?;
    list(meta, "packages").find(|p| Path::new(text(p, "manifest_path")) == file).ok_or("Cargo.toml has no package".into())
}

/// The names of its programs.
pub fn programs(meta: &Value, folder: &Path) -> Result<Vec<String>> {
    let is_program = |t: &&Value| list(t, "kind").any(|k| k == "bin");
    Ok(list(package(meta, folder)?, "targets").filter(is_program).map(|t| text(t, "name").to_string()).collect())
}

/// Texts of licences in a folder: of the same twice, as MIT and Apache-2.0, all of them.
fn licences(folder: &Path) -> Vec<String> {
    let is_one = |name: &str| ["licen", "copying", "unlicense", "notice"].iter().any(|n| name.to_lowercase().starts_with(n));
    let mut files: Vec<PathBuf> = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && p.file_name().is_some_and(|n| is_one(&n.to_string_lossy()))).collect();
    files.sort();
    files.iter().filter_map(|f| fs::read(f).ok()).map(|t| String::from_utf8_lossy(&t).replace('\r', "").trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// What whoever passes the file on has to pass on, too: the licence of the app and those of all that is in its program. Each text once.
fn all_licences(folder: &Path, about: &About) -> Result<String> {
    let own = licences(folder);
    if own.is_empty() {
        println!("  there is no LICENSE in {}: others can't know what they may do with it", folder.display());
    }
    let mut out = format!("{} {}, {}\n\n{}\n", about.title, about.version, about.licence, own.join("\n\n"));
    if folder.join("Cargo.toml").is_file() {
        let meta = metadata(folder)?;
        let me = text(package(&meta, folder)?, "id");
        let nodes: BTreeMap<&str, &Value> = list(&meta["resolve"], "nodes").map(|n| (text(n, "id"), n)).collect();
        let (mut left, mut used) = (vec![me], Vec::new());
        while let Some(one) = left.pop() {
            if !used.contains(&one) {
                used.push(one);
                // Without what only builds and tests need.
                let linked = |d: &&Value| list(d, "dep_kinds").any(|k| k["kind"].is_null());
                left.extend(nodes.get(one).into_iter().flat_map(|n| list(n, "deps")).filter(linked).map(|d| text(d, "pkg")));
            }
        }
        let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in list(&meta, "packages").filter(|p| used.contains(&text(p, "id")) && text(p, "id") != me) {
            let name = format!("{} {} ({})", text(p, "name"), text(p, "version"), p["license"].as_str().unwrap_or("no licence is named"));
            let mut all = licences(Path::new(text(p, "manifest_path")).parent().unwrap_or(Path::new("")));
            if all.is_empty() {
                println!("  {name} brings no text of its licence");
                all.push(String::new());
            }
            all.into_iter().for_each(|t| texts.entry(t).or_default().push(name.clone()));
        }
        for (text, names) in texts {
            out += &format!("\n{}\n{}\n\n{text}\n", "=".repeat(78), names.join("\n"));
        }
    }
    if out.len() > MOST_LICENCE {
        return Err(format!("the texts of all licences are {} KB, at most {} have room", out.len() >> 10, MOST_LICENCE >> 10).into());
    }
    Ok(out)
}

/// Smaller: each pixel is the mean of what was there.
fn small(picture: &[u32], width: usize) -> Vec<u8> {
    let height = picture.len() / width;
    let part = |i: usize, all: usize, n: usize| i * all / n..((i + 1) * all).div_ceil(n);
    let mut out = Vec::new();
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            let (ys, xs) = (part(y, height, SIZE.1), part(x, width, SIZE.0));
            let n = (ys.len() * xs.len()) as u32;
            out.extend([16, 8, 0].map(|shift| (ys.clone().flat_map(|y| &picture[y * width..][xs.clone()]).map(|p| p >> shift & 0xFF).sum::<u32>() / n) as u8));
        }
    }
    out
}

pub fn write_ppm(file: &Path, picture: &[u32], width: usize) -> Result<()> {
    let mut out = format!("P6\n{width} {}\n255\n", picture.len() / width).into_bytes();
    out.extend(picture.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    Ok(fs::write(file, out)?)
}

/// `P6`, as `write_ppm` and the app itself write it.
fn read_ppm(file: &Path) -> Result<(Vec<u32>, usize)> {
    let bytes = fs::read(file)?;
    let mut lines = bytes.splitn(4, |b| *b == b'\n');
    let size = lines.nth(1).and_then(|l| std::str::from_utf8(l).ok()?.split_once(' ')?.0.parse().ok()).ok_or("not a picture")?;
    Ok((lines.nth(1).unwrap_or_default().as_chunks().0.iter().map(|[r, g, b]| u32::from_be_bytes([0, *r, *g, *b])).collect(), size))
}

/// `picture.png` in the folder of the app, or what it shows on this PC.
fn picture(folder: &Path) -> Result<Vec<u8>> {
    let file = folder.join("picture.png");
    if file.is_file() {
        let mut decoder = Decoder::new(Arc::new(fs::read(&file)?), Goal::Fine, 256 << 20)?;
        while !decoder.step() {}
        let picture = decoder.finish()?;
        if picture.width * 3 != picture.height * 4 {
            println!("  picture.png isn't 4:3 and gets narrower or wider");
        }
        return Ok(small(&picture.pixels.iter().map(|[r, g, b]| u32::from_be_bytes([0, *r, *g, *b])).collect::<Vec<_>>(), picture.width));
    }
    let to = std::env::temp_dir().join(format!("beam-app-{}", std::process::id()));
    let n = PICTURE_AT.to_string();
    let done = cargo(folder).args(["run", "--quiet", "--release", "--", "--shots"]).arg(&to).arg(&n).stdin(std::process::Stdio::null()).status()?;
    let made = read_ppm(&to.join(format!("{n}.ppm")));
    let _ = fs::remove_dir_all(&to);
    match made {
        Ok((picture, width)) if done.success() => Ok(small(&picture, width)),
        _ => Err("its picture couldn't be made: `cargo run -- --shots FOLDER 150` has to work, or there has to be a picture.png".into()),
    }
}

/// Returns where the file is. `programs`: there may only be one.
pub fn pack(folder: &Path, programs: &[PathBuf], out: Option<PathBuf>, data: Option<PathBuf>) -> Result<PathBuf> {
    let [program] = programs else { return Err(format!("an app is one program, here are {}", programs.len()).into()) };
    let said = fs::read_to_string(folder.join("app.txt")).map_err(|e| format!("app.txt: {e}"))?;
    // Remarks are for whoever reads the source.
    let said: String = said.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| format!("{l}\n")).collect();
    let about = About::read(&said).map_err(|e| format!("app.txt: {e}"))?;
    if let Some(line) = about.unknown {
        return Err(format!("app.txt: nobody knows this line: {line}").into());
    }
    if !is_free(about.name) {
        return Err(format!("app.txt: the name \"{}\" belongs to Beam, or looks like one that does", about.name).into());
    }
    let (elf, licence, picture) = (fs::read(program).map_err(|e| format!("{}: {e}", program.display()))?, all_licences(folder, &about)?, picture(folder)?);
    let mut own = data.as_ref().map(|f| fs::File::open(f).map_err(|e| format!("{}: {e}", f.display()))).transpose()?;
    let needs = if about.uses.chip { CHIP } else { 0 } | if about.small { SMALL } else { 0 };
    let parts = Parts {
        name: &about.name.to_uppercase(), title: about.title, version: about.version, build: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(), picture: &picture, picture_size: (SIZE.0 as u16, SIZE.1 as u16),
        licence: &licence, about: &said, needs, own: own.as_ref().map_or(Ok(0), |f| f.metadata().map(|m| m.len()))?, ..Parts::default()
    };
    let bytes = write(&elf::parts(&elf, parts)?)?;
    let file = out.unwrap_or_else(|| folder.join(format!("{}.app", about.name)));
    let mut to = fs::File::create(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    std::io::Write::write_all(&mut to, &bytes)?;
    if let Some(own) = &mut own {
        to.seek(SeekFrom::Start(Head::read(&bytes)?.own_at()))?;
        std::io::copy(own, &mut to)?;
    }
    Ok(file)
}
