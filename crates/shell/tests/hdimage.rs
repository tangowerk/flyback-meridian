//! `hdimage`: from a game's folder or .zip to a PC that starts from the disk, with a DOS of our own (`dos.asm`), which shows AUTOEXEC.BAT.

mod common;
#[path = "common/pack.rs"]
mod pack;

use common::{Desk, Fake};
use luneo_beam_files::image::{Head, Old, SECTOR, Tree, entries, partition};
use luneo_beam_home::Kind;
use luneo_beam_pc::{Asked, Config, Pc};
use pack::zip;
use std::process::Command;

const AUTO: &str = "@ECHO OFF\r\nSET BLASTER=A220 I7 D1\r\n\x1Aold rest";

fn head(name: &[u8; 11], attributes: u8) -> Head {
    Head { name: *name, attributes, time: [0x5D9E, 0x4000] }
}

/// All of a disk whose files are here.
fn whole(tree: &mut Tree<Vec<u8>>, old: &Old, size: Option<u64>) -> Vec<u8> {
    let shape = tree.lay(size, 1 << 20).unwrap();
    let mut out = tree.begin(&shape, old, 7, b"SYSTEM     ");
    for i in 1..tree.nodes.len() {
        out.extend(tree.nodes[i].what.clone().unwrap_or_else(|| tree.folder(i)));
        let clusters = out.len() - tree.begin(&shape, old, 7, b"SYSTEM     ").len();
        out.resize(out.len() - clusters + clusters.next_multiple_of(shape.cluster()), 0);
    }
    out.resize(shape.size() as usize, 0);
    out
}

/// The disk with DOS that a person has. The file that comes first has to come first again.
fn system() -> Vec<u8> {
    let parts = include_bytes!("dos.bin");
    let old = Old::new(parts[..SECTOR].to_vec(), parts[SECTOR..2 * SECTOR].to_vec(), 0).unwrap();
    let mut tree = Tree::default();
    let mut file = |folder, name, attributes, data: &[u8]| tree.add(folder, head(name, attributes), data.len() as u32, Some(data.to_vec()));
    file(0, b"KERNEL  SYS", 7, &parts[2 * SECTOR..]);
    file(0, b"FDCONFIGSYS", 0x20, b"FILES=40\r\nshell=C:\\COMMAND.COM C:\\ /E:1024 /p=C:\\AUTOEXEC.BAT\r\n");
    file(0, b"AUTOEXECBAT", 0x20, AUTO.as_bytes());
    let folder = tree.add(0, head(b"DOS        ", 0x10), 0, None);
    tree.add(folder, head(b"MEM     EXE", 0x20), 5000, Some(vec![0x4D; 5000]));
    whole(&mut tree, &old, None)
}

fn world() -> Fake {
    let mut w = Fake::new();
    for folder in ["/roms", "/roms/pc", "/home/Cave", "/home/Cave/save", "/home/Cave/Level Data"] {
        w.put(folder, Kind::Folder, b"");
    }
    w.put("/roms/pc/dos.img", Kind::File, &system());
    w.put("/home/Cave/cave.exe", Kind::File, &[0x5A; 70_000]);
    w.put("/home/Cave/SETUP.EXE", Kind::File, b"MZ");
    w.put("/home/Cave/.trash", Kind::File, b"no");
    w.put("/home/Cave/Read me first.txt", Kind::File, b"hello");
    w.put("/home/Cave/Read me later.txt", Kind::File, b"later");
    w.put("/home/Cave/Level Data/map1.dat", Kind::File, &(0..100_000u32).flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>());
    w.put("/home/Cave/Level Data/empty", Kind::File, b"");
    w
}

fn data(d: &Desk, path: &str) -> Vec<u8> {
    d.world.nodes[&path.to_lowercase()].data.clone()
}

