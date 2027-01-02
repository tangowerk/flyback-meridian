//! exFAT on images made by mkfs.exfat: compared with a plain model, with fsck.exfat, and with the power going after every single block.

mod common;

use common::*;
use flyback_files::Files;
use flyback_home::{Fault, Kind, Zone};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

struct Image {
    /// Without it the image goes with the test.
    path: PathBuf,
    card: Card,
    crowded: bool,
}

impl Drop for Image {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn card(file: File) -> Card {
    Card { first: true, ..Card::new(Rc::new(file), 1) }
}

/// The numbers of the first block.
#[derive(Clone, Copy)]
struct Shape {
    table: u64,
    data: u64,
    clusters: u32,
    root: u32,
    /// Bytes.
    cluster: u64,
}

fn four(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

fn eight(d: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(d[at..at + 8].try_into().unwrap())
}

fn bytes(file: &File, at: u64, len: usize) -> Vec<u8> {
    let mut data = vec![0; len];
    file.read_exact_at(&mut data, at).unwrap();
    data
}

impl Shape {
    fn of(file: &File) -> Self {
        let b = bytes(file, 0, 512);
        Self { table: four(&b, 80) as u64 * 512, data: four(&b, 88) as u64 * 512, clusters: four(&b, 92), root: four(&b, 96), cluster: 512 << b[109] }
    }

    fn at(&self, cluster: u32) -> u64 {
        self.data + (cluster - 2) as u64 * self.cluster
    }

    /// Where the bitmap is, which mkfs puts in one piece.
    fn bitmap(&self, file: &File) -> u64 {
        let root = bytes(file, self.at(self.root), 512);
        let e = root.chunks(32).find(|e| e[0] == 0x81).unwrap();
        self.at(four(e, 20))
    }
}

impl Image {
    fn new(name: &str, cluster: u64, megabytes: u64) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("exfat-{name}-{cluster}.img"));
        let _ = std::fs::remove_file(&path);
        let file = File::options().read(true).write(true).create_new(true).open(&path).unwrap();
        file.set_len(megabytes << 20).unwrap();
        let (ok, text) = run(Command::new("mkfs.exfat").args(["-c", &cluster.to_string(), "-L", "LABEL", "-b", "64K"]).arg(&path));
        assert!(ok, "{text}");
        Self { path, card: card(file), crowded: false }
    }

    fn copy(&self, name: &str) -> Self {
        let path = self.path.with_extension(name);
        let (ok, text) = run(Command::new("cp").args(["--sparse=always", "--reflink=auto"]).args([&self.path, &path]));
        assert!(ok, "{text}");
        let mut card = card(File::options().read(true).write(true).open(&path).unwrap());
        card.most = Rc::new(self.card.most.get().into());
        Self { path, card, crowded: self.crowded }
    }

    /// Leaves only one of so many clusters, here and there.
    fn crowd(&mut self, one_of: u32) {
        let s = Shape::of(&self.card.file);
        let at = s.bitmap(&self.card.file);
        let mut map = bytes(&self.card.file, at, s.clusters.div_ceil(8) as usize);
        for c in (0..s.clusters).filter(|c| !(c.wrapping_mul(0x9E37_79B1) >> 8).is_multiple_of(one_of)) {
            map[c as usize / 8] |= 1 << (c % 8);
        }
        self.card.file.write_all_at(&map, at).unwrap();
        self.crowded = true;
    }

    fn files(&self) -> Files<Card> {
        let files = Files::new(self.card.clone());
        files.set_time(TIME, Zone::Central);
        files
    }

    fn fsck(&self) -> (bool, String) {
        run(Command::new("fsck.exfat").arg("-n").arg(&self.path))
    }

    /// All that was begun is done: what others say of it.
    fn is_fine(&self, files: &mut Files<Card>) {
        wait(&self.card, || files.settle()).unwrap();
        wait(&self.card, || files.tidy()).unwrap();
        assert!(!files.is_untidy());
        let (ok, text) = self.fsck();
        assert!(ok && text.contains(": clean.") && !text.to_lowercase().contains("error"), "{text}");
    }
}

