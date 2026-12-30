//! Apps and kernels to receivers of all ages: what `beam-update` sends, in which order, and what it says.

use luneo_beam_app::{Parts, write};
use luneo_beam_update::{APPS_REQUEST, MAX_PACKAGE, app, build};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

fn made(name: &str, build: u64) -> Vec<u8> {
    write(&Parts { name, title: "Test", version: "1", build, picture: &[], picture_size: (0, 0), licence: "", code: &[0; 64], constants: &[], data: &[], zeros: 0, entry: 0, makes_code: false, needs: 0, own: 0 }).unwrap()
}

/// A folder with a key, a kernel and the apps.
struct Desk(PathBuf);

impl Desk {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("beam-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("apps")).unwrap();
        std::fs::write(folder.join("key"), "07".repeat(32)).unwrap();
        std::fs::write(folder.join("kernel"), [7; 1000]).unwrap();
        for app in ["neogeo", "pc", "viewer"] {
            std::fs::write(folder.join(format!("apps/{app}.app")), made(&app.to_uppercase(), 5)).unwrap();
        }
        Self(folder)
    }

    fn run(&self, line: &str) -> (bool, String) {
        let done = Command::new(env!("CARGO_BIN_EXE_beam-update")).args(line.split(' ')).current_dir(&self.0).output().unwrap();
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
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut kernels, mut last) = (0, 0);
        for mut s in listener.incoming().map_while(Result::ok) {
            let mut len = [0; 4];
            if s.read_exact(&mut len).is_err() {
                continue;
            }
            let len = u32::from_le_bytes(len);
            let answer = if len == 0 {
                format!("OK confirmed build {last}")
            } else if len == APPS_REQUEST && kernels >= knows {
                format!("OK apps free 9000000{has}")
            } else if len as usize > MAX_PACKAGE {
                "ERROR too large".into()
            } else {
                let mut package = vec![0; len as usize];
                s.read_exact(&mut package).unwrap();
                match app(&package) {
                    // As receivers from before say it.
                    Some(_) if kernels < knows => "ERROR not a package this receiver knows".into(),
                    Some(name) if full => format!("ERROR no room for {name}.app"),
                    Some(name) => {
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
    let (address, told) = receiver(0, " pc weather", false);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good, "{said}");
    // The one that no kernel has, and one that is there; not the viewer.
    assert_eq!(sent(&told), ["neogeo", "pc", "kernel"], "{said}");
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
    assert_eq!(sent(&told), ["kernel", "neogeo"], "{said}");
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
    assert_eq!(sent(&told), ["neogeo", "kernel"], "{said}");
}

#[test]
fn a_full_card_gets_the_kernel_alone() {
    let desk = Desk::new("full");
    let (address, told) = receiver(0, "", true);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good && said.contains("neogeo is left out: receiver: ERROR no room for neogeo.app"), "{said}");
    assert_eq!(sent(&told), ["kernel"]);
}

/// It would never fit into a package. The others go nevertheless.
#[test]
fn an_app_with_much_data() {
    let desk = Desk::new("much");
    std::fs::File::create(desk.0.join("apps/film.app")).unwrap().set_len(9 << 20).unwrap();
    let (address, told) = receiver(0, "", false);
    let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
    assert!(good && said.contains("film.app is left out, 9 MB are too much for an update"), "{said}");
    assert_eq!(sent(&told), ["neogeo", "kernel"]);
}

#[test]
fn packages_of_a_release() {
    let desk = Desk::new("release");
    for line in ["pack --key key beam.update --kernel kernel", "pack --key key neogeo.app.update --app apps/neogeo.app"] {
        let (good, said) = desk.run(line);
        assert!(good, "{said}");
    }
    let (address, told) = receiver(0, "", false);
    // In whatever order they are named.
    let (good, said) = desk.run(&format!("send beam.update neogeo.app.update {address}"));
    assert!(good && sent(&told) == ["neogeo", "kernel"], "{said}");
    let (good, said) = desk.run(&format!("send neogeo.app.update {address}"));
    assert!(good && sent(&told) == ["neogeo"], "{said}");
    let (good, said) = desk.run(&format!("send beam.update {address} --no-wait"));
    assert!(good && sent(&told) == ["kernel"], "{said}");
    // An app alone, to one that doesn't know them.
    let (address, told) = receiver(1, "", false);
    let (good, said) = desk.run(&format!("send neogeo.app.update {address}"));
    assert!(!good && said.contains("too old") && sent(&told).is_empty(), "{said}");
    let (_, names) = desk.run("apps");
    assert_eq!(names, "neogeo\n");
}

#[test]
fn apps_that_no_kernel_would_take() {
    let desk = Desk::new("wrong");
    let (address, told) = receiver(0, "", false);
    let file: &Path = &desk.0.join("apps/pc.app");
    let good = std::fs::read(file).unwrap();
    let mut other = good.clone();
    other[8] = 0;
    for (bad, why) in [(&other[..], "too old for this Beam"), (&good[..good.len() - 1], "damaged"), (b"", "not an app")] {
        std::fs::write(file, bad).unwrap();
        let (good, said) = desk.run(&format!("install --key key --kernel kernel --apps apps {address}"));
        assert!(!good && said.contains(why) && said.contains("--no-apps") && sent(&told).is_empty(), "{said}");
    }
}
