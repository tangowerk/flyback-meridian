//! `floppy` with a made-up Greaseweazle at the cable, which speaks the protocol of the real one, and disks that are only numbers.
mod common;

use common::*;
use flyback_floppy::{Format, Kind as Type, Reading, Turn, format::{AMIGA, C1541, C1541_40, FORMATS, PC_1200, PC_1440}, scp, sim::{Cable, HZ, Sim, Trouble}};
use flyback_home::{Fault, Ipv4Addr, Kind, LineId, Link, Net, News, Reply, SocketAddrV4, Stage, Way};
use flyback_shell::Button;
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Port {
    /// The line to it, and how often one was opened.
    open: Option<u32>,
    last: u32,
}

/// The same as in the kernel: one line at a time, and whoever opens it ends what the device was at.
struct Plug(Option<Cable>, Rc<RefCell<Port>>);

impl Net for Plug {
    fn link(&self) -> Option<Link> {
        None
    }
    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        assert_eq!(way, Way::Floppy);
        let port = &mut *self.1.borrow_mut();
        let Some(cable) = self.0.as_ref().filter(|c| !c.sim.borrow().is_gone()) else { return Err(Fault::Other("no Greaseweazle is plugged in".into())) };
        if port.open.is_some() {
            return Err(Fault::Other("another command has the drives".into()));
        }
        cable.sim.borrow_mut().clear();
        port.last += 1;
        port.open = Some(port.last);
        Ok(LineId(port.last))
    }
    fn stage(&mut self, line: LineId) -> Stage {
        let gone = self.0.as_ref().is_none_or(|c| c.sim.borrow().is_gone()) || self.1.borrow().open != Some(line.0);
        if gone { Stage::Failed(Fault::Other("it is gone".into())) } else { Stage::Open(None) }
    }
    fn send(&mut self, _: LineId, data: &[u8]) -> usize {
        // Never all at once.
        let n = data.len().min(30_000);
        self.0.as_ref().unwrap().sim.borrow_mut().take(&data[..n]);
        n
    }
    fn send_to(&mut self, _: LineId, _: SocketAddrV4, _: &[u8], _: Option<u8>) -> Option<u64> {
        None
    }
    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }
    fn news(&mut self, _: LineId) -> Option<News> {
        let some = self.0.as_ref()?.sim.borrow_mut().give(64 << 10);
        (!some.is_empty()).then_some(News::Bytes(some, false))
    }
    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
    fn finish(&mut self, _: LineId) {}
    fn close(&mut self, line: LineId) {
        let port = &mut *self.1.borrow_mut();
        if port.open == Some(line.0) {
            port.open = None;
        }
    }
}

fn desk(kind: Type) -> (Desk, Cable) {
    let cable = Cable::new(Sim::new(kind));
    let mut w = Fake::new();
    w.net = Box::new(Plug(Some(cable.clone()), Rc::default()));
    let mut d = Desk::new(w, "/home", 80);
    assert_eq!(go(&mut d, &format!("floppy set a {}", kind.word())), "");
    (d, cable)
}

fn image(format: &Format) -> Vec<u8> {
    (0..format.bytes() as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 21) as u8 ^ (i >> 8) as u8).collect()
}

/// As another computer would have written it.
fn insert(cable: &Cable, format: &Format, data: &[u8]) {
    let sim = &mut *cable.sim.borrow_mut();
    for cylinder in 0..format.cylinders {
        for head in 0..format.heads {
            let bits = format.lay(cylinder, head, &data[format.place(cylinder, head)], *b"AB");
            let turn = HZ / 5;
            sim.put((cylinder * if format.wide { 2 } else { 1 }, head), &format.turn(&bits, cylinder, turn, HZ));
        }
    }
}

fn put(d: &mut Desk, name: &str, data: &[u8]) {
    d.world.put(name, Kind::File, data);
}

/// Runs it until nothing has happened for a second and a half: a track takes its time, and nobody says anything in it.
fn settled(d: &mut Desk) -> String {
    let mut last = (d.shell.transcript().version, d.world.asked);
    let mut quiet = 0;
    while quiet < 1500 {
        d.turn();
        let now = (d.shell.transcript().version, d.world.asked);
        quiet = if now == last { quiet + 1 } else { 0 };
        last = now;
    }
    d.last()
}

