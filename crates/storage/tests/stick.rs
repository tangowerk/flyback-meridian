//! From the commands to the files, against a device that does what it should, that doesn't, and that is pulled out.

mod common;

use common::{EXFAT, Image, Random, Rig, fsck, mkfs};
use flyback_files::{Error as Trouble, Files};
use flyback_storage::{Error, State, What, share, sim::{Device, Trick, Unit}};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const START: u64 = 2048;

fn long(data: &mut [u8], at: usize, n: u32) {
    data[at..at + 4].copy_from_slice(&n.to_le_bytes());
}

/// With a table of partitions: kind and contents.
fn with_mbr(parts: &[(u8, &[u8])]) -> Vec<u8> {
    let mut disk = vec![0; START as usize * 512];
    disk[510..512].copy_from_slice(&[0x55, 0xAA]);
    for (i, (kind, data)) in parts.iter().enumerate() {
        let (from, e) = ((disk.len() / 512) as u32, 446 + i * 16);
        disk[e + 4] = *kind;
        long(&mut disk, e + 8, from);
        long(&mut disk, e + 12, (data.len() / 512) as u32);
        disk.extend_from_slice(data);
    }
    disk
}

fn crc(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ *b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()))
}

fn with_gpt(parts: &[&[u8]]) -> Vec<u8> {
    let mut disk = vec![0; START as usize * 512];
    let mut entries = vec![0; 128 * 128];
    for (data, e) in parts.iter().zip(entries.chunks_mut(128)) {
        let from = (disk.len() / 512) as u64;
        e[..16].fill(0xA2);
        e[32..40].copy_from_slice(&from.to_le_bytes());
        e[40..48].copy_from_slice(&(from + data.len() as u64 / 512 - 1).to_le_bytes());
        disk.extend_from_slice(data);
    }
    disk.resize(disk.len() + 33 * 512, 0);
    let last = disk.len() as u64 / 512 - 1;
    disk[510..512].copy_from_slice(&[0x55, 0xAA]);
    disk[450] = 0xEE;
    long(&mut disk, 454, 1);
    long(&mut disk, 458, last as u32);
    for (at, table) in [(1, 2), (last, last - 32)] {
        let mut head = [0; 512];
        head[..8].copy_from_slice(b"EFI PART");
        head[12] = 92;
        head[24..32].copy_from_slice(&at.to_le_bytes());
        head[72..80].copy_from_slice(&table.to_le_bytes());
        (head[80], head[84]) = (128, 128);
        long(&mut head, 88, crc(&entries));
        let sum = crc(&head[..92]);
        long(&mut head, 16, sum);
        disk[at as usize * 512..][..512].copy_from_slice(&head);
        disk[table as usize * 512..][..entries.len()].copy_from_slice(&entries);
    }
    disk
}

/// What a person would see of it: label, kind, and "" or why not.
fn seen(disk: Vec<u8>) -> Vec<(String, String, String)> {
    let volumes = Rig::of(&Image::new(disk)).volumes().unwrap();
    let why = |v: &flyback_storage::Volume| match &v.what {
        What::Files(_) => v.locked.unwrap_or("").to_string(),
        What::No(why) => why.clone(),
    };
    volumes.iter().map(|v| (v.label.clone(), v.kind.to_string(), why(v))).collect()
}

fn is(label: &str, kind: &str, why: &str) -> (String, String, String) {
    (label.into(), kind.into(), why.into())
}

#[test]
fn volumes_in_every_kind_of_table() {
    let (a, b) = (mkfs("table-a", 16, 4, 5000, "FIRST", "11112222"), mkfs("table-b", 32, 1, 66_000, "", "33334444"));
    let want = vec![is("FIRST", "FAT16", ""), is("", "FAT32", "")];
    assert_eq!(seen(a.clone()), want[..1]);
    assert_eq!(seen(b.clone()), want[1..]);
    assert_eq!(seen(with_mbr(&[(6, &a), (0x0C, &b)])), want);
    let gpt = with_gpt(&[&a, &b]);
    assert_eq!(seen(gpt.clone()), want);
    // The second copy of the table counts, but nothing is written then.
    let mut broken = gpt.clone();
    broken[512 + 60] ^= 1;
    assert_eq!(seen(broken.clone())[0].2, "its first partition table is damaged");
    let len = broken.len();
    broken[len - 512 + 60] ^= 1;
    assert_eq!(seen(broken), [is("", "", "its partition table is damaged")]);
    // Logical partitions: each has a table of its own.
    let mut chain = vec![0; 512];
    chain[510..].copy_from_slice(&[0x55, 0xAA]);
    let mut second = chain.clone();
    (chain[450], chain[466], second[450]) = (6, 5, 0x0C);
    long(&mut chain, 454, 1);
    long(&mut chain, 458, a.len() as u32 / 512);
    long(&mut chain, 470, a.len() as u32 / 512 + 1);
    long(&mut chain, 474, 1);
    long(&mut second, 454, 1);
    long(&mut second, 458, b.len() as u32 / 512);
    let inside = [&chain[..], &a, &second, &b].concat();
    assert_eq!(seen(with_mbr(&[(0x0F, &inside)])), want);
}

