//! On images made by mkfs.fat: compared with a plain model, with mtools, and with the power going after every single block.

mod common;

use common::*;
use flyback_files::{Files, Found, Moving};
use flyback_home::{Fault, Kind, Room, Zone, places};
use flyback_menu::Settings;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::task::Poll;

#[derive(Clone, Copy, Debug)]
struct Kinds {
    fat: u32,
    per_cluster: u32,
    clusters: u32,
}

const KINDS: [Kinds; 6] = [
    Kinds { fat: 32, per_cluster: 1, clusters: 66_000 },
    Kinds { fat: 32, per_cluster: 8, clusters: 66_000 },
    Kinds { fat: 32, per_cluster: 64, clusters: 66_000 },
    Kinds { fat: 16, per_cluster: 1, clusters: 5_000 },
    Kinds { fat: 16, per_cluster: 8, clusters: 5_000 },
    Kinds { fat: 16, per_cluster: 64, clusters: 5_000 },
];

struct Image {
    /// Without it the image goes with the test.
    path: PathBuf,
    card: Card,
    kinds: Kinds,
    /// Hardly anything is free.
    crowded: Cell<bool>,
}

impl Drop for Image {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Image {
    fn new(name: &str, kinds: Kinds) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}-{}.img", kinds.fat, kinds.per_cluster));
        let _ = std::fs::remove_file(&path);
        let file = File::options().read(true).write(true).create_new(true).open(&path).unwrap();
        let blocks = kinds.clusters * kinds.per_cluster + 32 + 2 * kinds.clusters.div_ceil(if kinds.fat == 32 { 128 } else { 256 }) + 64;
        file.set_len(blocks as u64 * 512).unwrap();
        let (ok, text) = run(Command::new("mkfs.fat").args(["-F", &kinds.fat.to_string(), "-s", &kinds.per_cluster.to_string(), "-n", "LABEL"]).arg(&path));
        assert!(ok, "{text}");
        Self { path, card: Card::new(Rc::new(file), 1), kinds, crowded: Cell::new(false) }
    }

    /// Another one with the same contents.
    fn copy(&self, name: &str) -> Self {
        let path = self.path.with_extension(name);
        let (ok, text) = run(Command::new("cp").args(["--sparse=always", "--reflink=auto"]).args([&self.path, &path]));
        assert!(ok, "{text}");
        let file = File::options().read(true).write(true).open(&path).unwrap();
        Self { path, card: Card::new(Rc::new(file), self.card.most.get()), kinds: self.kinds, crowded: self.crowded.clone() }
    }

    /// Leaves only one of so many clusters, here and there.
    fn crowd(&self, one_of: u32) {
        let Kinds { fat, per_cluster, clusters } = self.kinds;
        let mut first = [0; 512];
        self.card.file.read_exact_at(&mut first, 0).unwrap();
        let reserved = u16::from_le_bytes([first[14], first[15]]) as u32;
        let len = if fat == 32 { u32::from_le_bytes(first[36..40].try_into().unwrap()) } else { u16::from_le_bytes([first[22], first[23]]) as u32 };
        let bytes = fat / 8;
        // More than there are, up to the end of the table.
        let all = (len * 512 / bytes).min(clusters + 64 / per_cluster + 2);
        for cluster in (3..all).filter(|c| !(c.wrapping_mul(0x9E37_79B1) >> 8).is_multiple_of(one_of)) {
            for table in [reserved, reserved + len] {
                self.card.file.write_all_at(&BAD.to_le_bytes()[..bytes as usize], table as u64 * 512 + (cluster * bytes) as u64).unwrap();
            }
        }
        self.crowded.set(true);
    }

    fn files(&self) -> Files<Card> {
        let files = Files::new(self.card.clone());
        files.set_time(TIME, Zone::Utc);
        files
    }

    /// What fsck.fat has to say, but for what it always says.
    fn fsck(&self) -> Vec<String> {
        let (_, text) = run(Command::new("fsck.fat").arg("-n").arg(&self.path));
        text.lines().filter(|l| !l.starts_with("fsck.fat ") && !l.contains(" files, ") && !l.trim().is_empty()).map(str::to_string).collect()
    }

    fn mtools(&self, tool: &str, args: &[&str]) -> String {
        let (ok, text) = run(Command::new(tool).arg("-i").arg(&self.path).args(args));
        assert!(ok, "{tool} {args:?}: {text}");
        text
    }
}

/// In the table: a cluster that must not be used.
const BAD: u32 = 0x0FFF_FFF7;

/// Reads everything on a card without any of the code that is tested. Checks that chains are whole and nothing is used twice, but for
/// two names of one file with the mark for that. Returns the clusters that nobody has, too.
fn look(card: &Card) -> Result<(Tree, usize), String> {
    let block = |i: u32| {
        let mut data = [0; 512];
        card.file.read_exact_at(&mut data, i as u64 * 512).unwrap();
        data
    };
    let two = |d: &[u8], at: usize| u16::from_le_bytes([d[at], d[at + 1]]) as u32;
    let four = |d: &[u8], at: usize| two(d, at) | two(d, at + 2) << 16;
    let b = block(0);
    let (per, reserved, entries) = (b[13] as u32, two(&b, 14), two(&b, 17));
    let fat32 = two(&b, 22) == 0;
    let table_len = if fat32 { four(&b, 36) } else { two(&b, 22) };
    let root = reserved + 2 * table_len;
    let data = root + entries / 16;
    let mut table = vec![0; table_len as usize * 512];
    card.file.read_exact_at(&mut table, reserved as u64 * 512).unwrap();
    let all = if two(&b, 19) != 0 { two(&b, 19) } else { four(&b, 32) };
    let clusters = (all - data) / per;
    let next = |c: u32| if fat32 { four(&table, c as usize * 4) & 0x0FFF_FFFF } else { two(&table, c as usize * 2) };
    let end = if fat32 { 0x0FFF_FFF8 } else { 0xFFF8 };
    let mut used: BTreeMap<u32, bool> = BTreeMap::new();
    let mut chain = |first: u32, twin: bool, what: &str| -> Result<Vec<u32>, String> {
        let (mut out, mut c) = (vec![], first);
        while c != 0 {
            if !(2..clusters + 2).contains(&c) {
                return Err(format!("{what}: cluster {c} after {}", out.len()));
            }
            if used.insert(c, twin).is_some_and(|before| !before || !twin) {
                return Err(format!("{what}: cluster {c} is used twice"));
            }
            out.push(c);
            if next(c) >= end {
                break;
            }
            c = next(c);
        }
        Ok(out)
    };
    let read = |chain: &[u32]| chain.iter().flat_map(|c| (0..per).flat_map(move |i| block(data + (c - 2) * per + i))).collect::<Vec<u8>>();
    let mut tree = Tree::new();
    let top = if fat32 { read(&chain(four(&b, 44), false, "/")?) } else { (root..data).flat_map(block).collect() };
    let mut folders = vec![(String::new(), top, 0, false)];
    while let Some((path, content, own, twin)) = folders.pop() {
        let mut long: Vec<u16> = vec![];
        let mut sum = None;
        for e in content.chunks(32).take_while(|e| e[0] != 0) {
            if e[0] == 0xE5 {
                long.clear();
                continue;
            }
            if e[11] == 15 {
                if e[0] & 0x40 != 0 {
                    long.clear();
                    sum = Some(e[13]);
                }
                let part: Vec<u16> = [&e[1..11], &e[14..26], &e[28..32]].iter().flat_map(|p| p.chunks(2)).map(|p| two(p, 0) as u16).collect();
                long.splice(0..0, part);
                continue;
            }
            let first = four(&[e[26], e[27], e[20], e[21]], 0);
            if e[0] == b'.' {
                // While a folder moves, its way up may still be the old one.
                if e[1] == b' ' && first != own {
                    return Err(format!("{path}/.: {first} and not {own}"));
                }
                continue;
            }
            if e[11] & 8 != 0 {
                long.clear();
                continue;
            }
            let short = |part: &[u8], small: bool| String::from_utf8_lossy(part).trim_end().chars().map(|c| if small { c.to_ascii_lowercase() } else { c }).collect::<String>();
            let mut name = short(&e[..8], e[12] & 8 != 0);
            if e[8] != b' ' {
                name = name + "." + &short(&e[8..11], e[12] & 16 != 0);
            }
            if !long.is_empty() && sum == Some(e[..11].iter().fold(0u8, |s, b| s.rotate_right(1).wrapping_add(*b))) {
                let len = long.iter().position(|u| *u == 0).unwrap_or(long.len());
                name = String::from_utf16(&long[..len]).unwrap();
            }
            long.clear();
            let path = format!("{path}/{name}");
            // What is in a folder with two names is there twice, too.
            let twin = twin || e[12] & 0x40 != 0;
            let chain = chain(first, twin, &path)?;
            let mut content = read(&chain);
            if e[11] & 16 != 0 {
                folders.push((path.clone(), content, first, twin));
                assert!(tree.insert(path, None).is_none());
            } else {
                let size = four(e, 28) as usize;
                if content.len() < size {
                    return Err(format!("{path}: {size} bytes in {} clusters", chain.len()));
                }
                content.truncate(size);
                if tree.insert(path.clone(), Some(content)).is_some() {
                    return Err(format!("{path}: twice"));
                }
            }
        }
    }
    let bad = if fat32 { BAD } else { BAD & 0xFFFF };
    let taken = (2..clusters + 2).filter(|c| next(*c) != 0 && next(*c) != bad).count();
    Ok((tree, taken - used.len()))
}