struct Seen {
    tree: Tree,
    /// Clusters that nobody has.
    lost: usize,
    dirty: bool,
}

/// Reads everything without any of the code that is tested: every sum, that each cluster is marked as used, and that only names with the mark
/// for that have the same ones.
fn look(card: &Card) -> Result<Seen, String> {
    let file = &card.file;
    let s = Shape::of(file);
    let table = bytes(file, s.table, (s.clusters as usize + 2) * 4);
    let map = bytes(file, s.bitmap(file), s.clusters.div_ceil(8) as usize);
    let mut used: BTreeMap<u32, bool> = BTreeMap::new();
    let mut chain = |first: u32, straight: bool, size: Option<u64>, twin: bool, what: &str| -> Result<Vec<u8>, String> {
        let count = size.map_or(u32::MAX, |n| n.div_ceil(s.cluster) as u32);
        let (mut out, mut c, mut n) = (Vec::new(), first, 0);
        if (first == 0) != (count == 0) {
            return Err(format!("{what}: {count} clusters from {first} on"));
        }
        while n < count {
            if !(2..s.clusters + 2).contains(&c) {
                return Err(format!("{what}: cluster {c:x} after {n}"));
            }
            if map[(c - 2) as usize / 8] & 1 << ((c - 2) % 8) == 0 {
                return Err(format!("{what}: cluster {c} is free"));
            }
            if used.insert(c, twin).is_some_and(|before| !before || !twin) {
                return Err(format!("{what}: cluster {c} is used twice"));
            }
            out.extend(bytes(file, s.at(c), s.cluster as usize));
            n += 1;
            c = if straight { c + 1 } else { four(&table, c as usize * 4) };
            if size.is_none() && c == 0xFFFF_FFFF {
                break;
            }
        }
        Ok(out)
    };
    let mut tree = Tree::new();
    let mut folders = vec![(String::new(), chain(s.root, false, None, false, "/")?, false)];
    while let Some((path, content, twin)) = folders.pop() {
        let entries: Vec<&[u8]> = content.chunks(32).take_while(|e| e[0] != 0).collect();
        let mut i = 0;
        while i < entries.len() {
            let e = entries[i];
            i += 1;
            match e[0] {
                0x81 | 0x82 => _ = chain(four(e, 20), false, Some(eight(e, 24)), false, "own")?,
                0x85 => {
                    let Some(set) = entries.get(i - 1..i + e[1] as usize) else { continue };
                    let sum = set.concat().iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |s, (_, b)| s.rotate_right(1).wrapping_add(*b as u16));
                    if sum != u16::from_le_bytes([e[2], e[3]]) {
                        // Being crossed out, or not whole yet: a name of more than one block.
                        if set.iter().all(|e| e[0] & 0x80 != 0) {
                            return Err(format!("{path}: a wrong sum"));
                        }
                        continue;
                    }
                    let stream = set[1];
                    let units: Vec<u16> = set[2..].iter().flat_map(|e| e[2..].chunks(2)).map(|u| u16::from_le_bytes([u[0], u[1]])).take(stream[3] as usize).collect();
                    let path = format!("{path}/{}", String::from_utf16(&units).unwrap());
                    let twin = twin || e[31] & 0x40 != 0;
                    let (size, valid) = (eight(stream, 24), eight(stream, 8));
                    let mut content = chain(four(stream, 20), stream[1] & 2 != 0, Some(size), twin, &path)?;
                    let was = if e[4] & 0x10 != 0 {
                        folders.push((path.clone(), content, twin));
                        tree.insert(path.clone(), None)
                    } else {
                        content.truncate(size as usize);
                        content[valid as usize..].fill(0);
                        tree.insert(path.clone(), Some(content))
                    };
                    // Its set gets another place.
                    if was.is_some() && !twin && size > 0 {
                        return Err(format!("{path}: twice"));
                    }
                }
                _ => {}
            }
        }
    }
    let taken = (0..s.clusters as usize).filter(|c| map[c / 8] & 1 << (c % 8) != 0).count();
    Ok(Seen { tree, lost: taken - used.len(), dirty: bytes(file, 106, 1)[0] & 2 != 0 })
}