#[test]
fn others_are_named_and_never_touched() {
    let of = |at: usize, text: &[u8]| {
        let mut data = vec![0; 200 * 512];
        data[at..at + text.len()].copy_from_slice(text);
        data
    };
    for (data, kind) in [(of(3, b"NTFS    "), "NTFS"), (of(1080, &[0x53, 0xEF]), "ext4"), (of(1024, b"H+"), "HFS+"), (of(65536 + 64, b"_BHRfS_M"), "Btrfs")] {
        let want = [is("", kind, &format!("{kind}: can't be read yet"))];
        assert_eq!((seen(data.clone()), seen(with_mbr(&[(7, &data)]))), (want.to_vec(), want.to_vec()));
    }
    assert_eq!(seen(vec![0; 4096]), [is("", "", "no file system that is known here")]);
    // It says that it is larger than its place.
    let a = mkfs("cut", 16, 4, 5000, "CUT", "1");
    assert_eq!(seen(a[..a.len() / 2].to_vec())[0].2, "FAT that says it is larger than its partition");
    // Doubts: it can be read, but not changed.
    let mut damaged = a.clone();
    damaged[4 * 512] ^= 1;
    assert_eq!(seen(damaged), [is("CUT", "FAT16", "the beginning of its tables is damaged")]);
    // The same for exFAT, which has a sum over its first blocks.
    let a = mkfs("ex-cut", EXFAT, 8, 1000, "Größe", "1234");
    let want = |why: &str| [is("Größe", "exFAT", why)];
    assert_eq!((seen(a.clone()), seen(with_mbr(&[(7, &a)])), seen(with_gpt(&[&a]))), (want("").to_vec(), want("").to_vec(), want("").to_vec()));
    assert_eq!(seen(a[..a.len() / 2].to_vec())[0].2, "exFAT that says it is larger than its partition");
    for at in [100, 5 * 512 + 9, 11 * 512 + 77] {
        let mut damaged = a.clone();
        damaged[at] ^= 1;
        assert_eq!(seen(damaged), want("its first blocks are damaged"));
    }
    let mut four = a.clone();
    four[108] = 12;
    assert_eq!(seen(four)[0].2, "exFAT with sectors that aren't 512 bytes long: can't be read");
    let a = mkfs("cut", 16, 4, 5000, "CUT", "1");
    let mut twice = with_mbr(&[(6, &a), (6, &a)]);
    long(&mut twice, 446 + 16 + 8, START as u32 + 8);
    assert_eq!(seen(twice)[0].2, "its partitions overlap");
}

#[test]
fn a_locked_or_doubtful_one_is_only_read() {
    let image = Image::new(mkfs("locked", 16, 4, 5000, "LOCKED", "1"));
    for doubt in [false, true] {
        let image = image.copy();
        if doubt {
            image.0.borrow_mut()[4 * 512] ^= 1;
        }
        let before = image.0.borrow().clone();
        let mut rig = Rig::of(&image);
        rig.device.units[0].protected = !doubt;
        let mut files = Files::new(rig.part().unwrap());
        assert!(rig.tree(&mut files).unwrap().is_empty());
        assert_eq!(rig.write(&mut files, "/a.txt", b"text", 512), Err(Trouble::Card(Error::Protected)));
        assert!(*image.0.borrow() == before && !rig.device.seen.iter().any(|c| c.0 == 0x2A));
    }
}

#[test]
fn nothing_is_written_because_it_was_plugged_in_or_read() {
    let image = Image::new(mkfs("quiet", 32, 8, 66_000, "QUIET", "1"));
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    rig.write(&mut files, "/a.txt", b"text", 512).unwrap();
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    let before = image.0.borrow().clone();
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    rig.tree(&mut files).unwrap();
    rig.wait(|| files.room()).unwrap();
    (0..100_000).for_each(|_| rig.turn());
    assert!(*image.0.borrow() == before && rig.device.seen.iter().all(|c| !matches!(c.0, 0x2A | 0x8A | 0x35)));
}

/// The disk below, by way of the drive.
/// Of the files, whose folders know everything then.
fn files_disk(rig: &mut Rig, files: &mut Files<flyback_storage::Part>) -> std::rc::Rc<flyback_storage::Disk> {
    rig.wait(|| files.settle()).unwrap();
    rig.line.drive.disks()[0].clone().unwrap()
}

#[test]
fn large_files_take_few_commands() {
    let image = Image::new(mkfs("large", 32, 64, 66_000, "LARGE", "1"));
    let data = Random(7).bytes(20 << 20);
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    let before = rig.device.seen.len();
    rig.write(&mut files, "/a.bin", &data, 256 << 10).unwrap();
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    let wrote = rig.device.seen.split_off(before);
    let (writes, syncs) = (wrote.iter().filter(|c| c.0 == 0x2A).count(), wrote.iter().filter(|c| c.0 == 0x35).count());
    // The contents in commands of 64 KB, and every 8 MB the tables and the folder.
    assert!(writes < 20 * 16 + 40 && syncs <= 16, "{writes} writes, {syncs} syncs");
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    let before = rig.device.seen.len();
    assert!(rig.read(&mut files, "/a.bin", 16 << 10).unwrap() == data);
    let reads = rig.device.seen.len() - before;
    assert!(reads < data.len() / (120 << 10) * 12 / 10 + 40, "{reads} reads");
    // By its place alone, from anywhere.
    let found = rig.wait(|| files.find("/a.bin")).unwrap();
    for from in [0, 5, 1 << 20, (19 << 20) + 511, data.len() as u64 - 3] {
        let mut buffer = vec![0; 70_000];
        let n = rig.wait(|| files.contents(found.cluster, data.len() as u64, from, &mut buffer)).unwrap();
        assert!(buffer[..n] == data[from as usize..data.len().min(from as usize + 70_000)]);
    }
}

type Step = Box<dyn Fn(&mut Rig, &mut Files<flyback_storage::Part>) -> Result<(), Trouble<Error>>>;
type Tree = BTreeMap<String, Option<Vec<u8>>>;

/// Some of everything that changes a volume; after each step the tree as it has to be.
fn steps() -> Vec<(&'static str, Step)> {
    let bytes = |seed, n| Random(seed).bytes(n);
    let (a, b, c) = (bytes(1, 9000), bytes(2, 3000), bytes(3, 20_000));
    vec![
        ("new", Box::new({ let a = a.clone(); move |r, f| r.write(f, "/keep/first file.bin", &a, 100_000) })),
        ("short", Box::new({ let b = b.clone(); move |r, f| r.write(f, "/keep/B.BIN", &b, 100_000) })),
        ("over", Box::new({ let c = c.clone(); move |r, f| r.write(f, "/keep/first file.bin", &c, 100_000) })),
        ("rename", Box::new(|r, f| r.wait(|| f.rename("/keep/B.BIN", "/keep/another name.bin")))),
        ("move", Box::new(|r, f| r.wait(|| f.rename("/keep/another name.bin", "/moved.bin")))),
        ("replace", Box::new(|r, f| r.wait(|| f.replace("/moved.bin", "/keep/first file.bin")))),
        ("folder", Box::new(|r, f| r.wait(|| f.make_folder("/a new folder with a long name")))),
        ("on", Box::new({ let a = a.clone(); move |r, f| r.wait(|| f.write("/keep/first file.bin", 3000, &a)) })),
        // It grows piece by piece, and the folder hears of it at the end.
        ("grow", Box::new({ let c = c.clone(); move |r, f| [0..700, 700..5000, 5000..5120, 5120..20_000].into_iter().try_for_each(|p| r.wait(|| f.write("/keep/first file.bin", 12_000 + p.start as u64, &c[p.clone()]))) })),
        // Others are read meanwhile, and whoever changes something has the rest told first.
        ("grow and read", Box::new({ let c = c.clone(); move |r, f| {
            let mut some = [0; 700];
            r.wait(|| f.read("/keep/old.bin", 0, &mut some))?;
            for (i, p) in c.chunks(1500).enumerate() {
                r.wait(|| f.write("/keep/first file.bin", 32_000 + i as u64 * 1500, p))?;
                r.wait(|| f.read("/keep/old.bin", 1000, &mut some))?;
            }
            Ok(())
        } })),
        ("remove", Box::new(|r, f| r.wait(|| f.remove("/keep/first file.bin")))),
        ("folder away", Box::new(|r, f| r.wait(|| f.remove("/a new folder with a long name")))),
    ]
}