/// Does it on the card, and then block by block on `slow`, with a look at everything after each of them. `fsck`: that too.
fn act_and_cut(image: &Image, slow: &Image, files: &mut Files<Card>, tree: &mut Tree, action: &Action, fsck: bool) {
    image.card.writes.take();
    let what = format!("{:?}: {}", image.kinds, format!("{action:?}").chars().take(300).collect::<String>());
    let after = match act(&image.card, files, tree, action) {
        Ok(()) => expect(tree, action),
        // Then all is as before.
        Err(Fault::Full) if image.crowded.get() => tree.clone(),
        Err(e) => panic!("{what}: {e}"),
    };
    let writes = image.card.writes.take();
    let (last, mut seen_new) = (writes.len(), false);
    for (i, (block, data)) in writes.iter().enumerate() {
        slow.card.file.write_all_at(data, (block - START) as u64 * 512).unwrap();
        let what = format!("{what}, {} of {last} blocks, block {block}", i + 1);
        let (now, _) = look(&slow.card).unwrap_or_else(|e| panic!("{what}: {e}"));
        let both: Tree = match action {
            Action::Rename(..) | Action::Replace(..) => tree.iter().chain(&after).map(|(k, v)| (k.clone(), v.clone())).collect(),
            _ => Tree::new(),
        };
        // In the middle of the old contents, which are being written over: nobody promised more.
        let half = |t: &Tree| matches!(action, Action::Over(p, ..) if { let (mut t, mut n) = (t.clone(), now.clone()); t.remove(p); n.remove(p).is_some() && t == n });
        assert!(now == *tree && !seen_new || now == after || now == both || half(tree), "{what}");
        seen_new |= now == after && now != *tree;
        if fsck {
            for line in slow.fsck() {
                let known = ["FATs differ", "Using first FAT", "Free cluster summary wrong", "unused cluster", "Leaving filesystem unchanged", "(No action)", "Not auto-correcting", "Reclaim", "Reclaiming", "Orphaned long", "Long filename fragment", "(Maybe", "Not auto-correcting", "Delete LFN", "Leave it", "1) ", "2) ", "Use first", "Use second", "Auto-deleting", "Auto-correcting", "Correct", "Don't correct", "Unattended"];
                let own = match action {
                    Action::More(path, _) | Action::Over(path, ..) | Action::Write(path, _) => line.trim().to_lowercase() == path.to_lowercase() || line.contains("cluster chain length") || line.contains("Truncating file"),
                    // It looks behind the end of a folder, too, and has its own way to write names: any two may share what is moved.
                    Action::Rename(..) | Action::Replace(..) => line.starts_with('/') || ["share clusters", "Truncating", "cluster chain length", "Invalid '..' entry"].iter().any(|k| line.contains(k)) || line.trim() == "and",
                    _ => false,
                };
                assert!(own || known.iter().any(|k| line.contains(k)), "{what}: fsck.fat: {line}");
            }
        }
    }
    let (now, lost) = look(&image.card).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(now == after, "{what}: {:?}", now.keys().collect::<Vec<_>>());
    assert_eq!(lost, 0, "{what}");
    *tree = after;
}

fn listed(list: Vec<Found>) -> Vec<(String, Kind, u64)> {
    list.into_iter().map(|f| (f.entry.name, f.entry.kind, f.entry.size)).collect()
}

/// Hundreds of things in a row, each cut after every block.
fn many(name: &str, kinds: Kinds, most: usize, seed: u32, count: usize, fsck: bool, crowd: Option<u32>) {
    let image = Image::new(&format!("{name}-{most}"), kinds);
    image.card.most.set(most);
    if let Some(one_of) = crowd {
        image.crowd(one_of);
    }
    let slow = image.copy("slow");
    let cluster = kinds.per_cluster as usize * 512;
    let (mut files, mut tree, mut random) = (image.files(), Tree::new(), Random(seed));
    let mut done = 0;
    while done < count {
        let Some(action) = something(&mut random, &tree, cluster) else { continue };
        act_and_cut(&image, &slow, &mut files, &mut tree, &action, fsck);
        done += 1;
        if done.is_multiple_of(7) {
            // Another one who remembers nothing.
            files = image.files();
        }
        if done.is_multiple_of(25) {
            let piece = [512, 1000, 40_000][random.below(3)];
            assert!(whole(&image.card, &mut files, "", piece) == tree);
        }
    }
    assert!(tree.len() > 3);
    wait(&image.card, || files.room()).unwrap();
    wait(&image.card, || files.tidy()).unwrap();
    assert_eq!(image.fsck(), Vec::<String>::new());
    // The same as mtools reads it.
    let to = image.path.with_extension("copy");
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir(&to).unwrap();
    image.mtools("mcopy", &["-s", "-n", "-Q", "::/*", to.to_str().unwrap()]);
    for (path, content) in &tree {
        let there = to.join(&path[1..]);
        match content {
            Some(content) => assert!(std::fs::read(&there).unwrap_or_else(|e| panic!("{path}: {e}")) == *content, "{path}"),
            None => assert!(there.is_dir(), "{path}"),
        }
    }
    std::fs::remove_dir_all(&to).unwrap();
}

#[test]
fn the_power_may_go_after_every_block() {
    std::thread::scope(|s| {
        for (i, kinds) in KINDS.into_iter().enumerate() {
            s.spawn(move || many("many", kinds, 1, 1000 + i as u32, 150, false, None));
            s.spawn(move || many("many", kinds, 16, 2000 + i as u32, 150, false, None));
        }
    });
}

#[test]
fn fsck_finds_nothing_but_lost_clusters() {
    std::thread::scope(|s| {
        for (i, kinds) in KINDS.into_iter().enumerate() {
            s.spawn(move || many("fsck", kinds, 1 + i % 2 * 7, 77 + i as u32, 25, true, None));
        }
    });
}

#[test]
fn on_a_card_that_is_nearly_full_and_in_pieces() {
    std::thread::scope(|s| {
        for (i, (kinds, one_of)) in KINDS.into_iter().zip([1000, 1500, 2500, 60, 100, 200]).enumerate() {
            s.spawn(move || many("crowded", kinds, 1 + (i + 1) % 2 * 7, 5 + i as u32, 150, false, Some(one_of)));
        }
    });
}

#[test]
fn what_others_wrote() {
    for kinds in KINDS {
        let image = Image::new("others", kinds);
        let from = image.path.with_extension("from");
        let _ = std::fs::remove_dir_all(&from);
        let mut random = Random(9);
        let mut tree = Tree::new();
        for folder in ["/games", "/games/c64", "/Bücher und Hefte", "/games/c64/Zak"] {
            std::fs::create_dir_all(from.join(&folder[1..])).unwrap();
            tree.insert(folder.into(), None);
            for (i, name) in ["a.d64", "Übermäßig lange Namen sind kein Problem.prg", "UPPER.CRT", "MiXeD.txt", "ohne", "x y.z"].iter().enumerate() {
                let data = random.data(i * 700);
                std::fs::write(from.join(&folder[1..]).join(name), &data).unwrap();
                tree.insert(format!("{folder}/{name}"), Some(data));
            }
        }
        // More than one block of entries.
        for i in 0..40 {
            std::fs::write(from.join(format!("games/Number {i}")), [i]).unwrap();
            tree.insert(format!("/games/Number {i}"), Some(vec![i]));
        }
        let names: Vec<_> = std::fs::read_dir(&from).unwrap().map(|f| f.unwrap().path().to_str().unwrap().to_string()).collect();
        image.mtools("mcopy", &["-s", "-Q", names[0].as_str(), names[1].as_str(), "::"]);
        std::fs::remove_dir_all(&from).unwrap();
        let mut files = image.files();
        let ours = whole(&image.card, &mut files, "", 700);
        assert_eq!(ours.keys().collect::<Vec<_>>(), tree.keys().collect::<Vec<_>>());
        assert!(ours == tree);
        assert!(image.card.writes.borrow().is_empty());
        // Whoever has more than one name for it.
        for path in ["/GAMES/C64/ÜBERMÄSSIG LANGE NAMEN SIND KEIN PROBLEM.PRG", "/games//c64/übermäßig LANGE Namen sind kein Problem.prg/"] {
            let found = wait(&image.card, || files.find(path));
            assert_eq!(found.map(|f| f.entry.size).ok(), path.contains("//").then_some(700), "{path}");
        }
        assert!(wait(&image.card, || files.find("/games/number~1")).is_ok());
    }
}

/// Other systems see what the clock on the wall showed. We count in UTC, and what stands on the card stays the same in every zone.
#[test]
fn local_time() {
    let image = Image::new("local", KINDS[1]);
    let (card, mut files) = (&image.card, image.files());
    let f = &mut files;
    f.set_time(TIME, Zone::Central);
    wait(card, || f.write("/a.txt", 0, b"12345")).unwrap();
    assert!(image.mtools("mdir", &["::a.txt"]).contains("2026-12-28  16:25"), "{}", image.mtools("mdir", &["::a.txt"]));
    let found = wait(card, || f.find("/a.txt")).unwrap();
    assert_eq!((found.entry.time, found.stamp), (TIME, TIME + 3600));
    // Read elsewhere, and another name: its time stays.
    f.set_time(TIME + 5000, Zone::Fixed(-90));
    wait(card, || f.rename("/a.txt", "/b.txt")).unwrap();
    let found = wait(card, || f.find("/b.txt")).unwrap();
    assert_eq!((found.entry.time, found.stamp), (TIME + 3600 + 5400, TIME + 3600));
    assert!(image.mtools("mdir", &["::b.txt"]).contains("2026-12-28  16:25"));
}