/// Does it, and then block by block on `slow`, with a look at everything after each of them.
fn act_and_cut(image: &Image, slow: &Image, files: &mut Files<Card>, tree: &mut Tree, action: &Action, lost: usize, some: &mut Vec<PathBuf>) {
    image.card.writes.take();
    let what: String = format!("{:?}: {action:?}", image.path.file_name().unwrap()).chars().take(300).collect();
    let after = match act(&image.card, files, tree, action) {
        Ok(()) => expect(tree, action),
        Err(Fault::Full) if image.crowded => tree.clone(),
        Err(e) => panic!("{what}: {e}"),
    };
    let writes = image.card.writes.take();
    let mut seen_new = false;
    for (i, (block, data)) in writes.iter().enumerate() {
        slow.card.file.write_all_at(data, (block - START) as u64 * 512).unwrap();
        let what = format!("{what}, {} of {} blocks, block {block}", i + 1, writes.len());
        let now = look(&slow.card).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(now.dirty, "{what}");
        let both: Tree = match action {
            Action::Rename(..) | Action::Replace(..) => tree.iter().chain(&after).map(|(k, v)| (k.clone(), v.clone())).collect(),
            _ => Tree::new(),
        };
        // In the middle of the old contents, which are being written over: nobody promised more.
        let half = |t: &Tree| matches!(action, Action::Over(p, ..) if { let (mut t, mut n) = (t.clone(), now.tree.clone()); t.remove(p); n.remove(p).is_some() && t == n });
        assert!(now.tree == *tree && !seen_new || now.tree == after || now.tree == both || half(tree), "{what}");
        seen_new |= now.tree == after && now.tree != *tree;
        // Somebody finds it like this later: see `after_the_power_went`.
        if i * 7 % 23 == 5 && some.len() < 60 {
            let copy = slow.path.with_extension(format!("cut{}", some.len()));
            std::fs::copy(&slow.path, &copy).unwrap();
            some.push(copy);
        }
    }
    let now = look(&image.card).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(now.tree == after, "{what}: {:?}", now.tree.keys().collect::<Vec<_>>());
    assert_eq!(now.lost, lost, "{what}");
    *tree = after;
}

/// The power went there: the next one who changes something looks through all of it first, and goes on without harm.
fn after_the_power_went(cut: &Path, random: &mut Random, cluster: usize) {
    let card = card(File::options().read(true).write(true).open(cut).unwrap());
    let fsck = || run(Command::new("fsck.exfat").arg("-n").arg(cut)).1;
    // Entries of long names without their beginning, a chain that is longer than its file, garbage behind the end of a folder, and a name that is there
    // twice while its set gets another place: nothing that is lost or shared.
    let known = ["unknown entry type 0xc", "more clusters are allocated", "follows unused entry", "filename is duplicated", "Select (Number", "] "];
    let is_fine = |text: String| text.lines().all(|l| !(l.contains("ERROR") || l.contains("Select")) || known.iter().any(|k| l.contains(k)));
    assert!(is_fine(fsck()), "{}", fsck());
    let mut files = Files::new(card.clone());
    let mut tree = look(&card).unwrap().tree;
    assert!(whole(&card, &mut files, "", 5000) == tree);
    for _ in 0..12 {
        let Some(action) = something(random, &tree, cluster) else { continue };
        match act(&card, &mut files, &tree, &action) {
            Ok(()) => tree = expect(&tree, &action),
            Err(Fault::Full) => {}
            Err(e) => panic!("{}: {action:?}: {e}", cut.display()),
        }
        let now = look(&card).unwrap_or_else(|e| panic!("{}: {action:?}: {e}", cut.display()));
        assert!(now.tree == tree, "{}: {action:?}", cut.display());
    }
    wait(&card, || files.tidy()).unwrap();
    let now = look(&card).unwrap();
    assert!(!now.dirty);
    assert!(is_fine(fsck()), "{}", fsck());
    std::fs::remove_file(cut).unwrap();
}