fn go(d: &mut Desk, line: &str) -> String {
    d.run(line);
    settled(d)
}

fn yes(d: &mut Desk) -> String {
    d.push(Button::Right);
    d.push(Button::Ok);
    settled(d)
}

fn ending(format: &Format) -> &'static str {
    match format.code {
        flyback_floppy::Code::Ibm => "img",
        flyback_floppy::Code::Amiga => "adf",
        flyback_floppy::Code::Commodore => "d64",
    }
}

#[test]
fn what_is_there() {
    let (mut d, cable) = desk(Type::Small);
    insert(&cable, &AMIGA, &image(&AMIGA));
    let said = go(&mut d, "floppy");
    assert!(said.contains("Greaseweazle V4") && said.contains("3.5 inch") && said.contains("300.0 turns") && said.contains("can be written") && said.ends_with("on it: Amiga 880 KB"), "{said}");
    // A pipe gets that, too.
    assert_eq!(go(&mut d, "floppy | grep 'on it' | wc -l"), "1");
    cable.sim.borrow_mut().trouble.protected = true;
    assert!(go(&mut d, "floppy info").contains("the disk is write protected"), "{}", d.last());
    assert_eq!(go(&mut d, "floppy rpm").lines().count(), 5);
    assert_eq!(go(&mut d, "floppy seek 40; floppy clean; echo $?"), "0");
    assert!(go(&mut d, "floppy seek 83").contains("from track 0 to 82"));
    cable.sim.borrow_mut().trouble = Trouble { empty: true, ..Trouble::default() };
    assert!(go(&mut d, "floppy").contains("no disk in it"), "{}", d.last());
    assert!(go(&mut d, "floppy read a.adf").contains("-i reads"), "{}", d.last());
    cable.sim.borrow_mut().trouble = Trouble { no_drive: true, ..Trouble::default() };
    assert!(go(&mut d, "floppy").contains("the drive doesn't find track 0"), "{}", d.last());
    d.world.net = Box::new(Plug(None, Rc::default()));
    assert_eq!(go(&mut d, "floppy"), "floppy: no Greaseweazle is plugged in");
}

#[test]
fn what_is_typed_wrong() {
    let (mut d, _) = desk(Type::Small);
    for (line, says) in [
        ("floppy fly", "there is no fly"), ("floppy read", "which file"), ("floppy read a.doc", "not .doc"), ("floppy write -f a.adf", "-f isn't for write"), ("floppy read -c 3 a.adf", "nothing may be missing"), ("floppy -t 5k read a.adf", "-t is one of 160k"),
        ("floppy -d x info", "-d a or b"), ("floppy set a 8hd", "8hd is no drive"), ("floppy read -c 9-3 a.scp", "-c takes"), ("floppy read -d b a.adf", "floppy set b 3.5hd"), ("floppy write -d b a.adf", "floppy set b 3.5hd"), ("floppy erase -d b", "floppy set b 3.5hd"), ("floppy convert a.scp", "takes a file and a new one"),
        ("floppy write none.adf", "none.adf"), ("floppy info x", "too many words"),
    ] {
        assert!(go(&mut d, line).contains(says), "{line}: {}", d.last());
    }
    assert_eq!(go(&mut d, "floppy set b 5.25dd; floppy set a none; floppy set"), "b  5.25dd  5.25 inch for 360 KB, 48 tracks in an inch");
}

/// Written and read again, each kind in each drive that can: what comes back is the same file.
#[test]
fn there_and_back() {
    for kind in Type::ALL {
        for format in FORMATS.iter().filter(|f| kind.refuses(f).is_none() && ![163_840, 184_320, 327_680].contains(&f.bytes())) {
            let (mut d, cable) = desk(kind);
            let (name, data) = (ending(format), image(format));
            put(&mut d, &format!("/home/a.{name}"), &data);
            let asked = go(&mut d, &format!("floppy write a.{name}"));
            assert!(asked.contains("WILL BE LOST") && asked.contains(format.name) && asked.contains("On the disk now: nothing, where it looked.") && cable.sim.borrow().writes == 0, "{asked}");
            let said = yes(&mut d);
            assert!(said.ends_with(&format!("a.{name} is on the disk, and every sector was read back.")), "{} {}: {said}", kind.word(), format.name);
            let said = go(&mut d, &format!("floppy read b.{name}"));
            assert!(said.ends_with(&format!("b.{name} is written.")), "{} {}: {said}", kind.word(), format.name);
            assert!(d.world.bytes(&format!("/home/b.{name}")) == data, "{} {}", kind.word(), format.name);
        }
    }
}

