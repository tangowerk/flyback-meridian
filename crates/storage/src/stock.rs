//! All volumes that are plugged in, with their names. The USB driver brings media here and takes them away, everybody else finds the files.

use crate::{format::{self, Plan}, Disk, Drive, Error, Identity, Kept, Look, Names, Part, Stats, Volume, What};
use alloc::{boxed::Box, format, rc::Rc, string::{String, ToString}, vec::Vec};
use core::cell::{Cell, RefCell};
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use flyback_files::{Device, Files};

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
/// Some sticks lose what they have just taken if they lose their power at once, whatever they say about it: so long they get.
pub const DOUBT_US: u64 = 3_000_000;
const BEHIND_US: u64 = 1_000_000;
/// So long a device that was pulled out in the middle of something may take to come back, and one that has to begin anew.
const OUT_US: u64 = 10_000_000;
const ANEW_US: u64 = 20_000_000;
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
    part: Part,
    pub disk: Rc<Disk>,
    pub kind: &'static str,
    pub blocks: u64,
    pub locked: Option<&'static str>,
    leaves: bool,
    /// Since when nobody has written there.
    calm: Option<u64>,
    /// A file has more than its folder knows: since when, when it has grown last, and how long it was then.
    behind: Option<(u64, u64, u64)>,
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

/// What people do with a device, besides storage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hands {
    pub keyboard: bool,
    pub mouse: bool,
    /// Any keys at all, and be they a remote's.
    pub keys: bool,
    /// How a controller speaks; empty: it is none.
    pub pad: &'static str,
}

/// A device at a socket, whether it has a medium or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plugged {
    pub slot: u8,
    pub name: String,
    pub storage: bool,
    pub speed: &'static str,
    /// Vendor and product.
    pub id: (u16, u16),
    pub hands: Hands,
    /// What it may take, 0: unknown, or it has its own supply.
    pub milliamperes: u32,
}

/// By this a device is known again, together with what is on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passport {
    /// Vendor, product and version.
    pub id: (u16, u16, u16),
    /// Many have none, and then only the socket says something.
    pub serial: String,
    /// Port of the controller, and the way from there.
    pub socket: (u8, u32),
}

impl Passport {
    fn fits(&self, other: &Self) -> bool {
        self.id == other.id && self.serial == other.serial && (!self.serial.is_empty() || self.socket == other.socket)
    }
}

/// One medium, whatever is on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    /// Never the same twice, also not for the same one when it comes back.
    pub number: u32,
    /// `Plugged::slot`; a card reader may have several media.
    pub slot: u8,
    /// Flyback was started from it: nobody formats or ejects it, and `volumes` lacks the one that it uses.
    pub kept: bool,
    /// What the device calls itself.
    pub name: String,
    pub bytes: u64,
    pub protected: bool,
    pub volumes: Vec<Info>,
}

enum Stage {
    /// Until what was still to be written is. `None`: somebody takes it as it is, see `Stock::take_whole`.
    Leaving(Option<Plan>),
    /// It is whoever's took it.
    Held,
    Writing(Pin<Box<dyn Future<Output = Result<(), String>>>>),
    /// Until the new volume has its name.
    Looking,
    /// Since when nobody has fetched this.
    Done(Result<String, String>, u64),
}

/// A medium that is made new.
struct Making {
    number: u32,
    disk: Rc<Disk>,
    stage: Stage,
    done: Rc<Cell<(u64, u64)>>,
    end: u64,
}

fn info<D: Device>(m: &Mount<D>) -> Info {
    Info { name: m.name.clone(), device: m.disk.about.name.clone(), kind: m.kind.into(), bytes: m.blocks * 512, why: m.locked.unwrap_or_default().into() }
}

struct Leaving {
    disk: Rc<Disk>,
    names: Vec<String>,
    end: u64,
}

/// A volume that is somebody else's now.
#[derive(Clone)]
pub struct Taken {
    pub name: String,
    pub identity: u64,
    pub kind: &'static str,
    pub part: Part,
}

