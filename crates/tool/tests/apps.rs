//! Apps and kernels to receivers of all ages: what `flyback update` sends, in which order, and what it says.

use flyback_package::{Parts, write};
use flyback_update::{APPS_REQUEST, MAX_BEFORE, MAX_PACKAGE, app, build};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

/// All that come with a kernel.
const SHIPPED: [&str; 20] = ["a2600", "amiga", "badapple", "c64", "commands", "flash", "https", "mac", "md", "neogeo", "nes", "pc", "player", "radio", "ringlet", "snes", "spectrum", "vectrex", "viewer", "weather"];
/// These, and then the kernel.
const ALL: [&str; 21] = ["a2600", "amiga", "badapple", "c64", "commands", "flash", "https", "mac", "md", "neogeo", "nes", "pc", "player", "radio", "ringlet", "snes", "spectrum", "vectrex", "viewer", "weather", "kernel"];

fn made(name: &str, build: u64) -> Vec<u8> {
    write(&Parts { name, title: "Test", version: "1", build, picture: &[], picture_size: (0, 0), licence: "", about: "", code: &[0; 64], constants: &[], data: &[], zeros: 0, entry: 0, makes_code: false, needs: 0, own: 0 }).unwrap()
}

/// A folder with a key, a kernel and the apps.
struct Desk(PathBuf);

impl Desk {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("flyback-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("apps")).unwrap();
        std::fs::write(folder.join("key"), "07".repeat(32)).unwrap();
        std::fs::write(folder.join("kernel"), [7; 1000]).unwrap();
        for app in ["a2600", "amiga", "badapple", "c64", "commands", "flash", "https", "mac", "md", "meridian", "neogeo", "nes", "pc", "player", "radio", "ringlet", "snes", "spectrum", "vectrex", "viewer", "weather"] {
            std::fs::write(folder.join(format!("apps/{app}.app")), made(&app.to_uppercase(), 5)).unwrap();
        }
        Self(folder)
    }

    fn run(&self, line: &str) -> (bool, String) {
        let done = Command::new(env!("CARGO_BIN_EXE_flyback")).arg("update").args(line.split(' ')).current_dir(&self.0).output().unwrap();
        (done.status.success(), String::from_utf8_lossy(&[done.stdout, done.stderr].concat()).into())
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A receiver: `knows` from when on it takes apps, `has` which ones are there. What it was sent, one after the other.
fn receiver(knows: usize, has: &'static str, full: bool) -> (String, mpsc::Receiver<String>) {
    receiver_that(false, knows, has, full)
}

/// `waits`: its new kernel stays on trial until it has the app of the NES.
fn receiver_that(waits: bool, knows: usize, has: &'static str, full: bool) -> (String, mpsc::Receiver<String>) {
    receiver_of(0, waits, knows, has, full)
}

/// `large`: from this kernel on it takes large apps, and says so. The ones before neither do nor say it.
fn receiver_of(large: usize, waits: bool, knows: usize, has: &'static str, full: bool) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut kernels, mut last, mut has_come) = (0, 0, false);
        for mut s in listener.incoming().map_while(Result::ok) {
            let mut len = [0; 4];
            if s.read_exact(&mut len).is_err() {
                continue;
            }
            let len = u32::from_le_bytes(len);
            let answer = if len == 0 && (waits && kernels > 0 && !has_come) {
                format!("OK trial build {last}")
            } else if len == 0 {
                format!("OK confirmed build {last}")
            } else if len == APPS_REQUEST && kernels >= knows {
                let most = if kernels >= large { format!(" most={MAX_PACKAGE}") } else { String::new() };
                format!("OK apps free 9000000{most}{has}")
            } else if len as usize > if kernels >= large { MAX_PACKAGE } else { MAX_BEFORE } {
                "ERROR too large".into()
            } else {
                let mut package = vec![0; len as usize];
                s.read_exact(&mut package).unwrap();
                match app(&package) {
                    // As receivers from before say it.
                    Some(_) if kernels < knows => "ERROR not a package this receiver knows".into(),
                    Some(name) if full => format!("ERROR no room for {name}.app"),
                    Some(name) => {
                        has_come |= name == "nes";
                        let _ = tell.send(name.to_string());
                        format!("OK {name}.app is on the card")
                    }
                    None => {
                        let _ = tell.send("kernel".into());
                        (kernels, last) = (kernels + 1, build(&package).unwrap());
                        "OK installed, starting it on trial".into()
                    }
                }
            };
            let _ = s.write_all(format!("{answer}\n").as_bytes());
            let _ = s.shutdown(Shutdown::Write);
        }
    });
    (address, told)
}

fn sent(told: &mpsc::Receiver<String>) -> Vec<String> {
    told.try_iter().collect()
}