/// Hundreds of things in a row, each cut after every block.
fn many(name: &str, cluster: u64, most: usize, seed: u32, count: usize, crowd: Option<u32>) {
    let mut image = Image::new(&format!("{name}-{most}"), cluster, 8);
    image.card.most.set(most);
    if let Some(one_of) = crowd {
        image.crowd(one_of);
    }
    let lost = look(&image.card).unwrap().lost;
    let slow = image.copy("slow");
    let (mut files, mut tree, mut random) = (image.files(), Tree::new(), Random(seed));
    let (mut done, mut some) = (0, Vec::new());
    while done < count {
        let Some(action) = something(&mut random, &tree, cluster as usize) else { continue };
        act_and_cut(&image, &slow, &mut files, &mut tree, &action, lost, &mut some);
        done += 1;
        if done.is_multiple_of(7) {
            // Another one who remembers nothing.
            wait(&image.card, || files.tidy()).unwrap();
            files = image.files();
        }
        if done.is_multiple_of(25) {
            let piece = [512, 1000, 40_000][random.below(3)];
            assert!(whole(&image.card, &mut files, "", piece) == tree);
        }
    }
    assert!(tree.len() > 3);
    if crowd.is_none() {
        image.is_fine(&mut files);
    }
    assert!(some.len() > 20);
    for cut in some {
        after_the_power_went(&cut, &mut random, cluster as usize);
    }
}

#[test]
fn the_power_may_go_after_every_block() {
    std::thread::scope(|s| {
        for (i, cluster) in [512, 4096, 32768].into_iter().enumerate() {
            s.spawn(move || many("many", cluster, 1, 1000 + i as u32, 150, None));
            s.spawn(move || many("many", cluster, 16, 2000 + i as u32, 150, None));
        }
    });
}

#[test]
fn on_a_disk_that_is_nearly_full_and_in_pieces() {
    std::thread::scope(|s| {
        for (i, (cluster, one_of)) in [(512, 80), (4096, 12), (16384, 3)].into_iter().enumerate() {
            s.spawn(move || many("crowded", cluster, 1 + i % 2 * 7, 5 + i as u32, 150, Some(one_of)));
        }
    });
}

/// Writes the folders anew as somebody else might: sets begin in the last entry of a block.
fn tear(image: &Image) {
    let file = &image.card.file;
    let s = Shape::of(file);
    let mut folders = vec![(s.root, s.cluster as usize)];
    while let Some((cluster, len)) = folders.pop() {
        let old = bytes(file, s.at(cluster), len);
        let entries: Vec<&[u8]> = old.chunks(32).take_while(|e| e[0] != 0).collect();
        let (mut new, mut i): (Vec<Vec<u8>>, usize) = (Vec::new(), 0);
        while i < entries.len() {
            let n = if entries[i][0] == 0x85 { entries[i][1] as usize + 1 } else { 1 };
            if n > 1 {
                let mut free = vec![0; 32];
                free[0] = 0x05;
                while new.len() % 16 != 15 {
                    new.push(free.clone());
                }
                if entries[i][4] & 0x10 != 0 {
                    folders.push((four(entries[i + 1], 20), eight(entries[i + 1], 24) as usize));
                }
            }
            if entries[i][0] & 0x80 != 0 {
                new.extend(entries[i..i + n].iter().map(|e| e.to_vec()));
            }
            i += n;
        }
        let mut new = new.concat();
        assert!(new.len() < len);
        new.resize(len, 0);
        file.write_all_at(&new, s.at(cluster)).unwrap();
    }
}

