//! A made-up stick on images made by mkfs, and everything above it.
#![allow(dead_code)]

use luneo_beam_files::{Answer as Ask, Error as Trouble, Files, Found};
use luneo_beam_home::Kind;
use luneo_beam_storage::{Answer, Broken, Data, Disk, End, Error, Job, Line, Look, Outcome, Part, STATUS, Service, Stage, Transfer, Volume, Way, pages, share, What, Why, sim::{Device, Medium, Unit}};
use std::collections::VecDeque;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::task::Poll;

/// An image that stays when the device is gone.
#[derive(Clone, Default)]
pub struct Image(pub Rc<RefCell<Vec<u8>>>);

impl Image {
    pub fn new(data: Vec<u8>) -> Self {
        Self(Rc::new(RefCell::new(data)))
    }

    pub fn copy(&self) -> Self {
        Self::new(self.0.borrow().clone())
    }
}

impl Medium for Image {
    fn blocks(&self) -> u64 {
        Medium::blocks(&*self.0.borrow())
    }
    fn read(&self, at: u64, to: &mut [u8; 512]) {
        Medium::read(&*self.0.borrow(), at, to);
    }
    fn write(&mut self, at: u64, from: &[u8; 512]) {
        Medium::write(&mut *self.0.borrow_mut(), at, from);
    }
}

pub fn temp(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("storage-{name}-{}", std::process::id()))
}

pub fn run(command: &mut Command) -> (bool, String) {
    let out = command.env("LC_ALL", "C.UTF-8").env("MTOOLS_SKIP_CHECK", "1").output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
}

/// A file system without a partition table. `serial` as in mkfs.
pub fn mkfs(name: &str, fat: u32, per_cluster: u32, clusters: u32, label: &str, serial: &str) -> Vec<u8> {
    if fat == EXFAT {
        return mkfs_exfat(name, per_cluster, clusters, label, serial);
    }
    let path = temp(name);
    let blocks = clusters * per_cluster + 32 + 2 * clusters.div_ceil(if fat == 32 { 128 } else { 256 }) + 64;
    std::fs::write(&path, []).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_len(blocks as u64 * 512).unwrap();
    let mut c = Command::new("mkfs.fat");
    c.args(["-F", &fat.to_string(), "-s", &per_cluster.to_string(), "-i", serial]);
    if !label.is_empty() {
        c.args(["-n", label]);
    }
    let (ok, text) = run(c.arg(&path));
    assert!(ok, "{text}");
    let data = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    data
}

/// In place of the 16 or 32 of a FAT.
pub const EXFAT: u32 = 64;

fn mkfs_exfat(name: &str, per_cluster: u32, clusters: u32, label: &str, serial: &str) -> Vec<u8> {
    let path = temp(name);
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(clusters as u64 * per_cluster as u64 * 512 + (1 << 20)).unwrap();
    let (ok, text) = run(Command::new("mkfs.exfat").args(["-q", "-b", "4K", "-c", &(per_cluster * 512).to_string(), "-L", label, "-i", &format!("0x{serial}")]).arg(&path));
    assert!(ok, "{text}");
    let data = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    data
}

/// What fsck.exfat says of one that was pulled out.
fn fsck_exfat(name: &str, data: &[u8]) -> String {
    let path = temp(name);
    std::fs::write(&path, data).unwrap();
    let (_, text) = run(Command::new("fsck.exfat").arg("-n").arg(&path));
    std::fs::remove_file(&path).unwrap();
    // What crates/files may leave behind: see its tests.
    let fine = ["unknown entry type 0xc", "more clusters are allocated", "follows unused entry", "filename is duplicated"];
    text.lines().filter(|l| l.contains("ERROR") && !fine.iter().any(|f| l.contains(f))).collect::<Vec<_>>().join("\n")
}