#[test]
fn apps_come_before_the_kernel() {
    let desk = Desk::new("before");
    let (address, told) = receiver(0, " meridian pc", false);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good, "{said}");
    // Those that come with each, and one that is there.
    assert_eq!(sent(&told), ["a2600", "amiga", "badapple", "c64", "commands", "flash", "https", "mac", "md", "meridian", "neogeo", "nes", "pc", "player", "radio", "ringlet", "snes", "spectrum", "vectrex", "viewer", "weather", "kernel"], "{said}");
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --no-apps {address}"));
    assert!(good && sent(&told) == ["kernel"], "{said}");
    // Until the next start only a kernel is wanted.
    let (good, said) = desk.run(&format!("run --key key --kernel kernel {address}"));
    assert!(good && sent(&told) == ["kernel"], "{said}");
}

#[test]
fn an_old_receiver_gets_them_after_it() {
    let desk = Desk::new("old");
    let (address, told) = receiver(1, "", false);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good, "{said}");
    assert_eq!(sent(&told), ["kernel", "a2600", "amiga", "badapple", "c64", "commands", "flash", "https", "mac", "md", "neogeo", "nes", "pc", "player", "radio", "ringlet", "snes", "spectrum", "vectrex", "viewer", "weather"], "{said}");
    // Its new kernel only stays with them: they come while it is on trial, and once.
    let (address, told) = receiver_that(true, 1, "", false);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good, "{said}");
    assert_eq!(sent(&told), ["kernel", "a2600", "amiga", "badapple", "c64", "commands", "flash", "https", "mac", "md", "neogeo", "nes", "pc", "player", "radio", "ringlet", "snes", "spectrum", "vectrex", "viewer", "weather"], "{said}");
    // Nobody waits for it: then that is said.
    let (address, told) = receiver(9, "", false);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address} --no-wait"));
    assert!(good && said.contains("too old") && sent(&told) == ["kernel"], "{said}");
}

/// It hangs up on whoever comes too soon after the last one.
#[test]
fn a_receiver_that_is_not_ready_yet() {
    let desk = Desk::new("reset");
    let (inner, told) = receiver(0, "", false);
    let front = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = front.local_addr().unwrap();
    std::thread::spawn(move || {
        for (n, s) in front.incoming().map_while(Result::ok).enumerate() {
            // Closed with something unread: the other side sees a reset.
            if n % 3 != 2 {
                let _ = s.peek(&mut [0; 4]);
                continue;
            }
            let to = std::net::TcpStream::connect(&inner).unwrap();
            let (mut a, mut b) = (s.try_clone().unwrap(), to.try_clone().unwrap());
            std::thread::spawn(move || std::io::copy(&mut a, &mut b));
            let _ = std::io::copy(&mut &to, &mut &s);
            let _ = s.shutdown(Shutdown::Write);
        }
    });
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good, "{said}");
    assert_eq!(sent(&told), ALL, "{said}");
}

/// Nobody loses an app that was in the kernel before.
#[test]
fn a_kernel_without_its_apps_stays_here() {
    let desk = Desk::new("trap");
    // No room for one that the card doesn't have.
    let (address, told) = receiver(0, " pc radio", true);
    let install = format!("install --key key --kernel kernel --apps apps {address}");
    let (good, said) = desk.run(&install);
    assert!(!good && said.contains("neogeo is left out: receiver: ERROR no room for neogeo.app") && said.contains("would be missing: a2600, amiga, c64, commands, https, mac, md, neogeo, nes, player, ringlet, snes, spectrum, vectrex, viewer, weather."), "{said}");
    assert!(sent(&told).is_empty());
    let (good, said) = desk.run(&install.replace("--apps apps", "--no-apps"));
    assert!(good && sent(&told) == ["kernel"] && said.contains("not on the card: a2600, amiga, c64, commands, https, mac, md, neogeo, nes, player, ringlet, snes, spectrum, vectrex, viewer, weather. They won't run"), "{said}");
    // An older file of each is there: it still runs.
    let (address, told) = receiver(0, " a2600 amiga badapple c64 commands https mac md neogeo nes pc player radio ringlet snes spectrum vectrex viewer weather", true);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good && sent(&told) == ["kernel"], "{said}");
    // Nothing goes along at all, or not all of them: that is known before anything is sent.
    std::fs::remove_file(desk.0.join("apps/pc.app")).unwrap();
    let (address, told) = receiver(0, "", false);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(!good && sent(&told).is_empty() && said.contains("would be missing: pc."), "{said}");
    let (good, said) = desk.run(&format!("install --key key --kernel kernel {address}"));
    assert!(!good && sent(&told).is_empty() && said.contains("--no-apps does without"), "{said}");
}

/// It would never fit into a package. The others go nevertheless.
#[test]
fn an_app_with_much_data() {
    let desk = Desk::new("much");
    std::fs::File::create(desk.0.join("apps/film.app")).unwrap().set_len(16 << 20).unwrap();
    let (address, told) = receiver(0, "", false);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good && said.contains("film.app is left out, 16 MB are too much for an update"), "{said}");
    assert_eq!(sent(&told), ALL);
}