#[test]
fn lists_and_faults() {
    let image = Image::new("faults", KINDS[1]);
    let (card, mut files) = (&image.card, image.files());
    let f = &mut files;
    for name in ["config.txt", "KERNEL8.IMG", "start4.elf"] {
        std::fs::write(image.path.with_extension("one"), "boot").unwrap();
        image.mtools("mcopy", &[image.path.with_extension("one").to_str().unwrap(), &format!("::{name}")]);
    }
    std::fs::remove_file(image.path.with_extension("one")).unwrap();
    wait(card, || f.make_folder("/Saves")).unwrap();
    wait(card, || f.make_folder("/games")).unwrap();
    for name in ["b.prg", "A.prg", "ä.prg", "C 64.prg"] {
        wait(card, || f.write(&format!("/games/{name}"), 0, b"12345")).unwrap();
    }
    wait(card, || f.make_folder("/games/z")).unwrap();
    let list = |f: &mut Files<Card>, path: &str| wait(card, || f.list(path)).map(|l| listed(l).into_iter().map(|(n, ..)| n).collect::<Vec<_>>());
    assert_eq!(list(f, "/").unwrap(), ["games", "Saves", "config.txt", "KERNEL8.IMG", "start4.elf"]);
    assert_eq!(list(f, "/GAMES/").unwrap(), ["z", "A.prg", "b.prg", "C 64.prg", "ä.prg"]);
    let found = wait(card, || f.find("/games/a.PRG")).unwrap();
    assert_eq!((found.entry.name.as_str(), found.entry.size, found.entry.time, found.entry.kind), ("A.prg", 5, TIME, Kind::File));
    assert_eq!(wait(card, || f.find("/")).unwrap().entry.kind, Kind::Folder);

    let written = card.writes.borrow().len();
    assert_eq!(list(f, "/nothing"), Err(Fault::NotFound));
    assert_eq!(list(f, "/games/A.prg"), Err(Fault::NotAFolder));
    assert_eq!(wait(card, || f.read("/games", 0, &mut [0; 10])), Err(Fault::IsAFolder));
    assert_eq!(wait(card, || f.read("/games/A.prg", 5, &mut [0; 10])), Ok(0));
    assert_eq!(wait(card, || f.read("/games/A.prg", 5000, &mut [0; 10])), Ok(0));
    assert_eq!(wait(card, || f.write("/games", 0, b"")), Err(Fault::IsAFolder));
    assert_eq!(wait(card, || f.write("/games/A.prg", 6, b"x")), Err(Fault::Other("a file has no gaps".into())));
    assert_eq!(wait(card, || f.write("/games/new", 6, b"x")), Err(Fault::NotFound));
    // In its place, and never longer.
    assert_eq!(wait(card, || f.patch("/games/new", 0, b"x")), Err(Fault::NotFound));
    assert_eq!(wait(card, || f.patch("/games", 0, b"x")), Err(Fault::IsAFolder));
    assert_eq!(wait(card, || f.patch("/games/A.prg", 4, b"xy")), Err(Fault::Full));
    assert_eq!(wait(card, || f.write("/games/A.prg/x", 0, b"x")), Err(Fault::NotAFolder));
    assert_eq!(wait(card, || f.write("/games/a:b", 0, b"x")), Err(Fault::BadName));
    for path in ["/games", "/GAMES/z", "/games/a.prg", "/"] {
        assert_eq!(wait(card, || f.make_folder(path)), Err(Fault::Exists), "{path}");
    }
    assert_eq!(wait(card, || f.remove("/games")), Err(Fault::NotEmpty));
    assert_eq!(wait(card, || f.remove("/")), Err(Fault::IsAFolder));
    assert_eq!(wait(card, || f.rename("/games/A.prg", "/games/B.PRG")), Err(Fault::Exists));
    for to in ["/games/z/y", "/Games/x", "/GAMES~1/x"] {
        assert!(wait(card, || f.rename("/games", to)).is_err(), "{to}");
    }
    assert_eq!(wait(card, || f.replace("/games/A.prg", "/games/z")), Err(Fault::IsAFolder));
    assert_eq!(wait(card, || f.replace("/games", "/games/A.prg")), Err(Fault::IsAFolder));
    assert_eq!(wait(card, || f.replace("/games/nothing", "/games/A.prg")), Err(Fault::NotFound));
    assert_eq!(wait(card, || f.replace("/games/A.prg", "/games/a.PRG")), Ok(()));
    // What the Pi starts from.
    for path in ["/config.txt", "/CONFIG.TXT", "/kernel8.img", "/start4.elf"] {
        assert_eq!(wait(card, || f.remove(path)), Err(Fault::ReadOnly), "{path}");
        assert_eq!(wait(card, || f.write(path, 0, b"")), Err(Fault::ReadOnly), "{path}");
        assert_eq!(wait(card, || f.write(path, 4, b"x")), Err(Fault::ReadOnly), "{path}");
        assert_eq!(wait(card, || f.patch(path, 0, b"x")), Err(Fault::ReadOnly), "{path}");
        assert_eq!(wait(card, || f.rename(path, "/x")), Err(Fault::ReadOnly), "{path}");
        assert_eq!(wait(card, || f.replace("/games/A.prg", path)), Err(Fault::ReadOnly), "{path}");
    }
    assert_eq!(wait(card, || f.rename("/games/A.prg", "/kernel7.img")), Err(Fault::ReadOnly));
    assert_eq!(card.writes.borrow().len(), written);
    // Elsewhere such names are like all others.
    wait(card, || f.write("/games/config.txt", 0, b"x")).unwrap();
    wait(card, || f.remove("/games/config.txt")).unwrap();
    // Without one that makes way it is another name.
    wait(card, || f.write("/games/new", 0, b"new")).unwrap();
    wait(card, || f.replace("/games/new", "/Saves/x")).unwrap();
    assert_eq!((wait(card, || f.find("/Saves/x")).unwrap().entry.size, wait(card, || f.find("/games/new"))), (3, Err(Fault::NotFound)));
    // Only letters change.
    wait(card, || f.rename("/games/A.prg", "/games/a.PRG")).unwrap();
    wait(card, || f.rename("/games", "/Games")).unwrap();
    assert_eq!(list(f, "/").unwrap()[0], "Games");
    assert_eq!(list(f, "/games").unwrap()[1], "a.PRG");
}

/// A hard disk in a file: only its own blocks change.
#[test]
fn a_file_is_changed_in_its_place() {
    let image = Image::new("patch", KINDS[0]);
    let (card, f) = (&image.card, &mut image.files());
    let long: Vec<u8> = (0..30_000).map(|i| (i % 251) as u8).collect();
    assert_eq!(wait(card, || f.write("/long", 0, &long)), Ok(()));
    let mut want = long.clone();
    for (from, len) in [(0, 512), (700, 9), (29_999, 1), (4090, 5000), (511, 2), (12_288, 8192)] {
        let new = vec![0xA0 + len as u8 % 7; len];
        assert_eq!(wait(card, || f.patch("/long", from as u64, &new)), Ok(()));
        want[from..from + len].copy_from_slice(&new);
        assert!(look(card).unwrap().0["/long"].as_deref() == Some(&want[..]), "{len} bytes at {from}");
    }
    card.writes.take();
    assert_eq!(wait(card, || f.patch("/long", 1024, &[1; 2048])), Ok(()));
    assert_eq!(card.writes.take().len(), 4);
    // Its time has stayed, and only nothing gives it another one, each time, whatever the clock says.
    let mut before = wait(card, || f.find("/long")).unwrap();
    for time in [TIME, TIME, 0, 0, TIME + 5000] {
        f.set_time(time, Zone::Utc);
        assert_eq!(wait(card, || f.patch("/long", 0, &[])), Ok(()));
        let now = wait(card, || f.find("/long")).unwrap();
        assert!(now.stamp != before.stamp && (now.cluster, now.entry.size) == (before.cluster, before.entry.size), "{time}");
        before = now;
    }
    assert_eq!(before.stamp, TIME + 5000);
}

#[test]
fn the_free_room_is_what_fsck_counts() {
    for kinds in KINDS {
        let image = Image::new("room", kinds);
        let mut files = image.files();
        let size = kinds.per_cluster as u64 * 512;
        let Room { free: before, all, about } = wait(&image.card, || files.room()).unwrap();
        assert!(!about);
        assert!(all - before <= size && all / size >= kinds.clusters as u64 * 99 / 100);
        wait(&image.card, || files.write("/x", 0, &vec![1; 100_000])).unwrap();
        let used = 100_000u64.div_ceil(size) * size;
        assert_eq!(wait(&image.card, || files.room()), Ok(Room { free: before - used, all, about }));
        assert_eq!(files.is_untidy(), kinds.fat == 32);
        wait(&image.card, || files.tidy()).unwrap();
        assert!(!files.is_untidy());
        assert_eq!(image.fsck(), Vec::<String>::new());
        // Without having counted before.
        let mut files = image.files();
        wait(&image.card, || files.remove("/x")).unwrap();
        wait(&image.card, || files.tidy()).unwrap();
        assert_eq!(image.fsck(), Vec::<String>::new());
        assert_eq!(wait(&image.card, || files.room()), Ok(Room { free: before, all, about }));
    }
}

/// A state is written while the note is on its way: what it says is old then, and nobody would write another one.
#[test]
fn a_reservation_makes_the_note_old() {
    let image = Image::new("note", *KINDS.iter().find(|k| k.fat == 32).unwrap());
    let (card, mut files) = (&image.card, image.files());
    wait(card, || files.room()).unwrap();
    wait(card, || files.write("/x", 0, &[1; 100_000])).unwrap();
    assert!(files.tidy().is_pending());
    while files.is_changing() {
        files.go_on();
    }
    wait(card, || files.reserve("/y", 100_000)).unwrap();
    assert!(files.is_untidy());
    wait(card, || files.tidy()).unwrap();
    assert!(!files.is_untidy());
    assert_eq!(image.fsck(), Vec::<String>::new());
}

/// Whoever has asked for a name of the system's may be late, and what was begun is ended without them: it still may do that, and nobody else may.
#[test]
fn a_name_of_the_systems_is_given_also_if_nobody_waits_for_it() {
    for kinds in KINDS {
        let image = Image::new("late", kinds);
        let (card, mut files) = (&image.card, image.files());
        for steps in 0..40 {
            wait(card, || files.write("/start4.new", 0, b"new")).unwrap();
            for turn in [0, 1, 2] {
                let ask = |files: &mut Files<Card>| match turn {
                    0 => files.fit("/start4.new", "/start4.elf"),
                    1 => files.keep("/start4.elf", b"kept"),
                    _ => files.remove_own("/start4.elf"),
                };
                assert!(ask(&mut files).is_pending());
                (0..steps).for_each(|_| files.go_on());
                assert_eq!(wait(card, || ask(&mut files)), Ok(()), "{kinds:?}, {turn} after {steps} steps");
                assert_eq!(wait(card, || files.write("/start4.elf", 0, b"no")), Err(Fault::ReadOnly));
                if turn < 2 {
                    assert_eq!(wait(card, || files.remove("/start4.elf")), Err(Fault::ReadOnly));
                }
            }
        }
        assert_eq!(image.fsck(), Vec::<String>::new());
    }
}