/// What fsck.fat says of a file system, without lost clusters and counts, which a pulled stick may have.
pub fn fsck(name: &str, data: &[u8]) -> String {
    if data[3..8] == *b"EXFAT" {
        return fsck_exfat(name, data);
    }
    let path = temp(name);
    std::fs::write(&path, data).unwrap();
    let (_, text) = run(Command::new("fsck.fat").arg("-n").arg(&path));
    std::fs::remove_file(&path).unwrap();
    // The same that crates/files leaves behind on the card. A path alone only says what the next line is about.
    let fine = [
        "fsck.fat", " files, ", "FATs differ", "Using first FAT", "Free cluster summary wrong", "unused cluster", "Leaving filesystem unchanged", "(No action)", "Reclaim", "Orphaned long",
        "Long filename fragment", "(Maybe", "Not auto-correcting", "Delete LFN", "Leave it", "1) ", "2) ", "Use first", "Use second", "Auto-", "orrect", "Unattended", "cluster chain length", "Truncating file",
    ];
    text.lines().filter(|l| !l.trim().is_empty() && !l.trim().starts_with('/') && !fine.iter().any(|f| l.contains(f))).collect::<Vec<_>>().join("\n")
}

pub type Change = Box<dyn FnMut(&mut Device<Image>)>;

pub struct Rig {
    pub line: Line,
    /// What the controller has.
    queue: VecDeque<Transfer>,
    /// To be fetched.
    waiting: Option<Result<([u8; STATUS], usize), Broken>>,
    pub device: Device<Image>,
    pub now: u64,
    pub jobs: u32,
    /// Every command that writes blocks takes so long.
    pub slow: u64,
    ready: u64,
    pub restarts: u32,
    /// Done to the device when its port is reset.
    pub while_away: Option<Change>,
    /// How long a reset of the port takes.
    pub away: u64,
    /// From this job on the device is gone.
    pub gone_at: Option<u32>,
    pub log: Vec<String>,
}

impl Rig {
    pub fn new(device: Device<Image>) -> Self {
        Self { line: Line::default(), queue: VecDeque::new(), waiting: None, device, now: 0, jobs: 0, slow: 0, ready: 0, restarts: 0, while_away: None, away: 300_000, gone_at: None, log: Vec::new() }
    }

    pub fn of(image: &Image) -> Self {
        Self::new(Device::new(vec![Unit::new(Some(image.clone()))]))
    }

    pub fn is_gone(&self) -> bool {
        self.gone_at.is_some_and(|at| self.jobs >= at)
    }

    pub fn turn(&mut self) {
        share([&mut self.line].into_iter(), self.now);
        self.go_on();
    }

    /// A command that writes blocks is with the device.
    pub fn is_writing(&self) -> bool {
        self.queue.front().is_some_and(|t| t.way == Way::Out && t.len == 31 && matches!(t.data[0].0[15], 0x2A | 0x8A))
    }

    /// A turn of one among several, that have shared before.
    pub fn go_on(&mut self) {
        self.now += 100;
        if self.is_gone() {
            self.line.drive.end();
        }
        while let Some(transfer) = self.line.next(self.now) {
            self.queue.push_back(transfer);
        }
        self.log.extend(self.line.drive.take_log());
        if self.is_gone() {
            return;
        }
        if let Some(service) = self.line.service() {
            self.serve(service);
        } else if self.now < self.ready || self.device.hung && !self.queue.is_empty() {
            self.now += 100_000;
        } else if self.queue.front().is_some_and(|t| t.way == Way::Out && t.len == 31) {
            if self.slow > 0 && self.ready == 0 && self.is_writing() {
                self.ready = self.now + self.slow;
                return;
            }
            self.ready = 0;
            self.exchange();
        } else if self.queue.front().is_some_and(|t| t.way == Way::In && t.len == STATUS) {
            if let Some(status) = self.waiting.take() {
                self.status(status);
            } else if let Answer::Outcome(Outcome { status, .. }) = self.device.run(Job::Status { us: 0 }) {
                self.status(status);
            }
        } else if !self.queue.is_empty() {
            self.now += 200_000; // nothing comes before the time is over
        }
    }

