//! All volumes that are plugged in, with their names. The USB driver brings media here and takes them away, everybody else finds the files.

use crate::{Disk, Drive, Error, Identity, Look, Names, Part, Stats, Volume, What};
use alloc::{format, rc::Rc, string::{String, ToString}, vec::Vec};
use core::cell::{Cell, RefCell};
use core::task::Poll;
use luneo_beam_files::{Device, Files};

/// Volumes at once; more are named in the log and left alone.
const VOLUMES: usize = 16;
/// So long an eject waits for what is being written.
const EJECT_US: u64 = 60_000_000;
/// What is worth a line in the log, and how long nothing may happen before it is over.
const MUCH: u64 = 2 << 20;
const PAUSE_US: u64 = 200_000;
/// So long after the last change of a volume it is noted there how much is free.
const CALM_US: u64 = 3_000_000;
/// So long after its last piece the folder is told of a file that has grown, and so often while it grows.
const REST_US: u64 = 300_000;
const BEHIND_US: u64 = 1_000_000;
/// All sockets of a Pi 4 together deliver so much.
pub const MILLIAMPERES: u32 = 1200;

/// A volume whose files can be used.
pub struct Mount<D: Device> {
    /// Its folder in /usb.
    pub name: String,
    /// The same one has the same number when it comes back.
    number: usize,
    /// Of this volume and hardly any other, today and next year.
    pub identity: u64,
    /// Never 0, and never the same twice: whoever is in the middle of something goes on only if this hasn't changed.
    pub mount: u32,
    pub files: Files<D>,
    pub disk: Rc<Disk>,
    pub kind: &'static str,
    pub blocks: u64,
    pub locked: Option<&'static str>,
    leaves: bool,
    /// Since when nobody has written there.
    calm: Option<u64>,
    /// A file has more than its folder knows: since when, when it has grown last, and how long it was then.
    behind: Option<(u64, u64, u32)>,
    /// While much is read or written: since when, when the last of it came, what had been read and written before, and then.
    work: Option<(u64, u64, Stats)>,
    seen: Stats,
}

/// A line for whoever wants to know what is plugged in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    /// Of its folder; empty: there is none.
    pub name: String,
    /// What the device calls itself.
    pub device: String,
    /// "FAT32", or what it is instead.
    pub kind: String,
    pub bytes: u64,
    /// Why it can't be used, or why nothing can be written there.
    pub why: String,
}

/// A device at a socket, whether it has a medium or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plugged {
    pub slot: u8,
    pub name: String,
    pub storage: bool,
    pub speed: &'static str,
    /// What it may take, 0: unknown, or it has its own supply.
    pub milliamperes: u32,
}

struct Leaving {
    disk: Rc<Disk>,
    names: Vec<String>,
    end: u64,
}

/// Shared by reference; nobody keeps a borrow of its parts from one call to the next.
pub struct Stock<D: Device> {
    new: RefCell<Vec<Look>>,
    pub mounts: RefCell<Vec<Mount<D>>>,
    /// Volumes that can't be used, and why.
    others: RefCell<Vec<(Rc<Disk>, Info)>>,
    names: RefCell<Names>,
    next_mount: Cell<u32>,
    /// Changes whenever a volume comes or goes.
    pub changes: Cell<u32>,
    leaving: RefCell<Option<Leaving>>,
    /// Ejected: the drive is to let go of them.
    out: RefCell<Vec<Rc<Disk>>>,
    plugged: RefCell<Vec<Plugged>>,
    log: RefCell<Vec<String>>,
    /// For people who don't read logs.
    notices: RefCell<Vec<String>>,
}

impl<D: Device> Default for Stock<D> {
    fn default() -> Self {
        Self {
            new: RefCell::default(), mounts: RefCell::new(Vec::new()), others: RefCell::default(), names: RefCell::default(), next_mount: Cell::new(1), changes: Cell::new(0),
            leaving: RefCell::default(), out: RefCell::default(), plugged: RefCell::default(), log: RefCell::default(), notices: RefCell::default(),
        }
    }
}