#[test]
fn a_file_is_written_with_few_blocks() {
    let image = Image::new("few", KINDS[0]);
    let mut files = image.files();
    wait(&image.card, || files.write("/first", 0, b"x")).unwrap();
    image.card.writes.take();
    // 512 blocks for the data; each block of the two tables once; the entry.
    wait(&image.card, || files.write("/large", 0, &[7; 256 << 10])).unwrap();
    assert!(image.card.writes.take().len() <= 512 + 2 * 5 + 1);
    for i in 1..5 {
        wait(&image.card, || files.write("/large", i * (256 << 10), &[7; 4096])).ok();
    }
    image.card.writes.take();
    let from = wait(&image.card, || files.find("/large")).unwrap().entry.size;
    wait(&image.card, || files.write("/large", from, &[8; 4096])).unwrap();
    assert!(image.card.writes.take().len() <= 8 + 2 * 3 + 1);
    assert_eq!(image.card.hurried.get(), 0);
}

#[test]
fn whoever_gives_up_or_ends_early() {
    let image = Image::new("early", KINDS[1]);
    let mut files = image.files();
    let data = vec![3; 20_000];
    assert!(files.write("/a", 0, &data).is_pending());
    assert!(files.is_busy() && files.is_changing() && !files.is_committed());
    // Somebody else needs the card: it is done at once, and the answer waits.
    files.finish();
    assert!(!files.is_busy() && files.is_committed());
    assert!(matches!(files.write("/a", 0, &data), Poll::Ready(Ok(()))));
    // Something else is asked for.
    assert!(files.write("/b", 0, &data).is_pending());
    for _ in 0..20 {
        assert!(files.write("/b", 0, &data).is_pending());
    }
    assert_eq!(wait(&image.card, || files.list("/")).map(|l| l.len()), Ok(1));
    wait(&image.card, || files.write("/b", 0, &data)).unwrap();
    let (tree, lost) = look(&image.card).unwrap();
    assert_eq!((tree.len(), lost), (2, 0));
}

/// Ctrl+C: something else is wanted in the middle of a change, whatever that is and wherever it is. Nothing is lost by it.
#[test]
fn something_else_in_the_middle() {
    let mut dropped = 0;
    for kinds in [KINDS[0], KINDS[4]] {
        let image = Image::new("middle", kinds);
        let (card, f) = (&image.card, &mut image.files());
        let (old, new) = (vec![1; 9_000], vec![2; 30_000]);
        for what in 0..7 {
            for steps in 0.. {
                wait(card, || f.write("/old", 0, &old)).unwrap();
                wait(card, || f.write("/long", 0, &new)).unwrap();
                let ask = |f: &mut Files<Card>| match what {
                    0 => f.write("/new", 0, &new),
                    1 => f.write("/old", 0, &new),
                    2 => f.write("/old", 9_000, &new),
                    3 => f.replace("/long", "/old"),
                    4 => f.remove("/long"),
                    5 => f.make_folder("/new"),
                    _ => f.reserve("/A/B.LOG", 40_000).map_ok(|_| ()),
                };
                let done = (0..steps).any(|_| ask(f).is_ready());
                wait(card, || f.find("/old")).unwrap();
                let (tree, lost) = look(card).unwrap();
                assert_eq!(lost, 0, "{kinds:?} {what} {steps}");
                assert!([&old, &new, &[&old[..], &new[..]].concat()].iter().any(|d| tree["/old"].as_ref() == Some(d)), "{what} {steps}");
                dropped += !done as u32;
                for path in ["/new", "/long", "/A/B.LOG", "/A"] {
                    let _ = wait(card, || f.remove(path));
                }
                if done {
                    break;
                }
            }
        }
    }
    assert!(dropped > 500, "{dropped}");
}

#[test]
fn a_card_started_again() {
    let image = Image::new("again", KINDS[1]);
    let data = vec![3; 20_000];
    // Wherever it stops, in the end there is one file and no fault.
    let mut steps = 0;
    loop {
        let mut files = image.files();
        wait(&image.card, || files.write("/a", 0, &data)).unwrap();
        for ask in [|f: &mut Files<Card>| f.rename("/a", "/b"), |f: &mut Files<Card>| f.remove("/b"), |f: &mut Files<Card>| f.make_folder("/a")] {
            let mut done = false;
            for _ in 0..steps {
                done = done || ask(&mut files).is_ready();
            }
            files.renew(image.card.clone(), true);
            if !done {
                wait(&image.card, || ask(&mut files)).unwrap();
            }
        }
        wait(&image.card, || files.remove("/a")).unwrap();
        assert_eq!(wait(&image.card, || files.list("/")).map(|l| l.len()), Ok(0));
        steps += 1;
        if steps > 60 {
            break;
        }
    }
}

/// Large pieces wait for their folder: whenever the power goes the file is as long as it was at some time, right to its end, and nothing else has
/// changed. Small ones wait for nobody, and what is asked for is there.
#[test]
fn large_pieces_wait_for_their_folder() {
    for (i, kinds) in KINDS.into_iter().enumerate() {
        let image = Image::new("lazy", kinds);
        image.card.lazy.set(16 << 10);
        image.card.most.set(64);
        let (slow, card, f) = (image.copy("slow"), &image.card, &mut image.files());
        let data = Random(i as u32 + 1).data(1_300_000);
        wait(card, || f.write("/other", 0, &data[..70_000])).unwrap();
        wait(card, || f.write("/big", 0, &data[..100])).unwrap();
        let first = card.writes.take();
        first.iter().for_each(|(b, d)| slow.card.file.write_all_at(d, (b - START) as u64 * 512).unwrap());
        // Where each piece ends: that is how long it may be.
        let (mut ends, mut at) = (vec![100], 100);
        let mut random = Random(9);
        while at < data.len() {
            let len = [32 << 10, 16 << 10, 65_000, 20_001][random.below(4)].min(data.len() - at);
            wait(card, || f.write("/big", at as u64, &data[at..at + len])).unwrap();
            at += len;
            ends.push(at);
            if random.below(9) == 0 {
                // Somebody wants it all.
                assert_eq!(wait(card, || f.find("/big")).unwrap().entry.size, at as u64);
                assert!(!f.is_behind());
                assert!(look(card).unwrap().0["/big"].as_deref() == Some(&data[..at]));
            }
        }
        wait(card, || f.settle()).unwrap();
        assert!(!f.is_behind() && look(card).unwrap().0["/big"].as_deref() == Some(&data[..]));
        let (mut commands, mut now) = (0, 0);
        for (n, (block, d)) in card.writes.take().iter().enumerate() {
            slow.card.file.write_all_at(d, (block - START) as u64 * 512).unwrap();
            commands += 1;
            if n % 11 != 0 && *block > START + 600 {
                continue;
            }
            let (tree, _) = look(&slow.card).unwrap();
            let there = tree["/big"].as_deref().unwrap();
            assert!(ends.contains(&there.len()) && there.len() >= now && data.starts_with(there) && tree["/other"].as_deref() == Some(&data[..70_000]) && tree.len() == 2, "{kinds:?}, block {n}: {}", there.len());
            now = there.len();
        }
        assert!(commands > 2000);
        // A small one at once.
        wait(card, || f.write("/big", data.len() as u64, b"end")).unwrap();
        assert!(!f.is_behind() && look(card).unwrap().0["/big"].as_ref().unwrap().ends_with(b"end"));
        assert_eq!(look(card).unwrap().1, 0);
    }
}

/// The card is started anew in the middle of that, wherever: whoever writes goes on. If it is another one, or somebody has changed it, nothing goes there.
#[test]
fn what_waits_for_its_folder_outlives_a_start() {
    let data = Random(3).data(500_000);
    let mut renewed = 0;
    for steps in 0..220 {
        let image = Image::new("lazy-again", KINDS[steps % 2]);
        image.card.lazy.set(16 << 10);
        image.card.most.set(64);
        let (card, f) = (&image.card, &mut image.files());
        wait(card, || f.write("/big", 0, &data[..100])).unwrap();
        let (mut at, mut left) = (100, steps);
        while at < data.len() + 1 {
            let piece = &data[at.min(data.len())..(at + 60_000).min(data.len())];
            loop {
                let done = if piece.is_empty() { f.settle() } else { f.write("/big", at as u64, piece) };
                match done {
                    Poll::Ready(done) => break done.unwrap(),
                    Poll::Pending if left == 0 => {
                        renewed += f.is_behind() as u32;
                        f.renew(card.clone(), true);
                        left = usize::MAX;
                    }
                    Poll::Pending => left -= 1,
                }
            }
            at += piece.len().max(1);
        }
        let (tree, lost) = look(card).unwrap();
        assert!(tree["/big"].as_deref() == Some(&data[..]) && tree.len() == 1, "{steps}");
        assert_eq!(lost, 0, "{steps}");
        wait(card, || f.room()).unwrap();
        wait(card, || f.tidy()).unwrap();
        assert!(image.fsck().is_empty(), "{steps}");
    }
    assert!(renewed > 100, "{renewed}");

    for how in 0..4 {
        let image = Image::new("lazy-other", KINDS[0]);
        image.card.lazy.set(16 << 10);
        let (card, f) = (&image.card, &mut image.files());
        wait(card, || f.write("/big", 0, &data[..100])).unwrap();
        wait(card, || f.write("/big", 100, &data[100..60_000])).unwrap();
        assert!(f.is_behind());
        // Somebody else, who knows nothing of it.
        let other = &mut image.files();
        match how {
            0 => wait(card, || other.write("/new", 0, &data[..40_000])).unwrap(),
            1 => wait(card, || other.write("/big", 0, &data[..200])).unwrap(),
            2 => wait(card, || other.remove("/big")).unwrap(),
            _ => {}
        }
        let before = look(card).unwrap().0;
        f.renew(card.clone(), how < 3);
        let done = wait(card, || f.write("/big", 60_000, &data[60_000..90_000]));
        assert!(done.is_err(), "{how}: {done:?}");
        assert!(look(card).unwrap().0 == before && !f.is_behind(), "{how}");
        wait(card, || f.write("/more", 0, b"x")).unwrap();
        assert_eq!(look(card).unwrap().1, 0);
    }
}