#[test]
fn sets_in_two_blocks() {
    let image = Image::new("torn", 32768, 8);
    let (mut files, mut tree, mut random) = (image.files(), Tree::new(), Random(77));
    for folder in ["/a", "/b", "/a/c"] {
        wait(&image.card, || files.make_folder(folder)).unwrap();
        tree.insert(folder.into(), None);
        for i in 0..12 {
            let (path, data) = (format!("{folder}/File number {i}.txt"), random.data(i * 5000));
            wait(&image.card, || files.write(&path, 0, &data)).unwrap();
            tree.insert(path, Some(data));
        }
    }
    let mut some = Vec::new();
    for _ in 0..12 {
        wait(&image.card, || files.tidy()).unwrap();
        tear(&image);
        let (ok, text) = image.fsck();
        assert!(ok, "{text}");
        files = image.files();
        assert!(whole(&image.card, &mut files, "", 5000) == tree);
        let slow = image.copy("slow");
        for _ in 0..6 {
            let Some(action) = something(&mut random, &tree, 32768) else { continue };
            act_and_cut(&image, &slow, &mut files, &mut tree, &action, 0, &mut some);
        }
    }
    image.is_fine(&mut files);
    for cut in some {
        after_the_power_went(&cut, &mut random, 32768);
    }
}

/// A folder that grows past its clusters, and gets them from anywhere.
#[test]
fn a_folder_grows() {
    for cluster in [512, 4096] {
        let image = Image::new("grows", cluster, 8);
        let (card, mut files, mut tree) = (&image.card, image.files(), Tree::new());
        for folder in ["", "/one", "/one/two"] {
            if !folder.is_empty() {
                wait(card, || files.make_folder(folder)).unwrap();
                tree.insert(folder.into(), None);
            }
            for i in 0..150 {
                // Between two folders, too, so that they can't stay in one piece.
                let path = format!("{folder}/A file with a longer name {i}");
                wait(card, || files.write(&path, 0, &[i])).unwrap();
                tree.insert(path, Some(vec![i]));
            }
        }
        assert!(look(card).unwrap().tree == tree);
        assert!(whole(card, &mut files, "", 512) == tree);
        image.is_fine(&mut files);
        for path in tree.keys().rev() {
            wait(card, || files.remove(path)).unwrap();
        }
        let seen = look(card).unwrap();
        assert_eq!((seen.tree.len(), seen.lost), (0, 0));
        image.is_fine(&mut files);
    }
}

/// Clusters that a cache of Linux or somebody who pulled the stick has never marked: nothing may be written over them.
#[test]
fn a_bitmap_that_forgot_something() {
    let image = Image::new("forgot", 4096, 8);
    let (card, mut files, mut random) = (&image.card, image.files(), Random(3));
    let mut tree = Tree::new();
    for i in 0..20 {
        let (path, data) = (format!("/{i}.bin"), random.data(30_000));
        wait(card, || files.write(&path, 0, &data)).unwrap();
        tree.insert(path, Some(data));
    }
    wait(card, || files.tidy()).unwrap();
    let s = Shape::of(&card.file);
    let at = s.bitmap(&card.file);
    let map = bytes(&card.file, at, 512);
    let mut holes = map.clone();
    holes[3..15].fill(0x11);
    card.file.write_all_at(&holes, at).unwrap();
    // It says that somebody was in the middle of something.
    card.file.write_all_at(&[2], 106).unwrap();
    files = image.files();
    let data = random.data(100_000);
    wait(card, || files.write("/new", 0, &data)).unwrap();
    tree.insert("/new".into(), Some(data));
    assert!(look(card).unwrap().tree == tree);
    image.is_fine(&mut files);
    // Two files with the same cluster: hands off.
    let root = bytes(&card.file, s.at(s.root), s.cluster as usize);
    let streams: Vec<usize> = (0..root.len()).step_by(32).filter(|i| root[*i] == 0xC0).collect();
    let mut bad = root.clone();
    bad.copy_within(streams[0] + 20..streams[0] + 24, streams[1] + 20);
    let set = &mut bad[streams[1] - 32..streams[1] + 64];
    let sum = set.iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |s, (_, b)| s.rotate_right(1).wrapping_add(*b as u16));
    set[2..4].copy_from_slice(&sum.to_le_bytes());
    card.file.write_all_at(&bad, s.at(s.root)).unwrap();
    card.file.write_all_at(&[2], 106).unwrap();
    files = image.files();
    card.writes.take();
    assert!(matches!(wait(card, || files.remove("/3.bin")), Err(Fault::Other(why)) if why.contains("damaged")));
    assert!(wait(card, || files.write("/x", 0, b"x")).is_err());
    assert!(card.writes.take().is_empty());
    let mut buffer = [0; 100];
    assert_eq!(wait(card, || files.read("/3.bin", 0, &mut buffer)).unwrap(), 100);
}