/// Receivers up to 0.3.0 take no app as large as the browser. They get all others, the kernel, and then it.
#[test]
fn an_app_too_large_for_an_old_receiver() {
    let desk = Desk::new("large");
    let mut flash = made("FLASH", 5);
    let code = vec![0; 9 << 20];
    flash = write(&Parts { code: &code, ..flyback_package::App::read(&flash).unwrap().parts }).unwrap();
    std::fs::write(desk.0.join("apps/flash.app"), &flash).unwrap();
    let late: Vec<&str> = ALL.iter().copied().filter(|a| *a != "flash").chain(["flash"]).collect();
    let install = |address: &str| format!("install --key key --kernel kernel --apps apps {address}");
    let (address, told) = receiver_of(1, false, 0, "", false);
    let (good, said) = desk.run(&install(&address));
    assert!(good && sent(&told) == late && said.contains("too large for the Flyback that runs there: flash. The new one takes it") && !said.contains("left out") && !said.contains("not sent"), "{said}");
    // The new one doesn't, either: an older kernel was sent.
    let (address, told) = receiver_of(9, false, 0, "", false);
    let (good, said) = desk.run(&install(&address));
    assert!(good && sent(&told) == late[..late.len() - 1] && said.contains("not sent: flash. Send it again"), "{said}");
    // Nobody waits for the new one.
    let (address, told) = receiver_of(1, false, 0, "", false);
    let (good, said) = desk.run(&format!("{} --no-wait", install(&address)));
    assert!(good && sent(&told) == late[..late.len() - 1] && said.contains("not sent: flash. Send it again"), "{said}");
    // One that takes it has it before the kernel, as all others.
    let (address, told) = receiver(0, "", false);
    let (good, said) = desk.run(&install(&address));
    assert!(good && sent(&told) == ALL && !said.contains("too large"), "{said}");
    // And alone.
    let (good, said) = desk.run("pack --key key flash.app.update --app apps/flash.app");
    assert!(good, "{said}");
    let (address, told) = receiver_of(1, false, 0, "", false);
    let (good, said) = desk.run(&format!("send flash.app.update {address}"));
    assert!(!good && sent(&told).is_empty() && said.contains("flash is too large for the Flyback that runs there: send a newer one first"), "{said}");
}

#[test]
fn packages_of_a_release() {
    let desk = Desk::new("release");
    let lines = SHIPPED.map(|a| format!("pack --key key {a}.app.update --app apps/{a}.app"));
    for line in lines.iter().map(String::as_str).chain(["pack --key key beam.update --kernel kernel"]) {
        let (good, said) = desk.run(line);
        assert!(good, "{said}");
    }
    let (address, told) = receiver(0, "", false);
    // In whatever order they are named.
    let apps = SHIPPED.map(|a| format!("{a}.app.update")).join(" ");
    let (good, said) = desk.run(&format!("send beam.update {apps} {address}"));
    assert!(good && sent(&told) == ALL, "{said}");
    let (good, said) = desk.run(&format!("send neogeo.app.update {address}"));
    assert!(good && sent(&told) == ["neogeo"], "{said}");
    // The kernel alone would leave somebody without them.
    let (good, said) = desk.run(&format!("send beam.update {address} --no-wait"));
    assert!(!good && said.contains("would be missing: a2600, amiga, c64, commands, https, mac, md, neogeo, nes, pc, player, radio, ringlet, snes, spectrum, vectrex, viewer, weather.") && sent(&told).is_empty(), "{said}");
    let (good, said) = desk.run(&format!("send beam.update {address} --no-wait --no-apps"));
    assert!(good && sent(&told) == ["kernel"], "{said}");
    let (address, told) = receiver(0, " a2600 amiga badapple c64 commands https mac md neogeo nes pc player radio ringlet snes spectrum vectrex viewer weather", false);
    let (good, said) = desk.run(&format!("send beam.update {address}"));
    assert!(good && sent(&told) == ["kernel"], "{said}");
    // An app alone, to one that doesn't know them.
    let (address, told) = receiver(1, "", false);
    let (good, said) = desk.run(&format!("send neogeo.app.update {address}"));
    assert!(!good && said.contains("too old") && sent(&told).is_empty(), "{said}");
    let (_, names) = desk.run("apps");
    let mut names: Vec<&str> = names.lines().collect();
    names.sort();
    assert_eq!(names, SHIPPED);
}

#[test]
fn apps_that_no_kernel_would_take() {
    let desk = Desk::new("wrong");
    let (address, told) = receiver(0, "", false);
    let file: &Path = &desk.0.join("apps/pc.app");
    let good = std::fs::read(file).unwrap();
    let mut other = good.clone();
    other[8] = 0;
    for (bad, why) in [(&other[..], "too old for this Flyback"), (&good[..good.len() - 1], "damaged"), (b"", "not an app")] {
        std::fs::write(file, bad).unwrap();
        let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
        assert!(!good && said.contains(why) && said.contains("--no-apps") && sent(&told).is_empty(), "{said}");
    }
}