const KEPT: &str = "Flyback was started from this disk";
pub const CHANGED: &str = "somebody is changing it";
const USED: &str = "somebody is just using it";

/// What happened to a volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum News {
    Came,
    Went,
    /// Something that was to be written isn't on it.
    Lost,
}

/// Shared by reference; nobody keeps a borrow of its parts from one call to the next.
pub struct Stock<D: Device> {
    /// With the slot of the device.
    new: RefCell<Vec<(u8, Look)>>,
    pub mounts: RefCell<Vec<Mount<D>>>,
    /// Volumes that can't be used, and why.
    others: RefCell<Vec<(Rc<Disk>, Info)>>,
    names: RefCell<Names>,
    next_mount: Cell<u32>,
    /// Changes whenever a volume comes or goes.
    pub changes: Cell<u32>,
    leaving: RefCell<Option<Leaving>>,
    /// The mount that `doubt` lets rest, and until when.
    doubts: RefCell<Option<(u32, u64)>>,
    making: RefCell<Option<Making>>,
    /// All that were looked at and are still there, each with its number and slot.
    media: RefCell<Vec<(u32, Rc<Disk>, u8)>>,
    /// The one that somebody else has a volume of: nobody formats or ejects it.
    kept: RefCell<Option<Rc<Disk>>>,
    next_media: Cell<u32>,
    /// Devices that begin anew or were pulled out in the middle of something, and until when they may.
    away: RefCell<Vec<(Passport, Kept, u64)>>,
    /// Of these somebody was told that they are missing.
    missed: RefCell<Vec<Rc<Disk>>>,
    /// Ejected: the drive is to let go of them.
    out: RefCell<Vec<Rc<Disk>>>,
    plugged: RefCell<Vec<Plugged>>,
    log: RefCell<Vec<String>>,
    /// For people who don't read logs.
    notices: RefCell<Vec<String>>,
    news: Cell<Option<News>>,
}

impl<D: Device> Default for Stock<D> {
    fn default() -> Self {
        Self {
            new: RefCell::default(), mounts: RefCell::new(Vec::new()), others: RefCell::default(), names: RefCell::default(), next_mount: Cell::new(1), changes: Cell::new(0),
            leaving: RefCell::default(), doubts: RefCell::default(), making: RefCell::default(), media: RefCell::default(), kept: RefCell::default(), next_media: Cell::new(1), away: RefCell::default(), missed: RefCell::default(), out: RefCell::default(), plugged: RefCell::default(), log: RefCell::default(), notices: RefCell::default(), news: Cell::new(None),
        }
    }
}