fn pattern(from: u64, len: usize) -> Vec<u8> {
    (from..from + len as u64).map(|i| (i ^ i >> 9 ^ i >> 20 ^ i >> 31) as u8).collect()
}

/// More than 4 GB, in a sparse image, and past what 32 bits count.
#[test]
fn a_file_of_five_gigabytes() {
    let image = Image::new("large", 128 << 10, 12 << 10);
    let (card, mut files) = (&image.card, image.files());
    card.most.set(1024);
    card.writes.take();
    // Room first, as somebody else does it, then only here and there.
    let piece = pattern(0, 1 << 20);
    wait(card, || files.write("/large.bin", 0, &piece)).unwrap();
    wait(card, || files.write("/other", 0, b"in its way")).unwrap();
    wait(card, || files.write("/large.bin", 1 << 20, &pattern(1 << 20, 1 << 20))).unwrap();
    wait(card, || files.tidy()).unwrap();
    // One in a single piece whose end nobody has written: 5 GB, of which 3 count.
    let s = Shape::of(&card.file);
    let (size, valid) = (5u64 << 30, 3u64 << 30);
    let root = bytes(&card.file, s.at(s.root), s.cluster as usize);
    let at = (0..root.len()).step_by(32).filter(|i| root[*i] == 0xC0).nth(1).unwrap();
    let mut set = root[at - 32..at + 64].to_vec();
    let first = 2000u32;
    set[33] = 3;
    set[40..48].copy_from_slice(&valid.to_le_bytes());
    set[52..56].copy_from_slice(&first.to_le_bytes());
    set[56..64].copy_from_slice(&size.to_le_bytes());
    let sum = set.iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |s, (_, b)| s.rotate_right(1).wrapping_add(*b as u16));
    set[2..4].copy_from_slice(&sum.to_le_bytes());
    card.file.write_all_at(&set, s.at(s.root) + at as u64 - 32).unwrap();
    let map_at = s.bitmap(&card.file);
    let mut map = bytes(&card.file, map_at, s.clusters.div_ceil(8) as usize);
    (first - 2..first - 2 + size.div_ceil(s.cluster) as u32).for_each(|c| map[c as usize / 8] |= 1 << (c % 8));
    card.file.write_all_at(&map, map_at).unwrap();
    let there = s.at(first);
    for from in [0, (2 << 30) - 100, valid - 1000, (4 << 30) - 50] {
        card.file.write_all_at(&pattern(from, 1000), there + from).unwrap();
    }
    files = image.files();
    let found = wait(card, || files.find("/other")).unwrap();
    assert_eq!(found.entry.size, size);
    // Only nothing gives it another time.
    for time in [TIME, TIME, 0, 0] {
        let before = wait(card, || files.find("/other")).unwrap();
        files.set_time(time, Zone::Central);
        wait(card, || files.patch("/other", 0, &[])).unwrap();
        let now = wait(card, || files.find("/other")).unwrap();
        assert!(now.stamp != before.stamp && (now.cluster, now.entry.size) == (before.cluster, size), "{time}");
    }
    files.set_time(TIME, Zone::Central);
    let mut buffer = vec![1; 1000];
    let mut check = |files: &mut Files<Card>, from: u64, want: &[u8]| {
        assert_eq!(wait(card, || files.read("/other", from, &mut buffer)).unwrap(), want.len(), "{from}");
        assert!(buffer[..want.len()] == *want, "{from}");
        assert_eq!(wait(card, || files.contents(found.cluster, size, from, &mut buffer)).unwrap(), want.len());
        assert!(buffer[..want.len()] == *want, "{from}");
    };
    for from in [0, (2 << 30) - 100, valid - 1000] {
        check(&mut files, from, &pattern(from, 1000));
    }
    // Whatever lies there.
    check(&mut files, (4 << 30) - 50, &[0; 1000]);
    check(&mut files, size - 10, &[0; 10]);
    // In the part that was never written there are zeros up to what is new: 1 GB of them would take too long here.
    let from = valid + (3 << 20);
    wait(card, || files.patch("/other", from, b"here")).unwrap();
    let found = wait(card, || files.find("/other")).unwrap();
    let mut buffer = vec![1; 3000];
    wait(card, || files.read("/other", from - 1000, &mut buffer)).unwrap();
    assert!(buffer[..1000] == [0; 1000] && buffer[1000..1004] == *b"here" && buffer[1004..] == [0; 1996]);
    assert_eq!(found.entry.size, size);
    // It grows at its end past others, so it can't stay in one piece: all of its 40960 clusters get into the table.
    wait(card, || files.patch("/large.bin", 5, b"x")).unwrap();
    // Cut off in the middle: the rest is free again.
    let before = wait(card, || files.room()).unwrap().free;
    wait(card, || files.write("/other", (4 << 30) + 7, b"end")).unwrap();
    assert_eq!(wait(card, || files.find("/other")).unwrap().entry.size, (4 << 30) + 10);
    assert_eq!(wait(card, || files.room()).unwrap().free, before + (1 << 30) - s.cluster);
    image.is_fine(&mut files);
}

