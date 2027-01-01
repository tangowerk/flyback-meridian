//! What a tool asks, with the numbers and structures of Linux for 64 bit ARM: x8 says what, x0 to x5 have the words for it, and the answer goes to x0.
//! What isn't here doesn't exist, which programs are prepared for.
//!
//! A question that somebody outside has to answer first is worked on again from its beginning once the answer is there: before that nothing may have
//! changed, and each needs one answer at most. What needs more goes in steps that are noted somewhere.

use crate::{
    FLYBACK, End, Entry, Host, MOST_FLYBACK, Mode, MOST_SAID, News, Next, Process, Reply, UNIT, Want, errno,
    files::{Data, Kind, MOST_KEPT, Open, PIECE},
    space::Rights,
};
use alloc::{collections::VecDeque, format, string::String, vec, vec::Vec};

/// Bytes of `struct termios` as the kernel has it.
pub const TERMIOS: usize = 36;
/// Of the line to the terminal, for whoever asks: there is none.
const SPEED: u32 = 38400;
const MOST_PATH: usize = 4095;
/// Of one question. More is asked for once more.
const MOST_BYTES: usize = 1 << 20;

pub enum Stop {
    /// Until somebody has answered, or taken what it says.
    Wait,
    /// It is over.
    Over,
    /// The answer is an error.
    No(i32),
}

impl From<i32> for Stop {
    fn from(errno: i32) -> Self {
        Stop::No(errno)
    }
}

type Got<T = u64> = Result<T, Stop>;

/// What a terminal does before anybody has changed it.
pub fn terminal() -> [u8; TERMIOS] {
    let mut all = [0; TERMIOS];
    let flags: [u32; 4] = [0x100 | 0x400, 1 | 4, 0x30 | 0x80 | 0xF, 1 | 2 | 8 | 0x10 | 0x20 | 0x200 | 0x800 | 0x8000];
    all[..16].as_chunks_mut::<4>().0.iter_mut().zip(flags).for_each(|(to, n)| *to = n.to_le_bytes());
    all[17..28].copy_from_slice(&[3, 0x1C, 0x7F, 0x15, 4, 0, 1, 0, 0x11, 0x13, 0x1A]);
    all
}

fn flags(terminal: &[u8; TERMIOS], which: usize) -> u32 {
    u32::from_le_bytes(core::array::from_fn(|i| terminal[4 * which + i]))
}

const INPUT: usize = 0;
const OUTPUT: usize = 1;
const LOCAL: usize = 3;
/// Of the input: Enter is a line feed.
const ICRNL: u32 = 0x100;
const VTIME: usize = 17 + 5;
const VMIN: usize = 17 + 6;

fn mode(t: &[u8; TERMIOS]) -> Mode {
    let (local, out) = (flags(t, LOCAL), flags(t, OUTPUT));
    Mode { raw: local & 2 == 0, echo: local & 8 != 0, stops: local & 1 != 0, returns: out & 5 == 5 }
}

