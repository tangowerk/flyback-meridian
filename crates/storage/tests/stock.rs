//! Several sticks at once, under their names.

mod common;

use common::{Image, Random, Rig, fsck, mkfs};
use flyback_files::Error as Trouble;
use flyback_storage::{Error, Line, Media, News, Part, Passport, Plugged, Stock, format::{Kind, Plan}};
use std::task::Poll;

type Files = flyback_files::Files<Part>;

/// Sockets with sticks, as the USB driver has them.
struct Table {
    stock: Stock<Part>,
    rigs: Vec<Option<Rig>>,
    now: u64,
}

impl Table {
    fn new(images: &[&Image]) -> Self {
        let mut table = Self { stock: Stock::default(), rigs: Vec::new(), now: 0 };
        for image in images {
            table.plug(image);
        }
        table
    }

    fn plug(&mut self, image: &Image) -> usize {
        self.rigs.push(Some(Rig::of(image)));
        let before = self.stock.infos().len();
        self.until(|t| (t.stock.infos().len() > before).then_some(()));
        self.rigs.len() - 1
    }

    fn turn(&mut self) {
        self.now += 100;
        for (i, rig) in self.rigs.iter_mut().enumerate() {
            let Some(rig) = rig else { continue };
            rig.turn();
            self.stock.attend(&mut rig.line.drive, i as u8);
        }
        self.stock.poll(self.now);
    }

    fn pull(&mut self, i: usize) {
        let mut rig = self.rigs[i].take().unwrap();
        rig.line.drive.end();
        self.stock.attend(&mut rig.line.drive, i as u8);
    }

    fn until<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> T {
        for _ in 0..3_000_000 {
            if let Some(t) = f(self) {
                return t;
            }
            self.turn();
        }
        panic!("no end")
    }

    fn ask<T>(&mut self, name: &str, mut ask: impl FnMut(&mut Files) -> flyback_files::Answer<T, Error>) -> Result<T, Trouble<Error>> {
        self.until(|t| {
            let Some(i) = t.stock.find(name) else { return Some(Err(Trouble::Card(Error::Gone))) };
            match ask(&mut t.stock.mounts.borrow_mut()[i].files) {
                Poll::Ready(done) => Some(done),
                Poll::Pending => None,
            }
        })
    }

    fn eject(&mut self, name: &str) -> Result<Vec<String>, String> {
        self.until(|t| match t.stock.eject(name, t.now) {
            Poll::Ready(done) => Some(done),
            Poll::Pending => None,
        })
    }

    fn names(&self) -> Vec<String> {
        self.stock.infos().into_iter().map(|i| i.name).collect()
    }

    fn log(&self) -> String {
        self.stock.take_log().join("\n")
    }
}

fn image(name: &str, label: &str, serial: &str) -> Image {
    Image::new(mkfs(name, 16, 4, 5000, label, serial))
}

#[test]
fn eight_volumes_on_four_devices() {
    let images: Vec<Image> = (0..8).map(|i| image(&format!("eight-{i}"), ["GAMES", "MUSIC", "GAMES", ""][i % 4], &format!("{i}"))).collect();
    // Two partitions on each.
    let disks: Vec<Image> = images
        .chunks(2)
        .map(|two| {
            let (a, b) = (two[0].0.borrow(), two[1].0.borrow());
            let mut disk = vec![0; 512];
            for (i, (from, len)) in [(1, a.len() / 512), (1 + a.len() / 512, b.len() / 512)].into_iter().enumerate() {
                disk[446 + i * 16 + 4] = 6;
                disk[446 + i * 16 + 8..][..4].copy_from_slice(&(from as u32).to_le_bytes());
                disk[446 + i * 16 + 12..][..4].copy_from_slice(&(len as u32).to_le_bytes());
            }
            disk[510..].copy_from_slice(&[0x55, 0xAA]);
            Image::new([&disk[..], &a, &b].concat())
        })
        .collect();
    let mut table = Table::new(&disks.iter().collect::<Vec<_>>());
    let names = ["GAMES", "MUSIC", "GAMES 2", "USB", "GAMES 3", "MUSIC 2", "GAMES 4", "USB 2"];
    assert_eq!(table.names(), names);
    for (i, name) in names.iter().enumerate() {
        table.ask(name, |f| f.write("/a.txt", 0, format!("{i}").as_bytes())).unwrap();
    }
    // With one of its volumes the whole stick goes.
    assert_eq!(table.eject("games 2"), Ok(vec!["GAMES 2".to_string(), "USB".to_string()]));
    assert_eq!(table.names(), ["GAMES", "MUSIC", "GAMES 3", "MUSIC 2", "GAMES 4", "USB 2"]);
    let mut buffer = [0; 9];
    assert_eq!((table.ask("USB 2", |f| f.read("/a.txt", 0, &mut buffer)), buffer[0]), (Ok(1), b'7'));
    assert_eq!(table.ask("USB", |f| f.list("/")), Err(Trouble::Card(Error::Gone)));
    let half = disks[1].0.borrow().len() - images[3].0.borrow().len();
    assert_eq!(fsck("eight-look", &disks[1].0.borrow()[half..]), "");
}