/// Nobody is asked about a disk that can't be written, and nothing is written without a yes.
#[test]
fn never_without_a_word() {
    let (mut d, cable) = desk(Type::Small);
    let data = image(&AMIGA);
    insert(&cable, &PC_1440, &image(&PC_1440));
    put(&mut d, "/home/a.adf", &data);
    let before = cable.sim.borrow().disk.clone();
    for line in ["floppy write a.adf", "floppy erase"] {
        assert!(go(&mut d, line).contains("now: PC 1.44 MB."), "{}", d.last());
        d.push(Button::Ok);
        assert!(cable.sim.borrow().writes == 0, "the first answer is no");
        put(&mut d, "/home/bad.sh", line.as_bytes());
        assert!(go(&mut d, "/home/bad.sh").contains("only a person can"), "{}", d.last());
    }
    for trouble in [Trouble { protected: true, ..Trouble::default() }, Trouble { empty: true, ..Trouble::default() }, Trouble { no_drive: true, ..Trouble::default() }] {
        cable.sim.borrow_mut().trouble = trouble;
        for line in ["floppy write a.adf", "floppy erase"] {
            let said = go(&mut d, line);
            assert!(said.contains("floppy: ") && !said.contains("LOST"), "{said}");
        }
    }
    // It turns too slowly for this one.
    cable.sim.borrow_mut().trouble = Trouble::default();
    cable.sim.borrow_mut().rpm100 = 28_000;
    assert!(go(&mut d, "floppy write a.adf").contains("280.0 turns in a minute: that isn't right"), "{}", d.last());
    assert!(cable.sim.borrow().disk == before && cable.sim.borrow().writes == 0);
}

/// The disk of a friend was lost to this once: the drive reads back what it wrote, whatever it is called.
#[test]
fn a_drive_with_the_wrong_name_writes_nothing() {
    let c64 = image(&C1541);
    for (is, called, on_it) in [(Type::Wide, "5.25hd", C1541), (Type::Fine, "5.25dd", C1541), (Type::Fine, "5.25dd", PC_1200)] {
        let (mut d, cable) = desk(is);
        // That it turns faster would say it, too.
        cable.sim.borrow_mut().rpm100 = 30_000;
        insert(&cable, &on_it, &image(&on_it));
        put(&mut d, "/home/a.d64", &c64);
        go(&mut d, &format!("floppy set a {called}"));
        let said = go(&mut d, "floppy write a.d64");
        assert!(said.contains("this is a drive for") && said.contains("Nothing was changed") && cable.sim.borrow().writes == 0, "{}: {said}", is.word());
        assert!(go(&mut d, "floppy").contains("But "), "{}", d.last());
    }
    // And with nothing on the disk the person hears that nobody can know.
    let (mut d, _) = desk(Type::Fine);
    put(&mut d, "/home/a.d64", &c64);
    let said = go(&mut d, "floppy write a.d64");
    assert!(said.find("be sure that it").zip(said.find("WILL BE LOST")).is_some_and(|(a, b)| a < b), "{said}");
}

#[test]
fn what_cant_be_read_is_listed() {
    let (mut d, cable) = desk(Type::Wide);
    let data = image(&C1541);
    insert(&cable, &C1541, &data);
    // One whole track is gone.
    cable.sim.borrow_mut().disk.remove(&(20, 0));
    let said = go(&mut d, "floppy read a.d64; echo $?");
    assert!(said.contains("a.d64 is written, but 21 sectors couldn't be read") && said.contains("  10.0  0 1 2 3") && said.ends_with('1'), "{said}");
    let got = d.world.bytes("/home/a.d64");
    let gone = C1541.place(10, 0);
    assert_eq!(got.len(), 683 * 257);
    assert!(got[gone.clone()].iter().all(|b| *b == 0) && got[..gone.start] == data[..gone.start] && got[gone.end..data.len()] == data[gone.end..]);
    assert!(got[data.len()..].iter().enumerate().all(|(i, b)| *b == if (210..231).contains(&i) { 2 } else { 1 }));
    // Passing noise only costs attempts.
    let (mut d, cable) = desk(Type::Small);
    insert(&cable, &AMIGA, &image(&AMIGA));
    cable.sim.borrow_mut().trouble = Trouble { noise: 90_000, noisy: 20, ..Trouble::default() };
    let said = go(&mut d, "floppy read a.adf");
    assert!(said.ends_with("a.adf is written."), "{said}");
}