/// All files on a disk by their paths, with what is in them; folders with a `\` behind.
fn files(disk: &[u8]) -> Vec<(String, Vec<u8>)> {
    let from = partition(&disk[..SECTOR]).unwrap();
    let old = Old::new(disk[..SECTOR].to_vec(), disk[from as usize..][..SECTOR].to_vec(), from).unwrap();
    let part = |(at, len): (u64, usize)| &disk[at as usize..][..len];
    let table = part(old.table());
    let get = |first, size| old.pieces(table, first, size).unwrap().into_iter().flat_map(part).copied().collect::<Vec<u8>>();
    let (mut all, mut folders) = (Vec::new(), vec![(String::new(), part(old.root()).to_vec())]);
    while let Some((path, data)) = folders.pop() {
        for (h, first, size) in entries(&data) {
            let name = format!("{path}\\{}", h.text());
            if h.is_folder() {
                folders.push((name.clone(), get(first, None)));
                all.push((name + "\\", Vec::new()));
            } else {
                all.push((name, get(first, Some(size))));
            }
        }
    }
    all.sort();
    all
}

/// What other programs say to it, where they are installed.
fn checked(name: &str, disk: &[u8]) {
    let path = format!("{}/{name}.fat", env!("CARGO_TARGET_TMPDIR"));
    std::fs::write(&path, &disk[63 * SECTOR..]).unwrap();
    if let Ok(said) = Command::new("fsck.fat").args(["-n", "-v", &path]).output() {
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stdout));
    }
    std::fs::remove_file(&path).unwrap();
}

/// The lines on the screen of a PC some seconds after it was switched on.
fn screen(disk: &mut [u8]) -> Vec<String> {
    let mut pc = Pc::new(&Config { sectors: (disk.len() / SECTOR) as u32, ..Config::default() });
    for _ in 0..240 {
        while !pc.run() {
            let data = match pc.asked().unwrap().clone() {
                Asked::Read { from, len } => disk[from as usize * SECTOR..][..len].to_vec(),
                Asked::Write { .. } => panic!("nobody writes"),
            };
            pc.answer(Some(&data));
        }
    }
    let line = |y: usize| (0..80).map(|x| pc.letter(2 * (80 * y + x)) as char).collect::<String>().trim_end_matches([' ', '\0']).to_string();
    (0..25).map(line).filter(|l| !l.is_empty()).collect()
}

#[test]
fn a_folder_becomes_a_disk_that_starts_the_game() {
    let mut d = Desk::new(world(), "/home", 80);
    let said = d.run("hdimage Cave");
    assert_eq!(said, "Level Data is LEVELD~1 there\nRead me first.txt is README~1.TXT there\nRead me later.txt is README~2.TXT there\nCave.img, 8.8M with 8.3M free, starts CAVE.EXE");
    let mut disk = data(&d, "/games/pc/Cave.img");
    checked("cave", &disk);
    let all = files(&disk);
    let names: Vec<&str> = all.iter().map(|f| &f.0[..]).collect();
    assert_eq!(names, [
        "\\AUTOEXEC.BAT", "\\CAVE\\", "\\CAVE\\CAVE.EXE", "\\CAVE\\LEVELD~1\\", "\\CAVE\\LEVELD~1\\EMPTY", "\\CAVE\\LEVELD~1\\MAP1.DAT", "\\CAVE\\README~1.TXT", "\\CAVE\\README~2.TXT", "\\CAVE\\SAVE\\",
        "\\CAVE\\SETUP.EXE", "\\DOS\\", "\\DOS\\MEM.EXE", "\\FDCONFIG.SYS", "\\KERNEL.SYS",
    ]);
    let get = |name: &str| &all.iter().find(|f| f.0 == name).unwrap().1;
    assert!(*get("\\CAVE\\CAVE.EXE") == data(&d, "/home/Cave/cave.exe") && *get("\\CAVE\\LEVELD~1\\MAP1.DAT") == data(&d, "/home/cave/level data/map1.dat"));
    assert!(get("\\DOS\\MEM.EXE")[..] == [0x4D; 5000] && get("\\CAVE\\README~2.TXT") == b"later");
    assert_eq!(screen(&mut disk), ["@ECHO OFF", "SET BLASTER=A220 I7 D1", "C:", "CD \\CAVE", "CAVE.EXE"]);

    // Not over one that is there, unless somebody says so.
    d.world.put("/games/pc/cave.img", Kind::Game, b"mine");
    assert!(d.run("hdimage Cave").contains("/games/pc/cave.img is there already. Replace it?"));
    d.push(luneo_beam_shell::Button::Right);
    d.push(luneo_beam_shell::Button::Ok);
    assert_eq!(data(&d, "/games/pc/cave.img"), b"mine");
    d.run("hdimage -f -s 40M -r setup Cave");
    let mut disk = data(&d, "/games/pc/cave.img");
    assert_eq!(disk.len(), (40 << 20) / (1008 * 512) * (1008 * 512));
    checked("large", &disk);
    assert_eq!(screen(&mut disk).last().unwrap(), "SETUP.EXE");
}