/// What Flyback was started from: nobody else can use it, eject it or make it new.
#[test]
fn a_volume_that_is_taken() {
    let (a, b) = (image("taken-a", "SYSTEM", "00000001"), image("taken-b", "OTHER", "00000002"));
    let mut table = Table::new(&[&a, &b]);
    let mount = table.stock.mounts.borrow()[0].mount;
    let taken = table.stock.take(mount).unwrap();
    assert_eq!((taken.name.as_str(), table.names(), table.stock.take(mount).is_none()), ("SYSTEM", vec!["OTHER".to_string()], true));
    assert!(!table.stock.take_notice().is_some_and(|n| n.contains("SYSTEM")));
    assert_eq!(table.stock.media().iter().map(|m| m.number).collect::<Vec<_>>(), [2]);
    let plan = Plan { kind: Kind::Fat32, system: false, label: "NEW".into(), serial: 7 };
    assert!(matches!(table.stock.format(1, &plan, 0), Poll::Ready(Err(why)) if why.contains("started from")));
    assert!(table.eject("SYSTEM").is_err());
    // It still works, by whoever has it, and says when it is gone.
    let mut files = Files::new(taken.part.clone());
    table.until(|_| match files.write("/new.txt", 0, b"new") {
        Poll::Ready(done) => {
            done.unwrap();
            Some(())
        }
        Poll::Pending => None,
    });
    table.until(|_| taken.part.disk().is_stored().unwrap().then_some(()));
    table.pull(0);
    assert!(taken.part.disk().why_dead().is_some());
    table.stock.take_news();
    // The same one comes back: it is known by its number, and has its name.
    table.plug(&a);
    assert!(table.stock.mounts.borrow().iter().any(|m| m.identity == taken.identity && m.mount != mount));
    assert_eq!(table.names(), ["OTHER", "SYSTEM"]);
}

#[test]
fn a_stick_that_comes_back_is_the_same_and_another_one_is_not() {
    let (a, b) = (image("back-a", "STICK", "1"), image("back-b", "STICK", "2"));
    let mut table = Table::new(&[&a]);
    assert_eq!((table.stock.take_news(), table.stock.take_news()), (Some(News::Came), None));
    let first = (table.stock.mounts.borrow()[0].identity, table.stock.mounts.borrow()[0].mount);
    table.ask("STICK", |f| f.write("/a.txt", 0, b"text")).unwrap();
    table.pull(0);
    table.turn();
    assert!(table.log().contains("were not stored yet") && table.stock.take_notice().is_some());
    assert_eq!(table.stock.take_news(), Some(News::Lost));
    // Another one, with the same name: whoever still wants something from the first one doesn't find it there.
    let before = b.0.borrow().clone();
    table.plug(&b);
    assert_eq!(table.names(), ["STICK 2"]);
    assert_eq!(table.ask("STICK", |f| f.write("/a.txt", 4, b"more")), Err(Trouble::Card(Error::Gone)));
    assert!(*b.0.borrow() == before);
    // Changed elsewhere meanwhile: nothing of what was known counts.
    let changed = mkfs("back-c", 16, 4, 5000, "STICK", "1");
    *a.0.borrow_mut() = changed;
    table.plug(&a);
    let again = (table.stock.mounts.borrow()[1].identity, table.stock.mounts.borrow()[1].mount);
    assert_eq!((table.names()[1].as_str(), again.0, again.1 != first.1), ("STICK", first.0, true));
    assert_eq!(table.ask("STICK", |f| f.list("/")), Ok(Vec::new()));
}

