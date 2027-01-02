//! Images of hard disks that are made here: for an Amiga and for an old PC. `IMAGES=FOLDER` keeps them, for the tools of other people.

mod common;

use common::{Disk, run};
use flyback_pc::{Asked, Config, Pc};
use flyback_platter::{
    Sort, Table, amiga,
    change::{self, Form, New},
    check, image, resize, volume::volume,
};

const MB: u64 = 2048;
/// 2027-01-02 12:30:05.
const NOW: u64 = 1_798_893_005;

fn disk(blocks: u64) -> Disk {
    Disk::new(vec![0; blocks as usize * 512])
}

fn new(form: Form, label: &str) -> New {
    New { form, label: form.label(label).unwrap(), serial: 0x1234_5678, now: NOW }
}

fn table(d: &Disk) -> Table {
    run(Table::of(d)).unwrap()
}

fn add(d: &Disk, gap: usize, len: Option<u64>, what: &New) -> Result<u32, String> {
    let t = table(d);
    let (from, room) = t.gaps()[gap];
    run(change::add(d, (from, t.round(from, len.unwrap_or(room))), what, &mut |_, _| ()))
}

fn keep(d: &Disk, name: &str) {
    if let Some(folder) = std::env::var_os("IMAGES") {
        std::fs::write(std::path::Path::new(&folder).join(name), d.image()).unwrap();
    }
}

/// Number, what the table calls it, file system, name and whether its map is right: what is free is all but the folder and the maps.
fn seen(d: &Disk) -> Vec<(u32, String, &'static str, String, String)> {
    let t = table(d);
    assert_eq!(t.doubt, None);
    t.parts.iter().map(|p| {
        let v = run(volume(d, p.from, p.len, true)).unwrap();
        if v.kind.starts_with("Amiga") {
            let maps = (p.len - 2).div_ceil(127 * 32);
            assert_eq!(v.free, Some((p.len - 3 - maps - maps.saturating_sub(25).div_ceil(127)) * 512), "{}", v.why);
        }
        (p.number, p.name.clone(), v.kind, v.label, v.why)
    }).collect()
}

#[test]
fn disks_of_an_amiga() {
    let d = disk(100 * MB + 77);
    run(Table::blank(&d, true, 0).unwrap().store(&d)).unwrap();
    assert_eq!((table(&d).sort, table(&d).parts.len(), table(&d).gaps()), (Sort::Rigid, 0, vec![(128, 100 * MB - 128 + 64)]));
    assert_eq!(add(&d, 0, Some(20 * MB), &new(Form::Ofs, "Workbench")), Ok(1));
    assert_eq!(add(&d, 0, Some(70 * MB), &new(Form::Ffs, "Größe")), Ok(2));
    assert_eq!(add(&d, 0, None, &new(Form::Ffs, "Rest")), Ok(3));
    assert!(table(&d).gaps().is_empty() && table(&d).parts.iter().map(|p| p.starts).eq([true, false, false]));
    let of = |n: u32, name: &str, kind: &'static str, label: &str| (n, name.to_string(), kind, label.to_string(), String::new());
    let all = [of(1, "DH0", "Amiga OFS", "Workbench"), of(2, "DH1", "Amiga FFS", "Größe"), of(3, "DH2", "Amiga FFS", "Rest")];
    assert_eq!(seen(&d), all);
    keep(&d, "three.hdf");
    let found = run(image::look(&d, 100 * MB * 512)).unwrap();
    assert_eq!(found.iter().map(|f| (f.place.as_str(), f.volume.label.as_str())).collect::<Vec<_>>(), [("DH0", "Workbench"), ("DH1", "Größe"), ("DH2", "Rest")]);

    // The one in the middle, then the first: the others stay, and what is new gets the name that is free.
    run(change::name(&d, &table(&d).parts[2], "Games")).unwrap();
    run(change::remove(&d, 2)).unwrap();
    assert_eq!(seen(&d), [of(1, "DH0", "Amiga OFS", "Workbench"), of(2, "DH2", "Amiga FFS", "Games")]);
    assert_eq!(add(&d, 0, Some(30 * MB), &new(Form::Ofs, "Again")), Ok(3));
    run(change::remove(&d, 1)).unwrap();
    run(change::format(&d, 1, &new(Form::Ofs, "Empty"), &mut |_, _| ())).unwrap();
    // In the order of their places; the numbers are those of the list.
    assert_eq!(seen(&d), [of(2, "DH1", "Amiga OFS", "Again"), of(1, "DH2", "Amiga OFS", "Empty")]);
    keep(&d, "changed.hdf");
    assert!(add(&d, 0, None, &new(Form::Fat16, "DOS")).unwrap_err().contains("an Amiga's"));
    assert!(run(change::remove(&d, 3)).is_err() && run(resize::resize(&d, 1, 128, &mut |_, _| ())).is_err());

    // Without a table, as Flyback's Amiga takes it. Its blocks are counted in whole tracks.
    for (blocks, form) in [(512, Form::Ofs), (20 * MB, Form::Ofs), (60 * MB + 31, Form::Ffs)] {
        let d = disk(blocks);
        run(change::whole(&d, &new(form, "Work"), &mut |_, _| ())).unwrap();
        assert_eq!((table(&d).sort, table(&d).parts.len()), (Sort::None, 1));
        let v = run(volume(&d, 0, blocks, true)).unwrap();
        assert_eq!((v.label.as_str(), v.why.as_str(), v.free.is_some()), ("Work", "", true));
        assert_eq!(run(change::name(&d, &table(&d).parts[0], "Other")).as_deref(), Ok("Other"));
        assert_eq!(run(image::look(&d, blocks * 512)).unwrap()[0].volume.label, "Other");
        keep(&d, &format!("whole-{blocks}.hdf"));
    }
    assert!(run(change::whole(&disk(200), &new(Form::Ofs, "x"), &mut |_, _| ())).is_err());
}

