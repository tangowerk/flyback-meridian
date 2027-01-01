//! What others have made is understood as they say it, and what is damaged does no harm.

mod common;

use common::*;
use flyback_platter::{Medium, Shape, Sort, Table, check::check, image, volume::volume};

fn look(d: &Disk) -> flyback_platter::Volume {
    run(volume(d, 0, d.blocks(), true)).unwrap()
}

#[test]
fn file_systems_of_others() {
    for (blocks, line, kind, cluster, label) in [
        (2880, &["mkfs.fat", "-F", "12", "-n", "FLOPPY", "@"][..], "FAT12", 512, "FLOPPY"),
        (100_000, &["mkfs.fat", "-F", "16", "-n", "SIXTEEN", "@"], "FAT16", 2048, "SIXTEEN"),
        (200_000, &["mkfs.fat", "-F", "32", "-s", "1", "-n", "BIG ONE", "@"], "FAT32", 512, "BIG ONE"),
        (200_000, &["mkfs.exfat", "-L", "Größe", "-c", "4K", "@"], "exFAT", 4096, "Größe"),
    ] {
        let image = made(blocks, line);
        let empty = look(&Disk::new(image.clone()));
        assert_eq!((empty.kind, empty.cluster, &*empty.label, &*empty.why), (kind, cluster, label, ""));
        let d = if blocks < 5000 {
            let s = Scratch::new(&image);
            let file = Scratch::new(&[7; 5000]);
            s.must(&["mcopy", "-i", "@", file.0.to_str().unwrap(), "::A longer name.txt"]);
            Disk::new(s.read())
        } else {
            let (image, files) = fill(image, 40);
            let d = Disk::new(image);
            let there = contents(&d, 0, blocks).unwrap();
            let odd: Vec<_> = files.iter().filter(|(n, data)| there.get(*n) != Some(data)).map(|(n, data)| (n, data.len(), there.get(n).map(Vec::len))).collect();
            assert!(there.len() == files.len() && odd.is_empty(), "{kind} {} {}: {odd:?}", there.len(), files.len());
            d
        };
        let v = look(&d);
        assert!(v.free < empty.free);
        // Linux counts the same.
        let s = Scratch::new(&d.image());
        if kind == "exFAT" {
            s.must(&["fsck.exfat", "-n", "@"]);
        } else {
            let said = s.must(&["fsck.fat", "-n", "@"]);
            let used = v.clusters as u64 - v.free.unwrap() / v.cluster as u64;
            assert!(said.contains(&format!("{used}/{} clusters", v.clusters)), "{said} {used}");
        }
        let shape = v.shape.unwrap();
        let report = run(check(&d, 0, &shape, |_| ())).unwrap();
        assert!(report.is_good() && report.files > 0, "{kind}: {report:?}");
        // Both ways to read a table say the same.
        if let Shape::Fat(f) = &shape {
            let chains = flyback_platter::tree::Chains::new(&d, &shape, 0);
            let mut all = Vec::new();
            run(f.entries(&d, 0, 0, |n, e| all.push((n, e)))).unwrap();
            for (n, e) in all.into_iter().skip(2).step_by(7) {
                let next = run(chains.next(n)).unwrap();
                assert_eq!(next, match e { flyback_platter::fat::END => u32::MAX, e if f.is_inside(e) => e, _ => 0 }, "{kind} {n}");
            }
        }
    }
}

#[test]
fn tables_of_others() {
    // What sfdisk has written to an empty disk of 64 MB, each block behind its number.
    let table = |written: &[u8]| {
        let mut all = vec![0; 64 << 20];
        for block in written.chunks(520) {
            let at = u64::from_le_bytes(block[..8].try_into().unwrap()) as usize;
            all[at * 512..][..512].copy_from_slice(&block[8..]);
        }
        Disk::new(all)
    };
    // start=2048, size=20480, type=c, bootable; start=24576, size=40960, type=5; start=26624, size=8192, type=83; start=36864, size=8192, type=7
    let d = table(include_bytes!("tables/dos.bin"));
    let t = run(Table::of(&d)).unwrap();
    assert_eq!((t.sort, t.doubt), (Sort::Mbr, None));
    assert_eq!(t.parts.iter().map(|p| (p.number, p.from, p.len, p.kind, p.starts)).collect::<Vec<_>>(), [(1, 2048, 20480, 0x0C, true), (5, 26624, 8192, 0x83, false), (6, 36864, 8192, 7, false)]);
    assert_eq!(t.gaps(), [(65536, 65536 - 8192)]);
    assert_eq!((t.reach(&t.parts[0]), t.free()), (22528, Some(3)));
    assert!(t.with(5, None).is_err());

    // start=2048, size=20480, name="first"; start=40960, size=8192, name="Größe"
    let d = table(include_bytes!("tables/gpt.bin"));
    let t = run(Table::of(&d)).unwrap();
    assert_eq!((t.sort, t.doubt), (Sort::Gpt, None));
    assert_eq!(t.parts.iter().map(|p| (p.number, p.from, p.len, &*p.name)).collect::<Vec<_>>(), [(1, 2048, 20480, "first"), (2, 40960, 8192, "Größe")]);
    assert!(t.may_change().is_err());
    // Its second copy helps.
    let mut image = d.image();
    image[512 + 80] ^= 1;
    let t = run(Table::of(&Disk::new(image.clone()))).unwrap();
    assert_eq!((t.parts.len(), t.doubt), (2, Some("its first table is damaged")));
    let end = image.len() - 512;
    image[end..].fill(0);
    let t = run(Table::of(&Disk::new(image))).unwrap();
    assert_eq!((t.parts.len(), t.doubt), (0, Some("its table of partitions is damaged")));
    // A file system without a table, and nothing at all.
    let t = run(Table::of(&Disk::new(made(100_000, &["mkfs.fat", "@"])))).unwrap();
    assert_eq!((t.sort, t.parts.len(), t.parts[0].len), (Sort::None, 1, 100_000));
    assert_eq!(run(Table::of(&Disk::new(vec![0; 1 << 20]))).unwrap().sort, Sort::Empty);
}

