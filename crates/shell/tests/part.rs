//! `part`, all the way through the program that commands outside of the kernel run in.

mod common;

use common::{Desk, Fake, disk, made};
use flyback_home::{Kind, Part, Platter, Setting};

fn desk(columns: usize) -> Desk {
    let mut world = Fake::new();
    let card = disk(140_000, &[(0x0C, 8192, &made(80_000, &["mkfs.fat", "-F", "32", "-s", "1", "-n", "FLYBACK"], "a.txt"))]);
    let stick = disk(200_000, &[
        (0x0C, 2048, &made(70_000, &["mkfs.fat", "-F", "32", "-s", "1", "-n", "HOLIDAY", "-i", "12345678"], "b.txt")),
        (0x07, 81_920, &made(60_000, &["mkfs.exfat", "-L", "Größe"], "")),
    ]);
    let platter = |number, name: &str, data: Vec<u8>, volumes: &[(&str, u64)], locked: &str| {
        (Platter { number, name: name.into(), blocks: data.len() as u64 / 512, volumes: volumes.iter().map(|v| (v.0.into(), v.1)).collect(), locked: locked.into() }, data, false)
    };
    world.platters = vec![
        platter(0, "SD card", card, &[("", 0)], "Flyback was started from it"),
        platter(3, "Stick 3.0", stick, &[("HOLIDAY", 2048), ("Größe", 81_920)], ""),
    ];
    world.values.insert("status", Setting { value: 1, min: 0, max: 1, words: &["off", "on"] });
    Desk::new(world, "/home", columns)
}

fn data_back(d: &mut Desk, before: &[(Platter, Vec<u8>, bool)]) {
    let table = 2048 * 512 + 32 * 512;
    d.world.platters[1].1[table + 400..][..4].copy_from_slice(&before[1].1[table + 400..][..4]);
}

