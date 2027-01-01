//! Updates for devices with Flyback.
//!
//! `HELP` has the words.
//!
//! `run` starts the kernel until the next boot. `install` writes it to the card, restarts the receiver and waits until
//! the new kernel has made itself permanent; if that one doesn't work, the old one comes back.
//! The apps that aren't in the kernel go with it, and those that the receiver has as files already: from target/apps if there is one (scripts/apps.sh),
//! or from DIR. They come before the kernel. A receiver that is too old for that gets them after it. If an app that isn't in the kernel neither goes
//! along nor is on the card, the kernel stays here, too: the one before may have had it. With `--no-apps` it goes nevertheless.
//! With `--start` the receiver shows this mode after power on from then on, e.g. 576i50 for SCART or 480p60 for HDMI.

use flyback_package::{App, ENDING, Head};
use flyback_proto::{Mode, PORT};
use flyback_systems::System;
use flyback_update::{APPS_REQUEST, Action, LOG_REQUEST, MAX_APP, SigningKey, Update};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::me;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub const HELP: &str = "usage: {me} WORD ...

New versions and apps for a device in the network (docs/updates.md):

  send FILE ... ADDRESS    installs what somebody else has signed: the kernel
                           and the apps of a release
  status ADDRESS           how the device was started, and the build on its card
  log ADDRESS              its log, also of the start before (after a crash)
  apps                     names of the apps that aren't in the kernel

Kernels of your own:

  keygen KEYFILE [PUBFILE] a new pair of keys; without PUBFILE it prints the
                           public one
  run ADDRESS              starts target/kernel8.img until the next start
  install ADDRESS          writes it to the card, restarts the device, and waits
                           until the new one stays or the old one is back
  pack FILE                signs it for send, and writes it to FILE
  pack FILE --app NAME.app the same with an app

  --key KEYFILE            what run, install and pack sign with: they need it
  --kernel FILE            another kernel than target/kernel8.img
  --config FILE            a new config.txt for the card
  --start MODE             what it shows after power on from then on: 576i50 for
                           SCART, 480p60 for HDMI
  --apps DIR               the apps that go along, if not those in target/apps
  --no-apps                the kernel alone
  --no-wait                doesn't wait for the new version to stay

ADDRESS is what the device shows after its start; with :PORT if it isn't 24198.";

/// What it ends with.
pub fn main(args: Vec<OsString>) -> i32 {
    match run(&crate::texts(args)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}: {e}", me());
            1
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["keygen", key] => keygen(key, None),
        ["keygen", key, public] => keygen(key, Some(public)),
        ["run", ..] => send(Action::Run, &args[1..]),
        ["install", ..] => send(Action::Install, &args[1..]),
        ["pack", ..] => pack(&args[1..]),
        ["send", ref words @ ..] if words.iter().filter(|w| !w.starts_with("--")).count() > 1 => send_files(words),
        ["apps"] => {
            shipped().for_each(|a| println!("{a}"));
            Ok(())
        }
        ["status", address] => {
            println!("{}", exchange(&with_port(address), &[])?);
            Ok(())
        }
        ["log", address] => {
            print!("{}", log(&with_port(address))?);
            Ok(())
        }
        _ => Err(format!("usage: {} keygen KEYFILE [PUBFILE] | status ADDRESS | log ADDRESS | run|install --key KEYFILE ADDRESS [--kernel FILE] \
                  [--config FILE] [--start MODE] [--no-wait] [--apps DIR | --no-apps] | pack --key KEYFILE FILE [...] | send FILE ... ADDRESS [--no-wait] [--no-apps] | apps", me())
            .into()),
    }
}

fn keygen(path: &str, public: Option<&str>) -> Result<()> {
    let mut seed = [0; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut seed)?;
    // Never replaces a key: receivers that know the old one could not be updated any more.
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    writeln!(file, "{}", hex(&seed))?;
    let text = hex(SigningKey::from_bytes(&seed).verifying_key().as_bytes());
    match public {
        Some(public) => std::fs::write(public, text + "\n")?,
        None => println!("{text}"),
    }
    Ok(())
}

