//! What changes a disk, and what is there when the power goes in the middle of it: at every single block.

mod common;

use common::{Disk, Scratch, contents, fill, made, run};
use flyback_platter::{Areas, BLOCK, Medium, Part, Shape, Table, change, check::check, resize, table::CUT, volume::volume};
use flyback_storage::format::{Kind, Plan};
use std::collections::BTreeMap;

const FROM: u64 = 8192;

/// A disk with one partition, which has this in it.
fn disk(blocks: u64, kind: u8, data: &[u8]) -> Disk {
    let mut all = vec![0; blocks as usize * BLOCK];
    // Whatever was there before.
    all[BLOCK..].chunks_mut(BLOCK).enumerate().for_each(|(i, b)| b.fill((i * 7) as u8 | 1));
    all[FROM as usize * BLOCK..][..data.len()].copy_from_slice(data);
    all[450] = kind;
    all[454..458].copy_from_slice(&(FROM as u32).to_le_bytes());
    all[458..462].copy_from_slice(&(data.len() as u32 / 512).to_le_bytes());
    all[510..512].copy_from_slice(&[0x55, 0xAA]);
    Disk::new(all)
}

fn part(d: &Disk, number: u32) -> Part {
    run(Table::of(d)).unwrap().find(number).cloned().unwrap_or_else(|| panic!("no {number}"))
}

/// It is in order for us and for those who have made the tools, and has these files.
fn is_whole(d: &Disk, number: u32, files: &BTreeMap<String, Vec<u8>>, by_others: bool) {
    let p = part(d, number);
    let v = run(volume(d, p.from, p.len, true)).unwrap();
    assert!(v.why.is_empty(), "{}", v.why);
    let shape = v.shape.unwrap();
    let r = run(check(d, p.from, &shape, |_| ())).unwrap();
    assert!(r.is_good(), "{r:?}");
    assert!(contents(d, p.from, p.len).unwrap() == *files);
    if by_others {
        let s = Scratch::new(&d.image()[p.from as usize * BLOCK..][..p.len as usize * BLOCK]);
        let (ok, said) = s.tool(if matches!(shape, Shape::Fat(_)) { &["fsck.fat", "-n", "-v", "@"] } else { &["fsck.exfat", "-n", "@"] });
        assert!(ok, "{said}");
    }
}

fn nothing(_: u64, _: u64) {}

/// Goes through all moments of a change that has been done once: what was written by then, and any part of what wasn't stored yet.
fn cut_everywhere(before: &Disk, after: &Disk, files: &BTreeMap<String, Vec<u8>>) {
    let log = after.log.take();
    let p = part(before, 1);
    let used = run(async { Areas::of(before, &Table::of(before).await.unwrap(), Some(&p)).await.unwrap() });
    let decides = log.iter().position(|l| matches!(l, Some((0, b)) if (0..4).any(|i| b[450 + i * 16] == CUT))).expect("nothing decides");
    // Before that nothing is touched that somebody knows of. So whatever is there of it, all is as it was.
    for l in log[..decides].iter().flatten() {
        assert!(l.0 != 0 && (l.0 < p.from || l.0 >= p.end() || !used.next(l.0, 1).0), "{} is in use", l.0);
    }
    assert!(log[decides - 1].is_none() && log[decides + 1].is_none(), "that one is written alone");
    for n in (0..decides).step_by(decides / 5 + 1) {
        let d = before.with(log[..n].iter().flatten().copied());
        is_whole(&d, 1, files, false);
        assert!(run(resize::finish(&d, &mut nothing)).is_err());
    }
    // From then on it can always be brought to its end, and comes out the same.
    let mut seed = 3u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        seed >> 33
    };
    let rest = &log[decides + 1..];
    let stored = |n: usize| rest[..n].iter().rposition(|l| l.is_none()).map_or(0, |i| i + 1);
    let base = before.with(log[..=decides].iter().flatten().copied());
    for n in (1..=rest.len()).filter(|n| *n < 20 || *n + 20 > rest.len() || n % 211 == 0) {
        let sure = stored(n);
        for how in 0..3 {
            let d = base.with(rest[..n].iter().enumerate().filter(|(i, _)| *i < sure || how == 0 || how == 2 && next() % 2 == 0).filter_map(|(_, l)| *l));
            let is_cut = run(resize::is_cut(&d)).unwrap();
            if is_cut {
                let t = run(Table::of(&d)).unwrap();
                assert!(t.may_change().unwrap_err().contains("part finish"));
                // And once more in the middle of that.
                let again = d.back(|_| true);
                again.left.set(next() as usize % 900);
                if run(resize::finish(&again, &mut nothing)).is_err() {
                    let odd = next();
                    let again = again.back(|i| odd >> (i % 31) & 1 == 0);
                    if run(resize::is_cut(&again)).unwrap() {
                        run(resize::finish(&again, &mut nothing)).unwrap();
                    }
                    assert!(again.is_same(after), "{n} {how}");
                }
                run(resize::finish(&d, &mut nothing)).unwrap();
            }
            assert!(d.is_same(after), "{n} {how}");
        }
    }
}