fn prepared(name: &str, fat: u32, per_cluster: u32) -> Image {
    let image = Image::new(mkfs(name, fat, per_cluster, if fat == 32 { 66_000 } else { 5000 }, "CUTS", "1"));
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    rig.wait(|| files.make_folder("/keep")).unwrap();
    rig.write(&mut files, "/keep/old.bin", &Random(9).bytes(5000), 512).unwrap();
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    image
}

fn tree(image: &Image) -> Tree {
    let mut rig = Rig::of(image);
    let mut files = Files::new(rig.part().unwrap());
    rig.tree(&mut files).unwrap()
}

/// Whether this may be left in the middle of a step: all of the old or all of the new, or both, as something that moves has two names for a moment.
fn is_between(now: &Tree, before: &Tree, after: &Tree) -> bool {
    let has = |t: &Tree, (p, d): (&String, &Option<Vec<u8>>)| t.get(p) == Some(d);
    now.iter().all(|e| has(before, e) || has(after, e))
        && before.iter().filter(|e| has(after, *e)).all(|e| has(now, e))
        && (before.iter().all(|e| has(now, e)) || after.iter().all(|e| has(now, e)))
}

/// Pulled out at every command, with a cache that then keeps any part of what it had: what is there is always the tree before a step or after it.
fn pulled_out(name: &str, fat: u32, per_cluster: u32, no_sync: bool) {
    let image = prepared(name, fat, per_cluster);
    let mut trees = vec![tree(&image)];
    let (steps, whole) = (steps(), image.copy());
    let mut rig = Rig::of(&whole);
    let mut files = Files::new(rig.part().unwrap());
    let first = rig.jobs;
    for (what, step) in &steps {
        step(&mut rig, &mut files).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let disk = files_disk(&mut rig, &mut files);
        rig.stored(&disk).unwrap();
        trees.push(tree(&whole));
    }
    let last = rig.jobs;
    assert!(last - first > 50 && trees.windows(2).all(|t| t[0] != t[1]));
    let mut random = Random(4711);
    for cut in first..=last {
        for luck in 0..3 {
            let image = image.copy();
            let mut rig = Rig::of(&image);
            rig.device.no_sync = no_sync;
            let mut files = Files::new(rig.part().unwrap());
            rig.gone_at = Some(cut);
            let mut done = 0;
            for (_, step) in &steps {
                if step(&mut rig, &mut files).is_err() {
                    break;
                }
                if rig.wait(|| files.settle()).is_err() {
                    break;
                }
                let Some(disk) = rig.line.drive.disks()[0].clone() else { break };
                if rig.stored(&disk).is_err() {
                    break;
                }
                done += 1;
            }
            rig.device.units[0].cut(|_| match luck {
                0 => false,
                1 => true,
                _ => random.below(2) == 0,
            });
            let now = tree(&image);
            // What was said to be stored is.
            assert!(is_between(&now, &trees[done], &trees[(done + 1).min(trees.len() - 1)]), "{name}: pulled out at {cut} ({luck}), {done} steps done, then {:?}: {:?}", steps.get(done).map(|s| s.0), now.iter().map(|(p, d)| (p, d.as_ref().map(Vec::len))).collect::<Vec<_>>());
            let two_names = now.contains_key("/moved.bin") && now.keys().any(|k| k.ends_with("name.bin") || trees[done].get("/moved.bin") == now.get(k) && k != "/moved.bin");
            if luck == 2 && cut % 4 == 0 && !two_names {
                assert_eq!(fsck(&format!("{name}-fsck"), &image.0.borrow()), "", "pulled out at {cut}");
            }
        }
    }
}

#[test]
fn pulled_out_at_every_command_fat16() {
    pulled_out("cuts16", 16, 1, false);
}

#[test]
fn pulled_out_at_every_command_fat32() {
    pulled_out("cuts32", 32, 1, false);
}

#[test]
fn pulled_out_at_every_command_exfat() {
    pulled_out("cuts-ex", EXFAT, 1, false);
}

#[test]
fn pulled_out_at_every_command_exfat_large() {
    pulled_out("cuts-ex-large", EXFAT, 64, false);
}

#[test]
fn pulled_out_without_a_cache() {
    pulled_out("cuts-no-cache", 16, 4, true);
}