/// A signed package, its build, and what else was said.
struct Made {
    package: Vec<u8>,
    build: u64,
    /// The argument without a name: an address or a file.
    target: String,
    wait: bool,
    for_qemu: bool,
    apps: Vec<Packed>,
    /// Whoever says `--no-apps` knows it.
    without: bool,
}

/// An app in a package of its own.
struct Packed {
    name: String,
    package: Vec<u8>,
}

/// Built with `flyback app` as those of anybody else: a demo in a folder of its own, and the browser, which has a repository of its own (scripts/flash.sh).
const OTHERS: [&str; 2] = ["badapple", "flash"];

/// The apps that a kernel can't do without, and its helpers.
fn needed() -> impl Iterator<Item = &'static str> {
    System::ALL.iter().filter(|s| !s.is_built_in() && !s.is_extra()).map(|s| s.folder()).chain(flyback_package::HELPERS)
}

/// What comes with a kernel: these, and what it can do without.
fn shipped() -> impl Iterator<Item = &'static str> {
    needed().chain(OTHERS)
}

fn send(action: Action, args: &[String]) -> Result<()> {
    let made = make(action, args, action == Action::Install)?;
    let address = with_port(&made.target);
    // Kernels from before 2026-12-30 don't refuse it themselves.
    if made.for_qemu && !["127.", "localhost", "[::1]"].iter().any(|here| address.starts_with(here)) {
        return Err("this kernel is built for QEMU: on a Pi it finds no card. scripts/build.sh makes one for the Pi".into());
    }
    if action == Action::Run {
        println!("{}", exchange(&address, &made.package)?);
        return Ok(());
    }
    // What doesn't come with every kernel only goes to a receiver that has it.
    deliver(&address, made.apps, Some((&made.package, made.build)), made.wait, made.without, |name, there| shipped().any(|s| s == name) || there.iter().any(|t| t == name))
}

/// The apps that are `wanted`, by their names and those that are there, and the kernel with its build. `without`: also if apps are missing then.
fn deliver(address: &str, mut apps: Vec<Packed>, kernel: Option<(&[u8], u64)>, wait: bool, without: bool, wanted: impl Fn(&str, &[String]) -> bool) -> Result<()> {
    let there = there(address)?;
    if let Some(there) = there.as_ref().filter(|_| kernel.is_some()) {
        no_trap(there.apps.iter().chain(apps.iter().map(|a| &a.name)), without)?;
    }
    // Those that are on the card then. What is too large for this receiver stays here: the kernel that goes to it may take it.
    let bring = |apps: &mut Vec<Packed>, there: &There| {
        let mut all = there.apps.clone();
        apps.retain(|a| wanted(&a.name, &there.apps));
        for a in apps.extract_if(.., |a| a.package.len() <= there.most) {
            // One that is there already will do, and the receiver says what is missing.
            match exchange(address, &a.package) {
                Ok(answer) => {
                    println!("{answer}");
                    all.push(a.name);
                }
                Err(e) => eprintln!("{} is left out: {e}", a.name),
            }
        }
        all
    };
    if let Some(there) = &there {
        let all = bring(&mut apps, there);
        if kernel.is_some() {
            no_trap(all.iter(), without)?;
        }
    }
    let Some((package, build)) = kernel else {
        return match apps.first() {
            _ if there.is_none() => Err("the receiver is too old to take apps: copy them into /apps on its card".into()),
            Some(a) => Err(format!("{} is too large for the Flyback that runs there: send a newer one first", a.name).into()),
            None => Ok(()),
        };
    };
    let late = |apps: &[Packed]| apps.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", ");
    if there.is_some() && !apps.is_empty() {
        println!("too large for the Flyback that runs there: {}. The new one takes it", late(&apps));
    }
    println!("{}", exchange(address, package)?);
    // The new kernel may take them, and on trial already: one that misses what the old one had in itself doesn't stay.
    let mut brought = there.is_some();
    if wait {
        wait_for(address, build, || {
            if !brought && let Ok(Some(there)) = self::there(address) {
                bring(&mut apps, &there);
                brought = true;
            }
        })?;
    }
    // It has become permanent, and the one before never has to run with these.
    if brought && !apps.is_empty() {
        if wait && let Some(there) = self::there(address)? {
            bring(&mut apps, &there);
        }
        if !apps.is_empty() {
            println!("not sent: {}. Send it again once the new kernel runs, or copy it into /apps on the card", late(&apps));
        }
    }
    if !brought {
        match if wait { self::there(address)? } else { None } {
            Some(there) => {
                bring(&mut apps, &there);
            }
            None => println!("no apps were sent, the receiver was too old for that: send them again once the new kernel runs, or copy them into /apps on its card"),
        }
    }
    Ok(())
}