/// Any disk goes into an .scp and comes out of it, on a disk or as a file.
#[test]
fn flux() {
    for (kind, format) in [(Type::Small, AMIGA), (Type::Small, PC_1440), (Type::Fine, C1541_40), (Type::Wide, C1541), (Type::Fine, PC_1200)] {
        let (mut d, cable) = desk(kind);
        let (name, data) = (ending(&format), image(&format));
        insert(&cable, &format, &data);
        assert!(go(&mut d, "floppy read all").ends_with("all.scp is written."), "{}: {}", format.name, d.last());
        let file = d.world.bytes("/home/all.scp");
        let head = scp::Head::read(&file).unwrap();
        assert_eq!((head.fine, head.turns), (!format.wide, if format.dense { 1 } else { 2 }), "{}", format.name);
        go(&mut d, &format!("floppy convert all.scp a.{name}"));
        assert!(d.world.bytes(&format!("/home/a.{name}")) == data, "{}: {}", format.name, d.last());
        cable.sim.borrow_mut().disk.clear();
        go(&mut d, "floppy write all.scp");
        let said = yes(&mut d);
        assert!(said.contains("all.scp is on the disk"), "{}: {said}", format.name);
        go(&mut d, &format!("floppy read b.{name}"));
        assert!(d.world.bytes(&format!("/home/b.{name}")) == data, "{}: {}", format.name, d.last());
    }
}

#[test]
fn files_of_files() {
    let (mut d, cable) = desk(Type::Wide);
    let data = image(&C1541);
    put(&mut d, "/home/a.d64", &data);
    for line in ["floppy convert a.d64 b.g64", "floppy convert b.g64 c.scp", "floppy convert c.scp d.g64", "floppy convert d.g64 e.d64"] {
        assert!(go(&mut d, line).ends_with("is written."), "{line}: {}", d.last());
    }
    assert!(d.world.bytes("/home/e.d64") == data);
    assert!(cable.sim.borrow().log.is_empty(), "nobody touches the drive for this");
    assert!(go(&mut d, "floppy convert a.d64 e.d64").contains("is there already"));
    d.push(Button::Right);
    d.push(Button::Ok);
    assert!(go(&mut d, "floppy convert a.d64 x.adf").contains("Commodore 1541: that is no .adf"), "{}", d.last());
    // Damaged and cut ones.
    let whole = d.world.bytes("/home/c.scp");
    for (name, bytes) in [("x.scp", &whole[..5000]), ("x.scp", &whole[..90_000]), ("x.scp", b"SCP"), ("x.g64", &[0; 400]), ("x.d64", &data[..99_999])] {
        put(&mut d, &format!("/home/{name}"), bytes);
        for line in [format!("floppy convert -f {name} y.d64"), format!("floppy write {name}")] {
            assert!(go(&mut d, &line).starts_with("floppy: "), "{line}: {}", d.last());
        }
    }
    assert!(!d.world.has("/home/y.d64"));
}

/// Without sectors the changes are counted, and a track that isn't there is made so.
#[test]
fn a_disk_that_nobody_knows() {
    let (mut d, cable) = desk(Type::Small);
    let mut file = scp::File::default();
    for cylinder in 0..44 {
        let gaps: Vec<u32> = (0..40_000u32).map(|i| 160 + (i * (cylinder + 3)) % 7 * 13).collect();
        let heard = Reading { hz: scp::HZ, turns: vec![Turn { ticks: 8_000_000, gaps }], index: true };
        if cylinder != 5 {
            file.add(cylinder as u8, 0, &heard);
        }
    }
    put(&mut d, "/home/odd.scp", &file.pieces(true).flatten().collect::<Vec<_>>());
    insert(&cable, &AMIGA, &image(&AMIGA));
    assert!(go(&mut d, "floppy write odd.scp").contains("nothing that it knows, 44 tracks, side 0 only"), "{}", d.last());
    let said = yes(&mut d);
    assert!(said.contains(" 5.0  erased") && said.contains("Of 43 tracks nobody can say"), "{said}");
    assert!(go(&mut d, "floppy erase").contains("ALL OF IT WILL BE LOST"));
    yes(&mut d);
    assert!(go(&mut d, "floppy").ends_with("on it: nothing, where it looked"), "{}", d.last());
}