/// Every trick at every command: everything goes well in the end, or it is said that it doesn't, and what is there is right.
#[test]
fn a_device_that_misbehaves_once_does_no_harm() {
    let image = prepared("tricks", 16, 4);
    let tricks = [
        Trick::StallCommand, Trick::StallData(0), Trick::StallData(13), Trick::StallData(512), Trick::StallStatus, Trick::Short(0), Trick::Short(7), Trick::Short(512), Trick::WrongTag,
        Trick::WrongSignature, Trick::ShortStatus, Trick::Phase, Trick::Residue(1), Trick::Residue(u32::MAX), Trick::Silent(0), Trick::Silent(2), Trick::Refuse(6, 0x29, 0), Trick::Refuse(2, 4, 1),
        Trick::Refuse(3, 0x11, 0), Trick::Refuse(4, 0x44, 0), Trick::Refuse(11, 0, 0), Trick::Forget,
    ];
    let whole = image.copy();
    let mut rig = Rig::of(&whole);
    let mut files = Files::new(rig.part().unwrap());
    for (_, step) in steps() {
        step(&mut rig, &mut files).unwrap();
    }
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    let (want, count) = (tree(&whole), rig.device.seen.len());
    let (mut well, mut all) = (0, 0);
    for trick in tricks {
        for at in 0..count {
            let image = image.copy();
            let mut rig = Rig::of(&image);
            rig.device.tricks = (0..at).map(|_| None).chain([Some(trick)]).collect();
            let done = (|| {
                let mut files = Files::new(rig.part().map_err(Trouble::Card)?);
                // Later it may just be away.
                let disk = files_disk(&mut rig, &mut files);
                for (_, step) in steps() {
                    step(&mut rig, &mut files)?;
                }
                rig.stored(&disk).map_err(Trouble::Card)
            })();
            all += 1;
            if done.is_ok() {
                rig.device.units[0].cut(|_| false);
                assert!(tree(&image) == want, "{trick:?} at {at}: {:?}", rig.log);
                well += 1;
            } else {
                // Whatever is there makes sense.
                tree(&image);
            }
        }
    }
    println!("{well} of {all} went well");
    assert!(well * 100 > all * 90, "only {well} of {all} went well");
}

#[test]
fn blocks_that_cant_be_read() {
    let image = prepared("bad", 16, 4);
    let data = Random(5).bytes(300_000);
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    rig.write(&mut files, "/big.bin", &data, 64 << 10).unwrap();
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    let place = image.0.borrow().windows(512).step_by(512).position(|b| *b == data[200 * 512..201 * 512]).unwrap();
    let mut rig = Rig::of(&image);
    rig.device.units[0].bad = vec![place as u64];
    let mut files = Files::new(rig.part().unwrap());
    let mut buffer = vec![0; 512];
    // Those around it can be, and the rest stays in use.
    for i in [198, 199, 200, 201, 202, 0, 500] {
        let read = rig.wait(|| files.read("/big.bin", i * 512, &mut buffer));
        assert_eq!(read, if i == 200 { Err(Trouble::Card(Error::Read)) } else { Ok(512) }, "{i}");
        assert!(i == 200 || buffer == data[i as usize * 512..][..512]);
    }
    rig.write(&mut files, "/more.bin", &data, 64 << 10).unwrap();
}

#[test]
fn small_commands_only() {
    let image = prepared("small", 32, 8);
    let data = Random(5).bytes(1 << 20);
    let mut rig = Rig::of(&image);
    rig.device.most = 65536;
    let mut files = Files::new(rig.part().unwrap());
    rig.write(&mut files, "/big.bin", &data, 256 << 10).unwrap();
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    assert!(rig.read(&mut files, "/big.bin", 32 << 10).unwrap() == data);
    let refused = rig.device.seen.iter().filter(|c| c.1 > 65536).count();
    assert!(refused <= 2, "{refused} commands were too large");
}

#[test]
fn card_readers() {
    let (a, b) = (Image::new(mkfs("reader-a", 16, 4, 5000, "AAA", "1")), Image::new(mkfs("reader-b", 16, 4, 5000, "BBB", "2")));
    let units = vec![Unit::new(None), Unit::new(Some(a.clone())), Unit::new(None)];
    let mut rig = Rig::new(Device::new(units));
    let first = rig.volumes().unwrap();
    assert_eq!(first[0].label, "AAA");
    let disk = rig.line.drive.disks()[1].clone().unwrap();
    assert_eq!(rig.until(|r| (!r.line.drive.states().contains(&State::Starting)).then(|| r.line.drive.states())).unwrap(), [State::Empty, State::Ready, State::Empty]);
    // Another card in another slot, and then one in the place of the first.
    rig.device.units[2].change(Some(b.clone()));
    assert_eq!(rig.volumes().unwrap()[0].label, "BBB");
    assert_eq!(disk.why_dead(), None);
    let What::Files(part) = first.into_iter().next().unwrap().what else { panic!() };
    let mut files = Files::new(part);
    rig.wait(|| files.write("/a.txt", 0, b"text")).unwrap();
    rig.stored(&disk).unwrap();
    rig.device.units[2].change(None);
    rig.device.units[1].change(Some(b.clone()));
    let before = b.0.borrow().clone();
    // Nothing for the first card goes to the second one.
    for i in 0..50 {
        let _ = rig.wait(|| files.write(&format!("/{i}.txt"), 0, b"text"));
    }
    assert_eq!(disk.why_dead(), Some(Error::Gone));
    assert!(*b.0.borrow() == before);
    assert_eq!(rig.volumes().unwrap()[0].label, "BBB");
}

#[test]
fn ejected() {
    let image = prepared("eject", 16, 4);
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    rig.write(&mut files, "/a.txt", b"text", 512).unwrap();
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    rig.line.drive.eject(&disk);
    assert!(rig.until(|r| (r.line.drive.states()[0] == State::Ejected).then_some(())).is_some());
    let before = rig.device.seen.len();
    assert_eq!(rig.wait(|| files.write("/b.txt", 0, b"text")), Err(Trouble::Card(Error::Gone)));
    (0..200_000).for_each(|_| rig.turn());
    assert!(rig.line.drive.take_found().is_none() && rig.device.seen[before..].iter().all(|c| !matches!(c.0, 0x28 | 0x2A)));
    rig.device.units[0].cut(|_| false);
    assert_eq!(tree(&image)["/a.txt"].as_deref(), Some(&b"text"[..]));
}