#[test]
fn lists_and_faults() {
    let image = Image::new("faults", 4096, 8);
    let (card, mut files) = (&image.card, image.files());
    let f = &mut files;
    assert_eq!(wait(card, || f.list("/")).unwrap(), []);
    wait(card, || f.make_folder("/Größe")).unwrap();
    wait(card, || f.write("/Größe/b.D64", 0, b"12345")).unwrap();
    wait(card, || f.write("/größe/A", 0, b"")).unwrap();
    let list: Vec<_> = wait(card, || f.list("/GRÖSSE")).err().into_iter().collect();
    assert_eq!(list, [Fault::NotFound]);
    let list: Vec<_> = wait(card, || f.list("/GRÖßE/")).unwrap().into_iter().map(|f| (f.entry.name, f.entry.kind, f.entry.size, f.entry.time)).collect();
    assert_eq!(list, [("A".to_string(), Kind::File, 0, TIME), ("b.D64".to_string(), Kind::File, 5, TIME)]);
    assert_eq!(wait(card, || f.remove("/Größe")), Err(Fault::NotEmpty));
    assert_eq!(wait(card, || f.make_folder("/GRÖßE")), Err(Fault::Exists));
    assert_eq!(wait(card, || f.rename("/Größe", "/Größe/x")), Err(Fault::Other("a folder can't be in itself".into())));
    assert_eq!(wait(card, || f.rename("/Größe/a", "/größe/B.d64")), Err(Fault::Exists));
    assert_eq!(wait(card, || f.write("/Größe", 0, b"")), Err(Fault::IsAFolder));
    assert_eq!(wait(card, || f.write("/Größe/b.d64", 9, b"")), Err(Fault::Other("a file has no gaps".into())));
    assert_eq!(wait(card, || f.write("/a:b", 0, b"")), Err(Fault::BadName));
    assert_eq!(wait(card, || f.patch("/Größe/b.d64", 3, b"123")), Err(Fault::Full));
    assert_eq!(wait(card, || f.read("/Größe", 0, &mut [0])), Err(Fault::IsAFolder));
    assert!(wait(card, || f.reserve("/x", 5)).is_err());
    // Another spelling is a change like any other.
    wait(card, || f.rename("/größe/b.d64", "/größe/B.d64")).unwrap();
    assert_eq!(wait(card, || f.find("/größe/b.d64")).unwrap().entry.name, "B.d64");
    image.is_fine(f);
}