#[test]
fn what_is_free_is_noted_later_and_only_after_a_change() {
    let a = image("tidy", "TIDY", "1");
    let mut table = Table::new(&[&a]);
    let before = a.0.borrow().clone();
    table.ask("TIDY", |f| f.room()).unwrap();
    (0..100_000).for_each(|_| table.turn());
    assert!(*a.0.borrow() == before);
    assert!(table.stock.is_quiet());
    let data = Random(3).bytes(200_000);
    table.ask("TIDY", |f| f.write("/a.bin", 0, &data)).unwrap();
    assert!(!table.stock.is_quiet());
    table.until(|t| t.stock.is_quiet().then_some(()));
    assert_eq!(table.eject("TIDY"), Ok(vec!["TIDY".to_string()]));
    assert_eq!(fsck("tidy-look", &a.0.borrow()), "");
}

#[test]
fn nothing_is_left_to_be_noted_when_a_disk_has_stopped() {
    let a = image("tidy-stop", "TIDY", "1");
    let mut table = Table::new(&[&a]);
    let data = Random(3).bytes(200_000);
    table.ask("TIDY", |f| f.write("/a.bin", 0, &data)).unwrap();
    table.until(|t| t.stock.is_quiet().then_some(()));
    let since = table.now;
    table.until(|t| (t.stock.is_tidy() && t.stock.park()).then_some(()));
    // Not only after a while of calm.
    assert!(table.now < since + 1_000_000);
    let unit = |table: &mut Table| std::mem::take(&mut table.rigs[0].as_mut().unwrap().device.units[0].stopped);
    assert!(unit(&mut table));
    let before = a.0.borrow().clone();
    (0..100_000).for_each(|_| table.turn());
    assert!(!unit(&mut table) && *a.0.borrow() == before && table.stock.park());
    assert_eq!(fsck("tidy-stop-look", &a.0.borrow()), "");
}

#[test]
fn says_when_the_sockets_deliver_too_little() {
    let stock = Stock::<Part>::default();
    let plug = |slot, milliamperes| stock.plug(Plugged { slot, milliamperes, ..Plugged::default() });
    plug(1, 896);
    plug(2, 224);
    assert!(stock.take_notice().is_none());
    plug(3, 100);
    assert!(stock.take_notice().unwrap().contains("1220 mA"));
    stock.unplug(1);
    plug(3, 100);
    assert!(stock.take_notice().is_none());
}

impl Table {
    fn format(&mut self, number: u32, kind: Kind, label: &str) -> Result<String, String> {
        self.format_as(number, Plan { kind, system: false, label: label.into(), serial: 0x1234_5678 })
    }

    fn format_as(&mut self, number: u32, plan: Plan) -> Result<String, String> {
        self.until(|t| match t.stock.format(number, &plan, t.now) {
            Poll::Ready(done) => Some(done),
            Poll::Pending => None,
        })
    }

    fn media(&self) -> Vec<Media> {
        self.stock.media()
    }
}

/// The one partition of a medium.
fn partition(disk: &[u8]) -> &[u8] {
    let long = |at: usize| u32::from_le_bytes(disk[at..at + 4].try_into().unwrap()) as usize;
    assert!(disk[510..512] == [0x55, 0xAA] && disk[462..510] == [0; 48]);
    &disk[long(454) * 512..][..long(458) * 512]
}