/// As a real one does: it says at once that its cache is stored, and has lost it when the power goes right after.
#[test]
fn parked_before_the_power_goes() {
    for parks in [false, true] {
        let image = prepared(&format!("park-{parks}"), 16, 4);
        let mut rig = Rig::of(&image);
        rig.device.units[0].lies = true;
        let mut files = Files::new(rig.part().unwrap());
        rig.write(&mut files, "/a.txt", b"text", 512).unwrap();
        let disk = files_disk(&mut rig, &mut files);
        rig.stored(&disk).unwrap();
        if parks {
            assert!(rig.until(|_| disk.park().then_some(())).is_some() && rig.device.units[0].stopped);
            // Whoever writes afterwards has to ask again. It is told to start before.
            rig.write(&mut files, "/b.txt", b"more", 512).unwrap();
            assert!(!disk.park());
            assert!(rig.until(|_| disk.park().then_some(())).is_some() && rig.device.units[0].stopped);
        }
        rig.device.units[0].cut(|_| false);
        let now = tree(&image);
        assert_eq!((now.get("/a.txt").cloned().flatten().as_deref(), now.contains_key("/b.txt")), (parks.then_some(&b"text"[..]), parks));
        // Its power stayed on: it still stands, and is told to start.
        let mut rig = Rig::of(&image);
        rig.device.units[0].stopped = true;
        assert!(rig.part().is_ok() && !rig.device.units[0].stopped);
    }
}

/// What a stick has lost only shows if it is asked again.
#[test]
fn read_again_from_the_stick_itself() {
    for hides in [false, true] {
        read_again(hides);
    }
}

fn read_again(hides: bool) {
    let image = Image::new(vec![7; 1 << 20]);
    let mut rig = Rig::of(&image);
    rig.device.units[0].hides = hides;
    (0..100_000).for_each(|_| rig.turn());
    let disk = rig.line.drive.disks()[0].clone().unwrap();
    let get = |rig: &mut Rig| {
        rig.until(|_| disk.is_there(100).unwrap().then_some(())).unwrap();
        let mut block = [0; 512];
        assert!(disk.read(100, &mut block).unwrap());
        block[0]
    };
    disk.write(100, &[8; 512]).unwrap();
    assert!(!disk.forget() && get(&mut rig) == 8);
    rig.stored(&disk).unwrap();
    assert_eq!(get(&mut rig), 8);
    image.0.borrow_mut()[100 * 512..][..512].fill(9);
    assert_eq!(get(&mut rig), 8);
    // Also after it was stopped.
    assert!(rig.until(|_| disk.park().then_some(())).is_some() && rig.device.units[0].stopped);
    // It is let alone meanwhile.
    let end = rig.now + 5_000_000;
    rig.until(|r| (r.now > end).then_some(())).unwrap();
    assert!(rig.until(|_| disk.forget().then_some(())).is_some());
    assert!(get(&mut rig) == 9 && !rig.device.units[0].stopped);
}

#[test]
fn sizes_and_sectors_that_cant_be() {
    let say = |change: &dyn Fn(&mut Unit<Image>)| {
        let mut unit = Unit::new(Some(Image::new(vec![0; 1 << 20])));
        change(&mut unit);
        let mut rig = Rig::new(Device::new(vec![unit]));
        (0..100_000).for_each(|_| rig.turn());
        (rig.line.drive.states(), rig.line.drive.take_found().is_some())
    };
    let no = |why: &str| (vec![State::No(why.into())], false);
    assert_eq!(say(&|u| u.block = 4096), no("sectors of 4096 bytes can't be read, only of 512"));
    assert_eq!(say(&|u| u.claims = Some(0)), no("it doesn't say how large it is"));
    assert_eq!(say(&|u| u.claims = Some(1 << 60)), no("a size that can't be: 1152921504606846976 blocks"));
    assert_eq!(say(&|u| u.kind = 5), no("not a disk"));
    // More than 2 TB, beyond what the short commands can say.
    assert!(say(&|u| u.claims = Some(1 << 33)).1);
}

/// Anything instead of the contents, everywhere: no panic, no end that never comes, and nothing outside of its partition is written.
fn prepared_to_do_harm(seed: u32, fat: u32) {
    let name = format!("harm-{fat}-{seed}");
    let inner = prepared(&name, fat, 1);
    let len = inner.0.borrow().len();
    let disk = with_mbr(&[(0x0C, &inner.0.borrow()), (0x83, &vec![0xAB; 64 * 512])]);
    let start = START as usize * 512;
    let mut random = Random(seed);
    // Where it is worth it: the first block, the tables, the folders.
    let table = if fat == EXFAT { 24 * 512 } else { 32 * 512 };
    // Where mkfs.exfat has the bitmap and the folders.
    let folders = if fat == EXFAT { (24 << 10, 64 << 10) } else { (len.min(1 << 20) / 2, 1 << 19) };
    let places = [(0, 512), (0, 90), (446, 66), (table, 1024), folders];
    for round in 0..150 {
        let image = Image::new(disk.clone());
        for _ in 0..1 + random.below(12) {
            let (from, n) = places[random.below(places.len())];
            let (from, whole) = (from + random.below(n), random.below(3) == 0);
            let base = if (446..512).contains(&from) && random.below(2) == 0 { 0 } else { start };
            let value = [0, 1, 2, 3, 0x7F, 0x80, 0xFF, random.below(256) as u8][random.below(8)];
            let n = if whole { 4 } else { 1 };
            image.0.borrow_mut()[base + from..][..n].fill(value);
        }
        let before = image.0.borrow().clone();
        let mut rig = Rig::of(&image);
        let Ok(volumes) = rig.volumes() else { continue };
        for v in volumes {
            let What::Files(part) = v.what else { continue };
            let mut files = Files::new(part);
            let _ = rig.wait(|| files.room());
            let mut folders = vec![String::from("/")];
            for _ in 0..20 {
                let Some(folder) = folders.pop() else { break };
                for f in rig.wait(|| files.list(&folder)).unwrap_or_default().into_iter().take(20) {
                    let path = format!("{}/{}", folder.trim_end_matches('/'), f.entry.name);
                    let mut buffer = vec![0; 4096];
                    let _ = rig.wait(|| files.read(&path, 0, &mut buffer));
                    let _ = rig.wait(|| files.contents(f.cluster, f.entry.size, f.entry.size / 2, &mut buffer));
                    folders.push(path);
                }
            }
            let _ = rig.write(&mut files, "/keep/new.bin", &[1; 5000], 2000);
            let _ = rig.wait(|| files.remove("/keep/old.bin"));
        }
        (0..2000).for_each(|_| rig.turn());
        rig.device.units[0].sync();
        let after = image.0.borrow();
        // The table and the gap behind it are nobody's.
        assert!(after[..start.min(512)] == before[..start.min(512)], "round {round}");
    }
}

#[test]
fn harmful_fat16() {
    prepared_to_do_harm(1, 16);
}