/// As an editor saves: the new text beside the old one, then in its place.
#[test]
fn a_file_makes_way_for_another() {
    let image = Image::new("way", KINDS[1]);
    let (old, new) = (vec![1; 9_000], vec![2; 30_000]);
    for steps in 0..60 {
        let mut files = image.files();
        wait(&image.card, || files.write("/a.sh", 0, &old)).unwrap();
        wait(&image.card, || files.write("/a.sh.new", 0, &new)).unwrap();
        let mut done = false;
        for _ in 0..steps {
            done = done || files.replace("/a.sh.new", "/a.sh").is_ready();
        }
        let (tree, _) = look(&image.card).unwrap();
        let now = tree["/a.sh"].as_ref().unwrap();
        assert!(*now == new || *now == old && tree["/a.sh.new"].as_ref() == Some(&new), "{steps}");
        // The card is started again.
        files.renew(image.card.clone(), true);
        if !done {
            wait(&image.card, || files.replace("/a.sh.new", "/a.sh")).unwrap();
        }
        let (tree, _) = look(&image.card).unwrap();
        assert!(tree["/a.sh"].as_ref() == Some(&new) && tree.len() <= 2, "{steps}");
        assert!(steps > 0 || !done);
        assert!(steps < 59 || done);
        let _ = wait(&image.card, || files.remove("/a.sh.new"));
        wait(&image.card, || files.remove("/a.sh")).unwrap();
    }
}

/// Whatever is on the card: an answer, and never a write to where the partition isn't.
#[test]
fn a_damaged_card_is_no_reason_to_panic() {
    let mut random = Random(4711);
    for kinds in [KINDS[0], KINDS[4]] {
        let image = Image::new("damaged", kinds);
        let mut files = image.files();
        let mut tree = Tree::new();
        for _ in 0..60 {
            if let Some(action) = something(&mut random, &tree, 4096) {
                act(&image.card, &mut files, &tree, &action).unwrap();
                tree = expect(&tree, &action);
            }
        }
        let blocks: Vec<u32> = image.card.writes.take().iter().map(|w| w.0 - START).chain([0]).collect();
        let mut before = BTreeMap::new();
        for round in 0..150 {
            for _ in 0..1 + round % 4 {
                let block = blocks[random.below(blocks.len())];
                let at = block as u64 * 512 + random.below(512) as u64;
                let mut old = [0];
                image.card.file.read_exact_at(&mut old, at).unwrap();
                before.entry(at).or_insert(old[0]);
                image.card.file.write_all_at(&[random.below(256) as u8], at).unwrap();
            }
            let card = Card::new(image.card.file.clone(), 1 + round % 2 * 7);
            let mut files = Files::new(card.clone());
            let _ = wait(&card, || files.room());
            for _ in 0..6 {
                if let Some(action) = something(&mut random, &tree, 4096) {
                    let _ = act(&card, &mut files, &tree, &action);
                }
            }
            for path in tree.keys() {
                let _ = wait(&card, || files.list(path));
                let _ = wait(&card, || files.read(path, 0, &mut [0; 5000]));
            }
        }
    }
}

/// A hard disk of 100 MB on clusters of a single block, whole and in pieces: wherever something is read, hardly more than that is read.
#[test]
fn a_large_file_is_read_everywhere() {
    for (crowd, clusters) in [(None, 250_000), (Some(2), 500_000)] {
        let image = Image::new(if crowd.is_some() { "large-in-pieces" } else { "large" }, Kinds { fat: 32, per_cluster: 1, clusters });
        crowd.iter().for_each(|n| image.crowd(*n));
        let source = image.path.with_extension("source");
        let data: Vec<u8> = (0..100u32 << 18).flat_map(u32::to_le_bytes).collect();
        std::fs::write(&source, &data).unwrap();
        image.mtools("mcopy", &[source.to_str().unwrap(), "::/a.hdf"]);
        std::fs::remove_file(source).unwrap();
        let (card, f) = (&image.card, &mut image.files());
        let mut random = Random(5);
        let mut counts = Vec::new();
        for i in 0..200 {
            let from = if i == 0 { data.len() - 16_384 } else { random.below(data.len() / 512 - 32) * 512 };
            let mut out = [0; 16_384];
            let mut blocks = 0;
            assert_eq!(wait(card, || { let done = f.read("/a.hdf", from as u64, &mut out); blocks += *card.touched.borrow(); done }), Ok(out.len()));
            assert!(out[..] == data[from..][..out.len()]);
            counts.push(blocks);
        }
        // 32 blocks of its own, and those of the table on the way there from the mark before.
        assert!(*counts[1..].iter().max().unwrap() <= 32 + 9, "{crowd:?}: {counts:?}");
        // Somebody else writes and reads in between, and a part of the file is written: nothing has to be looked for again.
        let mut blocks = 0;
        for i in 0..20 {
            wait(card, || f.write("/other", i * 700, &[i as u8; 700])).unwrap();
            wait(card, || f.read("/OTHER", 0, &mut [0; 100])).unwrap();
            let from = random.below(data.len() / 512 - 8) * 512;
            wait(card, || { let done = f.patch("/a.hdf", from as u64, &[i as u8; 4096]); blocks += *card.touched.borrow(); done }).unwrap();
        }
        assert!(blocks <= 20 * (8 + 6), "{crowd:?}: {blocks}");
        println!("{crowd:?}: first {}, then {} on average, {} at most", counts[0], counts[1..].iter().sum::<u32>() / 199, counts[1..].iter().max().unwrap());
    }
}

/// Somebody else reads a file block by block and goes on from the last one: whatever happens elsewhere, that is still good, and as soon as it
/// isn't, it is said.
#[test]
fn a_place_is_lost_in_time() {
    use flyback_files::LOST;
    type End = fn(&mut Files<Card>) -> flyback_files::Answer<(), std::io::Error>;
    for kinds in [KINDS[0], KINDS[1], KINDS[4]] {
        let image = Image::new("place", kinds);
        let (card, f, place) = (&image.card, &mut image.files(), Rc::new(Cell::new(0)));
        f.watch(place.clone());
        let (data, len) = (Random(5).data(300_000), 300_000);
        let ends: [End; 4] = [|f| f.remove("/big"), |f| f.write("/big", 0, b"new"), |f| f.write("/big", 5000, b"shorter"), |f| f.replace("/other", "/big")];
        for (i, end) in ends.into_iter().enumerate() {
            for path in ["/before", "/big", "/other", "/after"] {
                wait(card, || f.write(path, 0, &data)).unwrap();
            }
            let blocks: Vec<u32> = wait(card, || f.reserve("/big", len)).unwrap().iter().flat_map(|r| r.0..r.0 + r.1).collect();
            let block = blocks[400];
            place.set(block);
            // All that leaves it where it is.
            wait(card, || f.remove("/before")).unwrap();
            wait(card, || f.write("/after", 100, b"shorter")).unwrap();
            wait(card, || f.write("/big", len, &data)).unwrap();
            wait(card, || f.write("/big", 500 * 512, b"shorter behind it")).unwrap();
            wait(card, || f.patch("/big", 0, b"x")).unwrap();
            wait(card, || f.rename("/big", "/moved")).unwrap();
            wait(card, || f.rename("/moved", "/big")).unwrap();
            for n in 0..20 {
                wait(card, || f.write(&format!("/small{n}"), 0, b"x")).unwrap();
            }
            assert_eq!(place.get(), block, "{kinds:?} {i}");
            if i % 2 == 1 {
                f.renew(card.clone(), false);
            }
            // It is said before the block gets something else, and before the table on the card says so.
            card.writes.take();
            while end(f).is_pending() {
                let changed = card.writes.borrow().iter().any(|(b, _)| *b == block);
                assert!(!changed || place.get() == LOST, "{kinds:?} {i}");
            }
            assert_eq!(place.get(), LOST, "{kinds:?} {i}");
        }
    }
}

/// A file gets room without contents. Whenever the power goes, it is a whole file, others never change, and it can be asked for again.
#[test]
fn a_file_gets_room() {
    for (name, kinds, crowd) in [("reserve", KINDS[0], None), ("reserve-in-pieces", KINDS[0], Some(3)), ("reserve", KINDS[1], None), ("reserve", KINDS[4], None)] {
        let image = Image::new(name, kinds);
        crowd.iter().for_each(|n| image.crowd(*n));
        let slow = image.copy("slow");
        let (card, f) = (&image.card, &mut image.files());
        let other = vec![7; 3000];
        for (i, len) in [100_000, 50_000, 3_000_000, 3_000_100, 3_500_000].into_iter().enumerate() {
            card.writes.take();
            // Somebody hasn't fetched an answer yet.
            assert!(f.write("/other", 0, &other).is_pending());
            f.finish();
            let runs = wait(card, || f.reserve("/SAVES/AMIGA/1234ABCD.LOG", len)).unwrap();
            let count = card.writes.borrow().len();
            assert!(matches!(f.write("/other", 0, &other), Poll::Ready(Ok(()))));
            assert_eq!(card.writes.borrow().len(), count);
            assert_eq!(wait(card, || f.find("/SAVES/AMIGA/1234ABCD.LOG")).unwrap().entry.time, TIME);
            let writes = card.writes.take();
            for (block, data) in &writes {
                slow.card.file.write_all_at(data, (block - START) as u64 * 512).unwrap();
                let (tree, _) = look(&slow.card).unwrap();
                assert!(tree.get("/other").is_none_or(|o| o.as_deref() == Some(&other)) && (i == 0 || tree.contains_key("/SAVES/AMIGA/1234ABCD.LOG")));
            }
            assert!(runs.iter().map(|r| r.1 as u64).sum::<u64>() >= len.div_ceil(512) && writes.iter().all(|(b, _)| !runs.iter().any(|r| (r.0..r.0 + r.1).contains(b))));
            assert!(crowd.is_some() == (runs.len() > 10), "{}", runs.len());
            // What is written there is in the file.
            let data = Random(i as u32 + 1).data(len as usize);
            for (block, data) in runs.iter().flat_map(|r| r.0..r.0 + r.1).zip(data.chunks(512)) {
                card.file.write_all_at(data, (block - START) as u64 * 512).unwrap();
                slow.card.file.write_all_at(data, (block - START) as u64 * 512).unwrap();
            }
            let (tree, lost) = look(card).unwrap();
            let there = tree["/SAVES/AMIGA/1234ABCD.LOG"].as_ref().unwrap();
            assert!(there.starts_with(&data) && lost == 0 && there.len() as u64 == [100_000, 100_000, 3_000_000, 3_000_100, 3_500_000][i]);
            wait(card, || f.tidy()).unwrap();
            // In the other case the number of free ones was wrong from the beginning.
            assert!(crowd.is_some() || image.fsck().is_empty());
            // From here on it goes on after the power has gone in the middle of it.
            if i == 2 {
                let half = image.copy("half");
                let f = &mut half.files();
                let mut turns = 0;
                while turns < 40 && f.reserve("/SAVES/AMIGA/1234ABCD.LOG", 6_000_000).is_pending() {
                    turns += 1;
                }
                let f = &mut half.files();
                assert_eq!(wait(&half.card, || f.reserve("/SAVES/AMIGA/1234ABCD.LOG", 10)).unwrap().len(), 1);
                let all = wait(&half.card, || f.reserve("/SAVES/AMIGA/1234ABCD.LOG", 6_000_000)).unwrap();
                assert!(all.iter().map(|r| r.1).sum::<u32>() >= 6_000_000 / 512 && look(&half.card).unwrap().0["/SAVES/AMIGA/1234ABCD.LOG"].as_ref().unwrap().starts_with(&data));
            }
        }
        // More than there is: all as before, and nothing is lost.
        let before = look(card).unwrap();
        for path in ["/SAVES/AMIGA/1234ABCD.LOG", "/new"] {
            assert_eq!(wait(card, || f.reserve(path, 1 << 31)), Err(Fault::Full));
            assert!(look(card).unwrap() == before, "{path}");
        }
        assert_eq!(wait(card, || f.reserve("/SAVES", 1)), Err(Fault::IsAFolder));
    }
}