/// A whole path, without `.` and `..`.
fn whole(folder: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let from = if path.starts_with('/') { "" } else { folder };
    for part in from.split('/').chain(path.split('/')) {
        match part {
            "" | "." => (),
            ".." => _ = parts.pop(),
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

/// A number for a file that is always the same one.
fn number_of(path: &str) -> u64 {
    path.bytes().fold(0xcbf2_9ce4_8422_2325, |h: u64, b| (h ^ b.to_ascii_lowercase() as u64).wrapping_mul(0x100_0000_01b3)) >> 1 | 1
}

/// What `stat` tells.
struct Facts {
    number: u64,
    mode: u32,
    size: u64,
    time: u64,
}

const FOLDER: u32 = 0o040_755;
const FILE: u32 = 0o100_755;
const DEVICE: u32 = 0o020_620;
const PIPE: u32 = 0o010_600;

impl Facts {
    fn of(path: &str, entry: &Entry) -> Self {
        let folder = entry.kind == crate::Kind::Folder;
        Self { number: number_of(path), mode: if folder { FOLDER } else { FILE }, size: if folder { 0 } else { entry.size }, time: entry.time }
    }

    fn stat(&self) -> [u8; 128] {
        let mut all = [0; 128];
        let mut put = |at: usize, bytes: &[u8]| all[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, &1u64.to_le_bytes());
        put(8, &self.number.to_le_bytes());
        put(16, &self.mode.to_le_bytes());
        for (at, n) in [(20, 1u32), (24, 1000), (28, 1000), (56, 4096)] {
            put(at, &n.to_le_bytes());
        }
        put(48, &self.size.to_le_bytes());
        put(64, &self.size.div_ceil(512).to_le_bytes());
        [72, 88, 104].into_iter().for_each(|at| put(at, &self.time.to_le_bytes()));
        all
    }

    fn statx(&self) -> [u8; 256] {
        let mut all = [0; 256];
        let mut put = |at: usize, bytes: &[u8]| all[at..at + bytes.len()].copy_from_slice(bytes);
        // All but the time when it was made.
        for (at, n) in [(0, 0x7FFu32), (4, 4096), (16, 1), (20, 1000), (24, 1000), (140, 1)] {
            put(at, &n.to_le_bytes());
        }
        put(28, &(self.mode as u16).to_le_bytes());
        put(32, &self.number.to_le_bytes());
        put(40, &self.size.to_le_bytes());
        put(48, &self.size.div_ceil(512).to_le_bytes());
        [64, 96, 112].into_iter().for_each(|at| put(at, &self.time.to_le_bytes()));
        all
    }
}

fn rights(prot: u64) -> Result<Rights, i32> {
    // Code that it makes itself: that is for apps.
    if prot & 4 != 0 { Err(errno::ACCES) } else { Ok(Rights { read: prot & 3 != 0, write: prot & 2 != 0, run: false }) }
}

/// Bytes that go over a line at a time.
const SENT: usize = 16 << 10;

/// A line to another computer.
pub struct Line {
    pub id: u32,
    /// Came, but wasn't read yet.
    came: VecDeque<u8>,
    ends: bool,
}

impl Process {
    pub(crate) fn call(&mut self, host: &mut dyn Host) -> Next {
        let answer = match self.answer(host) {
            Ok(n) => n,
            Err(Stop::No(errno)) => -(errno as i64) as u64,
            Err(Stop::Wait | Stop::Over) => return Next::Stop,
        };
        self.registers.x[0] = answer;
        Next::Go
    }

    fn beam(&mut self, host: &mut dyn Host, says: u64, len: u64, to: u64, room: u64) -> Got {
        let mut heard = core::mem::take(&mut self.heard);
        if len > 0 {
            if len > MOST_FLYBACK as u64 || host.spare() < 2 * MOST_FLYBACK {
                return Err(errno::NOMEM.into());
            }
            let mut said = Vec::new();
            if self.reply.is_none() {
                said.resize(len as usize, 0);
                self.space.read(host, says, &mut said)?;
            }
            let Reply::Flyback(new) = self.asks(|| Want::Flyback(said))? else { return Err(errno::INVAL.into()) };
            heard = new;
        }
        let n = heard.len() as u64;
        if n > room {
            self.heard = heard;
        } else {
            self.space.write(host, to, &heard)?;
        }
        Ok(n)
    }

    fn asks(&mut self, want: impl FnOnce() -> Want) -> Got<Reply> {
        match self.ask(want) {
            None => Err(Stop::Wait),
            Some(Reply::No(errno)) => Err(Stop::No(errno.clamp(1, 4095))),
            Some(reply) => Ok(reply),
        }
    }

    fn answer(&mut self, host: &mut dyn Host) -> Got {
        let x = self.registers.x;
        let [a, b, c, d] = [x[0], x[1], x[2], x[3]];
        match x[8] {
            17 => self.getcwd(host, a, b),
            23 => Ok(self.files.again(a, 0, false)? as u64),
            24 => self.dup3(a, b),
            25 => self.fcntl(a, b, c),
            29 => self.ioctl(host, a, b, c),
            34 => {
                let path = self.path(host, a, b)?;
                self.asks(|| Want::MakeFolder(path)).map(|_| 0)
            }
            35 => self.unlink(host, a, b, c),
            // FAT knows no links.
            36 | 37 => Err(errno::PERM.into()),
            38 | 276 => self.rename(host, a, b, c, d),
            46 => self.ftruncate(host, a, b),
            48 | 439 => {
                let path = self.path(host, a, b)?;
                self.look(&path, c & 2 != 0).map(|_| 0)
            }
            49 => {
                let path = self.path(host, AT_HERE, a)?;
                self.go_to(path)
            }
            50 => match &self.files.open(a)?.kind {
                Kind::Folder { path, .. } => {
                    self.folder = path.clone();
                    Ok(0)
                }
                _ => Err(errno::NOTDIR.into()),
            },
            // Rights, owners and times: there are none that could be kept.
            52 | 53 | 54 | 55 | 88 | 166 => Ok(0),
            56 => self.open(host, a, b, c),
            57 => self.close(a),
            61 => self.getdents(host, a, b, c),
            62 => self.seek(a, b as i64, c),
            63 => self.read(host, a, &[(b, c)], None),
            64 => self.write(host, a, &[(b, c)], None),
            65 | 66 => {
                let mut pieces = Vec::new();
                for i in 0..c.min(1024) {
                    pieces.push((self.space.number(host, b.wrapping_add(16 * i))?, self.space.number(host, b.wrapping_add(16 * i + 8))?));
                }
                if x[8] == 65 { self.read(host, a, &pieces, None) } else { self.write(host, a, &pieces, None) }
            }
            67 => self.read(host, a, &[(b, c)], Some(d)),
            68 => self.write(host, a, &[(b, c)], Some(d)),
            72 => self.pselect(host, [b, c, d], a, x[4]),
            73 => self.ppoll(host, a, b, c),
            78 => {
                // No links; but some ask in this way who they are.
                let path = self.path(host, a, b)?;
                self.look(&path, false)?;
                Err(errno::INVAL.into())
            }
            79 => {
                // An empty name: what is open there.
                if d & 0x1000 != 0 && self.space.text(host, b, MOST_PATH)?.is_empty() {
                    return self.fstat(host, a, c);
                }
                let path = self.path(host, a, b)?;
                let facts = self.look(&path, false)?;
                self.space.write(host, c, &facts.stat())?;
                Ok(0)
            }
            80 => self.fstat(host, a, b),
            82 | 83 => match self.files.open(a)?.kind {
                Kind::File(image) => self.store(image, false).map(|()| 0),
                _ => Ok(0),
            },
            93 | 94 => {
                self.leaves = Some(End { code: (a & 0xFF) as i32, why: None });
                self.leave();
                Err(Stop::Over)
            }
            96 | 172 | 178 => Ok(1),
            173 | 174 | 175 | 176 | 177 | 155 | 156 => Ok(if (174..=177).contains(&x[8]) { 1000 } else { 1 }),
            // Nobody else is there who could wake it, or have what it waits for.
            98 => if b & 0x7F == 0 { Err(errno::AGAIN.into()) } else { Ok(0) },
            99 | 124 | 132 | 135 | 154 | 167 | 233 => Ok(0),
            101 => {
                let us = self.time_at(host, a)?;
                self.wait(us)
            }
            113 => {
                let now = self.clock(host, a);
                self.put_time(host, b, now)
            }
            114 => {
                if b != 0 {
                    self.put_time(host, b, 1)?;
                }
                Ok(0)
            }
            115 => {
                let until = self.time_at(host, c)?;
                let us = if b & 1 != 0 { until.saturating_sub(self.clock(host, a)) } else { until };
                self.wait(us)
            }
            129 => self.signal(b),
            130 => self.signal(b),
            131 => self.signal(c),
            134 => self.sigaction(host, a, b, c),
            153 => {
                if a != 0 {
                    self.space.write(host, a, &[0; 32])?;
                }
                Ok(host.micros() / 10_000)
            }
            160 => {
                let mut all = [0; 6 * 65];
                for (field, text) in all.chunks_mut(65).zip(["Linux", "flyback", "5.0.0-flyback", "Flyback", "aarch64", ""]) {
                    field[..text.len()].copy_from_slice(text.as_bytes());
                }
                self.space.write(host, a, &all)?;
                Ok(0)
            }
            165 => {
                self.space.write(host, b, &[0; 144])?;
                Ok(0)
            }
            169 => {
                let now = self.clock(host, 0);
                if a != 0 {
                    self.space.write(host, a, &(now / 1_000_000).to_le_bytes())?;
                    self.space.write(host, a + 8, &(now % 1_000_000).to_le_bytes())?;
                }
                Ok(0)
            }
            // `sysinfo`: how long the machine runs, the memory of all tools and what is free of it, both in bytes.
            179 => {
                let mut all = [0; 112];
                let bytes = |units: usize| (units * UNIT) as u64;
                for (at, value) in [(0, host.micros() / 1_000_000), (32, bytes(host.all())), (40, bytes(self.space.room(host)))] {
                    all[at..at + 8].copy_from_slice(&value.to_le_bytes());
                }
                (all[80], all[104]) = (1, 1);
                self.space.write(host, a, &all)?;
                Ok(0)
            }
            214 => Ok(self.space.brk(host, a)),
            215 => Ok(self.space.remove(host, a, b).map(|()| 0)?),
            216 => Ok(self.space.resize(host, a, b, c, d & 1 != 0)?),
            222 => {
                const FIXED: u64 = 0x10;
                const NOBODYS: u64 = 0x20;
                // Files aren't mapped: whoever wants that can read them, too.
                if d & NOBODYS == 0 {
                    return Err(errno::NODEV.into());
                }
                Ok(self.space.add(host, (d & FIXED != 0).then_some(a), b, rights(c)?)?)
            }
            226 => Ok(self.space.change(host, a, b, rights(c)?).map(|()| 0)?),
            261 => {
                if d != 0 {
                    // Of the stack and of files there are only so many.
                    let most: u64 = match b {
                        3 => 8 << 20,
                        7 => 256,
                        4 => 0,
                        _ => u64::MAX,
                    };
                    self.space.write(host, d, &most.to_le_bytes())?;
                    self.space.write(host, d.wrapping_add(8), &most.to_le_bytes())?;
                }
                Ok(0)
            }
            278 => {
                let mut noise = vec![0; usize::try_from(b).unwrap_or(256).min(256)];
                self.noise.fill(&mut noise);
                self.space.write(host, a, &noise)?;
                Ok(noise.len() as u64)
            }
            FLYBACK => self.beam(host, a, b, c, d),
            291 => {
                let facts = if c & 0x1000 != 0 && self.space.text(host, b, MOST_PATH)?.is_empty() {
                    self.facts_of(a)?
                } else {
                    let path = self.path(host, a, b)?;
                    self.look(&path, false)?
                };
                self.space.write(host, x[4], &facts.statx())?;
                Ok(0)
            }
            _ => Err(errno::NOSYS.into()),
        }
    }

    /// The path that its words mean. `folder`: a folder that is open, or `AT_HERE`.
    fn path(&mut self, host: &mut dyn Host, folder: u64, at: u64) -> Got<String> {
        let text = self.space.text(host, at, MOST_PATH)?;
        let text = String::from_utf8(text).map_err(|_| errno::INVAL)?;
        if text.is_empty() {
            return Err(errno::NOENT.into());
        }
        // A line feed in a name would be shown to people as something else.
        if text.contains(|c: char| c.is_control()) {
            return Err(errno::INVAL.into());
        }
        if text.starts_with('/') || folder as i32 == AT_HERE as i32 {
            return Ok(whole(&self.folder, &text));
        }
        match &self.files.open(folder)?.kind {
            Kind::Folder { path, .. } => Ok(whole(path, &text)),
            _ => Err(errno::NOTDIR.into()),
        }
    }

    /// What is there. One that is open and not stored yet is as the tool has it.
    fn look(&mut self, path: &str, write: bool) -> Got<Facts> {
        if self.reply.is_none()
            && let Some(i) = self.files.find(path)
        {
            let image = self.files.image(i)?;
            return Ok(Facts { number: number_of(path), mode: FILE, size: image.size(), time: image.time });
        }
        if path == "/dev/null" || path == "/dev/tty" && self.person[1] {
            return Ok(Facts { number: number_of(path), mode: DEVICE, size: 0, time: 0 });
        }
        match self.asks(|| Want::Look { path: path.into(), write })? {
            Reply::Entry(entry) => Ok(Facts::of(path, &entry)),
            Reply::Done => Err(errno::NOENT.into()),
            _ => Err(errno::IO.into()),
        }
    }

    fn go_to(&mut self, path: String) -> Got {
        if path != "/" && self.look(&path, false)?.mode != FOLDER {
            return Err(errno::NOTDIR.into());
        }
        self.folder = path;
        Ok(0)
    }

    fn getcwd(&mut self, host: &mut dyn Host, at: u64, len: u64) -> Got {
        let mut text = self.folder.clone().into_bytes();
        text.push(0);
        if text.len() as u64 > len {
            return Err(errno::RANGE.into());
        }
        self.space.write(host, at, &text)?;
        Ok(text.len() as u64)
    }

    fn open(&mut self, host: &mut dyn Host, folder: u64, name: u64, flags: u64) -> Got {
        const CREATE: u64 = 0x40;
        const NEW: u64 = 0x80;
        const EMPTY: u64 = 0x200;
        const APPEND: u64 = 0x400;
        const HASTY: u64 = 0x800;
        const IS_FOLDER: u64 = 0x4000;
        let (reads, writes) = (flags & 3 != 1, flags & 3 != 0);
        let path = self.path(host, folder, name)?;
        let mut open = Open::new(Kind::Null, reads, writes);
        (open.appends, open.hasty) = (flags & APPEND != 0, flags & HASTY != 0);
        let device = match path.as_str() {
            "/dev/null" => Some(Kind::Null),
            "/dev/zero" => Some(Kind::Zero),
            "/dev/random" | "/dev/urandom" => Some(Kind::Noise),
            "/dev/stdin" | "/dev/fd/0" => Some(Kind::In),
            "/dev/stdout" | "/dev/fd/1" => Some(Kind::Out),
            "/dev/stderr" | "/dev/fd/2" => Some(Kind::Errors),
            "/dev/tty" if self.person[1] => Some(Kind::Person),
            _ => None,
        };
        if let Some((secure, to)) = path.strip_prefix("/dev/tcp/").map(|to| (false, to)).or(path.strip_prefix("/dev/tls/").map(|to| (true, to))) {
            let (host, port) = to.split_once('/').ok_or(errno::NOENT)?;
            let port = port.parse().ok().filter(|p| *p != 0).ok_or(errno::NOENT)?;
            if host.is_empty() || host.len() > 253 {
                return Err(errno::NOENT.into());
            }
            let Reply::Line(id) = self.asks(|| Want::Call { host: host.into(), port, secure })? else { return Err(errno::IO.into()) };
            self.lines.push(Line { id, came: VecDeque::new(), ends: false });
            open.kind = Kind::Line(id);
            (open.reads, open.writes) = (true, true);
            return Ok(self.files.add(open, 0)? as u64);
        }
        if let Some(kind) = device {
            open.kind = kind;
            return Ok(self.files.add(open, 0)? as u64);
        }
        // The rest of one that has to be here as a whole, for whoever wants to change something in it.
        if let Some(i) = self.files.find(&path)
            && let Data::Far { size, piece, .. } = &self.files.image(i)?.data
            && writes
        {
            let (size, have) = (*size, piece.len() as u64);
            let wants_all = flags & EMPTY == 0 && size <= MOST_KEPT as u64 && size > 0;
            if wants_all {
                if self.reply.is_none() && !self.files.has_room((size - have) as usize, host.spare()) {
                    self.files.drop_image(i);
                    return Err(errno::NOMEM.into());
                }
                let from = if self.is_loading(i) { have } else { 0 };
                let done = self.asks(|| Want::Read { path: path.clone(), from, len: PIECE.min((size - from) as usize) });
                let bytes = match done {
                    Ok(Reply::Bytes(bytes)) => bytes,
                    Err(Stop::Wait) => return Err(Stop::Wait),
                    other => {
                        self.files.drop_image(i);
                        return Err(other.err().unwrap_or(errno::IO.into()));
                    }
                };
                let Data::Far { size, from, piece } = &mut self.files.image(i)?.data else { return Err(errno::IO.into()) };
                if *from != LOADING {
                    (*from, *piece) = (LOADING, Vec::new());
                }
                let ends = bytes.is_empty();
                piece.extend(bytes);
                if (piece.len() as u64) < *size && !ends {
                    // The same question once more, for the next piece.
                    return self.open(host, folder, name, flags);
                }
                let data = core::mem::take(piece);
                self.files.image(i)?.data = Data::Whole { data, changed: false };
            } else if flags & EMPTY != 0 || size == 0 {
                self.files.image(i)?.data = Data::Whole { data: Vec::new(), changed: flags & EMPTY != 0 };
            } else {
                // Too large: it can only grow.
                if !open.appends {
                    self.files.drop_image(i);
                    return Err(errno::FBIG.into());
                }
                self.files.image(i)?.data = Data::Flows { at: size, behind: true, rest: Vec::new() };
            }
        }
        if let Some(i) = self.files.find(&path) {
            if flags & CREATE != 0 && flags & NEW != 0 {
                return Err(errno::EXIST.into());
            }
            if flags & IS_FOLDER != 0 {
                return Err(errno::NOTDIR.into());
            }
            let image = self.files.image(i)?;
            if flags & EMPTY != 0 && writes && !matches!(image.data, Data::Whole { changed: true, ref data } if data.is_empty()) {
                image.data = Data::Whole { data: Vec::new(), changed: true };
            }
            open.kind = Kind::File(i);
            return Ok(self.files.add(open, 0)? as u64);
        }
        let entry = match self.asks(|| Want::Look { path: path.clone(), write: writes }) {
            Ok(Reply::Entry(_)) if flags & CREATE != 0 && flags & NEW != 0 => return Err(errno::EXIST.into()),
            Ok(Reply::Entry(entry)) => entry,
            Ok(Reply::Done) if flags & CREATE != 0 => {
                let i = self.files.add_image(path, self.now(host), Data::Whole { data: Vec::new(), changed: true });
                open.kind = Kind::File(i);
                return Ok(self.files.add(open, 0)? as u64);
            }
            Ok(Reply::Done) => return Err(errno::NOENT.into()),
            Ok(_) => return Err(errno::IO.into()),
            Err(why) => return Err(why),
        };
        if entry.kind == crate::Kind::Folder {
            if writes {
                return Err(errno::ISDIR.into());
            }
            open.kind = Kind::Folder { path, entries: None };
            return Ok(self.files.add(open, 0)? as u64);
        }
        if flags & IS_FOLDER != 0 {
            return Err(errno::NOTDIR.into());
        }
        let i = self.files.add_image(path, entry.time, Data::Far { size: entry.size, from: 0, piece: Vec::new() });
        if writes {
            // Now it is one of those above.
            return self.open(host, folder, name, flags & !NEW);
        }
        open.kind = Kind::File(i);
        Ok(self.files.add(open, 0)? as u64)
    }

    fn is_loading(&mut self, i: usize) -> bool {
        matches!(self.files.image(i).map(|i| &i.data), Ok(Data::Far { from: LOADING, .. }))
    }

    fn dup3(&mut self, from: u64, to: u64) -> Got {
        if !self.files.is_open(from) || from == to {
            return Err(if from == to { errno::INVAL } else { errno::BADF }.into());
        }
        if self.files.is_open(to) {
            // What it was isn't lost if it can't be stored: then it is said here.
            self.close(to)?;
        }
        Ok(self.files.again(from, to, true)? as u64)
    }

    fn fcntl(&mut self, n: u64, what: u64, value: u64) -> Got {
        match what {
            0 | 1030 => Ok(self.files.again(n, value, false)? as u64),
            1 | 2 => self.files.open(n).map(|_| 0).map_err(Stop::No),
            3 => {
                let open = self.files.open(n)?;
                let access = if open.reads && open.writes { 2 } else { open.writes as u64 };
                Ok(access | (open.appends as u64) << 10 | (open.hasty as u64) << 11)
            }
            4 => {
                let open = self.files.open(n)?;
                (open.appends, open.hasty) = (value & 0x400 != 0, value & 0x800 != 0);
                Ok(0)
            }
            // Locks: nobody else is there.
            5..=7 | 36..=38 => self.files.open(n).map(|_| 0).map_err(Stop::No),
            _ => Err(errno::INVAL.into()),
        }
    }

    fn close(&mut self, n: u64) -> Got {
        if let Some(id) = self.files.last_line(n)? {
            match self.asks(|| Want::HangUp(id)) {
                Err(Stop::Wait) => return Err(Stop::Wait),
                _ => self.lines.retain(|l| l.id != id),
            }
        }
        let stored = match self.files.last_of(n)? {
            Some(image) => match self.store(image, true) {
                Err(Stop::Wait) => return Err(Stop::Wait),
                stored => stored,
            },
            None => Ok(()),
        };
        self.files.close(n)?;
        stored.map(|()| 0)
    }

    /// Has what was changed of a file stored. `last`: nobody needs it any more. After an error it counts as stored, too, as elsewhere.
    fn store(&mut self, i: usize, last: bool) -> Got<()> {
        let is_answered = self.reply.is_some();
        let image = self.files.image(i)?;
        if !is_answered && !image.is_unsaved() {
            return Ok(());
        }
        let path = image.path.clone();
        let want = match &mut image.data {
            _ if is_answered => None,
            Data::Far { .. } => return Ok(()),
            Data::Whole { data, .. } => Some(Want::Save { path, data: if last { core::mem::take(data) } else { data.clone() } }),
            // Only its end makes it whole.
            Data::Flows { .. } if !last => return Ok(()),
            Data::Flows { at, behind, rest } => {
                let (data, from) = (core::mem::take(rest), *at);
                *at += data.len() as u64;
                Some(Want::More { path, from, behind: *behind, data, last: true })
            }
        };
        let done = self.asks(|| want.unwrap_or(Want::Wait { us: 0 }));
        if matches!(done, Err(Stop::Wait)) {
            return Err(Stop::Wait);
        }
        let image = self.files.image(i)?;
        match &mut image.data {
            Data::Whole { changed, .. } => *changed = false,
            Data::Flows { at, .. } => image.data = Data::Far { size: *at, from: 0, piece: Vec::new() },
            Data::Far { .. } => (),
        }
        done.map(|_| ())
    }

    /// Stores what is open, one after the other, and ends it.
    pub(crate) fn leave(&mut self) -> Next {
        while let Some(i) = self.files.unsaved() {
            match self.store(i, true) {
                Err(Stop::Wait) => return Next::Stop,
                Err(Stop::No(_)) => {
                    let path = self.files.image(i).map(|i| i.path.clone()).unwrap_or_default();
                    self.say(News::Errors(format!("{}: {path} couldn't be stored\n", self.name).into_bytes()));
                }
                _ => (),
            }
            if let Ok(image) = self.files.image(i) {
                image.gone = true;
            }
            self.asked = false;
        }
        self.end = self.leaves.take();
        Next::Stop
    }

    fn unlink(&mut self, host: &mut dyn Host, folder: u64, name: u64, flags: u64) -> Got {
        let path = self.path(host, folder, name)?;
        let open = self.files.find(&path);
        let done = self.asks(|| Want::Remove { path, folder: flags & 0x200 != 0 });
        if matches!(done, Err(Stop::Wait)) {
            return Err(Stop::Wait);
        }
        let Some(open) = open else { return done.map(|_| 0) };
        // Whoever has it open keeps it, and one that wasn't stored yet was there only for this tool.
        match done {
            Ok(_) | Err(Stop::No(errno::NOENT)) => {
                self.files.image(open)?.gone = true;
                Ok(0)
            }
            Err(why) => Err(why),
        }
    }

    fn rename(&mut self, host: &mut dyn Host, folder: u64, from: u64, to_folder: u64, to: u64) -> Got {
        let (from, to) = (self.path(host, folder, from)?, self.path(host, to_folder, to)?);
        self.asks(|| Want::Rename { from: from.clone(), to: to.clone() })?;
        if let Some(i) = self.files.find(&from) {
            self.files.image(i)?.path = to;
        }
        Ok(0)
    }

    fn facts_of(&mut self, n: u64) -> Got<Facts> {
        let person = self.person;
        let device = |yes| Facts { number: n + 1, mode: if yes { DEVICE } else { PIPE }, size: 0, time: 0 };
        let i = match &self.files.open(n)?.kind {
            Kind::In => return Ok(device(person[0])),
            Kind::Out => return Ok(device(person[1])),
            Kind::Errors => return Ok(device(person[2])),
            Kind::Person | Kind::Null | Kind::Zero | Kind::Noise => return Ok(device(true)),
            Kind::Line(_) => return Ok(device(false)),
            Kind::Folder { path, .. } => return Ok(Facts { number: number_of(path), mode: FOLDER, size: 0, time: 0 }),
            Kind::File(i) => *i,
        };
        let image = self.files.image(i)?;
        Ok(Facts { number: number_of(&image.path), mode: FILE, size: image.size(), time: image.time })
    }

    fn fstat(&mut self, host: &mut dyn Host, n: u64, at: u64) -> Got {
        let facts = self.facts_of(n)?;
        self.space.write(host, at, &facts.stat())?;
        Ok(0)
    }

    fn getdents(&mut self, host: &mut dyn Host, n: u64, at: u64, len: u64) -> Got {
        let Kind::Folder { path, entries } = &self.files.open(n)?.kind else { return Err(errno::NOTDIR.into()) };
        if entries.is_none() {
            let path = path.clone();
            if self.reply.is_none() && !(self.files.may_list() && host.spare() > 0) {
                return Err(errno::NOMEM.into());
            }
            let Reply::Entries(mut all) = self.asks(|| Want::List(path))? else { return Err(errno::IO.into()) };
            let own = |name: &str| Entry { name: name.into(), kind: crate::Kind::Folder, size: 0, time: 0 };
            all.splice(0..0, [own("."), own("..")]);
            if let Kind::Folder { entries, .. } = &mut self.files.open(n)?.kind {
                *entries = Some(all);
            }
        }
        let open = self.files.open(n)?;
        let Kind::Folder { path, entries: Some(all) } = &open.kind else { return Err(errno::IO.into()) };
        let (mut out, mut next, most) = (Vec::new(), open.at as usize, len.min(PIECE as u64) as usize);
        while let Some(entry) = all.get(next) {
            let size = (19 + entry.name.len() + 1).next_multiple_of(8);
            if out.len() + size > most {
                if out.is_empty() {
                    return Err(errno::INVAL.into());
                }
                break;
            }
            next += 1;
            let end = out.len() + size;
            out.extend(number_of(&whole(path, &entry.name)).to_le_bytes());
            out.extend((next as u64).to_le_bytes());
            out.extend((size as u16).to_le_bytes());
            out.push(if entry.kind == crate::Kind::Folder { 4 } else { 8 });
            out.extend(entry.name.as_bytes());
            out.resize(end, 0);
        }
        self.space.write(host, at, &out)?;
        self.files.open(n)?.at = next as u64;
        Ok(out.len() as u64)
    }

    fn seek(&mut self, n: u64, by: i64, from: u64) -> Got {
        let open = self.files.open(n)?;
        let (at, i) = (open.at, match open.kind {
            Kind::File(i) => Some(i),
            Kind::Folder { ref mut entries, .. } if by == 0 && from == 0 => {
                // From the beginning: as it is by now.
                *entries = None;
                None
            }
            Kind::Folder { .. } => None,
            _ => return Err(errno::SPIPE.into()),
        });
        let start = match from {
            0 => 0,
            1 => at,
            2 => match i {
                Some(i) => self.files.image(i)?.size(),
                None => return Err(errno::INVAL.into()),
            },
            _ => return Err(errno::INVAL.into()),
        };
        let to = start.checked_add_signed(by).filter(|to| *to <= i64::MAX as u64).ok_or(errno::INVAL)?;
        self.files.open(n)?.at = to;
        Ok(to)
    }

    fn ftruncate(&mut self, host: &dyn Host, n: u64, size: u64) -> Got {
        let open = self.files.open(n)?;
        let Kind::File(i) = open.kind else { return Err(errno::INVAL.into()) };
        if !open.writes {
            return Err(errno::INVAL.into());
        }
        let size = usize::try_from(size).ok().filter(|s| *s <= MOST_KEPT).ok_or(errno::FBIG)?;
        if !self.files.has_room(size, host.spare()) {
            return Err(errno::NOSPC.into());
        }
        let Data::Whole { data, changed } = &mut self.files.image(i)?.data else { return Err(errno::FBIG.into()) };
        data.resize(size, 0);
        *changed = true;
        Ok(0)
    }

    fn put(&mut self, host: &mut dyn Host, pieces: &[(u64, u64)], mut bytes: &[u8]) -> Got {
        let all = bytes.len();
        for (at, len) in pieces {
            let n = (*len).min(bytes.len() as u64) as usize;
            self.space.write(host, *at, &bytes[..n])?;
            bytes = &bytes[n..];
        }
        Ok((all - bytes.len()) as u64)
    }

    fn read(&mut self, host: &mut dyn Host, n: u64, pieces: &[(u64, u64)], at: Option<u64>) -> Got {
        let most = pieces.iter().fold(0u64, |all, p| all.saturating_add(p.1)).min(MOST_BYTES as u64) as usize;
        let open = self.files.open(n)?;
        if !open.reads {
            return Err(errno::BADF.into());
        }
        if most == 0 {
            return Ok(0);
        }
        let (from, hasty) = (at.unwrap_or(open.at), open.hasty);
        match open.kind {
            Kind::In | Kind::Person => self.read_input(host, pieces, most, hasty),
            Kind::Null => Ok(0),
            Kind::Zero => self.put(host, pieces, &vec![0; most.min(PIECE)]),
            Kind::Noise => {
                let mut noise = vec![0; most.min(PIECE)];
                self.noise.fill(&mut noise);
                self.put(host, pieces, &noise)
            }
            Kind::Line(id) => {
                if !self.hears(false, &[id], if hasty { Some(0) } else { None })? {
                    return Err(errno::AGAIN.into());
                }
                let line = self.lines.iter_mut().find(|l| l.id == id).ok_or(errno::BADF)?;
                let bytes: Vec<u8> = line.came.drain(..most.min(line.came.len())).collect();
                self.put(host, pieces, &bytes)
            }
            Kind::Folder { .. } => Err(errno::ISDIR.into()),
            Kind::Out | Kind::Errors => Err(errno::BADF.into()),
            Kind::File(i) => {
                let bytes = self.bytes_of(i, from, most)?;
                let n_bytes = self.put(host, pieces, &bytes)?;
                if at.is_none() {
                    self.files.open(n)?.at = from + n_bytes;
                }
                Ok(n_bytes)
            }
        }
    }

    fn bytes_of(&mut self, i: usize, at: u64, most: usize) -> Got<Vec<u8>> {
        let image = self.files.image(i)?;
        let cut = |data: &[u8], from: u64| {
            let from = usize::try_from(from).unwrap_or(usize::MAX).min(data.len());
            data[from..data.len().min(from.saturating_add(most))].to_vec()
        };
        let (size, start) = match &image.data {
            Data::Whole { data, .. } => return Ok(cut(data, at)),
            Data::Flows { .. } => return Err(errno::IO.into()),
            Data::Far { size, .. } if at >= *size => return Ok(Vec::new()),
            Data::Far { from, piece, .. } if at >= *from && at - from < piece.len() as u64 => return Ok(cut(piece, at - from)),
            // From a round place on: whoever reads backwards doesn't need all of it again each time.
            Data::Far { size, .. } => (*size, at / PIECE as u64 * PIECE as u64),
        };
        let path = image.path.clone();
        let Reply::Bytes(bytes) = self.asks(|| Want::Read { path, from: start, len: PIECE.min((size - start) as usize) })? else { return Err(errno::IO.into()) };
        let out = cut(&bytes, at - start);
        self.files.make_way(i);
        if let Data::Far { from, piece, .. } = &mut self.files.image(i)?.data {
            (*from, *piece) = (start, bytes);
        }
        Ok(out)
    }

    fn has_input(&mut self, us: Option<u64>) -> Got<bool> {
        self.hears(true, &[], us)
    }

    /// Whether there is something at the keys or the pipe (`keys`) or on one of these lines, or never will be. `us`: how long to wait for that.
    fn hears(&mut self, keys: bool, lines: &[u32], us: Option<u64>) -> Got<bool> {
        if let Some(reply) = self.reply.take() {
            match reply {
                Reply::Input { data, end } => {
                    let returns = self.mode.raw && flags(&self.terminal, INPUT) & ICRNL != 0;
                    self.late = data.is_empty() && !end;
                    self.input_ends |= end;
                    self.input.extend(data.into_iter().map(|b| if returns && b == b'\r' { b'\n' } else { b }));
                }
                Reply::Came { line, data, end } => {
                    if let Some(line) = self.lines.iter_mut().find(|l| l.id == line) {
                        line.ends |= end;
                        line.came.extend(data);
                    }
                }
                // Nobody can say it: then there is nothing more.
                _ => {
                    self.input_ends |= keys;
                    self.lines.iter_mut().filter(|l| lines.contains(&l.id)).for_each(|l| l.ends = true);
                }
            }
        }
        if keys && self.is_heard(None) || lines.iter().any(|id| self.is_heard(Some(*id))) {
            self.late = false;
            return Ok(true);
        }
        if core::mem::take(&mut self.late) {
            return Ok(false);
        }
        self.asks(|| Want::Input { us, keys, lines: lines.into() })?;
        Ok(false)
    }

    /// Whether reading wouldn't wait: from this line, or from the keys or the pipe.
    fn is_heard(&self, line: Option<u32>) -> bool {
        match line {
            None => !self.input.is_empty() || self.input_ends,
            Some(id) => self.lines.iter().find(|l| l.id == id).is_none_or(|l| !l.came.is_empty() || l.ends),
        }
    }

    fn read_input(&mut self, host: &mut dyn Host, pieces: &[(u64, u64)], most: usize, hasty: bool) -> Got {
        let (least, tenths) = (self.terminal[VMIN], self.terminal[VTIME] as u64);
        let us = match () {
            _ if hasty => Some(0),
            _ if self.mode.raw && least == 0 => Some(tenths * 100_000),
            _ => None,
        };
        if !self.has_input(us)? {
            return if hasty { Err(errno::AGAIN.into()) } else { Ok(0) };
        }
        if self.input.is_empty() {
            // Somebody who has ended a line with Ctrl+D may go on typing.
            self.input_ends &= !self.person[0];
            return Ok(0);
        }
        // A line at a time, unless it wants keys.
        let line = self.input.iter().position(|b| *b == b'\n').map_or(self.input.len(), |n| n + 1);
        let n = most.min(if self.mode.raw || !self.person[0] { self.input.len() } else { line });
        let bytes: Vec<u8> = self.input.drain(..n).collect();
        self.put(host, pieces, &bytes)
    }

    fn write(&mut self, host: &mut dyn Host, n: u64, pieces: &[(u64, u64)], at: Option<u64>) -> Got {
        let most = pieces.iter().fold(0u64, |all, p| all.saturating_add(p.1)).min(MOST_BYTES as u64) as usize;
        let open = self.files.open(n)?;
        if !open.writes && !matches!(open.kind, Kind::In if self.person[0]) {
            return Err(errno::BADF.into());
        }
        let (from, appends) = (at.unwrap_or(open.at), open.appends);
        let to_errors = matches!(open.kind, Kind::Errors);
        match open.kind {
            Kind::Out | Kind::Errors | Kind::Person | Kind::In => {
                if most == 0 {
                    return Ok(0);
                }
                let room = MOST_SAID.saturating_sub(self.said);
                if room == 0 {
                    self.full = true;
                    return Err(Stop::Wait);
                }
                let bytes = self.gather(host, pieces, most.min(room))?;
                let n = bytes.len() as u64;
                self.say(if to_errors { News::Errors(bytes) } else { News::Out(bytes) });
                Ok(n)
            }
            Kind::Null | Kind::Zero | Kind::Noise => Ok(most as u64),
            Kind::Line(line) => {
                let data = if self.reply.is_some() { Vec::new() } else { self.gather(host, pieces, most.min(SENT))? };
                self.asks(|| Want::Send { line, data })?;
                Ok(most.min(SENT) as u64)
            }
            Kind::Folder { .. } => Err(errno::ISDIR.into()),
            Kind::File(i) => {
                let size = self.files.image(i)?.size();
                let from = if appends { size } else { from };
                self.make_room(host, i, from, most)?;
                let bytes = self.gather(host, pieces, most)?;
                let len = bytes.len();
                let now = self.now(host);
                let image = self.files.image(i)?;
                image.time = now;
                match &mut image.data {
                    Data::Whole { data, changed } => {
                        let from = from as usize;
                        if data.len() < from + len {
                            data.resize(from + len, 0);
                        }
                        data[from..from + len].copy_from_slice(&bytes);
                        *changed = true;
                    }
                    Data::Flows { rest, .. } => rest.extend(bytes),
                    Data::Far { .. } => return Err(errno::BADF.into()),
                }
                if at.is_none() {
                    self.files.open(n)?.at = from + len as u64;
                }
                Ok(len as u64)
            }
        }
    }

    fn gather(&mut self, host: &mut dyn Host, pieces: &[(u64, u64)], most: usize) -> Got<Vec<u8>> {
        let mut bytes = Vec::new();
        for (at, len) in pieces {
            let (start, n) = (bytes.len(), (*len).min((most - bytes.len()) as u64) as usize);
            bytes.resize(start + n, 0);
            self.space.read(host, *at, &mut bytes[start..])?;
        }
        Ok(bytes)
    }

    /// So that these bytes can be written there: a file that gets too large to be kept goes to the card in pieces from then on.
    fn make_room(&mut self, host: &dyn Host, i: usize, from: u64, len: usize) -> Got<()> {
        const FLOWS: usize = 256 << 10;
        let answered = self.reply.is_some();
        let roomy = self.files.has_room(len, host.spare());
        let image = self.files.image(i)?;
        let size = image.size();
        if let Data::Whole { data, .. } = &mut image.data {
            if from.saturating_add(len as u64) <= MOST_KEPT as u64 && roomy {
                return Ok(());
            }
            // Only at its end, and there has to be a file to speak of.
            if from != size || data.is_empty() {
                return Err(if roomy { errno::FBIG } else { errno::NOSPC }.into());
            }
            image.data = Data::Flows { at: 0, behind: false, rest: core::mem::take(data) };
        }
        let path = image.path.clone();
        let Data::Flows { at, behind, rest } = &mut image.data else { return Err(errno::BADF.into()) };
        if from != at.saturating_add(rest.len() as u64) {
            return Err(errno::FBIG.into());
        }
        if !answered && rest.len() < FLOWS {
            return Ok(());
        }
        let (data, start) = (if answered { Vec::new() } else { core::mem::take(rest) }, *at);
        *at += data.len() as u64;
        let behind = *behind;
        let done = self.asks(|| Want::More { path, from: start, behind, data, last: false });
        if let Err(Stop::No(_)) = done {
            // Half a file is none.
            self.files.image(i)?.gone = true;
        }
        done.map(|_| ())
    }

    fn ioctl(&mut self, host: &mut dyn Host, n: u64, what: u64, at: u64) -> Got {
        let person = self.person;
        let is_terminal = match self.files.open(n)?.kind {
            Kind::In => person[0],
            Kind::Out => person[1],
            Kind::Errors => person[2],
            Kind::Person => true,
            _ => false,
        };
        if what as u32 == 0x541B {
            let is_input = matches!(self.files.open(n)?.kind, Kind::In | Kind::Person);
            let n = if is_input && self.has_input(Some(0))? { self.input.len() as u32 } else { 0 };
            self.space.write(host, at, &n.to_le_bytes())?;
            return Ok(0);
        }
        if !is_terminal {
            return Err(errno::NOTTY.into());
        }
        match what as u32 {
            0x5401 => {
                let terminal = self.terminal;
                self.space.write(host, at, &terminal)?;
            }
            // The same with the speeds as numbers behind it: a newer glibc knows only these.
            0x802C_542A => {
                let mut all = self.terminal.to_vec();
                all.extend([SPEED, SPEED].iter().flat_map(|n| n.to_le_bytes()));
                self.space.write(host, at, &all)?;
            }
            set @ (0x5402..=0x5404 | 0x402C_542B..=0x402C_542D) => {
                let mut terminal = [0; TERMIOS];
                self.space.read(host, at, &mut terminal)?;
                self.terminal = terminal;
                if matches!(set, 0x5404 | 0x402C_542D) {
                    self.input.clear();
                }
                let mode = mode(&terminal);
                if mode != self.mode {
                    self.mode = mode;
                    self.say(News::Mode(mode));
                }
            }
            0x540B => self.input.clear(),
            0x5409 | 0x540A | 0x5410 | 0x5414 => (),
            0x540F => self.space.write(host, at, &1u32.to_le_bytes())?,
            0x5413 => {
                let (columns, rows) = self.size;
                let bytes: Vec<u8> = [rows, columns, 0, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
                self.space.write(host, at, &bytes)?;
            }
            _ => return Err(errno::NOTTY.into()),
        }
        Ok(0)
    }

    /// What reading there may wait for: `Some(None)` the keys or the pipe, `Some(Some(..))` a line, `None`: nothing.
    fn waits_for(&mut self, n: u64) -> Result<Option<Option<u32>>, i32> {
        Ok(match self.files.open(n)?.kind {
            Kind::In | Kind::Person => Some(None),
            Kind::Line(id) => Some(Some(id)),
            _ => None,
        })
    }

    /// The same as `hears` for all of these.
    fn hears_any(&mut self, sources: &[Option<u32>], us: Option<u64>) -> Got<bool> {
        let lines: Vec<u32> = sources.iter().copied().flatten().collect();
        self.hears(sources.contains(&None), &lines, us)
    }

    fn ppoll(&mut self, host: &mut dyn Host, at: u64, count: u64, timeout: u64) -> Got {
        const IN: u16 = 1;
        const OUT: u16 = 4;
        const NOT_OPEN: u16 = 0x20;
        if count > 256 {
            return Err(errno::INVAL.into());
        }
        let us = if timeout == 0 { None } else { Some(self.time_at(host, timeout)?) };
        let mut all = vec![0; 8 * count as usize];
        self.space.read(host, at, &mut all)?;
        let (mut ready, mut waits) = (0, Vec::new());
        for one in all.as_chunks_mut::<8>().0 {
            let n = i32::from_le_bytes([one[0], one[1], one[2], one[3]]);
            let wants = u16::from_le_bytes([one[4], one[5]]);
            let is = match u64::try_from(n) {
                Err(_) => 0,
                Ok(n) if !self.files.is_open(n) => NOT_OPEN,
                Ok(n) if wants & IN != 0
                    && let Some(source) = self.waits_for(n)? =>
                {
                    waits.push(source);
                    wants & OUT
                }
                Ok(_) => wants & (IN | OUT),
            };
            ready += (is != 0) as u64;
            one[6..].copy_from_slice(&is.to_le_bytes());
        }
        if !waits.is_empty() && self.hears_any(&waits, if ready > 0 { Some(0) } else { us })? {
            for one in all.as_chunks_mut::<8>().0 {
                let n = i32::from_le_bytes([one[0], one[1], one[2], one[3]]);
                if one[4] & IN as u8 != 0
                    && let Ok(n) = u64::try_from(n)
                    && let Ok(Some(source)) = self.waits_for(n)
                    && self.is_heard(source)
                {
                    ready += (one[6] == 0) as u64;
                    one[6] |= IN as u8;
                }
            }
        } else if waits.is_empty() && ready == 0 {
            self.wait(us.unwrap_or(u64::MAX))?;
        }
        self.space.write(host, at, &all)?;
        Ok(ready)
    }

    fn pselect(&mut self, host: &mut dyn Host, sets: [u64; 3], count: u64, timeout: u64) -> Got {
        let us = if timeout == 0 { None } else { Some(self.time_at(host, timeout)?) };
        // More numbers than 64 nobody has here who doesn't try.
        let mut all = [0; 3];
        for (set, at) in all.iter_mut().zip(sets) {
            if at != 0 {
                *set = self.space.number(host, at)?;
            }
        }
        let mask = if count >= 64 { u64::MAX } else { (1 << count) - 1 };
        let [mut read, write, _] = all.map(|set| set & mask);
        let (mut inputs, mut sources) = (0, Vec::new());
        for n in (0..64).filter(|n| (read | write) >> n & 1 != 0) {
            if let Some(source) = self.waits_for(n)?
                && read >> n & 1 != 0
            {
                inputs |= 1 << n;
                sources.push(source);
            }
        }
        read &= !inputs;
        let ready = read.count_ones() + write.count_ones();
        if inputs != 0 && self.hears_any(&sources, if ready > 0 { Some(0) } else { us })? {
            for n in (0..64).filter(|n| inputs >> n & 1 != 0) {
                if let Some(source) = self.waits_for(n)?
                    && self.is_heard(source)
                {
                    read |= 1 << n;
                }
            }
        } else if inputs == 0 && ready == 0 {
            self.wait(us.unwrap_or(u64::MAX))?;
        }
        for (at, set) in sets.into_iter().zip([read, write, 0]) {
            if at != 0 {
                self.space.write(host, at, &set.to_le_bytes())?;
            }
        }
        Ok((read.count_ones() + write.count_ones()) as u64)
    }

    fn wait(&mut self, us: u64) -> Got {
        if us == 0 && self.reply.is_none() {
            return Ok(0);
        }
        self.asks(|| Want::Wait { us }).map(|_| 0)
    }

    /// Microseconds of a `struct timespec`.
    fn time_at(&mut self, host: &mut dyn Host, at: u64) -> Got<u64> {
        let (seconds, ns) = (self.space.number(host, at)?, self.space.number(host, at.wrapping_add(8))?);
        if seconds > i64::MAX as u64 || ns >= 1_000_000_000 {
            return Err(errno::INVAL.into());
        }
        Ok(seconds.saturating_mul(1_000_000).saturating_add(ns.div_ceil(1000)))
    }

    fn put_time(&mut self, host: &mut dyn Host, at: u64, us: u64) -> Got {
        self.space.write(host, at, &(us / 1_000_000).to_le_bytes())?;
        self.space.write(host, at.wrapping_add(8), &(us % 1_000_000 * 1000).to_le_bytes())?;
        Ok(0)
    }

    /// Microseconds. 0 is the clock of the day, the others only grow.
    fn clock(&self, host: &dyn Host, which: u64) -> u64 {
        match (which, self.zero) {
            (0 | 5 | 11, Some(zero)) => zero.saturating_mul(1_000_000) + (host.micros() - self.since),
            // What it has used itself: nobody measures that here, and all of it since its beginning is close.
            (2 | 3, _) => host.micros() - self.since,
            _ => host.micros(),
        }
    }

    /// Seconds since 1970, or 0.
    fn now(&self, host: &dyn Host) -> u64 {
        if self.zero.is_some() { self.clock(host, 0) / 1_000_000 } else { 0 }
    }

    fn signal(&mut self, signal: u64) -> Got {
        match signal {
            0 => Ok(0),
            // CHLD, CONT, URG, WINCH: nothing happens by itself.
            17 | 18 | 23 | 28 => Ok(0),
            1..=64 if self.handled >> (signal - 1) & 1 == 1 => Ok(0),
            6 => {
                self.fails(134, "gave up".into());
                Err(Stop::Over)
            }
            1..=64 => {
                self.fails(128 + signal as i32, format!("ended itself with signal {signal}"));
                Err(Stop::Over)
            }
            _ => Err(errno::INVAL.into()),
        }
    }

    /// Nobody sends signals here, so its own functions for them are never called; only what it does to itself counts.
    fn sigaction(&mut self, host: &mut dyn Host, signal: u64, new: u64, old: u64) -> Got {
        if !(1..=64).contains(&signal) || matches!(signal, 9 | 19) && new != 0 {
            return Err(errno::INVAL.into());
        }
        if old != 0 {
            self.space.write(host, old, &[0; 32])?;
        }
        if new != 0 {
            let bit = 1 << (signal - 1);
            // 0 is what usually happens.
            if self.space.number(host, new)? == 0 { self.handled &= !bit } else { self.handled |= bit }
        }
        Ok(0)
    }
}

/// Of a file that is read piece by piece until all of it is here.
const LOADING: u64 = u64::MAX;
const AT_HERE: u64 = -100i64 as u64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        for (folder, path, is) in [("/home", "a", "/home/a"), ("/home", "/a//b/", "/a/b"), ("/home/x", "../../../y/./z", "/y/z"), ("/", "..", "/"), ("/", "a", "/a")] {
            assert_eq!(whole(folder, path), is);
        }
    }

    #[test]
    fn a_terminal_begins_as_everywhere() {
        assert_eq!(mode(&terminal()), Mode::default());
    }
}