/// Whatever is on it.
#[test]
fn a_damaged_disk_is_no_reason_to_panic() {
    let image = Image::new("damaged", 512, 4);
    let (card, mut files, mut random) = (&image.card, image.files(), Random(12));
    for i in 0..30 {
        if i % 10 == 0 {
            wait(card, || files.make_folder(&format!("/f{i}"))).unwrap();
        }
        let data = random.data(i * 200);
        wait(card, || files.write(&format!("/f{}/{i}.txt", i / 10 * 10), 0, &data)).unwrap();
    }
    wait(card, || files.tidy()).unwrap();
    let s = Shape::of(&card.file);
    let whole_image = std::fs::read(&image.path).unwrap();
    // Where there is something: the first block, the table, the bitmap, the folders.
    let mut places: BTreeSet<u64> = (64..113).collect();
    places.extend((0..1200).map(|i| s.table + i));
    places.extend((s.data..whole_image.len() as u64).filter(|i| whole_image[*i as usize] != 0));
    let places: Vec<u64> = places.into_iter().collect();
    for round in 0..1500 {
        let mut seal = false;
        for _ in 0..1 + random.below(4) {
            let at = places[random.below(places.len())];
            card.file.write_all_at(&[random.below(256) as u8], at).unwrap();
            seal |= at >= s.data;
        }
        if seal && round % 2 == 0 {
            // With the right sums, or nothing would come of it.
            let mut data = bytes(&card.file, s.data, 200 * 512);
            for i in (0..data.len() - 640).step_by(32).filter(|i| i % 512 < 512).collect::<Vec<_>>() {
                if data[i] == 0x85 && data[i + 32] == 0xC0 {
                    let end = i + 32 * (1 + data[i + 1].min(18) as usize);
                    let sum = data[i..end].iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |s, (_, b)| s.rotate_right(1).wrapping_add(*b as u16));
                    data[i + 2..i + 4].copy_from_slice(&sum.to_le_bytes());
                }
            }
            card.file.write_all_at(&data, s.data).unwrap();
        }
        if round % 3 == 0 {
            card.file.write_all_at(&[2], 106).unwrap();
        }
        let mut files = image.files();
        let mut buffer = [0; 3000];
        for path in ["/", "/f0", "/f10", "/f20"] {
            for f in wait(card, || files.list(path)).unwrap_or_default().into_iter().take(20) {
                let path = format!("{path}/{}", f.entry.name);
                let _ = wait(card, || files.read(&path, 0, &mut buffer));
                let _ = wait(card, || files.read(&path, f.entry.size / 2, &mut buffer));
                let _ = wait(card, || files.contents(f.cluster, f.entry.size, 700, &mut buffer));
            }
        }
        let _ = wait(card, || files.write("/f10/new", 0, &buffer[..1000]));
        let _ = wait(card, || files.write("/f10/new", 1000, &buffer[..1000]));
        let _ = wait(card, || files.write("/f10/12.txt", 50, &buffer[..700]));
        let _ = wait(card, || files.make_folder("/f20/folder"));
        let _ = wait(card, || files.rename("/f0/3.txt", "/f20/folder/3.txt"));
        let _ = wait(card, || files.replace("/f0/4.txt", "/f0/5.txt"));
        let _ = wait(card, || files.remove("/f0/6.txt"));
        let _ = wait(card, || files.room());
        let _ = wait(card, || files.tidy());
        card.file.write_all_at(&whole_image, 0).unwrap();
        card.writes.take();
    }
}

#[test]
fn several_write_the_same_file() {
    for (i, cluster) in [512, 4096, 32768].into_iter().enumerate() {
        let image = Image::new("several", cluster, 32);
        image.card.most.set([1, 16][i % 2]);
        let mut files = image.files();
        let lost = look(&image.card).unwrap().lost;
        many_writers(&image.card, &mut files, &mut Random(80 + i as u32), cluster as usize, |what| {
            let now = look(&image.card).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(now.lost, lost, "{what}");
            now.tree
        });
        image.is_fine(&mut files);
    }
}