#[test]
fn what_is_there() {
    let mut d = desk(80);
    let before = d.world.platters.clone();
    assert_eq!(d.run("part"), "\
card  68M  SD card, MBR
  card:1   39M  FAT32  38M free  /
  -        24M  free
3  97M  Stick 3.0, MBR
  3:1      34M  FAT32  33M free  /usb/HOLIDAY
  -       4.0M  free
  3:2      29M  exFAT  27M free  /usb/Größe
  -        24M  free");
    assert_eq!(d.run("lsblk"), d.run("part list"));
    let all = d.run("part show 3");
    for line in ["disk      3, 97M (102400000 bytes)", "device    Stick 3.0", "table     MBR", "  1         2048   34M  FAT32  33M free  HOLIDAY", "  -       147456   24M  free"] {
        assert!(all.lines().any(|l| l == line), "{line}: {all}");
    }
    let all = d.run("part show 3:1");
    for line in ["partition 3:1, 34M (35840000 bytes)", "folder    /usb/HOLIDAY", "blocks    2048 to 72047", "type      0C, FAT32", "serial    1234-5678", "clusters  68874 of 512", "free      33M (34962944 bytes)"] {
        assert!(all.lines().any(|l| l == line), "{line}: {all}");
    }
    assert_eq!(d.run("part show /usb/holiday"), all);
    assert!(d.run("part show Größe").contains("\nholds     exFAT\nname      Größe\n"), "{}", d.last());
    assert_eq!(d.run("part check 3:1"), "3:1: all is in order, 1 file and 0 folders");
    assert_eq!(d.run("part check card"), "card: all is in order, 1 file and 0 folders");
    for (line, says) in [("part show", "show what?"), ("part show 9", "no such disk"), ("part show 3:7", "no partition 7"), ("part check 3", "which partition? 3:1"), ("part nonsense", "there is no nonsense"), ("part show /home", "a folder"), ("part check 3 4", "check what?")] {
        assert!(d.run(line).contains(says), "{line}: {}", d.last());
    }
    // A chain that leads nowhere.
    let (_, data, _) = &mut d.world.platters[1];
    let table = 2048 * 512 + 32 * 512;
    data[table + 100 * 4..][..4].fill(0);
    assert!(d.run("part check 3:1 || echo bad").contains("bad"), "{}", d.last());
    assert!(d.run("part check 3:1").contains("its chain breaks off"), "{}", d.last());
    data_back(&mut d, &before);
    assert!(before == d.world.platters);
}

#[test]
fn images() {
    let mut d = desk(80);
    let stick = d.world.platters[1].1.clone();
    d.world.put("/home/stick.img", Kind::File, &stick);
    d.world.put("/home/none.img", Kind::File, &[0; 5000]);
    assert!(d.run("part show stick.img").contains("image     ~/stick.img, 97M"), "{}", d.last());
    assert!(d.run("part show stick.img:2").contains("holds     exFAT"), "{}", d.last());
    assert!(d.run("part check ~/stick.img:1").ends_with("all is in order, 1 file and 0 folders"), "{}", d.last());
    assert!(d.run("part show none.img").contains("table     empty"), "{}", d.last());
}

/// Says yes, where it is asked once.
fn go_on(d: &mut Desk, line: &str) -> String {
    let question = d.run(line);
    d.press(0x4F);
    d.press(0x28);
    d.settle();
    question
}

#[test]
fn images_for_an_amiga() {
    let mut d = desk(80);
    let before = d.world.platters.clone();
    // As Flyback's Amiga takes it, from a script, too.
    assert_eq!(d.run("mkdisk -s 2M -n Work work.hdf"), "work.hdf is Work now, with OFS");
    let all = d.run("part show work.hdf");
    for line in ["image     ~/work.hdf, 2.0M (2097152 bytes)", "holds     Amiga OFS", "name      Work", "clusters  4096 of 512"] {
        assert!(all.lines().any(|l| l == line), "{line}: {all}");
    }
    assert!(d.world.patched[0] == ("/home/work.hdf".into(), 0), "first of all it gets another time");
    d.world.patched.clear();
    assert!(go_on(&mut d, "part name work.hdf Games").starts_with("work.hdf, 2.0M. ~/work.hdf is called Games then. All that is on it stays."), "{}", d.last());
    assert!(d.last().ends_with("~/work.hdf is Games now") && d.run("part show work.hdf").contains("name      Games"), "{}", d.last());
    // The harmless button is chosen.
    d.world.patched.clear();
    d.run("part format -n New work.hdf");
    d.press(0x28);
    assert!(d.last().ends_with("Nothing was changed.") && d.world.patched.is_empty(), "{}", d.last());

    // Several partitions, one after the other.
    d.run("mkdisk -s 8M big.hdf");
    assert_eq!(d.run("part add -n Workbench -s 3M big.hdf"), "Workbench is there, with OFS");
    assert!(go_on(&mut d, "part add -t ffs -n Games big.hdf").contains("The others stay as they are."), "{}", d.last());
    assert!(d.last().ends_with("Games is there, with FFS"), "{}", d.last());
    let all = d.run("part show big.hdf");
    for line in ["table     RDB", "  1          128  3.0M  Amiga OFS  2.9M free  Workbench  DH0", "  2         6272  4.9M  Amiga FFS  4.9M free  Games  DH1"] {
        assert!(all.lines().any(|l| l == line), "{line}: {all}");
    }
    assert!(d.run("part show big.hdf:2").contains("name      Games"), "{}", d.last());
    go_on(&mut d, "part remove big.hdf:1");
    assert!(d.last().ends_with("~/big.hdf:1 is gone. The numbers behind it moved: 2 (DH1) is 1 now") && !d.run("part show big.hdf").contains("Workbench"), "{}", d.last());

    for (line, says) in [
        ("part resize big.hdf:1 1M", "only FAT32 and exFAT"), ("part format -t fat16 -n X big.hdf:1", "an Amiga's"), ("part add -n X big.hdf:1", "a whole disk is meant"), ("part format -n a:b work.hdf", "without : or /"),
        ("mkdisk -s 256k -n a/b c.hdf", "without : or /"), ("part format -t ofs -n X 3:1", "for images"), ("part format big.hdf:7", "no partition 7"), ("mkdisk -s 300k -t fat16 -n X c.img", "too small"),
    ] {
        assert!(d.run(line).contains(says), "{line}: {}", d.last());
    }
    assert!(!d.world.has("/home/c.hdf") && !d.world.has("/home/c.img"), "what can't be formatted doesn't stay");
    d.world.put("/home/a.adf", Kind::File, &[0; 901_120]);
    assert!(d.run("part format -n X a.adf").contains("mkdisk -n"), "{}", d.last());
    // Not while a game has it, and not on a share.
    d.world.in_game = Some("/home/big.hdf".into());
    go_on(&mut d, "part remove big.hdf:1");
    assert!(d.last().contains("a game has it open"), "{}", d.last());
    d.world.put("/net", Kind::Folder, b"");
    d.world.put("/net/nas", Kind::Folder, b"");
    d.world.put("/net/nas/a.hdf", Kind::File, &[0; 1 << 20]);
    assert!(d.run("part format -n X /net/nas/a.hdf").contains("only read here"), "{}", d.last());
    assert!(before == d.world.platters);
}

#[test]
fn images_for_a_pc() {
    let mut d = desk(80);
    assert_eq!(d.run("mkdisk -s 20M -n GAMES dos.img"), "dos.img is GAMES now, with FAT16");
    let all = d.run("part show dos.img");
    for line in ["table     MBR", "  1           63   19M  FAT16  19M free  GAMES"] {
        assert!(all.lines().any(|l| l == line), "{line}: {all}");
    }
    assert!(d.run("part show dos.img:1").contains("type      04, FAT16, a PC starts from it"), "{}", d.last());
    assert_eq!(d.run("part check dos.img"), "~/dos.img: all is in order, 0 files and 0 folders");
    // One with FAT32 gets another size, as on a disk.
    d.run("mkdisk -s 150M win.img");
    assert_eq!(d.run("part add -t fat32 -n WIN -s 70M win.img"), "WIN is there, with FAT32");
    assert!(go_on(&mut d, "part resize win.img").contains("goes from 69M to 149M"), "{}", d.last());
    assert!(d.last().ends_with("~/win.img:1 has 149M now, and all is in order"), "{}", d.last());
    // Nobody is there who could be asked.
    assert!(d.run("echo 'part remove win.img:1' > a.sh; sh a.sh < /dev/null; part show win.img").contains("WIN"), "{}", d.last());
    // The image of a stick stays as sticks are: 4 MB, and the numbers of blocks.
    let stick = d.world.platters[1].1.clone();
    d.world.put("/home/stick.img", Kind::File, &stick);
    go_on(&mut d, "part remove stick.img:1");
    assert!(d.run("part show stick.img").contains("  -         8192   36M  free"), "{}", d.last());
    // What is opened on the whole screen.
    d.run("part screen dos.img");
    let seen = screen(&d).join("\n");
    assert!(seen.contains(" dos.img  20M  image  MBR") && seen.contains("  :1      19M"), "{seen}");
    picture(&d, "image-80");
    d.press(0x51);
    d.press(0x28);
    picture(&d, "image-menu-80");
    let seen = screen(&d).join("\n");
    assert!(seen.contains("Format it") && !seen.contains("Write a copy"), "{seen}");
    d.press(0x29);
    d.press(0x29);
}

/// A third disk, empty, as large as the second or with so many blocks.
fn with_empty(d: &mut Desk, blocks: u64) {
    d.world.platters.push((Platter { number: 5, name: "Empty one".into(), blocks, volumes: vec![], locked: String::new() }, vec![0xA5; blocks as usize * 512], false));
}

/// Says yes to both questions, as somebody does who means it. Gives what was asked.
fn agree(d: &mut Desk, line: &str, name: &str) -> String {
    let question = d.run(line);
    // The harmless button is chosen.
    d.press(0x4F);
    d.press(0x28);
    let asked = d.last();
    d.run(name);
    format!("{question}\n{asked}")
}

#[test]
fn into_a_file_and_back() {
    let mut d = desk(80);
    with_empty(&mut d, 200_000);
    let before = d.world.platters.clone();
    d.world.put("/net", Kind::Folder, b"");
    d.world.put("/net/nas", Kind::Folder, b"");
    assert_eq!(d.run("part copy 3 /net/nas/stick.img.gz"), "3 is in /net/nas/stick.img.gz: 13M of 97M, 124k as a file, compared. What is\nfree was left out, and 24M that no partition has: -a copies that, too");
    assert_eq!(d.run("part copy -b 20M 3:1 /net/nas/holiday.img"), "3:1 is in /net/nas/holiday.img.001 to .002: 856k of 34M, 34M as a file,\ncompared. What is free was left out, -a copies that, too");
    assert!(d.run("part show /net/nas/stick.img.gz").contains("packed"));
    d.run("gunzip -t /net/nas/stick.img.gz && echo whole");
    while d.shell.is_busy() {
        d.turn();
    }
    assert_eq!(d.last(), "whole");

    // To another disk, which has to be meant.
    d.run("part copy /net/nas/stick.img.gz 5");
    d.press(0x28);
    assert!(d.last().contains("Nothing was changed.") && d.world.platters == before, "{}", d.last());
    agree(&mut d, "part copy /net/nas/stick.img.gz 5", "Other");
    assert!(d.last().contains("That isn't its name.") && d.world.platters == before, "{}", d.last());
    let asked = agree(&mut d, "part copy /net/nas/stick.img.gz 5", "empty one");
    assert!(asked.replace('\n', " ").starts_with("Disk 5, Empty one, 97M. All that is on it is gone then, and /net/nas/stick.img.gz, 97M, takes its place. What is on it isn't known here, or nothing. <Not now> <Go on> ") && asked.ends_with("To do it type its name: Empty one"), "{asked}");
    assert!(d.last().ends_with("/net/nas/stick.img.gz is on 5: 97M, compared"), "{}", d.last());
    assert!(!d.world.platters[2].2, "it was given back");
    assert_eq!(d.run("part check 5:1"), "5:1: all is in order, 1 file and 0 folders");
    assert_eq!(d.run("part check 5:2"), "5:2: all is in order, 0 files and 0 folders");
    // What is used is the same, the rest are zeros.
    let (from, to) = (&before[1].1, &d.world.platters[2].1);
    assert!(from.iter().zip(to).all(|(a, b)| a == b || *b == 0));

    // From one partition to another: its kind changes in the table.
    assert!(d.run("part copy /net/nas/holiday.img 5:2").contains("only room for 29M"), "{}", d.last());
    agree(&mut d, "part copy 3:2 5:1", "Empty one");
    assert!(d.run("part show 5:1").contains("type      07, exFAT") && d.run("part check 5:1").contains("in order"), "{}", d.last());

    for (line, says) in [
        ("part copy 3 /usb/HOLIDAY/x.img", "on the disk that is to be copied"), ("part copy card /home/x.img", "on the disk that is to be copied"), ("part copy 3 card", "started from it"), ("part copy card 3:1", "goes to a whole one: 3"), ("part copy 3 3", "a copy to itself"),
        ("part copy 3 3:1", "a copy to itself"), ("part copy /net/nas/none 5", "no such disk, and no file"), ("part copy a b", "no such disk"), ("part copy 3", "where to?"), ("part copy -b 5 3 /net/nas/a", "how large"), ("part copy -b 2G 3 5", "-b is for files"), ("part -a show 3", "show has no -a"),
    ] {
        assert!(d.run(line).contains(says), "{line}: {}", d.last());
    }
    // The card's folders are there now: a file on a stick with FAT, which takes 4 GB.
    d.world.platters[0].0.volumes.clear();
    d.world.platters[2].0.volumes = vec![("OTHER".into(), 81_920)];
    d.world.put("/usb", Kind::Folder, b"");
    d.world.put("/usb/HOLIDAY", Kind::Folder, b"");
    assert!(d.run("part copy card /usb/HOLIDAY/card.img").contains("there is no room for 68M"), "{}", d.last());
    assert!((0..2).all(|i| before[i].1 == d.world.platters[i].1));
}

/// A fault on the way, or somebody who has enough: the disk is given back, and what is on it is no half copy.
#[test]
fn stopped_in_the_middle() {
    let mut d = desk(80);
    with_empty(&mut d, 200_000);
    d.world.platters[1].1[30_000_000..40_000_000].fill(7);
    let line = "part -a copy 3 5";
    d.run(line);
    d.press(0x4F);
    d.press(0x28);
    d.shell.text("Empty one\n");
    while d.world.platters[2].1[31_000_000] != 7 {
        d.turn();
    }
    assert!(d.world.platters[2].2);
    d.press(0x29);
    assert!(d.last().contains("stopped. What is there now is no whole copy"), "{}", d.last());
    assert!(!d.shell.is_busy() && !d.world.platters[2].2, "{}", d.last());
    assert!(d.run("part show 5").contains("table     empty"), "{}", d.last());
    assert!(d.run("part show 3").contains("table     MBR"));
}

#[test]
fn a_file_that_is_stopped_goes() {
    let mut d = desk(80);
    d.world.put("/net", Kind::Folder, b"");
    d.world.put("/net/nas", Kind::Folder, b"");
    d.world.platters[1].1[30_000_000..40_000_000].fill(7);
    d.shell.text("part copy -a -b 10M 3 /net/nas/a.img\n");
    while !d.last().contains("28M of") {
        d.turn();
    }
    d.press(0x29);
    assert!(!d.shell.is_busy() && d.last().contains("stopped"), "{}", d.last());
    assert_eq!(d.run("ls /net/nas"), "empty");
}

#[test]
fn partitions_change() {
    let mut d = desk(80);
    let before = d.world.platters.clone();
    for (line, says) in [
        ("part add card", "started from it"), ("part remove card:1", "started from it"), ("part remove 3", "which partition? 3:1"), ("part add 3 -s 90M", "the largest free place has 24M"), ("part add 3", "64 MB are needed"), ("part add 3:1", "a whole disk"), ("part resize 3:1 2G", "only room for 39M"),
        ("part resize 3:1 x", "how large"), ("part resize 3:2 2M", "too small"), ("part resize 3:2 +0M", "steps"), ("part name 3:1 a/b", "up to 11 letters"), ("part copy 3 /nowhere/a.img", "/nowhere: there is no such folder"), ("part finish 3", "no change was cut off"), ("part format -t ntfs 3:1", "fat32 or exfat"), ("part remove", "which partition"), ("part add -n x/ 3", "up to 11"),
    ] {
        assert!(d.run(line).contains(says), "{line}: {}", d.last());
    }
    assert!(before == d.world.platters);
    with_empty(&mut d, 600_000);
    agree(&mut d, "part copy 3 5", "Empty one");
    let mut change = |line: &str, name: &str, asks: &str, says: &str| {
        let asked = agree(&mut d, line, name);
        assert!(asked.contains(asks) && asked.contains("<Not now> <Go on>"), "{line}: {asked}");
        assert!(d.last().ends_with(says), "{line}: {}", d.last());
    };
    change("part resize 3:2", "HOLIDAY", "Disk 3, Stick 3.0, 97M, with HOLIDAY and Größe. 3:2 goes from 29M to 56M", "3:2 has 56M now, and all is in order");
    change("part resize 3:2 -20M", "HOLIDAY", "3:2 goes from 56M to 36M", "3:2 has 36M now, and all is in order");
    change("part name 3:1 games", "HOLIDAY", "3:1 is called GAMES then", "3:1 is GAMES now");
    change("part remove 3:1", "HOLIDAY", "goes away, with all that is on it", "3:1 is gone");
    change("part add -t exfat -n NEW -s 100M 5", "Empty one", "A new partition of 100M with exFAT", "NEW is there, with exFAT");
    change("part format -n AGAIN 5:3", "Empty one", "Partition 5:3 is made new with FAT32", "5:3 is AGAIN now, with FAT32");
    assert_eq!(d.run("part check 3:2"), "3:2: all is in order, 0 files and 0 folders");
    assert_eq!(d.run("part check 5:3"), "5:3: all is in order, 0 files and 0 folders");
    let all = d.run("part");
    for line in ["  -        36M  free", "  3:2      36M  exFAT  33M free  /usb/Größe", "  5:3     100M  FAT32  95M free  AGAIN"] {
        assert!(all.lines().any(|l| l == line), "{line}: {all}");
    }
    assert!(d.world.platters.iter().all(|p| !p.2) && before[0] == d.world.platters[0]);
    // Nobody in front of it: a script.
    d.world.put("/home/a.sh", Kind::File, b"part remove 5:1\n");
    assert!(d.run("sh a.sh").contains("only a person can do that"), "{}", d.last());
}

/// Two that want the same disk: one of them gets it.
#[test]
fn only_one_has_a_disk() {
    let mut d = desk(80);
    d.run("part remove 3:1");
    d.world.platters[1].2 = true;
    d.press(0x4F);
    d.press(0x28);
    d.shell.text("HOLIDAY\n");
    d.settle();
    assert!(d.last().contains("somebody is changing it"), "{}", d.last());
    // It is still the other one's.
    assert!(d.world.platters[1].2 && d.world.platters[1].1[450] != 0);
}

/// The same with the whole screen: the questions are the shell's there, too.
#[test]
fn changes_on_the_whole_screen() {
    let mut d = desk(80);
    d.run("part screen");
    (0..4).for_each(|_| d.press(0x51));
    d.press(0x28);
    // Remove it is the last one.
    d.press(0x52);
    d.press(0x28);
    let seen = screen(&d).join("\n");
    assert!(seen.contains("Partition 3:1 goes away") && seen.contains("Not now"), "{seen}");
    picture(&d, "ask-80");
    d.press(0x28);
    assert!(screen(&d).join("\n").contains("Nothing was changed"), "{:?}", screen(&d));
    d.press(0x28);
    assert!(d.world.platters[1].1[450] != 0);
    d.press(0x28);
    d.press(0x52);
    d.press(0x28);
    d.press(0x51);
    d.press(0x28);
    assert!(screen(&d).join("\n").contains("type its name: HOLIDAY"), "{:?}", screen(&d));
    d.shell.text("HOLIDAY\n");
    d.settle();
    let seen = screen(&d).join("\n");
    assert!(seen.contains("3:1 is gone") && d.world.platters[1].1[450] == 0 && !d.world.platters[1].2, "{seen}");
    d.press(0x28);
    d.press(0x14);
    assert!(!d.shell.is_busy(), "{:?}", screen(&d));
}

/// A program in there that does what it wasn't asked for.
#[test]
fn nobody_writes_without_a_person() {
    use flyback_home::BlockDeed;
    use flyback_shell::errand::{pack::Pack, talk::{Ask, Say, Step}};
    for (command, number) in [("part show 3", 3), ("part show 3", 0), ("finger kim@192.168.7.9", 3)] {
        for deed in [BlockDeed::Write { at: 0, data: vec![1; 512] }, BlockDeed::Take, BlockDeed::Store, BlockDeed::GiveBack, BlockDeed::Read { at: 0, count: 1 }] {
            let mut d = desk(80);
            let before = d.world.platters.clone();
            let (mut asks, reads) = (Some(Ask::Platter(number, deed.clone())), matches!(deed, BlockDeed::Read { .. }));
            d.world.meddles = Some(Box::new(move |bytes| {
                let mut say = Say::whole(bytes).unwrap();
                if !matches!(say.ask, Some((Ask::Job(_), _))) && let Some(ask) = asks.take() {
                    (say.ask, say.step) = (Some((ask, true)), Step::Works { us: 0 });
                    *bytes = say.packed();
                }
            }));
            d.run(command);
            assert!(before == d.world.platters, "{command} {deed:?}");
            assert_eq!(d.last().contains("says what it shouldn't"), !(reads && command.starts_with("part")), "{command} {deed:?}: {}", d.last());
        }
    }
}

/// What is on the whole screen.
fn screen(d: &Desk) -> Vec<String> {
    let cells = d.shell.transcript().blocks.last().unwrap().parts.iter().find_map(|p| if let Part::Cells(c) = p { Some(c.clone()) } else { None }).expect("no screen");
    cells.cells.chunks(cells.columns).map(|r| r.iter().map(|c| c.letter).collect::<String>().trim_end().to_string()).collect()
}

#[test]
fn on_the_whole_screen() {
    for columns in [80, 40] {
        let mut d = desk(columns);
        d.run("part screen");
        (0..300).for_each(|_| d.turn());
        let seen = screen(&d);
        let place = if columns == 80 { "/usb/HOLIDAY" } else { "HOLIDAY" };
        assert!(seen.iter().any(|l| l.starts_with("  3:1     34M") && l.ends_with(place)), "{seen:?}");
        picture(&d, &format!("list-{columns}"));
        // The menu bar and the status line stay, and F2 goes to the bar as everywhere.
        let t = d.shell.transcript();
        assert!(!t.is_whole() && t.framed().is_some() && !t.bar.titles.is_empty() && !t.status.folder.is_empty());
        d.press(0x3B);
        assert!(d.shell.is_bar_open());
        picture(&d, &format!("bar-{columns}"));
        d.press(0x29);
        assert!(!d.shell.is_bar_open() && d.shell.is_busy() && d.shell.transcript().framed().is_some());
        (0..4).for_each(|_| d.press(0x51));
        d.press(0x28);
        picture(&d, &format!("menu-{columns}"));
        let seen = screen(&d).join("\n");
        for entry in ["Show all of it", "Copy it into a file", "Another size", "Remove it"] {
            assert!(seen.contains(entry), "{entry}: {seen}");
        }
        d.press(0x28);
        assert!(screen(&d)[0].starts_with(" 3:1 ") && screen(&d).iter().any(|l| l == " serial    1234-5678"), "{:?}", screen(&d));
        picture(&d, &format!("show-{columns}"));
        d.press(0x29);
        d.press(0x06);
        assert!(screen(&d)[2].starts_with(" 3:1: all is in order"), "{:?}", screen(&d));
        d.press(0x29);
        d.press(0x29);
        assert!(!d.shell.is_busy());
    }
}

/// PICTURES=DIR: how it looks on the TV set.
fn picture(d: &Desk, name: &str) {
    let Some(dir) = std::env::var_os("PICTURES") else { return };
    let mode = flyback_proto::Mode::from_name("576i50").unwrap();
    let mut screen = flyback_term::Screen::new(mode, d.columns < 60, Default::default());
    screen.show(d.shell.transcript(), 0);
    let mut pixels = vec![0u32; mode.width() * mode.height()];
    pixels.chunks_mut(mode.width()).enumerate().for_each(|(y, line)| screen.draw(y, line));
    let mut out = format!("P6\n{} {}\n255\n", mode.width(), mode.height()).into_bytes();
    out.extend(pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    std::fs::write(std::path::PathBuf::from(dir).join(format!("{name}.ppm")), out).unwrap();
}

// What a person trusts a copy for: all of it is there, or it says what isn't.

/// A disk in the place of the stick, an empty one as large, and a share.
fn two(data: Vec<u8>) -> Desk {
    let mut d = desk(80);
    let blocks = data.len() as u64 / 512;
    d.world.platters[1] = (Platter { number: 3, name: "Stick 3.0".into(), blocks, volumes: vec![], locked: String::new() }, data, false);
    with_empty(&mut d, blocks);
    d.world.put("/net", Kind::Folder, b"");
    d.world.put("/net/nas", Kind::Folder, b"");
    d
}

/// Every block has something in it.
fn full(blocks: usize) -> Vec<u8> {
    (0..blocks as u32).flat_map(|i| [i.to_le_bytes(), [0x77; 4]].concat().repeat(64)).collect()
}

fn entry(d: &mut [u8], at: usize, kind: u8, from: u32, len: u32) {
    d[at..at + 16].fill(0);
    d[at + 4] = kind;
    d[at + 8..at + 12].copy_from_slice(&from.to_le_bytes());
    d[at + 12..at + 16].copy_from_slice(&len.to_le_bytes());
    d[at / 512 * 512 + 510..][..2].copy_from_slice(&[0x55, 0xAA]);
}

/// Disks as people have them, there and back in three ways. What isn't the same is named as left out, and no file was there.
#[test]
fn nothing_gets_lost() {
    const BLOCKS: usize = 50_000;
    let text = |b: &[u8]| b.iter().all(|b| *b == b'x');
    let boot = |change: &dyn Fn(&mut [u8])| {
        let mut d = full(BLOCKS);
        (446..510).step_by(16).for_each(|at| entry(&mut d, at, 0, 0, 0));
        change(&mut d);
        d
    };
    let behind = |mut d: Vec<u8>| {
        let files = full(d.len() / 512);
        d[256 * 512..].copy_from_slice(&files[256 * 512..]);
        d
    };
    // By hand: who checks this may not have its tool. Its first two blocks are empty, its own block begins behind them.
    let ext4 = {
        let mut d = full(BLOCKS);
        d[..1024].fill(0);
        d[1024 + 56..][..2].copy_from_slice(&[0x53, 0xEF]);
        d
    };
    let gpt = |change: &dyn Fn(&mut [u8])| {
        let mut d = vec![0; 64 << 20];
        for block in include_bytes!("../../platter/tests/tables/gpt.bin").chunks(520) {
            let at = u64::from_le_bytes(block[..8].try_into().unwrap()) as usize;
            d[at * 512..][..512].copy_from_slice(&block[8..]);
        }
        let files = full(d.len() / 512);
        for (from, len) in [(2048, 20480), (40_960, 8192)] {
            d[from * 512..][..len * 512].copy_from_slice(&files[from * 512..][..len * 512]);
        }
        change(&mut d);
        d
    };
    let logical = || {
        let mut d = disk(150_000, &[(0x0C, 2048, &made(70_000, &["mkfs.fat", "-F", "32", "-s", "1"], "b.txt"))]);
        let files = full(150_000);
        entry(&mut d, 462, 5, 80_000, 60_000);
        entry(&mut d, 80_000 * 512 + 446, 0x83, 2048, 20_000);
        entry(&mut d, 80_000 * 512 + 462, 5, 30_000, 20_000);
        entry(&mut d, 110_000 * 512 + 446, 7, 2048, 10_000);
        for (from, len) in [(82_048, 20_000), (112_048, 10_000)] {
            d[from * 512..][..len * 512].copy_from_slice(&files[from * 512..][..len * 512]);
        }
        d
    };
    for (name, data, leaves) in [
        ("NTFS", boot(&|d| { d[..16].copy_from_slice(b"\xEB\x52\x90NTFS    \x00\x02\x08\x00\x00"); d[40..48].copy_from_slice(&(BLOCKS as u64 - 1).to_le_bytes()); }), false),
        ("ext4", ext4, false),
        ("isohybrid", boot(&|d| { entry(d, 446, 0, 0, 49_000); entry(d, 462, 0xEF, 40_000, 2048); d[64 * 512 + 1..][..5].copy_from_slice(b"CD001"); }), false),
        ("blocks of 4096", behind(made(BLOCKS as u64, &["mkfs.fat", "-F", "32", "-S", "4096", "-s", "1"], "")), false),
        ("GPT without its first head", gpt(&|d| d[512] = 0), false),
        ("GPT without its second head", gpt(&|d| { let end = d.len() - 512; d[end] = 0; }), true),
        ("hybrid", gpt(&|d| { entry(d, 462, 0x0C, 100_000, 10_000); d[100_000 * 512..][..5_120_000].fill(b'x'); }), false),
        ("FAT12", made(2880, &["mkfs.fat", "-F", "12"], "a.txt"), true),
        ("FAT16", made(40_000, &["mkfs.fat", "-F", "16"], "a.txt"), true),
        ("logical ones", logical(), true),
        ("nobody knows", full(BLOCKS), false),
    ] {
        for (way, back) in [("part copy 3 /net/nas/a.img.gz", "part copy /net/nas/a.img.gz 5"), ("part copy -b 5M 3 /net/nas/b.img", "part copy /net/nas/b.img 5"), ("part copy 3 5", "")] {
            // All ways with one of them, and the quick one with what has free places.
            if name != "NTFS" && (way.contains("-b") || !leaves && back.is_empty()) {
                continue;
            }
            let mut d = two(data.clone());
            let mut said = if back.is_empty() { agree(&mut d, way, "Empty one"); d.last() } else { d.run(way) };
            assert!(said.replace('\n', " ").contains(", compared"), "{name}, {way}: {said}");
            assert_eq!(said.replace('\n', " ").contains("What is free was left out"), leaves, "{name}, {way}: {said}");
            if name == "nobody knows" {
                assert!(d.run("part show 3").contains("something unknown"), "{}", d.last());
            }
            if !back.is_empty() {
                agree(&mut d, back, "Empty one");
                said = d.last();
                assert!(said.ends_with("compared"), "{name}, {back}: {said}");
            }
            let other = (0..data.len() / 512).filter(|i| data[i * 512..][..512] != d.world.platters[2].1[i * 512..][..512]).collect::<Vec<_>>();
            assert!(leaves || other.is_empty(), "{name}, {way}: {} blocks are others, from {}", other.len(), other[0]);
            // Of those none had a file in it, nor anything else.
            assert!(other.iter().all(|i| !text(&data[i * 512..][..512]) && data[i * 512..][..512].iter().all(|b| *b == 0)), "{name}, {way}");
        }
    }
}

fn bytes(d: &Desk, path: &str) -> Vec<u8> {
    d.world.nodes[path].data.clone()
}

/// Of several files one is missing, or is another one's.
#[test]
fn a_file_of_several_is_missing() {
    let mut d = two(disk(50_000, &[(0x83, 2048, &full(40_000))]));
    d.run("part -a copy -b 5M 3 /net/nas/a.img");
    d.run("part -a copy -b 20k 3 /net/nas/b.img.gz");
    assert!(d.last().contains("how large"), "{}", d.last());
    d.world.platters[1].1[3000 * 512..20_000 * 512].iter_mut().fold(7u32, |n, b| {
        *b = (n >> 24) as u8;
        n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
    });
    let before = d.world.platters.clone();
    let refuses = |d: &mut Desk, line: &str, says: &str| {
        assert!(d.run(line).replace('\n', " ").contains(says), "{line}: {}", d.last());
        assert!(!d.shell.is_busy() && d.world.platters == before, "{line}");
    };
    d.run("part -a copy -b 1M 3 /net/nas/b.img.gz");
    for name in ["a.img", "b.img.gz"] {
        let take = |d: &mut Desk, n: u32| { let path = format!("/net/nas/{name}.{n:03}"); let data = bytes(d, &path); d.world.nodes.remove(&path); (path, data) };
        let count = (1..).find(|n| !d.world.has(&format!("/net/nas/{name}.{n:03}"))).unwrap() - 1;
        assert!(count > 3, "{count}");
        let line = format!("part copy /net/nas/{name} 5");
        for n in 1..=count {
            let (path, data) = take(&mut d, n);
            refuses(&mut d, &line, &if n < count { format!("{path} is missing") } else { "missing".into() });
            if n < count {
                // One that is shorter than it was.
                d.world.put(&path, Kind::File, &data[..data.len() - 512]);
                refuses(&mut d, &line, "isn't as large as the others");
            }
            d.world.put(&path, Kind::File, &data);
        }
        refuses(&mut d, &format!("part copy /net/nas/{name}.002 9"), "no such disk");
    }
    // Cut between two pieces of gzip, where each of them is right; and something else behind them.
    d.run("part copy 3 /net/nas/c.img.gz");
    let packed = bytes(&d, "/net/nas/c.img.gz");
    let heads: Vec<usize> = (0..packed.len() - 4).filter(|i| packed[*i..][..4] == [0x1F, 0x8B, 8, 0] || packed[*i..][..4] == [0x1F, 0x8B, 8, 16]).collect();
    assert!(heads.len() >= 2 && heads[0] == 0, "{heads:?}");
    for at in &heads[1..] {
        d.world.put("/net/nas/c.img.gz", Kind::File, &packed[..*at]);
        refuses(&mut d, "part copy /net/nas/c.img.gz 5", "A part of it is missing");
        let mut damaged = packed.clone();
        damaged[*at] ^= 1;
        d.world.put("/net/nas/c.img.gz", Kind::File, &damaged);
        refuses(&mut d, "part copy /net/nas/c.img.gz 5", "damaged");
    }
    // One plain file that is too short: a person may still want it.
    let image = before[1].1[..10_000 * 512].to_vec();
    d.world.put("/net/nas/short.img", Kind::File, &image);
    assert!(d.run("part copy /net/nas/short.img 5").replace('\n', " ").contains("Something may be missing: by its own table there should be 20M in it, and there are only 4.8M"), "{}", d.last());
    d.press(0x28);
    // Two copies of one name.
    d.world.put("/net/nas/a.img", Kind::File, &image);
    refuses(&mut d, "part copy /net/nas/a.img 5", "are both there");
}

/// The old files of a longer copy go, and a copy that isn't right leaves the old one as it was.
#[test]
fn over_an_old_copy() {
    let mut d = two(disk(50_000, &[(0x83, 2048, &full(40_000))]));
    d.run("part -a copy -b 5M 3 /net/nas/b.img");
    assert!(d.world.has("/net/nas/b.img.005"));
    assert_eq!(d.run("part -a copy -b 10M 3 /net/nas/b.img"), "/net/nas/b.img.001 and 4 more of it are there already. Replace them?\n<Replace> <Keep>");
    d.press(0x4F);
    d.press(0x28);
    assert!(d.last().ends_with("nothing was copied") && bytes(&d, "/net/nas/b.img.001").len() == 5 << 20, "{}", d.last());
    d.run("part -a copy -b 10M 3 /net/nas/b.img");
    d.press(0x28);
    assert!(d.last().contains("b.img.001 to .003") && !d.world.has("/net/nas/b.img.004") && !d.world.has("/net/nas/b.img.005"), "{}", d.last());
    agree(&mut d, "part copy /net/nas/b.img 5", "Empty one");
    assert!(d.world.platters[1].1 == d.world.platters[2].1, "{}", d.last());

    // A share that keeps something else than it was given.
    d.run("part -a copy 3 /net/nas/one.img");
    let old = (bytes(&d, "/net/nas/one.img"), bytes(&d, "/net/nas/b.img.001"));
    d.after = Some(|w, _| w.nodes.values_mut().filter(|n| n.name.ends_with('~') && n.data.len() > 9_000_000).for_each(|n| n.data[8_000_000] = 1));
    for line in ["part -a copy 3 /net/nas/one.img", "part -a copy -b 10M 3 /net/nas/b.img", "part -a copy 3 /net/nas/new.img"] {
        d.run(line);
        if d.shell.is_busy() {
            d.press(0x28);
        }
        assert!(d.last().replace('\n', " ").contains("isn't what is on 3: something wrote there meanwhile, or one of the two disks or a plug has a fault. Nothing of it was kept"), "{line}: {}", d.last());
    }
    assert!((bytes(&d, "/net/nas/one.img"), bytes(&d, "/net/nas/b.img.001")) == old && !d.world.has("/net/nas/new.img"));
    assert_eq!(d.run("ls /net/nas").lines().filter(|l| l.contains('~')).count(), 0, "{}", d.last());
}

/// Many files: more than a program has open elsewhere.
#[test]
fn into_many_files() {
    let mut d = two(full(80_000));
    assert!(d.run("part copy -b 1M 3 /net/nas/a.img").contains("a.img.001 to .040"), "{}", d.last());
    assert_eq!(d.run("ls /net/nas | grep -c a.img.0"), "40");
}

#[test]
fn what_is_changed_meanwhile() {
    // One file in the source gets other contents: no table says so.
    let mut d = two(disk(50_000, &[(0x83, 2048, &full(40_000))]));
    d.after = Some(|w, _| if w.platters[2].1[20_000 * 512] != 0xA5 { w.platters[1].1[4000 * 512 + 3] = 9 });
    agree(&mut d, "part copy 3 5", "Empty one");
    assert!(d.last().contains("it isn't what was written") && d.world.platters[2].1[..512] == [0; 512], "{}", d.last());
    d.after = None;
    // Another table while the question stands there.
    let mut d = two(disk(50_000, &[(0x83, 2048, &full(10_000)), (0x83, 20_000, &full(10_000))]));
    d.world.platters[2].0.blocks = 200_000;
    for line in ["part copy 3:1 5:1", "part format -t exfat -n X 5:1", "part remove 5:1"] {
        d.world.platters[2].1 = disk(200_000, &[(0x0C, 2048, &full(140_000))]);
        d.run(line);
        d.press(0x4F);
        d.press(0x28);
        d.world.platters[2].1 = disk(200_000, &[(0x0C, 50_000, &full(140_000))]);
        let before = d.world.platters.clone();
        d.run("Empty one");
        assert!(d.last().replace('\n', " ").contains("it isn't as it was when the question was asked") && d.last().contains("Nothing was changed"), "{line}: {}", d.last());
        assert!(d.world.platters == before, "{line}");
    }
}

#[test]
fn escape_at_its_name() {
    let mut d = two(disk(50_000, &[(0x83, 2048, &full(40_000))]));
    let before = d.world.platters.clone();
    for line in ["part copy 3 5", "part remove 3:1"] {
        d.run(line);
        d.press(0x4F);
        d.press(0x28);
        d.press(0x29);
        assert!(!d.shell.is_busy() && d.last().ends_with("Nothing was changed."), "{line}: {}", d.last());
        d.run(if line.ends_with('5') { "Empty one" } else { "Stick 3.0" });
        assert!(d.world.platters == before, "{line}");
    }
}

#[test]
fn what_goes_nowhere() {
    let mut d = two({
        let mut all = disk(100_000, &[(0x7F, 50_000, &full(600)), (7, 60_000, &full(3000))]);
        entry(&mut all, 478, 5, 70_000, 20_000);
        entry(&mut all, 70_000 * 512 + 446, 0x83, 2048, 5000);
        all
    });
    d.world.platters[2].1 = disk(200_000, &[(0x0C, 2048, &full(5000))]);
    d.world.put("/home/a.img", Kind::File, &full(100));
    let before = d.world.platters.clone();
    // The note about a change is no partition, and a logical one can't be given another kind.
    for (line, says) in [
        ("part copy 3:1 /net/nas/a.img", "a change was cut off there"), ("part copy 3:1 5:1", "a change was cut off there"),
    ] {
        assert!(d.run(line).contains(says) && d.world.platters == before, "{line}: {}", d.last());
    }
    let mut all = disk(100_000, &[(5, 70_000, &full(20_000)), (7, 2048, &full(3000))]);
    all[60_000 * 512..90_001 * 512].fill(0);
    entry(&mut all, 70_000 * 512 + 446, 0x83, 2048, 5000);
    let ntfs = b"\xEB\x52\x90NTFS    ";
    all[2048 * 512..][..ntfs.len()].copy_from_slice(ntfs);
    d.world.platters[1].1 = all;
    let before = d.world.platters.clone();
    assert!(d.run("part copy a.img 3:5").contains("logical partitions") && !d.shell.is_busy() && d.world.platters == before, "{}", d.last());
    // What Flyback has no folder for is named all the same, and which of two sticks it is.
    let asked = agree(&mut d, "part copy 5 3", "no");
    assert!(asked.replace('\n', " ").contains("On it now: NTFS (1.4M), Linux (2.4M).") && asked.contains("Disk 3, Stick 3.0, 48M. To do it type its name: Stick 3.0"), "{asked}");
    let asked = agree(&mut d, "part remove 3:2", "no");
    assert!(asked.contains("On it now: NTFS (1.4M)."), "{asked}");
}

// From the second review.

/// Of a file system that nobody here knows only the file beside the copy tells how long all of it is.
#[test]
fn the_end_of_several_is_missing() {
    // By its sign a Linux partition, as far as anybody looks: not every computer has mkfs.ext4.
    let mut linux = full(80_000);
    linux[1024 + 56..][..2].copy_from_slice(&[0x53, 0xEF]);
    let mut d = two(disk(200_000, &[(0x83, 2048, &linux)]));
    let said = d.run("part copy -b 10M 3:1 /net/nas/a.img");
    assert!(said.contains("a.img.001 to .004"), "{said}");
    assert_eq!(d.world.data("/net/nas/a.img.size"), "part of Flyback, bytes: 40960000\n");
    d.world.platters[2].1 = disk(200_000, &[(0x83, 2048, &vec![0x11; 80_000 * 512])]);
    let before = d.world.platters.clone();
    let line = "part copy /net/nas/a.img 5:1";
    let last = bytes(&d, "/net/nas/a.img.004");
    for short in [None, Some(&last[..last.len() - 512])] {
        d.world.nodes.remove("/net/nas/a.img.004");
        if let Some(short) = short {
            d.world.put("/net/nas/a.img.004", Kind::File, short);
        }
        assert!(d.run(line).replace('\n', " ").contains("A part of it is missing") && !d.shell.is_busy() && d.world.platters == before, "{}", d.last());
    }
    // Without that file nobody knows, and the question says so. As it does for those of another program.
    d.world.nodes.remove("/net/nas/a.img.004");
    for size in [None, Some("a holiday\n"), Some("part of Flyback, bytes: many\n")] {
        d.world.nodes.remove("/net/nas/a.img.size");
        if let Some(size) = size {
            d.world.put("/net/nas/a.img.size", Kind::File, size.as_bytes());
        }
        assert!(d.run(line).replace('\n', " ").contains("Nothing tells how long all of it is: the end may be missing"), "{}", d.last());
        d.press(0x28);
        assert!(d.world.platters == before);
    }
    // What isn't Flyback's stays.
    d.world.put("/net/nas/a.img.size", Kind::File, b"a holiday\n");
    assert!(d.run("part copy -b 10M 3:1 /net/nas/a.img").contains("a.img.size is something else"), "{}", d.last());
    assert_eq!(d.world.data("/net/nas/a.img.size"), "a holiday\n");
    d.world.nodes.remove("/net/nas/a.img.size");
    // And all of it comes back.
    d.run("part copy -b 10M 3:1 /net/nas/a.img");
    d.press(0x28);
    d.settle();
    agree(&mut d, line, "Empty one");
    assert!(d.last().contains("compared") && !d.last().contains("may be missing") && d.world.platters[2].1[2048 * 512..][..linux.len()] == linux, "{}", d.last());
}

/// Zeros at the beginning don't say that nothing is on it.
#[test]
fn an_image_that_begins_with_zeros() {
    for (at, size) in [(200 << 10, 20 << 20), (19 << 20, 20 << 20), (299 << 20, 300 << 20)] {
        let mut image = vec![0u8; size];
        image[at..].fill(0x42);
        for line in ["part add -n NEW r.img", "part format -n NEW r.img", "sh s.sh", "echo y | part format -n NEW r.img"] {
            let mut d = desk(80);
            d.world.put("/home/r.img", Kind::File, &image);
            d.world.put("/home/s.sh", Kind::File, b"part format -n NEW r.img\n");
            d.run(line);
            d.settle();
            assert_eq!(d.shell.question().is_some(), !line.starts_with("sh"), "{line} {at}: {}", d.last());
            assert!(d.shell.question().is_some() || d.last().contains("only a person"), "{line} {at}: {}", d.last());
            d.press(0x28);
            assert!(bytes(&d, "/home/r.img") == image, "{line} {at}");
        }
    }
    // One of zeros only is as good as new, and what mkdisk makes is its own.
    let mut d = desk(80);
    d.world.put("/home/r.img", Kind::File, &vec![0; 20 << 20]);
    d.world.put("/home/s.sh", Kind::File, b"part format -n NEW r.img\nmkdisk -s 80M -n GAMES g.img\n");
    d.run("sh s.sh");
    d.settle();
    assert!(d.run("part show r.img").contains("NEW") && d.run("part show g.img").contains("GAMES"), "{}", whole(&d));
}

fn whole(d: &Desk) -> String {
    format!("{:?}", d.shell.transcript().blocks.last())
}

/// The volume has no folder any more once the disk is taken.
#[test]
fn changes_by_the_name_of_a_folder() {
    for (line, says) in [("part name /usb/HOLIDAY GAMES", "3:1 is GAMES now"), ("part resize Größe 36M", "3:2 has 36M now"), ("part remove HOLIDAY", "3:1 is gone"), ("part name 3:1 GAMES", "3:1 is GAMES now")] {
        let mut d = desk(80);
        d.after = Some(|w, _| if w.platters[1].2 { w.platters[1].0.volumes.clear() });
        agree(&mut d, line, "HOLIDAY");
        assert!(d.last().lines().last().unwrap().contains(says), "{line}: {}", d.last());
    }
}

/// Another disk, as large and called the same, has got the number while the questions stood there.
#[test]
fn another_disk_with_the_number() {
    let fs = |name: &str| made(140_000, &["mkfs.fat", "-F", "32", "-s", "1", "-n", name, "-i", "12345678"], "b.txt");
    let mut signed = disk(200_000, &[(0x0C, 2048, &fs("HOLIDAY"))]);
    signed[440] ^= 1;
    let others = [("table", disk(200_000, &[(0x0C, 4096, &fs("HOLIDAY"))])), ("number", signed), ("name", disk(200_000, &[(0x0C, 2048, &fs("WEDDING"))]))];
    for (what, other) in others {
        for line in ["part copy 3 5", "part copy 3:1 5:1", "part format -t exfat -n X 5:1", "part remove 5:1", "part name 5:1 X"] {
            let mut d = two(disk(200_000, &[(0x83, 2048, &full(140_000))]));
            d.world.platters[2].1 = disk(200_000, &[(0x0C, 2048, &fs("HOLIDAY"))]);
            d.run(line);
            d.press(0x4F);
            d.press(0x28);
            d.world.platters[2].1 = other.clone();
            d.run("Empty one");
            assert!(d.world.platters[2].1 == other && d.last().replace('\n', " ").contains("it isn't as it was when the question was asked"), "{what}, {line}: {}", d.last());
        }
    }
    // The one that is copied, too.
    let mut d = two(disk(200_000, &[(0x0C, 2048, &fs("HOLIDAY"))]));
    let before = d.world.platters[2].1.clone();
    d.run("part copy 3 5");
    d.press(0x4F);
    d.press(0x28);
    d.world.platters[1].1 = disk(200_000, &[(0x0C, 4096, &fs("HOLIDAY"))]);
    d.run("Empty one");
    assert!(d.world.platters[2].1 == before && d.last().contains("3: it isn't as it was"), "{}", d.last());
}

/// An Amiga counts its partitions: one goes, and those behind it have other numbers.
#[test]
fn numbers_of_an_amiga_move() {
    let mut d = desk(80);
    d.run("mkdisk -s 12M a.hdf");
    for name in ["One", "Two", "Three"] {
        go_on(&mut d, &format!("part add -n {name} -s 3M a.hdf"));
    }
    let asked = go_on(&mut d, "part remove a.hdf:1").replace('\n', " ");
    assert!(asked.contains("Amiga OFS One") && asked.contains("those behind it get other numbers"), "{asked}");
    let said = d.last().replace('\n', " ");
    assert!(said.contains("~/a.hdf:1 is gone. The numbers behind it moved: 2 (DH1) is 1 now, 3 (DH2) is 2 now"), "{said}");
    assert!(d.run("part show a.hdf:1").contains("name      Two"), "{}", d.last());
    let said = { go_on(&mut d, "part remove a.hdf:2"); d.last() };
    assert!(said.ends_with("~/a.hdf:2 is gone"), "{said}");
}