/// What was damaged in the file is damaged on the disk, and nobody is told that all is well.
#[test]
fn a_file_with_holes() {
    let (mut d, cable) = desk(Type::Small);
    insert(&cable, &AMIGA, &image(&AMIGA));
    cable.sim.borrow_mut().trouble.noise = 20_000;
    go(&mut d, "floppy read -r 1 a.scp");
    cable.sim.borrow_mut().trouble.noise = 0;
    go(&mut d, "floppy write a.scp");
    let said = yes(&mut d);
    assert!(said.contains("damaged in a.scp already, and so on the disk, too.") && said.ends_with("all others were read back."), "{said}");
}

/// A disk that takes nothing, one that is lost on the way, and a device that is pulled out: it says so, and nobody thinks that it went well.
#[test]
fn what_goes_wrong_while_it_writes() {
    let (mut d, cable) = desk(Type::Small);
    put(&mut d, "/home/a.adf", &image(&AMIGA));
    cable.sim.borrow_mut().trouble.deaf = true;
    go(&mut d, "floppy write a.adf");
    assert!(yes(&mut d).contains("3 tracks one after the other can't be written"), "{}", d.last());
    cable.sim.borrow_mut().trouble = Trouble { underflows: 2, overflows: 2, lost_steps: 1, ..Trouble::default() };
    go(&mut d, "floppy write a.adf");
    assert!(yes(&mut d).ends_with("every sector was read back."), "{}", d.last());
    go(&mut d, "floppy write a.adf");
    let given = cable.sim.borrow().given;
    cable.sim.borrow_mut().trouble.gone_after = Some(given + 2_000_000);
    assert!(yes(&mut d).ends_with("the Greaseweazle is gone. The disk in drive a isn't good now"), "{}", d.last());
    assert!(go(&mut d, "floppy").contains("no Greaseweazle is plugged in"));
}

fn of(word: &str) -> Format {
    Format::of_word(word).unwrap()
}

/// Nothing is there any more in this part of a turn, in hundredths.
fn silence(cable: &Cable, place: (u8, u8), from: u32, to: u32) {
    cable.sim.borrow_mut().disk.get_mut(&place).unwrap().retain(|at| !(from * (HZ / 500)..to * (HZ / 500)).contains(at));
}

/// As another computer wrote it, more tracks than such a disk has.
fn add(cable: &Cable, format: &Format, cylinder: u8, head: u8) {
    let more = Format { cylinders: 84, ..*format };
    let data = vec![cylinder; more.place(cylinder, head).len()];
    let turn = more.turn(&more.lay(cylinder, head, &data, *b"AB"), cylinder, HZ / 5, HZ);
    cable.sim.borrow_mut().put((cylinder * if format.wide { 2 } else { 1 }, head), &turn);
}

/// Says that it isn't all, with this word about it, and leaves an error.
fn is_not_all(d: &mut Desk, line: &str, says: &[&str]) {
    let said = go(d, &format!("{line}; echo code $?"));
    assert!(said.ends_with("code 1") && !said.contains("is written.\ncode"), "{line}: {said}");
    for word in says {
        assert!(said.contains(word), "{line}, {word}: {said}");
    }
}

/// The last sector of the first track is damaged: the disk has 9 sectors and all its tracks even so.
#[test]
fn a_damaged_first_track_loses_no_others() {
    for (kind, word) in [(Type::Small, "720k"), (Type::Wide, "360k"), (Type::Fine, "360k")] {
        for from in [90, 86] {
            let (format, (mut d, cable)) = (of(word), desk(kind));
            let data = image(&format);
            insert(&cable, &format, &data);
            silence(&cable, (0, 0), from, 97);
            is_not_all(&mut d, "floppy read x.img", &[&format!("On it: {}", format.name), "but 1 sector couldn't be read", "0.0  9"]);
            let got = d.world.bytes("/home/x.img");
            assert!(got.len() == data.len() && got[9 * 512..] == data[9 * 512..] && got[..8 * 512] == data[..8 * 512], "{word} in {kind:?}");
        }
    }
}