    fn back(&mut self, way: Way, end: End) {
        let at = self.queue.iter().position(|t| t.way == way).unwrap();
        let Transfer { way, data, len } = self.queue.remove(at).unwrap();
        self.line.moved(way, data, len, end);
    }

    fn serve(&mut self, service: Service) {
        let stop = |rig: &mut Self, way| {
            while rig.queue.iter().any(|t| t.way == way) {
                rig.back(way, End::Stopped(0));
            }
        };
        let job = match service {
            Service::Stop => {
                stop(self, Way::Out);
                stop(self, Way::In);
                return self.line.served(true, None);
            }
            Service::Clear(way) => {
                stop(self, way);
                Job::Clear(way)
            }
            Service::Reset => {
                stop(self, Way::Out);
                stop(self, Way::In);
                Job::Reset
            }
            Service::Units => Job::Units,
            Service::Restart => {
                // As the USB driver does it: a new line for the same device.
                self.restarts += 1;
                let kept = self.line.drive.keep(true, self.now + 10_000_000);
                self.now += self.away;
                if let Some(change) = &mut self.while_away {
                    change(&mut self.device);
                }
                self.device.run(Job::Restart);
                self.queue.clear();
                self.line = kept.map_or_else(Line::default, Line::again);
                return;
            }
        };
        match self.device.run(job) {
            Answer::Units(last) => self.line.served(last.is_some(), last),
            Answer::Done(ok) => self.line.served(ok, None),
            Answer::Outcome(_) => panic!(),
        }
    }

    /// As the endpoints of a real device would do it with three transfers.
    fn exchange(&mut self) {
        self.jobs += 1;
        self.waiting = None;
        let mut command = [0; 31];
        command.copy_from_slice(&self.queue[0].data[0].0[..31]);
        let len = u32::from_le_bytes(command[8..12].try_into().unwrap()) as usize;
        let data = match (len, command[12]) {
            (0, _) => Data::None,
            (_, 0) => Data::Out(self.queue[1].data.clone(), len),
            _ => Data::In(pages(len), len),
        };
        // Nothing is asked for before the device has the command.
        assert!(self.queue.iter().all(|t| t.way == Way::Out) && self.queue.len() == 1 + matches!(data, Data::Out(..)) as usize);
        assert!(self.queue.get(1).is_none_or(|t| t.len == len));
        let Answer::Outcome(Outcome { data, got, status }) = self.device.run(Job::Exchange { command, data, us: 0 }) else { panic!() };
        match status {
            Err(Broken { stage: Stage::Command, why: Why::Stall }) => return self.back(Way::Out, End::Stall(0)),
            // Nobody listens.
            Err(Broken { stage: Stage::Command, .. }) => {
                self.now += 30_000_000;
                return;
            }
            _ => self.back(Way::Out, End::Moved(31)),
        }
        while let Some(transfer) = self.line.next(self.now) {
            self.queue.push_back(transfer);
        }
        if matches!(status, Err(Broken { why: Why::Timeout, .. })) {
            return;
        }
        if !data.is_empty() {
            let way = if matches!(data, Data::In(..)) { Way::In } else { Way::Out };
            self.queue[0].data = data.into_buffer();
            let stalled = matches!(status, Err(Broken { stage: Stage::Data, .. }));
            self.back(way, if stalled { End::Stall(got) } else { End::Moved(got) });
            // The status is asked for when this is through.
            self.waiting = (!stalled).then_some(status);
            return;
        }
        self.status(status);
    }

    fn status(&mut self, status: Result<([u8; STATUS], usize), Broken>) {
        let end = match status {
            Ok((bytes, n)) => {
                self.queue[0].data[0].0[..STATUS].copy_from_slice(&bytes);
                End::Moved(n)
            }
            Err(Broken { why: Why::Stall, .. }) => End::Stall(0),
            // Nothing comes.
            Err(_) => {
                self.now += 30_000_000;
                return;
            }
        };
        self.back(Way::In, end);
    }