impl<D: Device<Error: From<Error>> + From<Part> + 'static> Stock<D> {
    /// The driver's part: a turn of a drive. Fetches what is new in it and tells it what is to go.
    pub fn attend(&self, drive: &mut Drive, slot: u8) {
        for line in drive.take_log() {
            self.say(format!("slot {slot}: {line}"));
        }
        while let Some(disk) = drive.take_found() {
            self.new.borrow_mut().push(Look::new(disk));
        }
        self.out.borrow_mut().retain(|disk| {
            drive.eject(disk);
            disk.why_dead().is_none()
        });
    }

    /// The driver's part: what is at the sockets now.
    pub fn plug(&self, plugged: Plugged) {
        self.unplug(plugged.slot);
        let all = &mut *self.plugged.borrow_mut();
        all.push(plugged);
        let sum: u32 = all.iter().map(|p| p.milliamperes).sum();
        if sum > MILLIAMPERES {
            self.say(format!("all devices together may take {sum} mA, the Pi's sockets deliver {MILLIAMPERES}: use a hub with a supply of its own"));
            self.notice(format!("USB: {sum} mA may be needed, there are {MILLIAMPERES}"));
        }
    }

    pub fn unplug(&self, slot: u8) {
        self.plugged.borrow_mut().retain(|p| p.slot != slot);
    }

    pub fn plugged(&self) -> Vec<Plugged> {
        self.plugged.borrow().clone()
    }

    fn say(&self, line: String) {
        let log = &mut *self.log.borrow_mut();
        if log.len() < 64 {
            log.push(line);
        }
    }

    fn notice(&self, line: String) {
        let notices = &mut *self.notices.borrow_mut();
        if notices.len() < 8 {
            notices.push(line);
        }
    }

    pub fn take_log(&self) -> Vec<String> {
        core::mem::take(&mut self.log.borrow_mut())
    }

    pub fn take_notice(&self) -> Option<String> {
        let notices = &mut *self.notices.borrow_mut();
        if notices.is_empty() { None } else { Some(notices.remove(0)) }
    }

    /// In every turn, by whoever uses the files: looks at what is new, and forgets what is gone.
    pub fn poll(&self, now: u64) {
        self.measure(now);
        for m in self.mounts.borrow_mut().iter_mut() {
            if m.leaves || !(m.files.is_behind() || m.files.is_settling()) {
                m.behind = None;
            } else {
                let size = m.files.behind().unwrap_or(0);
                let (since, grew, was) = m.behind.get_or_insert((now, now, size));
                if *was != size || m.files.is_busy() {
                    // Shorter than before: the folder knew all of it in between.
                    *since = if size < *was { now } else { *since };
                    (*grew, *was) = (now, size);
                }
                // An answer that nobody fetches for so long isn't waited for: whoever comes back for it asks again.
                if m.files.is_settling() || now > *grew + if m.files.is_in_use() { CALM_US } else { REST_US } {
                    let _ = m.files.settle();
                } else if now > *since + BEHIND_US {
                    *since = now;
                    m.files.hurry();
                }
            }
            // How much is free is noted when nobody writes any more. Not in place of an answer that somebody still wants.
            if !m.files.is_untidy() || m.leaves {
                m.calm = None;
            } else if m.files.is_in_use() && !m.files.is_tidying() {
                m.calm = Some(now);
            } else if m.files.is_tidying() || now > *m.calm.get_or_insert(now) + CALM_US {
                m.calm = Some(now);
                let _ = m.files.tidy();
            }
        }
        let mut done = Vec::new();
        self.new.borrow_mut().retain_mut(|look| match look.poll() {
            Poll::Pending => true,
            Poll::Ready(found) => {
                done.push((look.disk.clone(), found));
                false
            }
        });
        for (disk, found) in done {
            match found {
                Ok(volumes) => self.mount(&disk, volumes),
                Err(why) => self.say(format!("{}: {why}", disk.about.name)),
            }
        }
        self.sweep();
    }

    /// For the log: how fast it was, whenever somebody has read or written a lot.
    fn measure(&self, now: u64) {
        let mut lines = Vec::new();
        for m in self.mounts.borrow_mut().iter_mut() {
            let stats = m.disk.stats();
            let before = core::mem::replace(&mut m.seen, stats);
            if stats != before {
                m.work.get_or_insert((now, now, before)).1 = now;
            } else if let Some((since, last, first)) = m.work.take_if(|(_, last, _)| now > *last + PAUSE_US) {
                let (read, written, ms) = (stats.read - first.read, stats.written - first.written, ((last - since) / 1000).max(1));
                if read + written >= MUCH {
                    let each = [0, 1].map(|i| stats.each[i] - first.each[i]);
                    let took = [0, 1, 2].map(|i| (stats.us[i] - first.us[i]) / 1000);
                    let (commands, syncs) = (stats.commands - first.commands, stats.syncs - first.syncs);
                    lines.push(format!("/usb/{}: read {} KB and wrote {} KB in {ms} ms, {} KB/s, {commands} commands, stored {syncs} times; {} ms for {} reads, {} for {} writes, {} storing", m.name, read >> 10, written >> 10, (read + written) * 1000 / 1024 / ms, took[0], each[0], took[1], each[1], took[2]));
                }
            }
        }
        lines.into_iter().for_each(|line| self.say(line));
    }

    fn mount(&self, disk: &Rc<Disk>, volumes: Vec<Volume>) {
        if volumes.is_empty() {
            let info = Info { name: String::new(), device: disk.about.name.clone(), kind: String::new(), bytes: disk.about.blocks * 512, why: "nothing on it that is known here".into() };
            self.others.borrow_mut().push((disk.clone(), info));
        }
        for v in volumes {
            let mut info = Info { name: String::new(), device: disk.about.name.clone(), kind: v.kind.into(), bytes: v.blocks * 512, why: v.locked.unwrap_or_default().into() };
            let part = match v.what {
                What::Files(_) if self.mounts.borrow().len() >= VOLUMES => Err("too many volumes at once".to_string()),
                What::Files(part) => Ok(part),
                What::No(why) => Err(why),
            };
            match part {
                Ok(part) => {
                    let identity = Identity { serial: v.serial, blocks: v.blocks, label: v.label };
                    let (number, name) = self.names.borrow_mut().give(&identity);
                    self.say(format!("/usb/{name}: {}, {} MB on {:?}{}", v.kind, v.blocks * 512 / 1_000_000, disk.about.name, v.locked.map(|l| format!(", only to be read: {l}")).unwrap_or_default()));
                    self.notice(match v.locked {
                        Some(why) => format!("/usb/{name} is there, only to be read: {why}"),
                        None => format!("/usb/{name} is there"),
                    });
                    let mount = self.next_mount.replace(self.next_mount.get().wrapping_add(1).max(1));
                    self.mounts.borrow_mut().push(Mount { name, number, identity: identity.hash(), mount, files: Files::new(D::from(part)), disk: disk.clone(), kind: v.kind, blocks: v.blocks, locked: v.locked, leaves: false, calm: None, behind: None, work: None, seen: Stats::default() });
                }
                Err(why) => {
                    self.say(format!("{}, {} MB: {why}", disk.about.name, info.bytes / 1_000_000));
                    self.notice(format!("USB: {why}"));
                    info.why = why;
                    self.others.borrow_mut().push((disk.clone(), info));
                }
            }
        }
        self.changed();
    }

    fn changed(&self) {
        self.changes.set(self.changes.get().wrapping_add(1));
    }

    fn sweep(&self) {
        let before = self.mounts.borrow().len() + self.others.borrow().len();
        self.others.borrow_mut().retain(|(disk, _)| disk.why_dead().is_none());
        let mut gone = Vec::new();
        self.mounts.borrow_mut().retain_mut(|m| {
            let is_gone = m.disk.why_dead();
            if let Some(why) = is_gone {
                gone.push((m.name.clone(), m.number, m.leaves, why, m.disk.clone(), m.files.is_behind()));
            }
            is_gone.is_none()
        });
        for (name, number, leaves, why, disk, behind) in gone {
            self.names.borrow_mut().take_back(number);
            let s = disk.stats();
            self.say(format!("/usb/{name} is gone: {why}; read {} KB, written {} KB, {} commands, stored {} times", s.read >> 10, s.written >> 10, s.commands, s.syncs));
            if s.lost > 0 || behind {
                self.say(format!("{} KB were not stored yet{}", s.lost.div_ceil(2), if behind { ", and a file had more than its folder knew" } else { "" }));
                self.notice(format!("/usb/{name}: pulled out too early, the last changes are lost. Next time: eject {name}"));
            } else if !leaves {
                self.notice(match why {
                    Error::Gone => format!("/usb/{name} is gone"),
                    why => format!("/usb/{name}: {why}"),
                });
            }
        }
        if self.mounts.borrow().len() + self.others.borrow().len() != before {
            self.changed();
        }
    }

    /// Everything that can be told about the volumes.
    pub fn infos(&self) -> Vec<Info> {
        let of = |m: &Mount<D>| Info { name: m.name.clone(), device: m.disk.about.name.clone(), kind: m.kind.into(), bytes: m.blocks * 512, why: m.locked.unwrap_or_default().into() };
        self.mounts.borrow().iter().map(of).chain(self.others.borrow().iter().map(|o| o.1.clone())).collect()
    }

    /// The volume with this name, as a person writes it.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.mounts.borrow().iter().position(|m| !m.leaves && m.name.eq_ignore_ascii_case(name))
    }

    /// Whether a volume had this name, now or before.
    pub fn was_there(&self, name: &str) -> bool {
        self.names.borrow().is_known(name)
    }

    /// Whether everything that was written is on the medium. One that isn't there has nothing to wait for.
    pub fn is_stored(&self, name: &str) -> Result<bool, Error> {
        self.find(name).map_or(Err(Error::Gone), |i| self.mounts.borrow()[i].disk.is_stored())
    }

    /// Whether nothing is being written anywhere: a restart should wait for that.
    pub fn is_quiet(&self) -> bool {
        self.mounts.borrow().iter().all(|m| !m.files.is_changing() && !m.files.is_behind() && m.disk.is_stored().unwrap_or(true))
    }

    /// Ends the use of a volume and of all others on the same medium: ask again until there is an answer, the names of all that can be
    /// pulled out now.
    pub fn eject(&self, name: &str, now: u64) -> Poll<Result<Vec<String>, String>> {
        let leaving = &mut *self.leaving.borrow_mut();
        // Somebody else's goes on, too, but the answer is for the name.
        if leaving.as_ref().is_none_or(|l| !l.names.iter().any(|n| n.eq_ignore_ascii_case(name))) {
            let Some(i) = self.find(name) else { return Poll::Ready(Err("there is no such volume".into())) };
            if leaving.is_some() {
                return Poll::Pending;
            }
            let mounts = &mut *self.mounts.borrow_mut();
            let disk = mounts[i].disk.clone();
            let mut names = Vec::new();
            for m in mounts.iter_mut().filter(|m| Rc::ptr_eq(&m.disk, &disk)) {
                m.leaves = true;
                names.push(m.name.clone());
            }
            *leaving = Some(Leaving { disk, names, end: now + EJECT_US });
        }
        let Some(l) = leaving else { return Poll::Pending };
        let mut changing = false;
        for m in self.mounts.borrow_mut().iter_mut().filter(|m| Rc::ptr_eq(&m.disk, &l.disk)) {
            if m.files.is_changing() {
                m.files.go_on();
                changing = true;
            } else if m.files.is_untidy() && l.disk.why_dead().is_none() {
                changing |= m.files.tidy().is_pending();
            }
        }
        let answer = match l.disk.is_stored() {
            _ if now > l.end => Err("it isn't done after a minute: don't pull it out yet, or something is lost".to_string()),
            Ok(true) if !changing => {
                let out = &mut *self.out.borrow_mut();
                if !out.iter().any(|d| Rc::ptr_eq(d, &l.disk)) {
                    out.push(l.disk.clone());
                }
                return Poll::Pending;
            }
            Ok(_) => return Poll::Pending,
            Err(Error::Gone) if l.disk.stats().lost == 0 => Ok(core::mem::take(&mut l.names)),
            Err(Error::Gone) => Err("it was pulled out before everything was stored".into()),
            Err(why) => Err(why.to_string()),
        };
        if answer.is_err() {
            self.mounts.borrow_mut().iter_mut().filter(|m| Rc::ptr_eq(&m.disk, &l.disk)).for_each(|m| m.leaves = false);
        }
        *leaving = None;
        Poll::Ready(answer)
    }
}