/// The ninth sector is gone everywhere but in what the first one says: it asks, and -t answers.
#[test]
fn what_doesnt_agree_is_asked() {
    let (format, (mut d, cable)) = (of("720k"), desk(Type::Small));
    let mut data = image(&format);
    for (at, n) in [(11, 512u16), (19, 1440), (24, 9), (26, 2)] {
        data[at..at + 2].copy_from_slice(&n.to_le_bytes());
    }
    insert(&cable, &format, &data);
    for place in (0..80).flat_map(|c| [(c, 0), (c, 1)]) {
        silence(&cable, place, 86, 97);
    }
    let said = go(&mut d, "floppy read x.img");
    assert!(said.contains("can't be sure which disk") && said.contains("9 sectors, but found were") && said.contains("-t says it") && !d.world.has("/home/x.img"), "{said}");
    assert!(go(&mut d, "floppy").contains("Which one it can't say"), "{}", d.last());
    is_not_all(&mut d, "floppy read -t 720k x.img", &["but 160 sectors couldn't be read"]);
    assert_eq!(d.world.bytes("/home/x.img").len(), 737_280);
    // Chosen too small: what is left out is said.
    insert(&cable, &format, &data);
    is_not_all(&mut d, "floppy read -t 360k y.img", &["Behind the last track", "40.0 40.1"]);
    // Half an Amiga's, half a PC's.
    for cylinder in 0..3 {
        cable.sim.borrow_mut().disk.remove(&(cylinder, 0));
        add(&cable, &AMIGA, cylinder, 0);
    }
    for name in ["z.img", "z.adf"] {
        let said = go(&mut d, &format!("floppy read {name}"));
        assert!(said.contains("written in more than one way. -t says it"), "{said}");
    }
}

/// Tracks that a file doesn't have: said before it asks and at the end, and nothing of the old disk is left there.
#[test]
fn a_file_without_all_tracks() {
    let (mut d, cable) = desk(Type::Small);
    let data = image(&AMIGA);
    for cylinder in 0..82 {
        add(&cable, &AMIGA, cylinder, 0);
        add(&cable, &AMIGA, cylinder, 1);
    }
    let mut file = scp::File::default();
    for (c, h) in (0..70).flat_map(|c| [(c, 0), (c, 1)]).filter(|t| ![(5, 0), (9, 0), (9, 1)].contains(t)) {
        let turn = AMIGA.turn(&AMIGA.lay(c, h, &data[AMIGA.place(c, h)], *b"AB"), c, scp::HZ / 5, scp::HZ);
        file.add(c, h, &Reading { hz: scp::HZ, turns: vec![turn], index: true });
    }
    put(&mut d, "/home/part.scp", &file.pieces(true).flatten().collect::<Vec<_>>());
    let said = go(&mut d, "floppy write part.scp; echo code $?");
    assert!(said.contains("aren't in part.scp, and will be empty on the disk: 5.0 9 70-79.") && said.contains("23 tracks are missing in it.") && said.contains("LOST"), "{said}");
    let said = yes(&mut d);
    assert!(said.contains("23 tracks are missing in part.scp, and empty on the disk: 5.0 9 70-79.") && !said.contains("every sector") && said.ends_with("code 1"), "{said}");
    let is_empty = |c, h| cable.sim.borrow().disk.get(&(c, h)).is_none_or(Vec::is_empty);
    assert!([(5, 0), (9, 1), (70, 0), (79, 1), (80, 0), (81, 1)].iter().all(|t| is_empty(t.0, t.1)) && !is_empty(5, 1) && !is_empty(69, 1));
    is_not_all(&mut d, "floppy convert part.scp part2.scp", &["weren't there to be taken: 5.0 9 70-79"]);
    is_not_all(&mut d, "floppy convert part.scp part.adf", &["but 253 sectors couldn't be read"]);
    // The same with the cells of a C64's.
    let (mut d, _) = desk(Type::Wide);
    put(&mut d, "/home/a.d64", &image(&C1541));
    go(&mut d, "floppy convert a.d64 a.g64");
    let mut cells = d.world.bytes("/home/a.g64");
    cells[12 + 4 * 2 * 3..][..4].fill(0);
    put(&mut d, "/home/b.g64", &cells);
    assert!(go(&mut d, "floppy write b.g64; echo code $?").contains("will be empty on the disk: 3.0."), "{}", d.last());
    let said = yes(&mut d);
    assert!(said.contains("1 track is missing in b.g64, and empty on the disk: 3.0.") && said.ends_with("code 1"), "{said}");
    // And one with a track between two others.
    let mut cells = d.world.bytes("/home/a.g64");
    cells.copy_within(12..16, 16);
    put(&mut d, "/home/c.g64", &cells);
    is_not_all(&mut d, "floppy convert c.g64 c.d64", &["1 track between the others is left out"]);
    assert!(go(&mut d, "floppy write c.g64").contains("1 track between the others in c.g64 won't be written"), "{}", d.last());
}