#[test]
fn what_starts_the_game() {
    let mut w = world();
    w.put("/home/Cave/PLAY.BAT", Kind::File, b"cave -hard");
    let mut d = Desk::new(w, "/home", 80);
    let asked = d.run("hdimage Cave my.img");
    assert!(asked.contains("Which one starts the game?") && asked.contains("PLAY.BAT") && !asked.contains("SETUP"), "{asked}");
    d.push(luneo_beam_shell::Button::Right);
    d.push(luneo_beam_shell::Button::Ok);
    let auto = |d: &Desk| String::from_utf8(files(&data(d, "/home/my.img")).remove(0).1).unwrap();
    assert!(auto(&d).ends_with("C:\r\nCD \\CAVE\r\nCALL PLAY.BAT\r\n"), "{}", d.last());
    assert_eq!(d.run("hdimage -f -r 'level data/map1.dat' Cave my.img"), "hdimage: level data/map1.dat isn't a program in it: .exe, .com or .bat");
    d.world.put("/home/Cave/Level Data/edit.com", Kind::File, b"x");
    d.run("hdimage -f -r 'level data\\edit' Cave my.img");
    assert!(auto(&d).ends_with("CD \\CAVE\\LEVELD~1\r\nEDIT.COM\r\n"));
    // Only further down there is one.
    for (path, kind) in [("/home/Deep", Kind::Folder), ("/home/Deep/bin", Kind::Folder), ("/home/Deep/bin/deep.exe", Kind::File), ("/home/Deep/dosbox.bat", Kind::File)] {
        d.world.put(path, kind, b"x");
    }
    d.run("hdimage -f Deep my.img");
    assert!(auto(&d).ends_with("CD \\DEEP\\BIN\r\nDEEP.EXE\r\n"), "{}", d.last());
}

#[test]
fn what_cannot_be() {
    let mut d = Desk::new(world(), "/home", 80);
    let least = d.run("hdimage -s 2M Cave");
    assert!(least.contains("~/Cave doesn't fit into 2.0M: give it more, -s "), "{least}");
    let n: String = least.rsplit("-s ").next().unwrap().into();
    assert!(d.run(&format!("hdimage -s {n} Cave")).contains("starts CAVE.EXE"));
    assert!(d.run("hdimage -f -s 900M Cave").contains("doesn't fit"));
    assert!(d.run("hdimage /home/Cave/cave.exe").contains("neither a folder nor a .zip"));
    assert!(d.run("hdimage Cave Cave/a.img").contains("can't go into itself"));
    assert!(d.run("hdimage Cave a.txt").contains("has to end in .img"));
    d.world.room = 1 << 20;
    assert!(d.run("hdimage Cave b.img").contains("there is room for 1.0M"));
    d.world.room = 1 << 30;

    // Disks that are no use for it.
    for (name, change) in [("empty", (510, 0)), ("fat32", (450, 0x0C)), ("asleep", (446, 0)), ("odd", (63 * SECTOR + 11, 7))] {
        let mut disk = system();
        disk[change.0] = change.1;
        d.world.put("/home/x.img", Kind::File, &disk);
        let said = d.run("hdimage -d x.img Cave b.img");
        assert!(said.contains(if name == "fat32" { "has no FAT16" } else { "isn't the image of a hard disk" }), "{name}: {said}");
    }
    let mut cut = system();
    cut.truncate(100 * SECTOR);
    d.world.put("/home/x.img", Kind::File, &cut);
    assert!(d.run("hdimage -d x.img Cave b.img").contains("ends too early"));
    d.world.put("/roms/pc/two.img", Kind::File, b"");
    assert!(d.run("hdimage Cave b.img").contains("several disks in /roms/pc"));
    d.world.nodes.retain(|p, _| !p.starts_with("/roms"));
    assert!(d.run("hdimage Cave b.img").contains("a PC needs DOS"));
    assert!(!d.world.nodes.contains_key("/home/b.img"));
}