/// The largest that `mkdisk` makes: a folder that doesn't know all of its maps.
#[test]
fn a_large_one() {
    let d = disk(2000 * MB);
    run(change::whole(&d, &new(Form::Ffs, "Large"), &mut |_, _| ())).unwrap();
    seen(&d);
    let v = run(volume(&d, 0, 2000 * MB, true)).unwrap();
    assert_eq!((v.label.as_str(), v.why.as_str()), ("Large", ""));
    keep(&d, "large.hdf");
}

/// The list of partitions is the old or the new one after every block, and a volume in it can be read, or has nothing on it yet.
#[test]
fn power_goes_at_an_amiga() {
    let d = disk(4 * MB);
    run(Table::blank(&d, true, 0).unwrap().store(&d)).unwrap();
    add(&d, 0, Some(MB), &new(Form::Ofs, "One")).unwrap();
    type Work = Box<dyn Fn(&Disk) -> Result<(), String>>;
    let works: [(Work, usize); 4] = [
        (Box::new(|d| add(d, 0, None, &new(Form::Ffs, "Two")).map(drop)), 2), (Box::new(|d| run(change::remove(d, 1))), 0),
        (Box::new(|d| run(change::format(d, 1, &new(Form::Ffs, "Two"), &mut |_, _| ()))), 1), (Box::new(|d| run(change::name(d, &table(d).parts[0], "Two")).map(drop)), 1),
    ];
    for (work, after) in works {
        let whole = d.back(|_| true);
        work(&whole).unwrap();
        for left in 0..=whole.written.get() {
            let cut = d.back(|_| true);
            cut.left.set(left);
            let done = work(&cut);
            for keep in [0, 1, 2, 3] {
                let now = cut.back(|i| keep == 3 || keep != 0 && i % 2 == keep - 1);
                let t = table(&now);
                assert!(t.sort == Sort::Rigid && t.doubt.is_none() && [1, after].contains(&t.parts.len()), "{left}");
                assert!(done.is_err() || t.parts.len() == after);
                for p in &t.parts {
                    let v = run(volume(&now, p.from, p.len, true)).unwrap();
                    assert!(v.kind.is_empty() || ["One", "Two"].contains(&&*v.label) && v.why.is_empty(), "{left} {keep}: {v:?}");
                }
            }
        }
    }
}