/// Formatted without writing all of its table, as mkfs.fat would.
fn large(name: &str, blocks: u32, per_cluster: u32) -> Image {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{per_cluster}.img"));
    let _ = std::fs::remove_file(&path);
    let file = File::options().read(true).write(true).create_new(true).open(&path).unwrap();
    file.set_len(blocks as u64 * 512).unwrap();
    let table_len = ((blocks - 32 + 2 * per_cluster) as u64).div_ceil(128 * per_cluster as u64 + 2) as u32;
    let clusters = (blocks - 32 - 2 * table_len) / per_cluster;
    let mut first = [0; 512];
    first[..13].copy_from_slice(b"\xEB\x58\x90mkfs.fat\x00\x02");
    (first[13], first[14], first[16], first[21], first[44], first[48], first[50], first[66]) = (per_cluster as u8, 32, 2, 0xF8, 2, 1, 6, 0x29);
    first[32..36].copy_from_slice(&blocks.to_le_bytes());
    first[36..40].copy_from_slice(&table_len.to_le_bytes());
    first[71..90].copy_from_slice(b"NO NAME    FAT32   ");
    first[510..].copy_from_slice(&[0x55, 0xAA]);
    let mut info = [0; 512];
    info[..4].copy_from_slice(b"RRaA");
    info[484..488].copy_from_slice(b"rrAa");
    info[488..492].copy_from_slice(&(clusters - 1).to_le_bytes());
    info[492..496].copy_from_slice(&3u32.to_le_bytes());
    info[510..].copy_from_slice(&[0x55, 0xAA]);
    for (at, data) in [(0, first), (1, info), (6, first), (7, info)] {
        file.write_all_at(&data, at * 512).unwrap();
    }
    for table in [32, 32 + table_len] {
        file.write_all_at(&[0xF8, 0xFF, 0xFF, 0x0F, 0xFF, 0xFF, 0xFF, 0x0F, 0xFF, 0xFF, 0xFF, 0x0F], table as u64 * 512).unwrap();
    }
    Image { path, card: Card::new(Rc::new(file), 16), kinds: Kinds { fat: 32, per_cluster, clusters }, crowded: Cell::new(false) }
}

/// A piece of what a file has at this place: every block another one.
fn pattern(from: u64, len: usize) -> Vec<u8> {
    assert!(from.is_multiple_of(4) && len.is_multiple_of(4));
    (from / 4..).take(len / 4).flat_map(|i| (i as u32).to_le_bytes()).collect()
}

/// 32 GB to nearly 2 TB. Nothing that a person or a game waits for looks at the whole table.
fn on_a_large_card(name: &str, blocks: u32, per_cluster: u32) {
    let image = large(name, blocks, per_cluster);
    let (card, f, each) = (&image.card, &mut image.files(), per_cluster as u64 * 512);
    let commands = |card: &Card| { let (r, w) = card.commands.take(); r + w };
    let all = image.kinds.clusters as u64 * each;
    assert_eq!(wait(card, || f.room_noted()), Ok(Room { free: all - each, all, about: true }));
    assert!(commands(card) < 5);
    // Files at the very end of the card, where the numbers of the blocks are largest: whoever counts them wrong writes somewhere else.
    let last = image.kinds.clusters + 1;
    card.file.write_all_at(&(last - (5 << 20) / each as u32 - 740).to_le_bytes(), 512 + 492).unwrap();
    *f = image.files();
    let data = pattern(0, 5 << 20);
    wait(card, || f.write("/large.bin", 0, &data)).unwrap();
    assert!(card.writes.borrow().iter().any(|(b, _)| *b > START + blocks - 3000 * per_cluster));
    let count = commands(card);
    assert!(count < 5 * 128 + 60, "{count} commands for 5 MB");
    // Over the end, and on from the beginning of the card.
    let runs = wait(card, || f.reserve("/room.bin", 100 << 20)).unwrap();
    assert!(runs.iter().any(|r| r.0 > START + blocks - 3000 * per_cluster) && runs.iter().any(|r| r.0 < START + blocks / 2), "{runs:?}");
    assert!(runs.len() <= 3 && commands(card) < 700);
    let mut got = vec![0; 1 << 20];
    assert_eq!(wait(card, || f.read("/large.bin", 3 << 20, &mut got)), Ok(got.len()));
    assert!(got == data[3 << 20..][..1 << 20]);
    let count = commands(card);
    assert!(count <= 128 + 20, "{count} commands for reading 1 MB");
    // One cluster more would be a whole file, too, but fsck.fat counts its bytes with 32 bits.
    let most = (1 << 32) - each - 2;
    if all > 5 << 30 {
        let runs = wait(card, || f.reserve("/huge.bin", most)).unwrap();
        assert!(runs.iter().map(|r| r.1 as u64 * 512).sum::<u64>() >= most && runs.len() <= 3);
        for from in [0, 1 << 31, (1 << 32) - (1 << 18)] {
            wait(card, || f.patch("/huge.bin", from, &pattern(from, 65_536))).unwrap();
            let mut got = vec![0; 65_536];
            assert_eq!(wait(card, || f.read("/huge.bin", from, &mut got)), Ok(got.len()));
            assert!(got == pattern(from, 65_536));
        }
        let mut end = [0; 100];
        assert_eq!(wait(card, || f.read("/huge.bin", most - 10, &mut end)), Ok(10));
        }
    wait(card, || f.make_folder("/New folder")).unwrap();
    // Counting goes on where it was, whatever comes in between, and knows what has changed since.
    let mut steps = 0;
    while f.room().is_pending() {
        steps += 1;
        if steps % 100 == 0 && steps < 1000 {
            let (path, data) = (format!("/{steps}.txt"), vec![1; steps]);
            wait(card, || f.write(&path, 0, &data)).unwrap();
        } else if steps == 1050 {
            wait(card, || f.remove("/300.txt")).unwrap();
        }
    }
    let table = image.kinds.clusters as usize / 128;
    assert!(steps < table / 16 + 100, "{steps} steps for {table} blocks");
    wait(card, || f.tidy()).unwrap();
    let mut files = image.files();
    let counted = wait(card, || files.room()).unwrap();
    assert_eq!(wait(card, || f.room()).unwrap(), counted);
    wait(card, || f.remove("/room.bin")).unwrap();
    // fsck.fat needs a moment for the largest ones, too.
    wait(card, || f.tidy()).unwrap();
    assert_eq!(image.fsck(), Vec::<String>::new());
    assert!(image.mtools("mdir", &["-b", "::"]).contains("large.bin"));
    // There is no room for this, and nobody looks for it in the whole table.
    commands(card);
    if all < 100 << 30 {
        assert_eq!(wait(card, || f.write("/none", 0, &[])), Ok(()));
        let mut n = 0;
        while wait(card, || f.reserve(&format!("/full{n}"), most)).is_ok() {
            n += 1;
        }
        assert!(n + 2 >= all >> 32);
        wait(card, || f.remove("/none")).unwrap();
    }
}

/// An app with much data of its own on a large disk: whoever looks while it is copied sees how far that is, and a piece may lie anywhere.
#[test]
fn a_large_app_in_large_clusters() {
    let image = large("app", 32 << 21, 64);
    let (card, f) = (&image.card, &mut image.files());
    wait(card, || f.make_folder("/apps")).unwrap();
    let data = pattern(0, 3 * 32_768 * 7 + 500);
    for (n, piece) in data.chunks(16_384).enumerate() {
        wait(card, || f.write("/apps/film.app", n as u64 * 16_384, piece)).unwrap();
        if n % 5 == 0 {
            let list = wait(card, || f.list("/apps")).unwrap();
            assert_eq!(list[0].entry.size, (n * 16_384 + piece.len()) as u64);
        }
    }
    for (from, len) in [(0, 192), (512, 16_384), (32_768 - 100, 200), (3 * 32_768 + 7, 262_144), (data.len() - 10, 100), (data.len(), 10)] {
        let (mut got, want) = (vec![0; len], &data[from..data.len().min(from + len)]);
        assert_eq!(wait(card, || f.read("/apps/film.app", from as u64, &mut got)), Ok(want.len()));
        assert!(got[..want.len()] == *want, "from {from}");
    }
    wait(card, || f.tidy()).unwrap();
    assert_eq!(image.fsck(), Vec::<String>::new());
}