/// What `check` is there for.
#[test]
fn faults_are_found() {
    for (line, kind) in [(&["mkfs.fat", "-F", "32", "-s", "1", "@"][..], "FAT32"), (&["mkfs.exfat", "-c", "4K", "@"], "exFAT")] {
        let (image, _) = fill(made(200_000, line), 24);
        let d = Disk::new(image);
        let v = look(&d);
        let shape = v.shape.unwrap();
        let (table, data) = match &shape {
            Shape::Fat(f) => (vec![f.reserved, f.reserved + f.table_len], f.data),
            Shape::Exfat(x) => (vec![x.table], x.data),
        };
        let entry = |n: u32, new: u32| {
            let mut image = d.image();
            table.iter().for_each(|t| image[*t as usize * 512 + n as usize * 4..][..4].copy_from_slice(&new.to_le_bytes()));
            Disk::new(image)
        };
        let report = |d: &Disk| run(check(d, 0, &shape, |_| ())).unwrap();
        // The chain of some file: the first entry that goes on.
        let old = d.image();
        let n = (8..).find(|n| (1000..60000).contains(&u32::from_le_bytes(old[table[0] as usize * 512 + n * 4..][..4].try_into().unwrap())) || *n > 2000).unwrap_or(0) as u32;
        let n = if n > 2000 { (8..2000).find(|n| { let e = u32::from_le_bytes(old[table[0] as usize * 512 + *n as usize * 4..][..4].try_into().unwrap()); e > 1 && e < 60000 }).unwrap() } else { n };
        for (new, says) in [(0, "its chain breaks off"), (n, "another one has, too"), (shape.clusters() + 9, "its chain breaks off")] {
            let r = report(&entry(n, new));
            assert!(r.faults.iter().any(|f| f.contains(says)), "{kind} {new}: {r:?}");
        }
        if kind == "FAT32" {
            let mut image = d.image();
            image[table[1] as usize * 512 + 400] ^= 1;
            assert!(report(&Disk::new(image)).faults.iter().any(|f| f.contains("tables differ")));
            // One that nobody has.
            let free = (100..60000).find(|n| old[table[0] as usize * 512 + n * 4..][..4] == [0; 4]).unwrap() as u32;
            let r = report(&entry(free, 0x0FFF_FFFF));
            assert_eq!((r.faults.len(), r.lost), (0, 512));
        } else {
            let mut image = d.image();
            image[data as usize * 512 + 1000] |= 1;
            assert_eq!(report(&Disk::new(image)).lost, 4096);
        }
    }
}

/// An image with a hard disk of an Amiga, and damaged ones of all kinds: nothing here may panic or go on for ever.
#[test]
fn damaged_ones_do_no_harm() {
    let mut seed = 1u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    for line in [&["mkfs.fat", "-F", "12", "@"][..], &["mkfs.fat", "-F", "32", "-s", "1", "@"], &["mkfs.exfat", "-c", "4K", "@"]] {
        let blocks = if line.contains(&"12") { 2880 } else { 200_000 };
        let image = made(blocks, line);
        let image = if blocks < 5000 { image } else { fill(image, 8).0 };
        let good = Disk::new(image);
        let all = good.image();
        let used: Vec<u64> = (0..blocks).filter(|i| all[*i as usize * 512..][..512] != [0; 512]).take(400).collect();
        for _ in 0..if cfg!(debug_assertions) { 60 } else { 400 } {
            let d = good.clone();
            for _ in 0..1 + next() % 6 {
                let at = if next() % 3 == 0 { 0 } else { used[next() as usize % used.len()] };
                let mut b = run(d.read(at, 1)).unwrap();
                for _ in 0..1 + next() % 4 {
                    b[next() as usize % 512] = [0, 1, 0xFF, 0x7F, next() as u8][next() as usize % 5];
                }
                run(d.write(at, b)).unwrap();
            }
            let _ = run(Table::of(&d)).map(|t| t.gaps());
            if let Ok(v) = run(volume(&d, 0, blocks, true)) && let Some(shape) = v.shape {
                let _ = run(check(&d, 0, &shape, |_| ()));
            }
            let _ = run(image::look(&d, blocks * 512));
        }
    }
}