#[test]
fn formatted() {
    let two = image("format-b", "OTHER", "2");
    for (kind, label, name) in [(Kind::Fat32, "games", "GAMES"), (Kind::Exfat, "Größe", "Größe"), (Kind::Exfat, "OLD", "OLD")] {
        // What was on it before: a volume without a table, or nothing but noise.
        let mut old = if label == "Größe" { Random(1).bytes(100 << 20) } else { mkfs("format-old", 16, 16, 12_000, "OLD", "1") };
        old.resize(100 << 20, 0xEE);
        let a = Image::new(old);
        let mut table = Table::new(&[&a, &two]);
        let untouched = two.0.borrow().clone();
        let media = table.media();
        assert_eq!((media.len(), media[0].bytes, media[1].volumes[0].name.as_str()), (2, 100 << 20, "OTHER"));
        assert_eq!(table.format(media[0].number, kind, label), Ok(name.to_string()));
        let data = Random(4).bytes(3_000_000);
        table.ask(name, |f| f.write("/a.bin", 0, &data)).unwrap();
        assert_eq!((table.media()[0].volumes[0].kind.as_str(), table.media()[0].number), (kind.name(), media[0].number));
        assert!(table.media().len() == 2 && table.eject(name).is_ok());
        let disk = a.0.borrow();
        assert_eq!(fsck("format-look", partition(&disk)), "");
        assert!(*two.0.borrow() == untouched);
    }
}

#[test]
fn nothing_is_formatted_that_shouldnt_be() {
    let (small, a) = (image("format-small", "SMALL", "1"), Image::new(mkfs("format-used", 16, 16, 12_000, "USED", "1")));
    let mut table = Table::new(&[&small, &a]);
    let before = (small.0.borrow().clone(), a.0.borrow().clone());
    let numbers: Vec<u32> = table.media().iter().map(|m| m.number).collect();
    assert!(table.format(numbers[0], Kind::Fat32, "X").unwrap_err().contains("too small"));
    assert!(table.format(numbers[1], Kind::Fat32, "a name that is too long").unwrap_err().contains("11"));
    assert!(table.format(77, Kind::Fat32, "X").unwrap_err().contains("isn't there"));
    // Somebody reads there.
    let _ = table.stock.mounts.borrow_mut()[1].files.list("/");
    assert!(table.format(numbers[1], Kind::Fat32, "X").unwrap_err().contains("using"));
    table.ask("USED", |f| f.list("/")).unwrap();
    // The same stick once more is another one: it may have been changed.
    table.pull(1);
    table.turn();
    table.plug(&a);
    assert!(table.format(numbers[1], Kind::Fat32, "X").unwrap_err().contains("isn't there"));
    assert!(before == (small.0.borrow().clone(), a.0.borrow().clone()));
}

/// The partitions of a medium: type, where it begins, and what is in it.
fn partitions(disk: &[u8]) -> Vec<(u8, usize, &[u8])> {
    let long = |at: usize| u32::from_le_bytes(disk[at..at + 4].try_into().unwrap()) as usize;
    assert!(disk[510..512] == [0x55, 0xAA]);
    (446..510).step_by(16).filter(|at| disk[at + 4] != 0).map(|at| (disk[at + 4], long(at + 8), &disk[long(at + 8) * 512..][..long(at + 12) * 512])).collect()
}