#[test]
fn large_cards() {
    std::thread::scope(|s| {
        s.spawn(|| on_a_large_card("large-4", 4 << 21, 8));
        s.spawn(|| on_a_large_card("large-32", 32 << 21, 64));
        s.spawn(|| on_a_large_card("large-64", 64 << 21, 64));
        s.spawn(|| on_a_large_card("large-256", 256 << 21, 64));
        s.spawn(|| on_a_large_card("large-2000", u32::MAX - 100_000, 64));
    });
}

/// An update with the power cut after every block: the kernel that runs and its config never change, and a file with the name of a kernel is
/// always a whole one. Whatever is left over, the next update gets on the card.
#[test]
fn a_kernel_is_exchanged() {
    std::thread::scope(|s| {
        for (i, kinds) in KINDS.into_iter().enumerate() {
            s.spawn(move || exchanged(kinds, [1, 64][i % 2], 500 + i as u32));
        }
    });
}

fn exchanged(kinds: Kinds, most: usize, seed: u32) {
    const ASIDE: &str = "/KERNEL.NEW";
    // As the image of a release has it, and as older kernels wrote it.
    const OTHER: [&str; 2] = ["/kernelb.img", "/KERNELB.IMG"];
    let image = Image::new("exchange", kinds);
    image.card.most.set(most);
    let mut random = Random(seed);
    let (old, new) = (random.data(150_000), random.data(200_001));
    let mut before = Tree::new();
    for (name, data) in [("/config.txt", b"kernel=kernel8.img\n".to_vec()), ("/kernel8.img", random.data(180_000)), (OTHER[seed as usize % 2], old), ("/game.d64", random.data(3000))] {
        let from = image.path.with_extension("one");
        std::fs::write(&from, &data).unwrap();
        image.mtools("mcopy", &[from.to_str().unwrap(), &format!("::{name}")]);
        std::fs::remove_file(&from).unwrap();
        before.insert(name.into(), Some(data));
    }
    let slow = image.copy("slow");
    image.card.writes.take();
    let update = |image: &Image| flyback_files::exchange(|| Ok(image.card.clone()), || (), (TIME, Zone::Utc), ASIDE, OTHER[1], &new);
    let after: Tree = before.iter().filter(|(k, _)| !k.eq_ignore_ascii_case(OTHER[1])).map(|(k, v)| (k.clone(), v.clone())).chain([(OTHER[1].to_string(), Some(new.clone()))]).collect();

    assert!(update(&image).unwrap());
    let (now, lost) = look(&image.card).unwrap();
    assert!(now == after && lost == 0, "{kinds:?}: {:?}, {lost} lost", now.keys());
    assert_eq!(image.fsck(), Vec::<String>::new());
    // As the firmware may look for it: without a long name.
    assert!(image.mtools("mdir", &["-a", "::/"]).contains("KERNELB  IMG"));

    let writes = image.card.writes.take();
    for (i, (block, data)) in writes.iter().enumerate() {
        slow.card.file.write_all_at(data, (block - START) as u64 * 512).unwrap();
        let what = format!("{kinds:?}, {} of {} blocks", i + 1, writes.len());
        let (mut now, _) = look(&slow.card).unwrap_or_else(|e| panic!("{what}: {e}"));
        if i % 97 == 0 || i + 9 > writes.len() {
            let next = slow.copy("next");
            assert!(update(&next).unwrap(), "{what}");
            assert!(look(&next.card).unwrap().0 == after, "{what}: the next one");
        }
        let aside = now.remove(ASIDE).flatten();
        assert!(aside.is_none_or(|a| new.starts_with(&a)), "{what}");
        let kernel = OTHER.iter().find_map(|n| now.remove(*n)).flatten();
        assert!(kernel.is_none_or(|k| k == new || Some(&k) == before[OTHER[seed as usize % 2]].as_ref()), "{what}: half a kernel");
        now.iter().for_each(|(name, data)| assert!(before[name] == *data, "{what}: {name}"));
        assert_eq!(now.len(), before.len() - 1, "{what}");
    }

    // A card that has something else than was written: that file never gets the name of a kernel.
    let mut times = 0;
    let bad = flyback_files::exchange(
        || {
            times += 1;
            if times == 2 {
                let (block, mut data) = *image.card.writes.borrow().iter().rev().find(|(_, d)| new.as_chunks().0.contains(d)).unwrap();
                data[77] ^= 1;
                image.card.file.write_all_at(&data, (block - START) as u64 * 512).unwrap();
            }
            Ok(image.card.clone())
        },
        || (), (TIME, Zone::Utc), ASIDE, OTHER[1], &new,
    );
    assert!(!bad.unwrap());
    let (now, _) = look(&image.card).unwrap();
    assert!(now.contains_key(ASIDE) && !now.contains_key(OTHER[1]) && now["/config.txt"] == before["/config.txt"], "{:?}", now.keys());
}

/// The settings with the power cut after every block, also with one of them half old and half new: there are always the ones before or the new ones.
#[test]
fn settings_are_the_old_or_the_new_ones() {
    const NAMES: [&str; 2] = places::OLD_SETTINGS;
    const PARTS: usize = flyback_menu::FILE_LEN / flyback_menu::PART;
    // As the kernel finds them after a start.
    fn found(image: &Image) -> Option<Settings> {
        let tree = look(&image.card).unwrap().0;
        assert!(tree["/notes.txt"].as_deref() == Some(b"others"));
        Settings::newer(NAMES.map(|n| tree.get(n).and_then(|c| c.as_deref()).unwrap_or(&[])))
    }
    // With something in each of the first three parts, as each may stay behind; the fourth has the number.
    fn next(old: Option<Settings>, volume: u8) -> Settings {
        let mut s = old.unwrap_or_default();
        (s.number, s.volume, s.large, s.bluetooth) = (s.number + 1, volume, !s.large, !s.bluetooth);
        s
    }
    fn save(image: &Image, files: &mut Files<Card>, new: &Settings) {
        assert_eq!(wait(&image.card, || files.keep(NAMES[new.file()], &new.write())), Ok(()));
    }

    for (i, kinds) in KINDS.into_iter().enumerate() {
        let image = Image::new("settings", kinds);
        image.card.most.set([1, 64][i % 2]);
        let files = &mut image.files();
        assert_eq!(wait(&image.card, || files.write("/notes.txt", 0, b"others")), Ok(()));
        for round in 0..7 {
            if round == 3 {
                // An older kernel has written the next one: it is shorter, and made anew in the round after this one.
                let old = next(found(&image), 77);
                let from = image.path.with_extension("one");
                std::fs::write(&from, &old.write()[..[1024, 1536][i % 2]]).unwrap();
                image.mtools("mcopy", &["-o", from.to_str().unwrap(), &format!("::{}", NAMES[old.file()])]);
                std::fs::remove_file(&from).unwrap();
                *files = image.files();
            }
            let old = found(&image);
            let new = next(old, 10 + round);
            let slow = image.copy("slow");
            image.card.writes.take();
            save(&image, files, &new);
            let writes = image.card.writes.take();
            assert!([2, 3, 5, 6].contains(&round) == (writes.len() == PARTS), "{kinds:?}, round {round}: {} blocks", writes.len());
            let mut seen_new = false;
            for (n, (block, data)) in writes.iter().enumerate() {
                let (at, what) = ((block - START) as u64 * 512, format!("{kinds:?}, round {round}, {} of {} blocks", n + 1, writes.len()));
                let mut half = [0; 512];
                slow.card.file.read_exact_at(&mut half, at).unwrap();
                half[..200].copy_from_slice(&data[..200]);
                for (is_half, data) in [(true, &half), (false, data)] {
                    slow.card.file.write_all_at(data, at).unwrap();
                    // Half an entry of a table or a folder may be anything: a card doesn't leave that.
                    if is_half && writes.len() != PARTS {
                        continue;
                    }
                    let now = found(&slow);
                    assert!(now == old && !seen_new || now == Some(new), "{what}");
                    seen_new = now == Some(new);
                    // Those that come after the cut are whole, and never cost the ones that were left.
                    let (then, later) = (slow.copy("then"), next(now, 99));
                    then.card.writes.take();
                    save(&then, &mut then.files(), &later);
                    assert!(found(&then) == Some(later), "{what}: the next ones");
                }
            }
            assert!(seen_new && found(&image) == Some(new), "{kinds:?}, round {round}");
        }
        // Nobody else gets at them.
        for name in NAMES {
            assert_eq!(wait(&image.card, || files.patch(name, 0, b"x")), Err(Fault::ReadOnly));
        }
        // Counted, as others have written, too.
        assert!(wait(&image.card, || files.room()).is_ok());
        assert_eq!(wait(&image.card, || files.tidy()), Ok(()));
        assert_eq!(image.fsck(), Vec::<String>::new());
    }
}

/// Flyback's own files where an older kernel looks for them, as it sees them.
fn old_view(tree: &Tree) -> Vec<Option<Vec<u8>>> {
    places::before(false).iter().map(|b| tree.get(b.old).cloned().flatten()).collect()
}

fn new_view(tree: &Tree) -> Vec<Option<Vec<u8>>> {
    places::before(false).iter().map(|b| tree.get(b.now).cloned().flatten()).collect()
}

/// One start of a kernel that knows the new place, until nothing is left to be done. `counts`: it is no trial.
struct Boot(Files<Card>, Moving);

impl Boot {
    fn new(image: &Image, counts: bool) -> Self {
        let mut boot = Self(image.files(), Moving::new(false));
        if counts {
            boot.1.counts();
        }
        boot.rest(image);
        assert!(boot.1.is_ready());
        boot
    }

    fn rest(&mut self, image: &Image) {
        while !self.1.is_idle() {
            let files = &mut self.0;
            assert!(self.1.poll(|ask| Poll::Ready(wait(&image.card, || ask.put(files)))));
        }
    }

