//! Several sticks at once, under their names.

mod common;

use common::{Image, Random, Rig, fsck, mkfs};
use luneo_beam_files::Error as Trouble;
use luneo_beam_storage::{Error, Part, Plugged, Stock};
use std::task::Poll;

type Files = luneo_beam_files::Files<Part>;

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

    fn ask<T>(&mut self, name: &str, mut ask: impl FnMut(&mut Files) -> luneo_beam_files::Answer<T, Error>) -> Result<T, Trouble<Error>> {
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

#[test]
fn a_stick_that_comes_back_is_the_same_and_another_one_is_not() {
    let (a, b) = (image("back-a", "STICK", "1"), image("back-b", "STICK", "2"));
    let mut table = Table::new(&[&a]);
    let first = (table.stock.mounts.borrow()[0].identity, table.stock.mounts.borrow()[0].mount);
    table.ask("STICK", |f| f.write("/a.txt", 0, b"text")).unwrap();
    table.pull(0);
    table.turn();
    assert!(table.log().contains("were not stored yet") && table.stock.take_notice().is_some());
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