/// Two partitions, as the bootloader of a Raspberry Pi and a PC want them: both are used, by one drive, and the whole disk goes with either.
#[test]
fn one_for_the_system_and_one_for_all_else() {
    let mut old = mkfs("two-old", 16, 16, 12_000, "OLD", "1");
    old.resize(300 << 20, 0xEE);
    let a = Image::new(old);
    let mut table = Table::new(&[&a]);
    let number = table.media()[0].number;
    let plan = Plan { kind: Kind::Exfat, system: true, label: "T7".into(), serial: 7 };
    assert_eq!(table.format_as(number, plan.clone()), Ok("T7".to_string()));
    let volumes = table.media()[0].volumes.clone();
    assert_eq!(volumes.iter().map(|v| (v.name.as_str(), v.kind.as_str(), v.why.as_str())).collect::<Vec<_>>(), [("FLYBACK-SYS", "FAT32", ""), ("T7", "exFAT", "")]);
    assert_eq!((table.stock.beside("t7"), table.stock.beside("FLYBACK-SYS"), table.stock.beside("X")), ((vec!["FLYBACK-SYS".into()], false), (vec!["T7".into()], false), (vec![], false)));
    let data = Random(4).bytes(3_000_000);
    for name in ["FLYBACK-SYS", "T7"] {
        table.ask(name, |f| f.write("/a.bin", 0, &data)).unwrap();
    }
    assert_eq!(table.eject("T7"), Ok(vec!["FLYBACK-SYS".to_string(), "T7".to_string()]));
    table.pull(0);
    let looked = |a: &Image, name: &str| {
        let disk = a.0.borrow();
        let parts = partitions(&disk);
        assert_eq!(parts.iter().map(|p| (p.0, p.1 % 8192)).collect::<Vec<_>>(), [(0x0C, 0), (0x07, 0)]);
        assert_eq!(parts[1].1, parts[0].1 + parts[0].2.len() / 512);
        assert_eq!((fsck(&format!("{name}-a"), parts[0].2), fsck(&format!("{name}-b"), parts[1].2)), (String::new(), String::new()));
    };
    looked(&a, "two");
    // Flyback starts from the small one, which has the place of the card then: the other is where it was.
    let mut table = Table::new(&[&a]);
    let mount = table.stock.mounts.borrow().iter().find(|m| m.name == "FLYBACK-SYS").unwrap().mount;
    let taken = table.stock.take(mount).unwrap();
    assert_eq!((table.names(), table.stock.beside("T7")), (vec!["T7".to_string()], (vec![], true)));
    assert!(table.media().is_empty() && table.eject("T7").is_err());
    let _ = table.stock.take_log();
    // Both write at once, and it is pulled out.
    let mut system = Files::new(taken.part.clone());
    let (mut one, mut two) = (false, false);
    table.until(|t| {
        one = one || matches!(system.write("/b.bin", 0, &data), Poll::Ready(Ok(())));
        two = two || matches!(t.stock.mounts.borrow_mut()[0].files.write("/b.bin", 0, &data), Poll::Ready(Ok(())));
        (one && two).then_some(())
    });
    table.until(|_| taken.part.disk().is_stored().unwrap().then_some(()));
    table.pull(0);
    table.turn();
    assert!(taken.part.disk().why_dead().is_some() && table.names().is_empty());
    looked(&a, "two-again");
    let table = Table::new(&[&a]);
    assert!(table.stock.mounts.borrow().iter().any(|m| m.identity == taken.identity) && table.names() == ["FLYBACK-SYS", "T7"]);
}

/// Pulled out in the middle: what it was before, or nothing that anybody would use, or all of the new.
#[test]
fn formatting_is_cut_short() {
    for (kind, system) in [(Kind::Fat32, false), (Kind::Exfat, false), (Kind::Exfat, true)] {
        let mut old = mkfs("format-cut", 16, 16, 12_000, "OLD", "1");
        if system {
            old.resize(262 << 20, 0);
        }
        let old = Image::new(old);
        let (mut turns, mut seen) = (0, [0; 3]);
        loop {
            let a = old.copy();
            let mut table = Table::new(&[&a]);
            let number = table.media()[0].number;
            let plan = Plan { kind, system, label: "NEW".into(), serial: 7 };
            let mut done = false;
            for _ in 0..turns {
                done |= table.stock.format(number, &plan, table.now).is_ready();
                table.turn();
            }
            let mut random = Random(turns as u32 + 1);
            table.rigs[0].as_mut().unwrap().device.units[0].cut(|_| random.below(2) == 0);
            table.pull(0);
            let mut table = Table::new(&[&a]);
            let v = table.media()[0].volumes.last().unwrap().clone();
            match (v.name.as_str(), v.kind.as_str()) {
                ("OLD", "FAT16") => {
                    seen[0] += 1;
                    assert!(*a.0.borrow() == *old.0.borrow());
                }
                ("NEW", k) if k == kind.name() => {
                    seen[2] += 1;
                    assert_eq!(table.ask("NEW", |f| f.list("/")), Ok(Vec::new()));
                    let disk = a.0.borrow();
                    let parts = partitions(&disk);
                    assert_eq!((parts.len(), table.names().len()), if system { (2, 2) } else { (1, 1) });
                    parts.iter().for_each(|p| assert_eq!(fsck("format-cut-look", p.2), ""));
                }
                ("", _) => seen[1] += 1,
                other => panic!("{other:?} after {turns}"),
            }
            if done {
                break;
            }
            // The larger one takes longer to look at.
            turns += if system { 23 } else { 7 };
        }
        assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
    }
}