    /// As the server for SSH does it: beside the old one, and then in its place. `None`: removed.
    fn set(&mut self, image: &Image, path: &str, data: Option<&[u8]>) {
        let (files, new) = (&mut self.0, format!("{path}.new"));
        match data {
            Some(data) => {
                assert_eq!(wait(&image.card, || files.write(&new, 0, data)), Ok(()));
                assert_eq!(wait(&image.card, || files.replace(&new, path)), Ok(()));
            }
            None => assert_eq!(wait(&image.card, || files.remove(path)), Ok(())),
        }
        assert!(places::is_followed(path));
        self.1.changed();
        self.rest(image);
    }
}

fn put(image: &Image, path: &str, data: &[u8]) {
    let files = &mut image.files();
    let _ = wait(&image.card, || files.make_folder(path.rsplit_once('/').unwrap().0));
    assert_eq!(wait(&image.card, || files.write(path, 0, data)), Ok(()));
}

/// The card as an older kernel left it.
fn with_old_files(name: &str, kinds: Kinds) -> Image {
    let image = Image::new(name, kinds);
    for (i, b) in places::before(false).iter().enumerate() {
        // Paired is nothing yet.
        if b.now != places::PAIRED {
            put(&image, b.old, &vec![i as u8 + 65; [65, 5000, 3][i % 3]]);
        }
    }
    for (old, _) in places::TEXTS {
        put(&image, old, old.as_bytes());
    }
    put(&image, "/games/x.d64", b"not ours");
    image
}

/// Does `act`, then all of it once more block by block on a copy, with `check` after each block.
fn cut(image: &Image, act: impl FnOnce(), mut check: impl FnMut(&Image, &str)) {
    let slow = image.copy("slow");
    image.card.writes.take();
    act();
    let writes = image.card.writes.take();
    for (i, (block, data)) in writes.iter().enumerate() {
        slow.card.file.write_all_at(data, (block - START) as u64 * 512).unwrap();
        check(&slow, &format!("{:?}, {} of {} blocks", image.kinds, i + 1, writes.len()));
    }
}

/// Wherever the power goes while Flyback's own files move, an older kernel finds its own as they were, and the next start brings all of them.
#[test]
fn own_files_move() {
    for kinds in [KINDS[0], KINDS[2], KINDS[4]] {
        for trial in [true, false] {
            let image = with_old_files("moves", kinds);
            let before = old_view(&look(&image.card).unwrap().0);
            let mut n = 0;
            cut(&image, || drop(Boot::new(&image, !trial)), |slow, what| {
                let now = look(&slow.card).unwrap().0;
                assert!(old_view(&now) == before, "{what}: an older kernel misses something");
                assert!(now["/games/x.d64"].as_deref() == Some(b"not ours"));
                for (old, new) in places::TEXTS {
                    assert!([old, new].iter().any(|p| now.get(*p).is_some_and(|t| t.as_deref() == Some(old.as_bytes()))), "{what}: {old}");
                }
                n += 1;
                if n % 5 == 0 {
                    let next = slow.copy("next");
                    Boot::new(&next, true);
                    let then = look(&next.card).unwrap().0;
                    assert!(new_view(&then) == before && old_view(&then) == before, "{what}: the next start");
                    assert!(places::TEXTS.iter().all(|t| !then.contains_key(t.0) && then.contains_key(t.1)), "{what}");
                }
            });
            let now = look(&image.card).unwrap().0;
            assert!(new_view(&now) == before && now.keys().all(|k| !k.ends_with(".new")));
            // On trial nothing says that the new place counts.
            assert_eq!(now.contains_key(places::TEXTS[0].0), trial);
            let mut files = image.files();
            assert!(wait(&image.card, || files.room()).is_ok());
            assert_eq!(wait(&image.card, || files.tidy()), Ok(()));
            assert_eq!(image.fsck(), Vec::<String>::new());
            // Another start has nothing to do.
            image.card.writes.take();
            Boot::new(&image, !trial);
            assert!(image.card.writes.take().is_empty());
        }
    }
}

/// As long as the new kernel is on trial the older one has the last word, afterwards never again.
#[test]
fn who_counts() {
    let image = with_old_files("counts", KINDS[1]);
    let of = |path: &str| look(&image.card).unwrap().0.get(path).cloned().flatten();
    let mut trial = Boot::new(&image, false);
    // Paired on trial, and somebody thrown out: both have it.
    trial.set(&image, places::PAIRED, Some(b"pad"));
    trial.set(&image, places::KNOWN, Some(b"only one"));
    trial.set(&image, places::HOME, None);
    assert!(of("/ssh/bluetooth").unwrap() == b"pad" && of("/ssh/authorized_keys").unwrap() == b"only one" && of("/beam-home.txt").is_none());
    // The trial fails, and the older kernel lives on for a while.
    put(&image, "/ssh/authorized_keys", b"another one");
    put(&image, "/beam-home.txt", b"another disk");
    let mut files = image.files();
    assert_eq!(wait(&image.card, || files.remove("/ssh/bluetooth")), Ok(()));
    let mut next = Boot::new(&image, false);
    let same = |what: &str| {
        let now = look(&image.card).unwrap().0;
        assert!(new_view(&now) == old_view(&now), "{what}");
    };
    same("the older one counts");
    assert!(of(places::KNOWN).unwrap() == b"another one" && of(places::PAIRED).is_none());
    // This one passes.
    next.1.counts();
    next.rest(&image);
    assert!(of(places::MOVED).unwrap().ends_with(b"state: moved\n"));
    // Now somebody starts the older one again, which lets somebody in and pairs something.
    put(&image, "/ssh/authorized_keys", b"thrown out");
    put(&image, "/ssh/bluetooth", b"other pad");
    Boot::new(&image, true);
    same("the new one counts");
    assert!(of(places::KNOWN).unwrap() == b"another one" && of(places::PAIRED).is_none());
    // Nothing new comes to the old place. On another card, the one of an image, nothing ever does.
    let mut last = Boot::new(&image, true);
    last.set(&image, places::PAIRED, Some(b"pad"));
    assert!(of("/ssh/bluetooth").is_none());
    // The copies go, and with them the old settings.
    put(&image, "/ssh/mounts.new", b"left over");
    let kept = new_view(&look(&image.card).unwrap().0);
    let first = image.copy("first");
    for path in places::OLD_SETTINGS {
        let mut files = first.files();
        assert_eq!(wait(&first.card, || files.keep(path, &[b'x'; 1536])), Ok(()));
    }
    let mut boot = Boot::new(&first, true);
    let mut n = 0;
    cut(&first, || { boot.1.drops(); boot.rest(&first) }, |slow, what| {
        let now = look(&slow.card).unwrap().0;
        assert!(new_view(&now) == kept, "{what}");
        n += 1;
        if n % 4 == 0 {
            let next = slow.copy("next");
            let mut boot = Boot::new(&next, true);
            boot.1.drops();
            boot.rest(&next);
            let now = look(&next.card).unwrap().0;
            assert!(new_view(&now) == kept && now.keys().all(|k| k.starts_with("/system") || k.starts_with("/games")), "{what}: {:?}", now.keys());
        }
    });
}

/// What is taken back is gone in the old place, too, wherever the power goes, at the latest with the next start.
#[test]
fn taken_back_is_taken_back() {
    for path in [places::KNOWN, places::HOME] {
        let image = with_old_files("back", KINDS[3]);
        let mut boot = Boot::new(&image, true);
        let old = places::before(false).into_iter().find(|b| b.now == path).unwrap().old;
        let before = look(&image.card).unwrap().0[path].clone();
        let less = (path == places::KNOWN).then_some(&b"one less"[..]);
        cut(&image, || boot.set(&image, path, less), |slow, what| {
            let next = slow.copy("next");
            Boot::new(&next, true);
            let now = look(&next.card).unwrap().0;
            let at = |path: &str| now.get(path).cloned().flatten();
            assert!(at(path) == at(old) && (at(path) == before || at(path).as_deref() == less), "{path}, {what}");
        });
        let now = look(&image.card).unwrap().0;
        assert!(now.get(old).cloned().flatten().as_deref() == less);
    }
}

#[test]
fn without_room_or_a_card_nothing_is_lost() {
    let image = with_old_files("full", KINDS[4]);
    let before = old_view(&look(&image.card).unwrap().0);
    let (mut files, len) = (image.files(), 32 << 10);
    let mut at = 0;
    while wait(&image.card, || files.write("/large", at, &vec![1; len])).is_ok() {
        at += len as u64;
    }
    let mut boot = Boot::new(&image, true);
    assert!(!boot.1.take_log().is_empty());
    let here = |n: usize| look(&image.card).unwrap().0.get(places::before(false)[n].now).is_some_and(|d| *d == before[n]);
    assert!(old_view(&look(&image.card).unwrap().0) == before && !here(1));
    // What isn't here because of that doesn't count as taken back.
    boot.1.changed();
    boot.rest(&image);
    assert!(old_view(&look(&image.card).unwrap().0) == before);
    assert_eq!(wait(&image.card, || boot.0.remove("/large")), Ok(()));
    // The card comes and goes: begun again each time, and it ends.
    let (mut files, mut moving, mut calls) = (image.files(), Moving::new(false), 0);
    moving.counts();
    while !moving.is_idle() {
        calls += 1;
        let gone = calls % 41 == 0 && calls < 400;
        assert_eq!(moving.poll(|ask| if gone { Poll::Ready(Err(Fault::NoCard)) } else { Poll::Ready(wait(&image.card, || ask.put(&mut files))) }), !gone);
    }
    let now = look(&image.card).unwrap().0;
    assert!(new_view(&now) == before && old_view(&now) == before);
}

#[test]
fn several_write_the_same_file() {
    for (i, kinds) in KINDS.into_iter().enumerate() {
        let image = Image::new("several", kinds);
        image.card.most.set([1, 16][i % 2]);
        let mut files = image.files();
        many_writers(&image.card, &mut files, &mut Random(70 + i as u32), kinds.per_cluster as usize * 512, |what| {
            let (tree, lost) = look(&image.card).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(lost, 0, "{what}");
            tree
        });
        wait(&image.card, || files.tidy()).unwrap();
        assert_eq!(image.fsck(), Vec::<String>::new());
    }
}