#[test]
fn harmful_fat16_again() {
    prepared_to_do_harm(2, 16);
}

#[test]
fn harmful_exfat() {
    prepared_to_do_harm(4, EXFAT);
    prepared_to_do_harm(5, EXFAT);
}

#[test]
fn harmful_fat32() {
    prepared_to_do_harm(3, 32);
}

/// Answers without any sense to everything.
#[test]
fn a_device_that_talks_nonsense() {
    use flyback_storage::{Answer, Broken, Drive, Job, Outcome, STATUS, Stage, Why};
    let mut random = Random(99);
    for _ in 0..400 {
        let (mut drive, mut now, mut looks) = (Drive::new(), 0, Vec::new());
        for _ in 0..3000 {
            now += 1000;
            if let Some(disk) = drive.take_found() {
                looks.push(flyback_storage::Look::new(disk));
            }
            looks.retain_mut(|l| l.poll().is_pending());
            let Some(job) = drive.poll(now) else { continue };
            let nonsense = random.below(4) == 0;
            drive.answer(match job {
                Job::Restart => break,
                Job::Units => Answer::Units(Some(random.below(256) as u8)),
                Job::Clear(_) | Job::Reset => Answer::Done(random.below(8) > 0),
                Job::Status { .. } | Job::Exchange { .. } if random.below(40) == 0 => Answer::Done(true),
                Job::Status { .. } => Answer::Outcome(Outcome { data: flyback_storage::Data::None, got: 0, status: Ok(([0; STATUS], random.below(20))) }),
                Job::Exchange { command, mut data, .. } => {
                    if let flyback_storage::Data::In(pages, len) = &mut data {
                        let n = (*len).min(600);
                        pages[0].0[..n].copy_from_slice(&random.bytes(n));
                        // Now and then something that lets it go on.
                        if command[15] == 0x25 && !nonsense {
                            pages[0].0[..8].copy_from_slice(&[0, 1, 0, 0, 0, 0, 2, 0]);
                        }
                        if command[15] == 0x12 && !nonsense {
                            pages[0].0[0] = 0;
                        }
                    }
                    let mut status = [0; STATUS];
                    status[..4].copy_from_slice(b"USBS");
                    status[4..8].copy_from_slice(&command[4..8]);
                    let got = if nonsense { random.below(1 << 20) } else { data.len() };
                    let status = match random.below(30) {
                        0 => Err(Broken { stage: [Stage::Command, Stage::Data, Stage::Status][random.below(3)], why: [Why::Stall, Why::Failed, Why::Timeout][random.below(3)] }),
                        1 => Ok((random.bytes(STATUS).try_into().unwrap(), STATUS)),
                        2 => Ok((status, random.below(99))),
                        _ => Ok((status, STATUS)),
                    };
                    Answer::Outcome(Outcome { data, got, status })
                }
            });
        }
    }
}

/// A file that grows takes clusters that only the memory knows of: they are nobody else's, they count, and when there are no more nothing is lost.
#[test]
fn a_file_grows_until_the_stick_is_full() {
    grows_until_full("full", 16);
}

#[test]
fn a_file_grows_until_an_exfat_is_full() {
    grows_until_full("full-ex", EXFAT);
}

fn grows_until_full(name: &str, fat: u32) {
    let image = Image::new(mkfs(name, fat, 2, 5000, "FULL", "1"));
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    let free = rig.wait(|| files.room()).unwrap().free;
    let data = Random(11).bytes(free as usize + 100_000);
    rig.write(&mut files, "/other.bin", &data[..3000], 1000).unwrap();
    let mut at = 0;
    let why = loop {
        let piece = &data[at..at + 7000];
        match rig.wait(|| files.write("/a.bin", at as u64, piece)) {
            Ok(()) => at += piece.len(),
            Err(why) => break why,
        }
        // In between somebody else is asked for, and changes something.
        if at % 70_000 == 0 {
            let (n, piece) = ((at / 70_000) as u64, &data[..100]);
            rig.wait(|| files.write("/other.bin", 2900 + n * 100, piece)).unwrap();
        }
    };
    assert!(matches!(why, Trouble::Fault(_)) && format!("{why:?}").contains("Full"), "{why:?}");
    let left = rig.wait(|| files.room()).unwrap().free;
    assert!(left < 7000 && at as u64 + left + 3 * 1024 + (at as u64 / 700) + 2048 >= free, "{left} of {free} are free, {at} written");
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    assert!(rig.read(&mut files, "/a.bin", 30_000).unwrap() == data[..at]);
    assert_eq!(rig.wait(|| files.room()).unwrap().free, left);
    assert_eq!(fsck(&format!("{name}-fsck"), &image.0.borrow()), "");
}

/// One that takes no long commands gets short ones, and long ones again only after many that went well.
#[test]
fn one_long_command_that_goes_wrong() {
    let image = Image::new(mkfs("long", 32, 8, 70_000, "LONG", "1"));
    let mut rig = Rig::of(&image);
    rig.line.drive.set_most(512 << 10);
    let mut files = Files::new(rig.part().unwrap());
    let data = Random(12).bytes(20 << 20);
    rig.device.most = 65536;
    rig.write(&mut files, "/a.bin", &data[..10 << 20], 512 << 10).unwrap();
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    let refused = rig.device.seen.iter().filter(|c| c.1 > 65536).count();
    assert!((1..=4).contains(&refused), "{refused} commands were too large");
    rig.device.most = usize::MAX;
    rig.device.seen.clear();
    (0..3).for_each(|_| rig.write(&mut files, "/b.bin", &data, 512 << 10).unwrap());
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    assert!(rig.device.seen.iter().any(|c| c.1 == 512 << 10));
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    assert!(rig.read(&mut files, "/a.bin", 512 << 10).unwrap() == data[..10 << 20] && rig.read(&mut files, "/b.bin", 512 << 10).unwrap() == data);
}

/// All steps, with something done to the device at one command. The error, if it doesn't get to the end, and the rig.
fn all_steps(image: &Image, set: impl FnOnce(&mut Rig)) -> (Result<(), Trouble<Error>>, Rig) {
    let mut rig = Rig::of(image);
    let done = (|| {
        let mut files = Files::new(rig.part().map_err(Trouble::Card)?);
        let disk = files_disk(&mut rig, &mut files);
        set(&mut rig);
        for (_, step) in steps() {
            step(&mut rig, &mut files)?;
        }
        rig.wait(|| files.settle())?;
        rig.stored(&disk).map_err(Trouble::Card)
    })();
    (done, rig)
}