impl<D: Device<Error: From<Error>> + From<Part> + 'static> Stock<D> {
    /// The driver's part: a turn of a drive. Fetches what is new in it and tells it what is to go.
    pub fn attend(&self, drive: &mut Drive, slot: u8) {
        for line in drive.take_log() {
            self.say(format!("slot {slot}: {line}"));
        }
        while let Some(disk) = drive.take_back() {
            self.media.borrow_mut().iter_mut().filter(|m| Rc::ptr_eq(&m.1, &disk)).for_each(|m| m.2 = slot);
            if self.missed.borrow_mut().extract_if(.., |d| Rc::ptr_eq(d, &disk)).count() > 0 {
                self.names_on(&disk).iter().for_each(|name| self.tell(format!("/usb/{name} is back, nothing is lost")));
            }
        }
        while let Some(disk) = drive.take_found() {
            self.new.borrow_mut().push((slot, Look::new(disk)));
        }
        self.out.borrow_mut().retain(|disk| {
            drive.eject(disk);
            disk.why_dead().is_none()
        });
    }

    /// The driver's part: the end of a drive. `is_plugged`: its device only has to begin anew. What isn't stored yet waits for a moment, in
    /// case it comes back.
    pub fn part_with(&self, drive: &mut Drive, slot: u8, passport: Passport, is_plugged: bool, now: u64) {
        let until = now + if is_plugged { ANEW_US } else { OUT_US };
        let kept = drive.keep(is_plugged, until);
        self.attend(drive, slot);
        let Some(kept) = kept else { return };
        for disk in kept.disks.iter().flatten().filter(|d| !is_plugged && d.unsaved() > 0) {
            for name in self.names_on(disk) {
                self.tell(format!("/usb/{name} was pulled out too early, put it back at once: {} KB aren't stored yet", disk.unsaved().div_ceil(2)));
            }
            self.missed.borrow_mut().push(disk.clone());
        }
        self.away.borrow_mut().push((passport, kept, until));
    }

    /// The driver's part: what an earlier drive has left for this device.
    pub fn meet(&self, passport: &Passport) -> Option<Kept> {
        let away = &mut *self.away.borrow_mut();
        let i = away.iter().position(|a| a.0.fits(passport))?;
        Some(away.remove(i).1)
    }

    fn names_on(&self, disk: &Rc<Disk>) -> Vec<String> {
        self.mounts.borrow().iter().filter(|m| Rc::ptr_eq(&m.disk, disk)).map(|m| m.name.clone()).collect()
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

    /// Something for the log and for whoever sits in front of it.
    pub fn tell(&self, text: String) {
        self.say(text.clone());
        self.notice(text);
    }

    /// What happened to volumes since the last call; of several things the one that matters most.
    pub fn take_news(&self) -> Option<News> {
        self.news.take()
    }

    fn happens(&self, news: News) {
        self.news.set(self.news.get().max(Some(news)));
    }

    pub fn take_notice(&self) -> Option<String> {
        let notices = &mut *self.notices.borrow_mut();
        if notices.is_empty() { None } else { Some(notices.remove(0)) }
    }

    /// In every turn, by whoever uses the files: looks at what is new, and forgets what is gone.
    pub fn poll(&self, now: u64) {
        self.away.borrow_mut().retain(|a| now <= a.2);
        self.media.borrow().iter().filter(|m| m.1.is_overdue(now)).for_each(|m| m.1.die(Error::Gone));
        self.missed.borrow_mut().retain(|d| d.why_dead().is_none());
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
        self.new.borrow_mut().retain_mut(|(slot, look)| match look.poll() {
            Poll::Pending => true,
            Poll::Ready(found) => {
                done.push((*slot, look.disk.clone(), found));
                false
            }
        });
        for (slot, disk, found) in done {
            if !self.media.borrow().iter().any(|m| Rc::ptr_eq(&m.1, &disk)) {
                let number = self.next_media.replace(self.next_media.get().wrapping_add(1));
                self.media.borrow_mut().push((number, disk.clone(), slot));
            }
            match found {
                Ok(volumes) => self.mount(&disk, volumes),
                Err(why) => self.say(format!("{}: {why}", disk.about.name)),
            }
        }
        self.sweep();
        self.make(now);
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
        self.happens(News::Came);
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
                    self.mounts.borrow_mut().push(Mount { name, number, identity: identity.hash(), mount, files: Files::new(D::from(part.clone())), part, disk: disk.clone(), kind: v.kind, blocks: v.blocks, locked: v.locked, leaves: false, calm: None, behind: None, work: None, seen: Stats::default() });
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
        self.media.borrow_mut().retain(|(_, disk, _)| disk.why_dead().is_none());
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
            self.happens(if s.lost > 0 || behind { News::Lost } else { News::Went });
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
        self.mounts.borrow().iter().map(info).chain(self.others.borrow().iter().map(|o| o.1.clone())).collect()
    }

    /// All media with what is on them, but for the one that Flyback was started from.
    pub fn media(&self) -> Vec<Media> {
        self.all_media().into_iter().filter(|m| !m.kept).collect()
    }

    pub fn all_media(&self) -> Vec<Media> {
        let volumes = |disk: &Rc<Disk>| {
            let mounts = self.mounts.borrow();
            let mounts = mounts.iter().filter(|m| Rc::ptr_eq(&m.disk, disk)).map(info);
            mounts.chain(self.others.borrow().iter().filter(|o| Rc::ptr_eq(&o.0, disk)).map(|o| o.1.clone())).collect()
        };
        self.media.borrow().iter().map(|(number, disk, slot)| Media { number: *number, slot: *slot, kept: self.is_kept(disk), name: disk.about.name.clone(), bytes: disk.about.blocks * 512, protected: disk.about.protected, volumes: volumes(disk) }).collect()
    }

    /// The names of the other volumes on the same medium, and whether Flyback was started from it.
    pub fn beside(&self, name: &str) -> (Vec<String>, bool) {
        let mounts = self.mounts.borrow();
        let Some(one) = mounts.iter().find(|m| m.name.eq_ignore_ascii_case(name)) else { return (Vec::new(), false) };
        let others = mounts.iter().filter(|m| Rc::ptr_eq(&m.disk, &one.disk) && m.mount != one.mount);
        (others.map(|m| m.name.clone()).collect(), self.is_kept(&one.disk))
    }

    /// The mounts of a medium: see `Mount::mount`.
    pub fn mounts_of(&self, number: u32) -> Vec<u32> {
        let media = self.media.borrow();
        let Some((_, disk, _)) = media.iter().find(|m| m.0 == number) else { return Vec::new() };
        self.mounts.borrow().iter().filter(|m| Rc::ptr_eq(&m.disk, disk)).map(|m| m.mount).collect()
    }

    /// ERASES a medium and makes a new volume on it. Ask again until there is an answer: its name, of two that of the large one. Once begun it goes on by itself.
    /// Whoever asks makes sure that nothing on it is open.
    pub fn format(&self, number: u32, plan: &Plan, now: u64) -> Poll<Result<String, String>> {
        let making = &mut *self.making.borrow_mut();
        if let Some(m) = making.as_ref() {
            if m.number != number {
                return Poll::Ready(Err("another one is being formatted".into()));
            }
            match m.stage {
                Stage::Done(..) => {}
                Stage::Held | Stage::Leaving(None) => return Poll::Ready(Err(CHANGED.into())),
                _ => return Poll::Pending,
            }
            let Some(Making { stage: Stage::Done(done, _), .. }) = making.take() else { return Poll::Pending };
            return Poll::Ready(done);
        }
        let Some(disk) = self.media.borrow().iter().find(|m| m.0 == number).map(|m| m.1.clone()) else { return Poll::Ready(Err("it isn't there any more".into())) };
        if self.is_kept(&disk) {
            return Poll::Ready(Err(KEPT.into()));
        }
        if disk.about.protected {
            return Poll::Ready(Err("it is write protected".into()));
        }
        let plan = match format::label(plan.kind, &plan.label).map_err(String::from).and_then(|label| format::fits(plan, disk.about.blocks).map(|()| Plan { label, ..plan.clone() })) {
            Ok(plan) => plan,
            Err(why) => return Poll::Ready(Err(why)),
        };
        if !self.goes(&disk) {
            return Poll::Ready(Err(USED.into()));
        }
        self.say(format!("{}: is formatted with {}{}, name {:?}", disk.about.name, if plan.system { "FAT32 for the system and " } else { "" }, plan.kind.name(), plan.label));
        *making = Some(Making { number, disk, stage: Stage::Leaving(Some(plan)), done: Rc::default(), end: now + EJECT_US });
        Poll::Pending
    }

    /// From now on nobody begins anything there; false: somebody is in the middle of something.
    fn goes(&self, disk: &Rc<Disk>) -> bool {
        let mounts = &mut *self.mounts.borrow_mut();
        let of_it = |m: &&mut Mount<D>| Rc::ptr_eq(&m.disk, disk);
        if mounts.iter_mut().filter(of_it).any(|m| m.leaves || m.files.is_in_use() && !m.files.is_tidying() || m.files.is_behind()) {
            return false;
        }
        mounts.iter_mut().filter(of_it).for_each(|m| m.leaves = true);
        true
    }

    /// The disk with this number, for whoever reads its blocks.
    pub fn disk(&self, number: u32) -> Option<Rc<Disk>> {
        self.media.borrow().iter().find(|m| m.0 == number).map(|m| m.1.clone())
    }

    /// Where the volumes of a medium begin, by their names.
    pub fn places(&self, number: u32) -> Vec<(String, u64)> {
        let Some(disk) = self.disk(number) else { return Vec::new() };
        self.mounts.borrow().iter().filter(|m| Rc::ptr_eq(&m.disk, &disk)).map(|m| (m.name.clone(), m.part.from())).collect()
    }

    /// All of a medium for somebody who changes its blocks: its volumes go, as with `eject`, but it stays. Ask again until there is an answer. Whoever asks makes
    /// sure that nothing on it is open, and gives it back in the end.
    pub fn take_whole(&self, number: u32, now: u64) -> Poll<Result<(), String>> {
        let making = &mut *self.making.borrow_mut();
        match making {
            Some(Making { number: n, .. }) if *n != number => return Poll::Ready(Err("another one is being changed".into())),
            Some(Making { stage: Stage::Held, .. }) => return Poll::Ready(Ok(())),
            Some(Making { stage: Stage::Done(Err(why), _), .. }) => {
                let why = core::mem::take(why);
                *making = None;
                return Poll::Ready(Err(why));
            }
            Some(_) => return Poll::Pending,
            None => {}
        }
        let Some(disk) = self.disk(number) else { return Poll::Ready(Err(Error::Gone.to_string())) };
        if self.is_kept(&disk) || disk.about.protected {
            return Poll::Ready(Err(if disk.about.protected { Error::Protected.to_string() } else { KEPT.into() }));
        }
        if !self.goes(&disk) {
            return Poll::Ready(Err(USED.into()));
        }
        self.say(format!("{}: its blocks are somebody's now", disk.about.name));
        *making = Some(Making { number, disk, stage: Stage::Leaving(None), done: Rc::default(), end: now + EJECT_US });
        Poll::Pending
    }

    /// Whether somebody is changing this one, or is about to. Whoever wants it asks this first: `take_whole` can't tell who asks.
    pub fn is_changed(&self, number: u32) -> bool {
        self.making.borrow().as_ref().is_some_and(|m| m.number == number && !matches!(m.stage, Stage::Done(..)))
    }

    /// Whether this one may be written by whoever took it.
    pub fn is_taken(&self, number: u32) -> bool {
        self.making.borrow().as_ref().is_some_and(|m| m.number == number && matches!(m.stage, Stage::Held))
    }

    /// Looks anew what is on it.
    pub fn give_back(&self, number: u32) {
        let making = &mut *self.making.borrow_mut();
        let Some(m) = making.take_if(|m| m.number == number && matches!(m.stage, Stage::Held | Stage::Leaving(None))) else { return };
        if matches!(m.stage, Stage::Held) {
            m.disk.barrier();
            self.new.borrow_mut().push((0, Look::new(m.disk)));
        } else {
            self.mounts.borrow_mut().iter_mut().filter(|x| Rc::ptr_eq(&x.disk, &m.disk)).for_each(|x| x.leaves = false);
        }
    }

    /// How far that is, in blocks: written, and all.
    pub fn formatted(&self) -> Option<(u64, u64)> {
        self.making.borrow().as_ref().map(|m| m.done.get())
    }

    /// Goes on with the medium that is made new.
    fn make(&self, now: u64) {
        let mut making = self.making.borrow_mut();
        let Some(m) = making.as_mut() else { return };
        if let Stage::Done(_, since) = m.stage {
            // Whoever wanted to know has gone.
            if now > since + CALM_US {
                *making = None;
            }
            return;
        }
        let over = |done: Result<String, String>| Stage::Done(done, now);
        if let Some(why) = m.disk.why_dead() {
            m.stage = over(Err(if matches!(m.stage, Stage::Held | Stage::Leaving(None)) { why.to_string() } else { format!("{why}: format it again") }));
            return;
        }
        let next = match &mut m.stage {
            Stage::Leaving(plan) => {
                let mut changing = false;
                for mount in self.mounts.borrow_mut().iter_mut().filter(|x| Rc::ptr_eq(&x.disk, &m.disk) && x.files.is_changing()) {
                    mount.files.go_on();
                    changing = true;
                }
                match m.disk.is_stored() {
                    _ if now > m.end => {
                        self.mounts.borrow_mut().iter_mut().filter(|x| Rc::ptr_eq(&x.disk, &m.disk)).for_each(|x| x.leaves = false);
                        over(Err("it doesn't get ready. Nothing was changed".into()))
                    }
                    Ok(true) if !changing => {
                        let names = &mut *self.names.borrow_mut();
                        self.mounts.borrow_mut().retain(|x| {
                            let stays = !Rc::ptr_eq(&x.disk, &m.disk);
                            // What comes back may have another length: it gets its old name all the same.
                            if !stays {
                                names.forget(x.number);
                            }
                            stays
                        });
                        self.others.borrow_mut().retain(|o| !Rc::ptr_eq(&o.0, &m.disk));
                        self.changed();
                        match plan.take() {
                            Some(plan) => Stage::Writing(Box::pin(format::format(m.disk.clone(), plan, m.done.clone()))),
                            None => Stage::Held,
                        }
                    }
                    _ => return,
                }
            }
            Stage::Writing(flow) => match flow.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                Poll::Pending => return,
                done => {
                    // Also after a fault: people should see what is there now.
                    // It has its number already, and its slot.
                    self.new.borrow_mut().push((0, Look::new(m.disk.clone())));
                    match done {
                        Poll::Ready(Err(why)) => over(Err(why)),
                        _ => Stage::Looking,
                    }
                }
            },
            Stage::Looking => {
                let mounts = self.mounts.borrow();
                // All of a medium come at once. The large one is the last.
                let mut its = mounts.iter().filter(|x| Rc::ptr_eq(&x.disk, &m.disk));
                if let Some(mount) = its.clone().find(|x| x.locked.is_some()).or(its.next_back()) {
                    over(match mount.locked {
                        None => Ok(mount.name.clone()),
                        Some(why) => Err(why.into()),
                    })
                } else if self.others.borrow().iter().any(|o| Rc::ptr_eq(&o.0, &m.disk)) {
                    over(Err("it doesn't give back what was written to it".into()))
                } else {
                    return;
                }
            }
            Stage::Held | Stage::Done(..) => return,
        };
        m.stage = next;
    }

    /// The volume with this name, as a person writes it.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.mounts.borrow().iter().position(|m| !m.leaves && m.name.eq_ignore_ascii_case(name))
    }

    /// Gives a volume away: from now on it is whoever's asked for it, and not here any more. Its medium stays as long as that one is there.
    pub fn take(&self, mount: u32) -> Option<Taken> {
        let mounts = &mut *self.mounts.borrow_mut();
        let i = mounts.iter().position(|m| m.mount == mount && !m.leaves && !m.files.is_in_use())?;
        let m = mounts.remove(i);
        // It has the same name when it comes back.
        self.names.borrow_mut().take_back(m.number);
        self.kept.replace(Some(m.disk.clone()));
        self.notices.borrow_mut().retain(|n| !n.starts_with(&format!("/usb/{} ", m.name)));
        self.changed();
        Some(Taken { name: m.name, identity: m.identity, kind: m.kind, part: m.part })
    }

    fn is_kept(&self, disk: &Rc<Disk>) -> bool {
        self.kept.borrow().as_ref().is_some_and(|k| Rc::ptr_eq(k, disk))
    }

    /// A volume for a look at it: whoever has it only reads.
    pub fn part(&self, mount: u32) -> Option<Part> {
        self.mounts.borrow().iter().find(|m| m.mount == mount).map(|m| m.part.clone())
    }

    /// Whether a volume had this name, now or before.
    pub fn was_there(&self, name: &str) -> bool {
        self.names.borrow().is_known(name)
    }

    /// Whether everything that was written is on the medium. One that isn't there has nothing to wait for.
    pub fn is_stored(&self, name: &str) -> Result<bool, Error> {
        self.find(name).map_or(Err(Error::Gone), |i| self.mounts.borrow()[i].disk.is_stored())
    }

    /// Notes at once how much is free, not only when it has been calm for a while: before `park`, or that would have to be done again. False
    /// while a volume isn't ready with it.
    pub fn is_tidy(&self) -> bool {
        let mut mounts = self.mounts.borrow_mut();
        let due = |m: &&mut Mount<D>| !m.leaves && m.disk.why_dead().is_none() && (m.files.is_tidying() || m.files.is_untidy() && !m.files.is_in_use());
        mounts.iter_mut().filter(due).filter_map(|m| m.files.tidy().is_pending().then_some(())).count() == 0
    }

    /// Whether nothing is being written anywhere: a restart should wait for that.
    pub fn is_quiet(&self) -> bool {
        self.making.borrow().as_ref().is_none_or(|m| matches!(m.stage, Stage::Done(..))) &&
        self.mounts.borrow().iter().all(|m| !m.files.is_changing() && !m.files.is_behind() && m.disk.is_stored().unwrap_or(true))
    }

    /// Lets the disk of this volume stop and rest, then nothing is known of it any more: whoever reads hears from itself what it has kept.
    pub fn doubt(&self, name: &str, now: u64) -> Poll<Result<(), Error>> {
        let Some(i) = self.find(name) else { return Poll::Ready(Err(Error::Gone)) };
        let mounts = self.mounts.borrow();
        let (m, mut doubts) = (&mounts[i], self.doubts.borrow_mut());
        if let Some(why) = m.disk.why_dead() {
            *doubts = None;
            return Poll::Ready(Err(why));
        }
        match *doubts {
            Some((mount, until)) if mount == m.mount => {
                if now < until || !m.disk.forget() {
                    return Poll::Pending;
                }
                *doubts = None;
                Poll::Ready(Ok(()))
            }
            _ => {
                if m.disk.park() {
                    *doubts = Some((m.mount, now + DOUBT_US));
                }
                Poll::Pending
            }
        }
    }

    /// Before the power may go: true when every medium has stored everything and has stopped.
    pub fn park(&self) -> bool {
        let mounts = self.mounts.borrow();
        let others = self.others.borrow();
        // All of them at once, not one after the other.
        mounts.iter().map(|m| &m.disk).chain(others.iter().map(|o| &o.0)).filter(|disk| !disk.park()).count() == 0
    }

    /// Ends the use of a volume and of all others on the same medium: ask again until there is an answer, the names of all that can be
    /// pulled out now.
    pub fn eject(&self, name: &str, now: u64) -> Poll<Result<Vec<String>, String>> {
        let leaving = &mut *self.leaving.borrow_mut();
        // Somebody else's goes on, too, but the answer is for the name.
        if leaving.as_ref().is_none_or(|l| !l.names.iter().any(|n| n.eq_ignore_ascii_case(name))) {
            let Some(i) = self.find(name) else { return Poll::Ready(Err("there is no such volume".into())) };
            if leaving.is_some() || self.making.borrow().is_some() {
                return Poll::Pending;
            }
            let mounts = &mut *self.mounts.borrow_mut();
            let disk = mounts[i].disk.clone();
            if self.is_kept(&disk) {
                return Poll::Ready(Err(KEPT.into()));
            }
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
