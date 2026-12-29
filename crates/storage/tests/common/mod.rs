//! A made-up stick on images made by mkfs, and everything above it.
#![allow(dead_code)]

use luneo_beam_files::{Answer as Ask, Error as Trouble, Files, Found};
use luneo_beam_home::Kind;
use luneo_beam_storage::{Answer, Disk, Drive, Error, Job, Look, Outcome, Part, Volume, What, sim::{Device, Medium, Unit}};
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

/// What fsck.fat says of a file system, without lost clusters and counts, which a pulled stick may have.
pub fn fsck(name: &str, data: &[u8]) -> String {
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

pub struct Rig {
    pub drive: Drive,
    pub device: Device<Image>,
    pub now: u64,
    pub jobs: u32,
    /// From this job on the device is gone.
    pub gone_at: Option<u32>,
    pub log: Vec<String>,
}

impl Rig {
    pub fn new(device: Device<Image>) -> Self {
        Self { drive: Drive::new(), device, now: 0, jobs: 0, gone_at: None, log: Vec::new() }
    }

    pub fn of(image: &Image) -> Self {
        Self::new(Device::new(vec![Unit::new(Some(image.clone()))]))
    }

    pub fn is_gone(&self) -> bool {
        self.gone_at.is_some_and(|at| self.jobs >= at)
    }

    pub fn turn(&mut self) {
        self.now += 100;
        if self.is_gone() {
            self.drive.end();
        }
        let job = self.drive.poll(self.now);
        self.log.extend(self.drive.take_log());
        let Some(job) = job else { return };
        if self.is_gone() {
            return;
        }
        self.jobs += 1;
        if matches!(job, Job::Restart) {
            // As the USB driver does it: a new drive for the same device.
            self.device.run(job);
            self.drive = Drive::new();
            return;
        }
        let us = if let Job::Exchange { us, .. } | Job::Status { us } = &job { *us } else { 0 };
        let answer = self.device.run(job);
        if let Answer::Outcome(Outcome { status: Err(b), .. }) = &answer
            && b.why == luneo_beam_storage::Why::Timeout
        {
            self.now += us;
        }
        self.drive.answer(answer);
    }

    pub fn until<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<T> {
        for _ in 0..3_000_000 {
            if let Some(t) = f(self) {
                return Some(t);
            }
            self.turn();
        }
        None
    }

    pub fn disk(&mut self) -> Option<Rc<Disk>> {
        self.until(|r| r.drive.take_found().map(Some).or(r.is_gone().then_some(None))).flatten()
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