fn passport(serial: &str, port: u8) -> Passport {
    Passport { id: (1, 2, 3), serial: serial.into(), socket: (port, 0) }
}

impl Table {
    /// Pulled out as it is, with what the device has in its cache gone or not.
    fn snatch(&mut self, i: usize, passport: Passport, keeps: bool) {
        let mut rig = self.rigs[i].take().unwrap();
        self.stock.part_with(&mut rig.line.drive, i as u8, passport, false, self.now);
        rig.device.units[0].cut(|_| keeps);
    }

    fn put_back(&mut self, image: &Image, passport: &Passport) {
        let mut rig = Rig::of(image);
        rig.now = self.now;
        if let Some(kept) = self.stock.meet(passport) {
            rig.line = Line::again(kept);
        }
        self.rigs.push(Some(rig));
    }

    fn wait(&mut self, us: u64) {
        let end = self.now + us;
        while self.now < end {
            self.turn();
        }
    }
}

/// Pulled out while it is written to, and put back at once: whoever writes only has to wait.
#[test]
fn put_back_in_time() {
    for keeps in [false, true] {
        let a = image("snatch", "SNATCH", "1");
        let mut table = Table::new(&[&a]);
        let mount = table.stock.mounts.borrow()[0].mount;
        let data = Random(5).bytes(900_000);
        for (i, piece) in data.chunks(30_000).enumerate() {
            table.ask("SNATCH", |f| f.write("/a.bin", i as u64 * 30_000, piece)).unwrap();
            if i % 7 == 3 {
                let last = table.rigs.len() - 1;
                table.snatch(last, passport("S1", 1), keeps);
                assert!(std::iter::from_fn(|| table.stock.take_notice()).any(|n| n.contains("put it back")));
                // Nobody is told that it is gone, or gets something wrong, while it is away.
                table.wait(2_000_000);
                assert_eq!(table.names(), ["SNATCH"]);
                // Into another socket, as it has a serial number.
                table.put_back(&a, &passport("S1", 2));
                // The next time it is pulled out before or after it has proved to be the same.
                table.wait(if i % 2 == 0 { 500_000 } else { 0 });
            }
        }
        table.until(|t| t.stock.is_quiet().then_some(()));
        let log = table.log();
        assert!((2..=4).contains(&log.matches("nothing is lost").count()) && log.ends_with("nothing is lost"), "{log}");
        assert_eq!(table.stock.mounts.borrow()[0].mount, mount);
        let mut now = vec![0; data.len()];
        for (i, piece) in now.chunks_mut(30_000).enumerate() {
            let n = piece.len();
            assert_eq!(table.ask("SNATCH", |f| f.read("/a.bin", i as u64 * 30_000, piece)), Ok(n));
        }
        assert!(now == data);
        assert_eq!(table.eject("SNATCH"), Ok(vec!["SNATCH".to_string()]));
        assert_eq!(fsck("snatch-look", &a.0.borrow()), "");
    }
}