/// It stops answering at any command, in the middle of what is written, and only a reset of its port helps: nobody notices, and nothing is lost.
fn hangs(name: &str, fat: u32, per_cluster: u32) {
    let image = prepared(name, fat, per_cluster);
    let whole = image.copy();
    let (done, rig) = all_steps(&whole, |r| r.device.seen.clear());
    done.unwrap();
    let (want, count) = (tree(&whole), rig.device.seen.len());
    assert!(count > 50);
    let mut random = Random(99);
    for at in 0..count {
        // Its cache survives, or it has none that would.
        for no_sync in [false, true] {
            let image = image.copy();
            let (done, mut rig) = all_steps(&image, |r| {
                r.device.no_sync = no_sync;
                let hang = Trick::Hang(random.below(240));
                r.device.tricks = (0..at).map(|_| None).chain([Some(hang)]).collect();
            });
            assert_eq!(done, Ok(()), "{name}: hangs at {at}: {:?}", rig.log);
            assert_eq!(rig.restarts, 1, "{:?}", rig.log);
            rig.device.units[0].cut(|_| false);
            assert!(tree(&image) == want, "{name}: hangs at {at}: {:?}", rig.log);
        }
    }
}

#[test]
fn hangs_at_every_command_fat16() {
    hangs("hangs16", 16, 4);
}

#[test]
fn hangs_at_every_command_fat32() {
    hangs("hangs32", 32, 1);
}

#[test]
fn hangs_at_every_command_exfat() {
    hangs("hangsex", EXFAT, 8);
}

/// Without its cache it has only what it has stored: that is enough if it told the truth about that, and else nothing more is written to it.
#[test]
fn hangs_and_loses_its_cache() {
    let image = prepared("hangs-cache", 16, 4);
    let whole = image.copy();
    let (done, rig) = all_steps(&whole, |r| r.device.seen.clear());
    done.unwrap();
    let (want, count) = (tree(&whole), rig.device.seen.len());
    let mut refused = 0;
    for at in 0..count {
        for lies in [false, true] {
            let image = image.copy();
            let left = Rc::new(RefCell::new(Vec::new()));
            let (there, keeps) = (left.clone(), image.clone());
            let (done, mut rig) = all_steps(&image, |r| {
                r.device.units[0].lies = lies;
                r.device.tricks = (0..at).map(|_| None).chain([Some(Trick::Hang(3))]).collect();
                r.while_away = Some(Box::new(move |d| {
                    d.units[0].cut(|_| false);
                    *there.borrow_mut() = keeps.0.borrow().clone();
                }));
            });
            if done.is_ok() {
                rig.device.units[0].sync();
                assert!(tree(&image) == want, "hangs at {at}, lies {lies}: {:?}", rig.log);
            } else {
                assert!(lies, "hangs at {at}: {done:?}, {:?}", rig.log);
                refused += 1;
                rig.device.units[0].sync();
                assert!(*image.0.borrow() == *left.borrow(), "hangs at {at}: something was written after all: {:?}", rig.log);
            }
        }
    }
    assert!(refused * 2 > count, "only {refused} of {count}");
}

/// Something else is in one block when it comes back, any of those that were written, or of the beginning, or it has another size. Then nothing is
/// written to it. Only those that weren't stored yet don't matter: they are written anew.
#[test]
fn another_one_in_its_place_gets_nothing() {
    let image = prepared("hangs-other", 16, 4);
    let whole = image.copy();
    all_steps(&whole, |_| {}).0.unwrap();
    let want = tree(&whole);
    // What is done to it: the size, a byte, or a block that is as it was before.
    enum Change {
        Size,
        Byte(usize),
        Old(usize),
    }
    let run = |change: Change| {
        let changed = image.copy();
        let left = Rc::new(RefCell::new(Vec::new()));
        let written = Rc::new(RefCell::new(Vec::new()));
        let (there, all, keeps, before) = (left.clone(), written.clone(), changed.clone(), image.copy());
        let (done, mut rig) = all_steps(&changed, |r| {
            r.device.tricks = (0..60).map(|_| None).chain([Some(Trick::Hang(0))]).collect();
            r.while_away = Some(Box::new(move |d| {
                d.units[0].sync();
                let (mut now, old) = (keeps.0.borrow_mut(), before.0.borrow());
                *all.borrow_mut() = (0..now.len() / 512).filter(|i| now[i * 512..][..512] != old[i * 512..][..512]).collect();
                match change {
                    Change::Size => {
                        let len = now.len();
                        now.truncate(len - 512);
                    }
                    Change::Byte(at) => now[at] ^= 1,
                    Change::Old(block) => now[block * 512..][..512].copy_from_slice(&old[block * 512..][..512]),
                }
                *there.borrow_mut() = now.clone();
            }));
        });
        let is_refused = done.is_err();
        rig.device.units[0].sync();
        if is_refused {
            assert_eq!(done, Err(Trouble::Card(Error::Gone)));
            assert!(*changed.0.borrow() == *left.borrow(), "something was written after all: {:?}", rig.log);
            // It is simply a new one, and can be used.
            assert!(rig.part().is_ok(), "{:?}", rig.log);
        } else {
            assert!(tree(&changed) == want, "{:?}", rig.log);
        }
        (is_refused, written.take())
    };
    let (is_refused, written) = run(Change::Size);
    assert!(is_refused && written.len() > 20);
    assert!(run(Change::Byte(40)).0);
    let refused = written.iter().filter(|block| run(Change::Old(**block)).0).count();
    println!("{refused} of {} refused", written.len());
    assert!(refused * 4 > written.len() * 3);
}

