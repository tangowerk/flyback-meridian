//! Updates for luneo-beam receivers.
//!
//! beam-update keygen KEYFILE [PUBFILE]              new key pair; without PUBFILE the public key is printed
//! beam-update run|install --key KEYFILE ADDRESS[:PORT] [--kernel target/kernel8.img] [--config FILE]
//!             [--start MODE] [--no-wait]
//! beam-update pack --key KEYFILE FILE [--kernel ...] [--config FILE] [--start MODE]
//!                                                   signs an update for `send` and writes it to FILE
//! beam-update send FILE ADDRESS[:PORT] [--no-wait]  installs an update that somebody else has signed
//! beam-update status ADDRESS[:PORT]                 how the receiver was started, and the build on its card
//! beam-update log ADDRESS[:PORT]                    the receiver's log, also of the start before (after a crash)
//!
//! `run` starts the kernel until the next boot. `install` writes it to the card, restarts the receiver and waits until
//! the new kernel has made itself permanent; if that one doesn't work, the old one comes back.
//! With `--start` the receiver shows this mode after power on from then on, e.g. 576i50 for SCART or 480p60 for HDMI.

use luneo_beam_proto::{Mode, PORT};
use luneo_beam_update::{Action, LOG_REQUEST, SigningKey, Update};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    if let Err(e) = run() {
        eprintln!("beam-update: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["keygen", key] => keygen(key, None),
        ["keygen", key, public] => keygen(key, Some(public)),
        ["run", ..] => send(Action::Run, &args[1..]),
        ["install", ..] => send(Action::Install, &args[1..]),
        ["pack", ..] => pack(&args[1..]),
        ["send", file, address] => send_file(file, address, true),
        ["send", file, address, "--no-wait"] => send_file(file, address, false),
        ["status", address] => {
            println!("{}", exchange(&with_port(address), &[])?);
            Ok(())
        }
        ["log", address] => {
            print!("{}", log(&with_port(address))?);
            Ok(())
        }
        _ => Err("usage: beam-update keygen KEYFILE [PUBFILE] | status ADDRESS | log ADDRESS | run|install --key KEYFILE ADDRESS [--kernel FILE] \
                  [--config FILE] [--start MODE] [--no-wait] | pack --key KEYFILE FILE [...] | send FILE ADDRESS [--no-wait]"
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
}

fn send(action: Action, args: &[String]) -> Result<()> {
    let made = make(action, args)?;
    let address = with_port(&made.target);
    // Kernels from before 2026-12-30 don't refuse it themselves.
    if made.for_qemu && !["127.", "localhost", "[::1]"].iter().any(|here| address.starts_with(here)) {
        return Err("this kernel is built for QEMU: on a Pi it finds no card. scripts/build.sh makes one for the Pi".into());
    }
    println!("{}", exchange(&address, &made.package)?);
    if action == Action::Install && made.wait { wait_for(&address, made.build) } else { Ok(()) }
}

fn pack(args: &[String]) -> Result<()> {
    let made = make(Action::Install, args)?;
    std::fs::write(&made.target, &made.package).map_err(|e| format!("{}: {e}", made.target))?;
    println!("{}: build {}, {} bytes", made.target, made.build, made.package.len());
    Ok(())
}

fn send_file(file: &str, address: &str, wait: bool) -> Result<()> {
    let package = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let build = luneo_beam_update::build(&package).ok_or_else(|| format!("{file} is no update"))?;
    let address = with_port(address);
    println!("{}", exchange(&address, &package)?);
    if wait { wait_for(&address, build) } else { Ok(()) }
}

fn make(action: Action, args: &[String]) -> Result<Made> {
    let (mut address, mut key, mut config) = (None, None, None);
    let (mut wait, mut start) = (true, None);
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
            _ if address.is_none() && !arg.starts_with('-') => address = Some(arg.clone()),
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    let target = address.ok_or("needs an address, or a file for pack")?;
    let key = read_key(&key.ok_or("needs --key")?)?;
    let kernel = std::fs::read(&kernel).map_err(|e| format!("{kernel}: {e}"))?;
    let config = config.map(std::fs::read).transpose()?.unwrap_or_default();
    let build = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let update = Update { action, build, start, kernel: &kernel, config: &config };
    let mut package = vec![0; update.package_len()];
    update.write(&key, &mut package);
    Update::open(&package, &key.verifying_key()).map_err(|e| format!("the receiver would refuse this: {e:?}"))?;
    Ok(Made { package, build, target, wait, for_qemu: luneo_beam_update::is_for_qemu(&kernel) })
}

/// Until the receiver runs this build for good, or an old one again.
fn wait_for(address: &str, build: u64) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(120);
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
            return Err(format!("the new kernel did not work, the old one is back ({state})").into());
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
    let to = address.to_socket_addrs()?.next().ok_or("unknown address")?;
    let mut stream = TcpStream::connect_timeout(&to, Duration::from_secs(3))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    stream.set_read_timeout(Some(Duration::from_secs(if package.is_empty() { 3 } else { 120 })))?;
    stream.write_all(&(package.len() as u32).to_le_bytes())?;
    stream.write_all(package)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    if !answer.starts_with("OK") {
        return Err(format!("receiver: {}", answer.trim()).into());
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