#[test]
fn put_back_too_late_or_another_one() {
    let data = Random(6).bytes(60_000);
    for how in ["late", "never", "another", "no serial, another socket", "changed", "formatted"] {
        let (a, b) = (image("late-a", "STICK", "1"), image("late-b", "STICK", "2"));
        let mut table = Table::new(&[&a]);
        table.ask("STICK", |f| f.write("/a.bin", 0, &data)).unwrap();
        let serial = if how.starts_with("no serial") { "" } else { "S1" };
        table.snatch(0, passport(serial, 1), true);
        table.wait(1_000_000);
        let target = match how {
            "never" => None,
            "late" => {
                table.wait(10_000_000);
                Some((&a, passport("S1", 1)))
            }
            // Of the same make, and with the same number, as cheap ones have.
            "another" => Some((&b, passport("S1", 1))),
            "no serial, another socket" => Some((&a, passport("", 2))),
            "changed" => {
                a.0.borrow_mut()[43] ^= 1;
                Some((&a, passport("S1", 1)))
            }
            _ => {
                *a.0.borrow_mut() = mkfs("late-new", 16, 4, 5000, "NEW", "3");
                Some((&a, passport("S1", 1)))
            }
        };
        let before = target.as_ref().map(|t| t.0.0.borrow().clone());
        if let Some((image, passport)) = &target {
            table.put_back(image, passport);
        }
        table.wait(12_000_000);
        let log = table.log();
        assert!(log.contains("were not stored yet") && !log.contains("nothing is lost"), "{how}: {log}");
        assert_eq!(table.names().len(), target.is_some() as usize, "{how}: {log}");
        if let (Some((image, _)), Some(before)) = (target, before) {
            assert!(*image.0.borrow() == before, "{how}: something was written");
        }
    }
}

/// A stick that somebody has for himself, as `part` sees it.
struct Taken<'a>(&'a std::cell::RefCell<Table>, u32);

impl flyback_platter::Medium for Taken<'_> {
    fn blocks(&self) -> u64 {
        self.0.borrow().stock.disk(self.1).map_or(0, |d| d.about.blocks)
    }

    async fn read(&self, at: u64, count: u32) -> Result<Vec<u8>, String> {
        loop {
            let disk = self.0.borrow().stock.disk(self.1).ok_or("gone")?;
            match disk.several(at, count.min(128)).map_err(|e| e.to_string())? {
                Some(mut some) => {
                    if count > 128 {
                        some.extend(Box::pin(self.read(at + 128, count - 128)).await?);
                    }
                    return Ok(some);
                }
                None => turn().await,
            }
        }
    }

    async fn write(&self, at: u64, data: Vec<u8>) -> Result<(), String> {
        loop {
            let disk = self.0.borrow().stock.disk(self.1).ok_or("gone")?;
            assert!(self.0.borrow().stock.is_taken(self.1));
            if disk.has_room().map_err(|e| e.to_string())? {
                return disk.write_many(at, data.len() as u32 / 512, &data[..].into(), 0).map_err(|e| e.to_string());
            }
            turn().await;
        }
    }

    async fn store(&self) -> Result<(), String> {
        loop {
            let disk = self.0.borrow().stock.disk(self.1).ok_or("gone")?;
            disk.barrier();
            if disk.is_stored().map_err(|e| e.to_string())? && disk.forget() {
                return Ok(());
            }
            turn().await;
        }
    }
}

async fn turn() {
    let mut first = true;
    std::future::poll_fn(|_| if std::mem::take(&mut first) { Poll::Pending } else { Poll::Ready(()) }).await;
}

/// Goes on with the work while the sockets are served. `None`: it was pulled out before the end.
fn beside<T>(table: &std::cell::RefCell<Table>, work: impl Future<Output = T>, mut pulls: impl FnMut(&mut Table) -> bool) -> Option<T> {
    let mut work = std::pin::pin!(work);
    for _ in 0..3_000_000 {
        if let Poll::Ready(done) = work.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
            return Some(done);
        }
        let mut table = table.borrow_mut();
        table.turn();
        if pulls(&mut table) {
            return None;
        }
    }
    panic!("no end")
}