/// Everything lies in a folder of its own there, as in most of them.
#[test]
fn a_zip_becomes_one_too() {
    let mut w = world();
    let big: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(i) >> 9) as u8).collect();
    w.put("/home/Moon 1 (1990).zip", Kind::File, &zip(&[("MOON/MOON1.EXE", &big), ("MOON/data/level 01.ck1", b"abc"), ("__MACOSX/._MOON1.EXE", b"no"), ("MOON/DATA/LEVEL02.CK1", b"def")]));
    let mut d = Desk::new(w, "/home", 80);
    assert_eq!(d.run("hdimage 'Moon 1 (1990).zip'"), "level 01.ck1 is LEVEL0~1.CK1 there\nMoon 1 (1990).img, 8.8M with 8.4M free, starts MOON1.EXE");
    let mut disk = data(&d, "/games/pc/Moon 1 (1990).img");
    checked("zip", &disk);
    let all = files(&disk);
    let of_game: Vec<(&str, usize)> = all.iter().filter(|f| f.0.contains("MOON")).map(|f| (&f.0[..], f.1.len())).collect();
    assert_eq!(of_game, [("\\MOON1199\\", 0), ("\\MOON1199\\DATA\\", 0), ("\\MOON1199\\DATA\\LEVEL02.CK1", 3), ("\\MOON1199\\DATA\\LEVEL0~1.CK1", 3), ("\\MOON1199\\MOON1.EXE", 300_000)]);
    assert!(all.iter().any(|f| f.1 == big));
    assert_eq!(screen(&mut disk).last().unwrap(), "MOON1.EXE");
}

/// With a real DOS and a real game: `DOS=dos.img GAME=folder-or-zip OUT=new.img OPTIONS="-r play" cargo test … --test hdimage -- --ignored by_hand --nocapture`.
#[test]
#[ignore]
fn by_hand() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let (mut w, game) = (Fake::new(), std::path::PathBuf::from(var("GAME")));
    let name = game.file_name().unwrap().to_str().unwrap().to_string();
    w.room = 1 << 30;
    ["/roms", "/roms/pc"].iter().for_each(|f| w.put(f, Kind::Folder, b""));
    w.put("/roms/pc/dos.img", Kind::File, &std::fs::read(var("DOS")).unwrap());
    let mut all = vec![(format!("/home/{name}"), game)];
    while let Some((path, real)) = all.pop() {
        if real.is_dir() {
            w.put(&path, Kind::Folder, b"");
            all.extend(std::fs::read_dir(real).unwrap().map(|e| e.unwrap()).map(|e| (format!("{path}/{}", e.file_name().to_str().unwrap()), e.path())));
        } else {
            w.put(&path, Kind::File, &std::fs::read(real).unwrap());
        }
    }
    let mut d = Desk::new(w, "/home", 80);
    d.run(&format!("hdimage {} '{name}' out.img", var("OPTIONS")));
    // Thousands of names take many turns in which nothing is to be seen.
    while d.shell.is_busy() && !d.last().contains("Which one") {
        d.turn();
    }
    d.settle();
    println!("{}", d.last());
    std::fs::write(var("OUT"), data(&d, "/home/out.img")).unwrap();
}