/// The new kernel has no such app itself, the one that runs now may have it: whoever updates must not lose it without a word. A demo that has no room
/// keeps nobody from an update.
fn no_trap<'a>(there: impl Iterator<Item = &'a String> + Clone, without: bool) -> Result<()> {
    let mut missing: Vec<&str> = needed().filter(|s| !there.clone().any(|t| t == s)).collect();
    missing.sort();
    if missing.is_empty() {
        return Ok(());
    }
    let missing = missing.join(", ");
    if without {
        eprintln!("not in the new kernel and not on the card: {missing}. They won't run until somebody copies their files into /apps");
        return Ok(());
    }
    Err(format!("the kernel wasn't sent, these apps aren't in it and would be missing: {missing}. scripts/apps.sh makes them, a release has them as NAME.app.update. --no-apps does without").into())
}

/// The apps that are on the receiver's card, and the longest package that it takes.
struct There {
    apps: Vec<String>,
    most: usize,
}

/// `None`: it is too old to say so.
fn there(address: &str) -> Result<Option<There>> {
    match request(address, APPS_REQUEST, &[], 20) {
        Ok(answer) => {
            let (free, apps) = flyback_update::apps(&answer).ok_or_else(|| format!("the receiver says: {answer}"))?;
            let apps: Vec<String> = apps.map(String::from).collect();
            println!("{} KB free on the card{}{}", free >> 10, if apps.is_empty() { "" } else { ", with the apps " }, apps.join(", "));
            Ok(Some(There { apps, most: flyback_update::most(&answer) }))
        }
        Err(e) if e.to_string() == "receiver: ERROR too large" => Ok(None),
        Err(e) => Err(e),
    }
}

fn pack(args: &[String]) -> Result<()> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["--key", key, file, "--app", app] | ["--key", key, "--app", app, file] | ["--app", app, "--key", key, file] = words[..] {
        let packed = pack_app(&read_key(key)?, Path::new(app))?;
        std::fs::write(file, &packed.package).map_err(|e| format!("{file}: {e}"))?;
        println!("{file}: {}, {} bytes", packed.name, packed.package.len());
        return Ok(());
    }
    let made = make(Action::Install, args, false)?;
    std::fs::write(&made.target, &made.package).map_err(|e| format!("{}: {e}", made.target))?;
    println!("{}: build {}, {} bytes", made.target, made.build, made.package.len());
    Ok(())
}

/// The file of an app, `neogeo.app` for example. One for another Flyback than this tool's isn't what anybody wants to send.
fn pack_app(key: &SigningKey, path: &Path) -> Result<Packed> {
    let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default().to_ascii_lowercase();
    let wrong = |why: &dyn std::fmt::Display| format!("{}: {why}", path.display());
    if !flyback_update::is_app(name.as_bytes()) {
        return Err(wrong(&"no name for an app").into());
    }
    let file = std::fs::read(path).map_err(|e| wrong(&e))?;
    App::read(&file).map_err(|e| wrong(&e))?;
    let build = Head::read(&file).map_err(|e| wrong(&e))?.build;
    let package = sign(key, &Update { action: Action::App, build, start: None, kernel: &file, config: name.as_bytes() })?;
    Ok(Packed { name, package })
}