#[test]
fn somebody_takes_all_of_it() {
    use flyback_platter::resize;
    // 40 MB of a stick with 80 are a partition.
    let mut data = vec![0; 8192 * 512];
    data.extend(mkfs("taken-whole", 32, 1, 80_000, "GAMES", "1"));
    let len = (data.len() / 512 - 8192) as u32;
    data[450] = 0x0C;
    data[454..458].copy_from_slice(&8192u32.to_le_bytes());
    data[458..462].copy_from_slice(&len.to_le_bytes());
    data[510..512].copy_from_slice(&[0x55, 0xAA]);
    data.resize(80 << 20, 0);
    let (a, other) = (Image::new(data), image("taken-other", "OTHER", "2"));
    let mut table = Table::new(&[&a, &other]);
    let file = Random(4).bytes(3_000_000);
    table.ask("GAMES", |f| f.make_folder("/more")).unwrap();
    table.ask("GAMES", |f| f.write("/more/a.bin", 0, &file)).unwrap();
    let number = table.media()[0].number;
    assert_eq!(table.stock.places(number), [("GAMES".to_string(), 8192)]);

    // While somebody reads there nobody gets it.
    let _ = table.stock.mounts.borrow_mut()[0].files.list("/");
    assert!(matches!(table.stock.take_whole(number, table.now), Poll::Ready(Err(why)) if why.contains("using")));
    table.ask("GAMES", |f| f.list("/")).unwrap();
    assert!(!table.stock.is_taken(number));
    let take = |table: &mut Table, number| table.until(|t| match t.stock.take_whole(number, t.now) {
        Poll::Ready(done) => Some(done),
        Poll::Pending => None,
    });
    assert!(!table.stock.is_changed(number));
    assert_eq!(take(&mut table, number), Ok(()));
    assert!(table.stock.is_changed(number));
    assert!(table.stock.is_taken(number) && table.names() == ["OTHER"]);
    assert!(take(&mut table, number + 1).is_err() && take(&mut table, 77).is_err());
    assert!(table.format(number, Kind::Fat32, "X").is_err_and(|why| why.contains("somebody")) && table.stock.is_taken(number));

    let table = std::cell::RefCell::new(table);
    let most = (80 << 11) - 8192 * 2;
    let m = Taken(&table, number);
    assert_eq!(beside(&table, resize::resize(&m, 1, most, &mut |_, _| ()), |_| false), Some(Ok(())));
    table.borrow().stock.give_back(number);
    let mut t = table.into_inner();
    t.until(|t| (t.names().len() == 2).then_some(()));
    // The same name, the same files, more room.
    assert!(t.names().contains(&"GAMES".to_string()) && !t.stock.is_taken(number));
    let mut read = vec![0; file.len()];
    for (i, piece) in read.chunks_mut(64 << 10).enumerate() {
        t.ask("GAMES", |f| f.read("/more/a.bin", (i << 16) as u64, piece)).unwrap();
    }
    assert!(read == file);
    assert_eq!(fsck("taken-look", partition(&a.0.borrow())), "");
    assert_eq!(partition(&a.0.borrow()).len() as u64, most * 512);

    // Pulled out in the middle: it is as it was, or can be brought to its end.
    for writes in [50, 1500, 2600, 3200, 3900] {
        let (b, mut written) = (a.copy(), 0);
        let table = std::cell::RefCell::new(Table::new(&[&b]));
        let number = table.borrow().media()[0].number;
        assert_eq!(take(&mut table.borrow_mut(), number), Ok(()));
        let m = Taken(&table, number);
        let before = b.copy();
        let done = beside(&table, resize::resize(&m, 1, 81_920, &mut |_, _| ()), |_| {
            written += 1;
            written == writes
        });
        let mut t = table.into_inner();
        if done.is_none() {
            t.pull(0);
        }
        drop(t);
        // Whoever reads it next: here only the image.
        let t = std::cell::RefCell::new(Table::new(&[]));
        t.borrow_mut().rigs.push(Some(Rig::of(&b)));
        t.borrow_mut().until(|t| (!t.media().is_empty() && t.stock.is_tidy()).then_some(()));
        let number = t.borrow().media()[0].number;
        assert_eq!(take(&mut t.borrow_mut(), number), Ok(()));
        let m = Taken(&t, number);
        if beside(&t, resize::is_cut(&m), |_| false) == Some(Ok(true)) {
            assert_eq!(beside(&t, resize::finish(&m, &mut |_, _| ()), |_| false), Some(Ok(())));
        }
        t.borrow().stock.give_back(number);
        drop(t);
        let (now, old) = (b.0.borrow(), before.0.borrow());
        assert!([partition(&old).len(), 81_920 * 512].contains(&partition(&now).len()), "{writes}");
        assert_eq!(fsck("taken-cut", partition(&now)), "", "{writes}");
    }
}