#[test]
fn disks_of_a_pc() {
    for (blocks, form) in [(3 * MB, Form::Fat16), (20 * MB, Form::Fat16), (504 * MB, Form::Fat16), (100 * MB, Form::Fat32), (1000 * MB, Form::Fat16)] {
        let d = disk(blocks);
        d.is_image.set(true);
        run(Table::blank(&d, false, 0x1122_3344).unwrap().store(&d)).unwrap();
        assert_eq!(add(&d, 0, None, &new(form, "GAMES")), Ok(1));
        let (t, image) = (table(&d), d.image());
        let (p, heads) = (&t.parts[0], 16);
        // All but what is left of the last cylinder, and it ends where the BIOS says its last one does.
        assert!(p.from == 63 && p.starts && p.end() % (heads * 63) == 0 && blocks - p.end() < heads * 63, "{p:?}");
        let e = &image[446..462];
        let (head, sector, cylinder) = (e[5] as u64, e[6] as u64 & 63, (e[6] as u64 & 0xC0) << 2 | e[7] as u64);
        let far = blocks > 504 * MB;
        assert_eq!(e[4], match form { Form::Fat16 if far => 0x0E, Form::Fat16 if p.len < 65_536 => 4, Form::Fat16 => 6, _ => 0x0B });
        // What is too far for that says so.
        assert!(!far || e[5..8] == [0xFE, 0xFF, 0xFF]);
        assert!(far || (e[0], &e[1..4], (cylinder * heads + head) * 63 + sector) == (0x80, &[1, 1, 0][..], p.end()));
        let b = &image[63 * 512..][..512];
        assert_eq!((u16::from_le_bytes([b[24], b[25]]), u16::from_le_bytes([b[26], b[27]]) as u64, b[28]), (63, heads, 63));
        let v = run(volume(&d, p.from, p.len, true)).unwrap();
        assert_eq!((v.kind, v.label.as_str(), v.why.as_str()), (form.name(), "GAMES", ""));
        let report = run(check::check(&d, p.from, v.shape.as_ref().unwrap(), |_| ())).unwrap();
        assert!(report.is_good(), "{:?}", report.faults);
        keep(&d, &format!("dos-{}-{}.img", blocks / MB, form.name()));
    }
    // Several, and one that gets another size.
    let d = disk(300 * MB);
    d.is_image.set(true);
    run(Table::blank(&d, false, 1).unwrap().store(&d)).unwrap();
    assert_eq!(add(&d, 0, Some(40 * MB), &new(Form::Fat16, "DOS")), Ok(1));
    assert_eq!(add(&d, 0, Some(100 * MB), &new(Form::Fat32, "WIN")), Ok(2));
    let t = table(&d);
    assert!(t.parts[0].starts && !t.parts[1].starts && t.parts[1].from.is_multiple_of(1008));
    for len in [200 * MB, 70 * MB] {
        let len = t.round(t.parts[1].from, len);
        run(resize::resize(&d, 2, len, &mut |_, _| ())).unwrap();
        let p = table(&d).parts[1].clone();
        let v = run(volume(&d, p.from, p.len, true)).unwrap();
        assert!(p.len == len && p.end().is_multiple_of(1008) && v.label == "WIN" && run(check::check(&d, p.from, v.shape.as_ref().unwrap(), |_| ())).unwrap().is_good());
    }
    keep(&d, "dos-two.img");
    assert!(add(&d, 0, None, &new(Form::Ofs, "x")).unwrap_err().contains("a PC's"));
    assert!(new(Form::Fat16, "x").fits(&d, 63, 1000).is_err());
}

/// The screen of our PC after a while, started from this image.
fn screen(d: &Disk) -> Vec<u8> {
    let image = d.image();
    let mut pc = Pc::new(&Config { sectors: (image.len() / 512) as u32, ..Config::default() });
    for _ in 0..120 {
        while !pc.run() {
            let data = match pc.asked().unwrap().clone() {
                Asked::Read { from, len } => image[from as usize * 512..][..len].to_vec(),
                Asked::Write { .. } => panic!("nothing writes here"),
            };
            pc.answer(Some(&data));
        }
    }
    (0..80 * 25).map(|i| pc.letter(2 * i)).collect()
}

/// From the BIOS over the first sector of the disk to that of the partition. And the BIOS counts as the table does.
#[test]
fn a_pc_starts_from_it() {
    for blocks in [20 * MB, 504 * MB, 2000 * MB] {
        let d = disk(blocks);
        d.is_image.set(true);
        run(Table::blank(&d, false, 1).unwrap().store(&d)).unwrap();
        add(&d, 0, None, &new(Form::Fat16, "DOS")).unwrap();
        if blocks == 20 * MB {
            let text = String::from_utf8_lossy(&screen(&d)).to_string();
            assert!(text.contains("No DOS on this disk yet: start from a floppy, then SYS C:"), "{text}");
        }
        // Asks the BIOS for the place of the last sector: cylinder, sector and head stand at the left above.
        let mut ask = *b"\xB4\x08\xB2\x80\xCD\x13\xB8\x00\xB8\x8E\xC0\x26\x88\x2E\x00\x00\x26\x88\x0E\x02\x00\x26\x88\x36\x04\x00\xEB\xFE";
        let mut first = d.image()[63 * 512..][..512].to_vec();
        first[..ask.len()].swap_with_slice(&mut ask);
        let s = screen(&d.with([(63, first.try_into().unwrap())]));
        assert_eq!((s[1] & 63, s[2] as u32 + 1), (63, 16), "{blocks}: cylinder {}", (s[1] as u32 & 0xC0) << 2 | s[0] as u32);
    }
}

#[test]
fn names() {
    assert_eq!(amiga::label(" Größe 1 ").as_deref(), Ok("Größe 1"));
    assert!(["", "a:b", "a/b", "漢字", &"x".repeat(31)].iter().all(|n| amiga::label(n).is_err()));
    assert!(Form::Fat16.label("games").as_deref() == Ok("GAMES") && Form::Fat16.label("twelve chars").unwrap_err().contains("for FAT has"));
}