fn through(image: Vec<u8>, kind: u8, files: BTreeMap<String, Vec<u8>>, sizes: &[u64], all: u64) {
    let mut d = disk(all, kind, &image);
    is_whole(&d, 1, &files, true);
    for len in sizes {
        let after = d.back(|_| true);
        let was = part(&d, 1).len;
        run(resize::resize(&after, 1, *len, &mut nothing)).unwrap_or_else(|why| panic!("{was} to {len}: {why}"));
        assert_eq!(part(&after, 1).len, *len);
        is_whole(&after, 1, &files, true);
        cut_everywhere(&d, &after, &files);
        d = after.back(|_| true);
    }
}

#[test]
fn fat32_grows_and_shrinks() {
    let (image, files) = fill(made(81_920, &["mkfs.fat", "-F", "32", "-s", "1", "-n", "OLD", "@"]), 24);
    through(image, 0x0C, files, &[90_112, 245_760, 98_304, 81_920], 270_000);
}

#[test]
fn exfat_grows_and_shrinks() {
    for cluster in ["512", "4K"] {
        let (image, files) = fill(made(81_920, &["mkfs.exfat", "-c", cluster, "-L", "OLD", "@"]), 24);
        through(image, 0x07, files, &[98_304, 245_760, 40_960, 81_920], 270_000);
    }
}

fn plan(kind: Kind, label: &str) -> Plan {
    Plan { kind, system: false, label: label.into(), serial: 0x1234_5678 }
}

#[test]
fn partitions_come_and_go() {
    let (image, files) = fill(made(163_840, &["mkfs.fat", "-F", "32", "-s", "1", "-n", "OLD", "@"]), 8);
    let d = disk(600_000, 0x0C, &image);
    let gap = run(Table::of(&d)).unwrap().gaps()[0];
    assert_eq!(gap.0, FROM + 163_840);
    for (place, why) in [((FROM, 8192), "something is there"), ((gap.0, gap.1 + 1), "something is there"), ((0, 8192), "something is there"), ((gap.0, 8192), "too small")] {
        assert!(run(change::add(&d, place, &plan(Kind::Fat32, "NEW"), &mut nothing)).unwrap_err().contains(why), "{place:?}");
    }
    assert!(d.log.borrow().is_empty());
    assert_eq!(run(change::add(&d, (gap.0, 204_800), &plan(Kind::Fat32, "NEW"), &mut nothing)), Ok(2));
    let last = run(Table::of(&d)).unwrap().gaps()[0];
    assert_eq!(run(change::add(&d, last, &plan(Kind::Exfat, "Größe"), &mut nothing)), Ok(3));
    let none = BTreeMap::new();
    for (n, files) in [(1, &files), (2, &none), (3, &none)] {
        is_whole(&d, n, files, true);
    }
    // One that is in the way.
    assert!(run(resize::resize(&d, 1, 200_000, &mut nothing)).unwrap_err().contains("room behind it"));
    run(change::format(&d, 2, &plan(Kind::Exfat, "OTHER"), &mut nothing)).unwrap();
    is_whole(&d, 2, &none, true);
    assert_eq!((part(&d, 2).kind, part(&d, 2).len), (7, 204_800));
    run(change::remove(&d, 2)).unwrap();
    assert!(run(change::remove(&d, 2)).is_err() && run(Table::of(&d)).unwrap().find(2).is_none());
    is_whole(&d, 1, &files, false);

    // Each of them has one block that decides.
    let d = d.back(|_| true);
    for (what, last) in [("add", 1), ("format", 1), ("format", 3), ("remove", 3)] {
        let after = d.back(|_| true);
        match what {
            "add" => _ = run(change::add(&after, (gap.0, 163_840), &plan(Kind::Fat32, "NEW"), &mut nothing)).unwrap(),
            "format" => run(change::format(&after, last, &plan(Kind::Exfat, "NEW"), &mut nothing)).unwrap(),
            _ => run(change::remove(&after, last)).unwrap(),
        }
        let log = after.log.take();
        let old = run(Table::of(&d)).unwrap();
        for (i, l) in log.iter().enumerate() {
            let Some((at, b)) = l else { continue };
            if *at == 0 {
                assert!(i == 0 || log[i - 1].is_none(), "{what}: what is before it is stored");
                assert!(log[i + 1].is_none(), "{what}: and it itself");
                let t = run(Table::of(&d.with([(0, *b)]))).unwrap();
                assert!(t.doubt.is_none() && t.parts.iter().all(|p| old.parts.contains(p) || i + 2 == log.len()), "{what}");
            } else {
                // Only where no partition is that has to stay.
                assert!(old.parts.iter().all(|p| what == "format" && p.number == last || *at < p.from || *at >= p.end()), "{what} {at}");
            }
        }
    }
}