#[test]
fn more_tracks_than_usual() {
    let (mut d, cable) = desk(Type::Small);
    insert(&cable, &AMIGA, &image(&AMIGA));
    for (c, h) in [(80, 0), (80, 1), (81, 0)] {
        add(&cable, &AMIGA, c, h);
    }
    is_not_all(&mut d, "floppy read a.adf", &["Behind the last track that it takes are more with sectors: 80.0 80.1 81.0."]);
    assert!(d.world.bytes("/home/a.adf") == image(&AMIGA));
    assert!(go(&mut d, "floppy read a.scp").ends_with("a.scp is written."), "{}", d.last());
    is_not_all(&mut d, "floppy convert -f a.scp a.adf", &["80.0 80.1 81.0"]);
    // An .adf over it: the old tracks don't stay behind.
    go(&mut d, "floppy write a.adf");
    assert!(yes(&mut d).ends_with("every sector was read back."), "{}", d.last());
    assert!(go(&mut d, "floppy read b.adf").ends_with("b.adf is written."), "{}", d.last());

    // A C64's with 40, whose 36th is damaged, and one with only one more than usual.
    let (mut d, cable) = desk(Type::Wide);
    insert(&cable, &C1541_40, &image(&C1541_40));
    cable.sim.borrow_mut().disk.remove(&(70, 0));
    is_not_all(&mut d, "floppy read a.d64", &["40 tracks", "but 17 sectors couldn't be read", "35.0"]);
    assert_eq!(d.world.bytes("/home/a.d64").len(), 768 * 257);
    cable.sim.borrow_mut().disk.clear();
    insert(&cable, &C1541, &image(&C1541));
    add(&cable, &C1541, 35, 0);
    is_not_all(&mut d, "floppy read b.d64", &["more with sectors: 35.0"]);
    // 42 go into a .g64.
    for c in 36..42 {
        add(&cable, &C1541, c, 0);
    }
    assert!(go(&mut d, "floppy read c.g64").ends_with("c.g64 is written.") && d.last().contains("41.0  "), "{}", d.last());
}

/// A disk with a side of its own on the other one, as people made them with scissors.
#[test]
fn turned_over() {
    let (mut d, cable) = desk(Type::Wide);
    let data = image(&C1541);
    insert(&cable, &C1541, &data);
    let other: Vec<_> = cable.sim.borrow().disk.iter().map(|((c, _), all)| ((*c, 1), all.iter().rev().map(|at| HZ / 5 - 1 - at).collect())).collect();
    cable.sim.borrow_mut().disk.extend(other);
    for name in ["a.d64", "a.g64", "a.scp"] {
        let said = go(&mut d, &format!("floppy read {name}; echo code $?"));
        assert!(said.contains(&format!("{name} is written.\nThe other side has a disk of its own, which isn't in it.")) && said.ends_with("code 0"), "{said}");
    }
    // Turned over: no index hole, and each kind of file holds turns all the same.
    cable.sim.borrow_mut().disk.retain(|t, _| t.1 == 0);
    cable.sim.borrow_mut().trouble.no_hole = true;
    for name in ["b.d64", "b.g64", "b.scp"] {
        assert!(go(&mut d, &format!("floppy read -i {name}")).ends_with(&format!("{name} is written.")), "{}", d.last());
    }
    for name in ["b.g64", "b.scp"] {
        assert!(go(&mut d, &format!("floppy convert -f {name} c.d64")).ends_with("c.d64 is written."), "{}", d.last());
        assert!(d.world.bytes("/home/c.d64") == data, "{name}");
    }
    // A side that is written like the first one.
    cable.sim.borrow_mut().trouble.no_hole = false;
    let other: Vec<_> = cable.sim.borrow().disk.iter().map(|((c, _), all)| ((*c, 1), all.clone())).collect();
    cable.sim.borrow_mut().disk.extend(other);
    is_not_all(&mut d, "floppy read e.d64", &["The other side has sectors, too."]);
}