fn sign(key: &SigningKey, update: &Update) -> Result<Vec<u8>> {
    let mut package = vec![0; update.package_len()];
    update.write(key, &mut package);
    Update::open(&package, &key.verifying_key()).map_err(|e| format!("the receiver would refuse this: {e:?}"))?;
    Ok(package)
}

fn send_files(words: &[&str]) -> Result<()> {
    let (flags, names): (Vec<&str>, Vec<&str>) = words.iter().partition(|w| w.starts_with("--"));
    if let Some(flag) = flags.iter().find(|f| !["--no-wait", "--no-apps"].contains(f)) {
        return Err(format!("unknown argument {flag}").into());
    }
    let (wait, without) = (!flags.contains(&"--no-wait"), flags.contains(&"--no-apps"));
    let (address, files) = names.split_last().ok_or("needs an address")?;
    let (mut apps, mut kernel) = (Vec::new(), None);
    for file in files {
        let package = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
        let build = flyback_update::build(&package).ok_or_else(|| format!("{file} is no update"))?;
        if let Some(name) = flyback_update::app(&package).map(String::from) {
            apps.push(Packed { name, package });
        } else if kernel.replace((package, build)).is_some() {
            return Err("only one kernel at a time".into());
        }
    }
    let kernel = kernel.as_ref().map(|(package, build)| (&package[..], *build));
    let address = with_port(address);
    deliver(&address, apps, kernel, wait, without, |_, _| true)
}

/// `apps`: they go with it, if nobody says anything else.
fn make(action: Action, args: &[String], apps: bool) -> Result<Made> {
    let (mut address, mut key, mut config) = (None, None, None);
    let (mut wait, mut start, mut without) = (true, None, false);
    // Without a word about them: those of scripts/apps.sh, if it was run.
    let mut folder = Some("target/apps".to_string()).filter(|d| apps && Path::new(d).is_dir());
    let mut kernel = "target/kernel8.img".to_string();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--key" => key = Some(value()?),
            "--kernel" => kernel = value()?,
            "--config" => config = Some(value()?),
            "--start" if action == Action::Install => {
                let name = value()?;
                let number = Mode::PRESETS.iter().position(|(n, _)| *n == name);
                let names = || Mode::PRESETS.map(|(n, _)| n).join(", ");
                start = Some(number.ok_or_else(|| format!("no mode {name}, there are {}", names()))? as u8);
            }
            "--no-wait" => wait = false,
            "--apps" if apps => folder = Some(value()?),
            "--no-apps" => (folder, without) = (None, true),
            _ if address.is_none() && !arg.starts_with('-') => address = Some(arg.clone()),
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    let target = address.ok_or("needs an address, or a file for pack")?;
    let key = read_key(&key.ok_or("needs --key")?)?;
    let kernel = std::fs::read(&kernel).map_err(|e| format!("{kernel}: {e}"))?;
    let config = config.map(std::fs::read).transpose()?.unwrap_or_default();
    let build = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let package = sign(&key, &Update { action, build, start, kernel: &kernel, config: &config })?;
    let mut apps = Vec::new();
    for file in folder.map(std::fs::read_dir).transpose()?.into_iter().flatten() {
        let path = file?.path();
        if path.extension().is_some_and(|e| e == ENDING) {
            // Such an app has much data of its own.
            let len = std::fs::metadata(&path)?.len();
            if len > MAX_APP as u64 {
                eprintln!("{} is left out, {} MB are too much for an update: copy it into /apps on the card, or on the disk with Flyback's files", path.display(), len >> 20);
                continue;
            }
            apps.push(pack_app(&key, &path).map_err(|e| format!("{e}. scripts/apps.sh makes them anew, --no-apps leaves them out"))?);
        }
    }
    apps.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Made { package, build, target, wait, for_qemu: flyback_update::is_for_qemu(&kernel), apps, without })
}