#[test]
fn another_name() {
    for (line, kind, new) in [(&["mkfs.fat", "-F", "32", "-s", "1", "-n", "OLD", "@"][..], 0x0C, "NEW 1"), (&["mkfs.fat", "-F", "16", "@"], 6, "FIRST"), (&["mkfs.exfat", "-L", "OLD", "@"], 7, "Größe"), (&["mkfs.exfat", "@"], 7, "First")] {
        let (image, files) = fill(made(81_920, line), 8);
        let d = disk(100_000, kind, &image);
        assert_eq!(run(change::name(&d, &part(&d, 1), new)).as_deref(), Ok(new));
        is_whole(&d, 1, &files, true);
        let p = part(&d, 1);
        assert_eq!(run(volume(&d, p.from, p.len, false)).unwrap().label, new);
        assert!(run(change::name(&d, &p, "far too long a name")).is_err() && run(change::name(&d, &p, "a/b")).is_err());
        // Each block by itself is either the old or the new name.
        assert!(d.log.borrow().iter().flatten().count() <= 3);
    }
}

#[test]
fn what_cannot_be() {
    let (image, files) = fill(made(81_920, &["mkfs.fat", "-F", "32", "-s", "1", "@"]), 24);
    let d = disk(200_000, 0x0C, &image);
    for (len, why) in [(190_464 + 8192, "room behind it"), (60_000, "too small for FAT32"), (1, "too small")] {
        assert!(run(resize::resize(&d, 1, len, &mut nothing)).unwrap_err().contains(why), "{len}");
    }
    assert!(run(resize::resize(&d, 2, 90_000, &mut nothing)).is_err() && run(resize::resize(&d, 1, 81_920, &mut nothing)).is_ok());
    let f = disk(200_000, 6, &made(81_920, &["mkfs.fat", "-F", "16", "@"]));
    assert!(run(resize::resize(&f, 1, 90_112, &mut nothing)).unwrap_err().contains("FAT16 stays"));
    // So full that nothing can move.
    let (image, _) = fill(made(81_920, &["mkfs.exfat", "-c", "4K", "@"]), 90);
    let x = disk(200_000, 7, &image);
    assert!(run(resize::resize(&x, 1, 8192, &mut nothing)).is_err());
    assert!([&d, &f, &x].iter().all(|d| d.log.borrow().iter().flatten().all(|l| l.0 != 0)));
    is_whole(&d, 1, &files, false);
    // With a fault in it nobody moves anything.
    let mut bad = d.image();
    let table = (FROM as usize + 32) * BLOCK;
    bad[table + 50 * 4..][..4].fill(0);
    let bad = Disk::new(bad);
    assert!(run(resize::resize(&bad, 1, 90_112, &mut nothing)).unwrap_err().contains("faults"));
    assert!(bad.log.borrow().is_empty());
}

/// Whatever somebody has written where the journal should be: nothing is changed.
#[test]
fn a_journal_that_is_none() {
    let (image, _) = fill(made(81_920, &["mkfs.fat", "-F", "32", "-s", "1", "@"]), 8);
    let d = disk(200_000, 0x0C, &image);
    let after = d.back(|_| true);
    run(resize::resize(&after, 1, 90_112, &mut nothing)).unwrap();
    let log = after.log.take();
    let decides = log.iter().position(|l| matches!(l, Some((0, _)))).unwrap();
    let cut = d.with(log[..=decides].iter().flatten().copied());
    let at = part(&cut, 1).from;
    for (block, byte) in (0..512).step_by(5).map(|b| (at, b)).chain([(at + 1, 13), (at + 2, 490), (at + 100, 0)]) {
        let mut b: [u8; BLOCK] = run(cut.read(block, 1)).unwrap().try_into().unwrap();
        b[byte] ^= 0x10;
        let bad = cut.with([(block, b)]);
        assert!(run(resize::finish(&bad, &mut nothing)).unwrap_err().contains("damaged"), "{block} {byte}");
        assert!(bad.log.borrow().is_empty());
    }
    run(resize::finish(&cut, &mut nothing)).unwrap();
    assert!(cut.is_same(&after));
}