/// Flux and cells take everything, also what nobody can read: that is said.
#[test]
fn damage_goes_into_every_file_with_a_word() {
    let (mut d, cable) = desk(Type::Small);
    insert(&cable, &AMIGA, &image(&AMIGA));
    // The header of the fourth sector, and nothing else.
    cable.sim.borrow_mut().disk.get_mut(&(7, 1)).unwrap().retain(|at| !((960 + 3 * 8704 + 70) * 144..(960 + 3 * 8704 + 90) * 144).contains(at));
    is_not_all(&mut d, "floppy read a.adf", &["On it: Amiga 880 KB", "but 1 sector couldn't be read", "7.1  3"]);
    is_not_all(&mut d, "floppy read a.scp", &["1 sector in it can't be read", "Tracks 7.1"]);
    go(&mut d, "floppy write a.scp; echo code $?");
    let said = yes(&mut d);
    assert!(said.contains("1 sector is missing or damaged in a.scp already") && said.ends_with("all others were read back.\ncode 1"), "{said}");

    // What a .d64 says of itself.
    let (mut d, _) = desk(Type::Wide);
    let mut data = image(&C1541);
    data.extend([1; 683]);
    data[174_848 + 21 + 4] = 5;
    put(&mut d, "/home/a.d64", &data);
    is_not_all(&mut d, "floppy convert a.d64 b.g64", &["1 sector in it can't be read", "Tracks 1.0"]);
    is_not_all(&mut d, "floppy convert a.d64 b.d64", &["1.0  4"]);
    assert!(d.world.bytes("/home/b.d64") == data);
    go(&mut d, "floppy write a.d64; echo code $?");
    assert!(yes(&mut d).contains("1 sector is missing or damaged in a.d64 already") && d.last().ends_with("code 1"), "{}", d.last());
}

/// Of two turns in a file only one is written: the one that is good.
#[test]
fn the_better_turn_is_written() {
    let (mut d, _) = desk(Type::Small);
    let data = image(&AMIGA);
    let mut file = scp::File::default();
    for (c, h) in (0..80).flat_map(|c| [(c, 0), (c, 1)]) {
        let good = AMIGA.turn(&AMIGA.lay(c, h, &data[AMIGA.place(c, h)], *b"AB"), c, scp::HZ / 5, scp::HZ);
        let mut bad = good.clone();
        bad.gaps.iter_mut().skip(9000).take(9).for_each(|g| *g += 60);
        file.add(c, h, &Reading { hz: scp::HZ, turns: vec![bad, good], index: true });
    }
    put(&mut d, "/home/a.scp", &file.pieces(true).flatten().collect::<Vec<_>>());
    go(&mut d, "floppy write a.scp");
    assert!(yes(&mut d).ends_with("every sector was read back."), "{}", d.last());
}

/// Erased is what has no sectors any more, and only that is called so.
#[test]
fn what_is_erased() {
    let (mut d, cable) = desk(Type::Small);
    insert(&cable, &AMIGA, &image(&AMIGA));
    add(&cable, &AMIGA, 81, 1);
    assert!(go(&mut d, "floppy erase -s 1 -c 3-4").contains("TRACKS 3 TO 4 OF SIDE 1 WILL BE LOST"), "{}", d.last());
    assert!(yes(&mut d).ends_with("Erased: 3.1-4.1. All else is as it was."), "{}", d.last());
    assert!(go(&mut d, "floppy write -s 0 -c 3 a.adf").contains("a.adf"));
    assert!(go(&mut d, "floppy erase").contains("ALL OF IT WILL BE LOST"), "{}", d.last());
    assert!(yes(&mut d).contains("The disk is erased."), "{}", d.last());
    assert!(cable.sim.borrow().disk.values().all(Vec::is_empty), "also behind the last track");
    insert(&cable, &AMIGA, &image(&AMIGA));
    cable.sim.borrow_mut().trouble.deaf = true;
    go(&mut d, "floppy erase; echo code $?");
    assert!(yes(&mut d).contains("the disk isn't erased: there are still sectors on") && d.last().ends_with("code 1"), "{}", d.last());
}