/// Until the receiver runs this build for good, or an old one again.
fn wait_for(address: &str, build: u64, mut on_trial: impl FnMut()) -> Result<()> {
    let mut end = Instant::now() + Duration::from_secs(120);
    let mut last = String::new();
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(500));
        // No answer while it restarts.
        let Ok(state) = exchange(address, &[]) else { continue };
        if state == format!("OK confirmed build {build}") {
            println!("build {build} works and is permanent now");
            return Ok(());
        }
        // Before the restart the answer is the same as when the old kernel is back, so only `card` counts.
        if state.starts_with("OK card ") && !last.is_empty() {
            return Err(format!("the new kernel did not stay, the old one is back ({state}). {} log {address} says why", me()).into());
        }
        if state.starts_with("OK trial ") {
            let begun = Instant::now();
            on_trial();
            end += begun.elapsed();
        }
        last = state;
    }
    Err(format!("no kernel became permanent, last answer: {last:?}").into())
}

fn with_port(address: &str) -> String {
    if address.contains(':') { address.into() } else { format!("{address}:{PORT}") }
}

/// Sends a package, or nothing to ask for the state, and returns the answer.
fn exchange(address: &str, package: &[u8]) -> Result<String> {
    request(address, package.len() as u32, package, if package.is_empty() { 3 } else { 120 })
}

/// `seconds`: how long it may take to answer. A receiver has one connection at a time: right after the last one it refuses the next.
fn request(address: &str, length: u32, package: &[u8], seconds: u64) -> Result<String> {
    use std::io::ErrorKind::{BrokenPipe, ConnectionRefused, ConnectionReset};
    let mut tries = 10;
    loop {
        let answer = ask(address, length, package, seconds);
        tries -= 1;
        // Nothing was answered, so nothing was done.
        match answer {
            Err(e) if tries > 0 && e.downcast_ref::<std::io::Error>().is_some_and(|e| [BrokenPipe, ConnectionRefused, ConnectionReset].contains(&e.kind())) => {
                std::thread::sleep(Duration::from_millis(100));
            }
            answer => return answer,
        }
    }
}

fn ask(address: &str, length: u32, package: &[u8], seconds: u64) -> Result<String> {
    let to = address.to_socket_addrs()?.next().ok_or("unknown address")?;
    let mut stream = TcpStream::connect_timeout(&to, Duration::from_secs(3))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    stream.set_read_timeout(Some(Duration::from_secs(seconds)))?;
    stream.write_all(&length.to_le_bytes())?;
    stream.write_all(package)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    if !answer.starts_with("OK") {
        let why = if answer.trim() == "ERROR wrong signature" { ": this update isn't signed with the key in update.pub on its card" } else { "" };
        return Err(format!("receiver: {}{why}", answer.trim()).into());
    }
    Ok(answer.trim().into())
}

fn log(address: &str) -> Result<String> {
    let to = address.to_socket_addrs()?.next().ok_or("unknown address")?;
    let mut stream = TcpStream::connect_timeout(&to, Duration::from_secs(3))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(&LOG_REQUEST.to_le_bytes())?;
    let mut text = Vec::new();
    stream.read_to_end(&mut text)?;
    Ok(String::from_utf8_lossy(&text).into())
}

fn read_key(path: &str) -> Result<SigningKey> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let text = text.trim().as_bytes();
    let mut seed = [0; 32];
    if text.len() != 64 {
        return Err("not a key file".into());
    }
    for (to, pair) in seed.iter_mut().zip(text.chunks(2)) {
        *to = u8::from_str_radix(std::str::from_utf8(pair)?, 16)?;
    }
    Ok(SigningKey::from_bytes(&seed))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