#[test]
fn nobody_waits_for_ever() {
    let image = prepared("hangs-long", 16, 4);
    // It is away for too long, hangs with every command, or never gets ready.
    for how in ["long", "always", "never ready"] {
        let image = image.copy();
        let (done, rig) = all_steps(&image, |r| {
            r.device.tricks = (0..40).map(|_| None).chain([Some(Trick::Hang(1))]).collect();
            r.while_away = Some(Box::new(move |d| match how {
                "long" => d.tricks.clear(),
                "always" => d.tricks = (0..6).map(|_| None).chain([Some(Trick::Hang(1)); 100]).collect(),
                _ => d.tricks = [Some(Trick::Refuse(2, 4, 1)); 3000].into(),
            }));
            if how == "long" {
                r.away = 11_000_000;
            }
        });
        assert!(done.is_err() && rig.restarts < 12, "{how}: {done:?}, {} restarts: {:?}", rig.restarts, rig.log);
        println!("{how}: {} s, {} restarts", rig.now / 1_000_000, rig.restarts);
    }
}

/// One that is only slow gets the time that it needs, once that is known.
#[test]
fn slow_but_there() {
    let image = prepared("slow", 16, 4);
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    rig.slow = 12_000_000;
    rig.write(&mut files, "/slow.bin", &Random(1).bytes(3000), 3000).unwrap();
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    assert!(rig.restarts == 1, "{} restarts: {:?}", rig.restarts, rig.log);
    rig.device.units[0].cut(|_| false);
    assert_eq!(tree(&image)["/slow.bin"], Some(Random(1).bytes(3000)));
}

/// All sockets share one supply: two write at the same time, the others wait for their turn, and it isn't held against them.
#[test]
fn two_write_at_the_same_time() {
    let images: Vec<Image> = ["one", "two", "three", "four"].iter().map(|n| prepared(&format!("share-{n}"), 16, 4)).collect();
    let mut rigs: Vec<Rig> = images.iter().map(Rig::of).collect();
    let disks: Vec<_> = rigs.iter_mut().map(|r| r.disk().unwrap()).collect();
    let at = disks[0].about.blocks - 900;
    for (disk, n) in disks.iter().zip(1..) {
        for i in 0..900 {
            disk.write(at + i, &[n; 512]).unwrap();
        }
    }
    let mut now = rigs.iter().map(|r| r.now).max().unwrap();
    rigs.iter_mut().for_each(|r| r.slow = 3_000_000);
    let mut most = 0;
    while !disks.iter().all(|d| d.is_stored().unwrap()) {
        share(rigs.iter_mut().map(|r| &mut r.line), now);
        for rig in &mut rigs {
            rig.now = now;
            rig.go_on();
        }
        most = most.max(rigs.iter().filter(|r| r.is_writing()).count());
        now = rigs.iter().map(|r| r.now).max().unwrap();
        assert!(now < 600_000_000, "{:?}", rigs.iter().map(|r| &r.log).collect::<Vec<_>>());
    }
    assert_eq!(most, 2);
    for (rig, n) in rigs.iter_mut().zip(1..) {
        assert!(rig.restarts == 0 && !rig.log.iter().any(|l| l.contains("Lost")), "{:?}", rig.log);
        rig.device.units[0].cut(|_| false);
        let data = images[n as usize - 1].0.borrow();
        assert!(data[at as usize * 512..][..900 * 512].iter().all(|b| *b == n));
    }
}

/// A block that comes anew after the device has the old one, in the same round: it counts once.
#[test]
fn written_twice_in_one_round_is_stored() {
    let image = prepared("twice", 16, 4);
    let mut rig = Rig::of(&image);
    let mut files = Files::new(rig.part().unwrap());
    let disk = files_disk(&mut rig, &mut files);
    rig.stored(&disk).unwrap();
    let at = disk.about.blocks - 1;
    disk.write(at, &[1; 512]).unwrap();
    rig.device.seen.clear();
    rig.until(|r| r.device.seen.iter().any(|c| matches!(c.0, 0x2A | 0x8A)).then_some(())).unwrap();
    disk.write(at, &[2; 512]).unwrap();
    rig.stored(&disk).unwrap();
    rig.device.units[0].cut(|_| false);
    assert!(image.0.borrow().ends_with(&[2; 512]));
}

/// Some take a second to stop, and whoever uses them waits so long.
#[test]
fn it_stops_only_when_somebody_asks() {
    let image = Image::new(vec![7; 1 << 20]);
    let mut rig = Rig::of(&image);
    (0..100_000).for_each(|_| rig.turn());
    let disk = rig.line.drive.disks()[0].clone().unwrap();
    let park = |rig: &mut Rig| rig.until(|_| disk.park().then_some(())).unwrap();
    park(&mut rig);
    assert!(std::mem::take(&mut rig.device.units[0].stopped));
    // Asked again: it has stopped, and needn't do so once more.
    assert!(disk.park());
    (0..100_000).for_each(|_| rig.turn());
    assert!(!rig.device.units[0].stopped && disk.park());
    // Nobody has asked since this was written.
    disk.write(100, &[8; 512]).unwrap();
    rig.stored(&disk).unwrap();
    (0..100_000).for_each(|_| rig.turn());
    assert!(!rig.device.units[0].stopped);
    park(&mut rig);
    assert!(rig.device.units[0].stopped);
}

/// An image that goes onto a disk, by somebody who always has more: what is stored is free again meanwhile, and not only at the end.
#[test]
fn a_long_round_is_stored_in_between() {
    let image = Image::new(vec![7; 48 << 20]);
    let mut rig = Rig::of(&image);
    (0..100_000).for_each(|_| rig.turn());
    let disk = rig.line.drive.disks()[0].clone().unwrap();
    let (mut held, mut most) = (Vec::new(), 0);
    for (i, at) in (0..disk.about.blocks).step_by(128).enumerate() {
        rig.until(|_| disk.has_room().unwrap().then_some(())).unwrap();
        let data: Rc<[u8]> = vec![i as u8; 128 * 512].into();
        held.push(Rc::downgrade(&data));
        disk.write_many(at, 128, &data, 0).unwrap();
        most = most.max(held.iter().filter(|d| d.strong_count() > 0).count());
    }
    rig.stored(&disk).unwrap();
    rig.device.units[0].cut(|_| false);
    assert!(image.0.borrow().chunks(128 * 512).enumerate().all(|(i, some)| some.iter().all(|b| *b == i as u8)));
    // 8 MB in its cache, 2 MB that wait, and a little.
    assert!(most <= 12 << 4, "{} KB are held", most * 64);
}