    pub fn until<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<T> {
        for _ in 0..3_000_000 {
            if let Some(t) = f(self) {
                return Some(t);
            }
            self.turn();
        }
        eprintln!("{:?} at {} s, {} restarts, hung {}", self.log, self.now / 1_000_000, self.restarts, self.device.hung);
        None
    }

    pub fn disk(&mut self) -> Option<Rc<Disk>> {
        self.until(|r| r.line.drive.take_found().map(Some).or(r.is_gone().then_some(None))).flatten()
    }

    pub fn volumes(&mut self) -> Result<Vec<Volume>, Error> {
        let mut look = Look::new(self.disk().ok_or(Error::Gone)?);
        self.until(|_| match look.poll() {
            Poll::Ready(found) => Some(found),
            Poll::Pending => None,
        })
        .expect("an end")
    }

    pub fn part(&mut self) -> Result<Part, Error> {
        match self.volumes()?.into_iter().next().map(|v| v.what) {
            Some(What::Files(part)) => Ok(part),
            Some(What::No(why)) => panic!("{why}"),
            None => panic!("nothing"),
        }
    }

    pub fn wait<T>(&mut self, mut ask: impl FnMut() -> Ask<T, Error>) -> Result<T, Trouble<Error>> {
        self.until(|_| match ask() {
            Poll::Ready(done) => Some(done),
            Poll::Pending => None,
        })
        .expect("an end")
    }

    /// Everything that was written is on the medium.
    pub fn stored(&mut self, disk: &Disk) -> Result<(), Error> {
        self.until(|_| match disk.is_stored() {
            Ok(true) => Some(Ok(())),
            Ok(false) => None,
            Err(why) => Some(Err(why)),
        })
        .expect("an end")
    }

    /// Writes a file in pieces.
    pub fn write(&mut self, files: &mut Files<Part>, path: &str, data: &[u8], piece: usize) -> Result<(), Trouble<Error>> {
        if data.is_empty() {
            return self.wait(|| files.write(path, 0, &[]));
        }
        for (i, p) in data.chunks(piece).enumerate() {
            self.wait(|| files.write(path, (i * piece) as u64, p))?;
        }
        Ok(())
    }

    pub fn read(&mut self, files: &mut Files<Part>, path: &str, piece: usize) -> Result<Vec<u8>, Trouble<Error>> {
        let (mut data, mut buffer) = (Vec::new(), vec![0; piece]);
        loop {
            let at = data.len() as u64;
            match self.wait(|| files.read(path, at, &mut buffer))? {
                0 => return Ok(data),
                n => data.extend_from_slice(&buffer[..n]),
            }
        }
    }

    /// Everything on a volume: folders have no contents.
    pub fn tree(&mut self, files: &mut Files<Part>) -> Result<BTreeMap<String, Option<Vec<u8>>>, Trouble<Error>> {
        let (mut all, mut folders) = (BTreeMap::new(), vec![String::new()]);
        while let Some(folder) = folders.pop() {
            let path = if folder.is_empty() { "/" } else { &folder };
            let list: Vec<Found> = self.wait(|| files.list(path))?;
            for f in list {
                let path = format!("{folder}/{}", f.entry.name);
                if f.entry.kind == Kind::Folder {
                    all.insert(path.clone(), None);
                    folders.push(path);
                } else {
                    let data = self.read(files, &path, 32 << 10)?;
                    all.insert(path, Some(data));
                }
            }
        }
        Ok(all)
    }
}

pub struct Random(pub u32);

impl Random {
    pub fn below(&mut self, n: usize) -> usize {
        // Marsaglia's xorshift.
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % n.max(1)
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.below(256) as u8).collect()
    }
}
