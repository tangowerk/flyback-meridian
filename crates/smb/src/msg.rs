//! What requests look like, and what answers say (MS-SMB2 2.2, MS-FSCC 2.4).

use crate::line::{self, Answer, Ask, HEAD};
use crate::wire::{Reader, Writer, part, text, utf16};
use alloc::{string::String, vec::Vec};

pub type Id = [u8; 16];
/// The one that the request before in the same packet has opened.
pub const SAME: Id = [0xFF; 16];

/// 2.1 to 3.1.1.
pub const DIALECTS: [u16; 4] = [0x0210, 0x0300, 0x0302, 0x0311];
pub const NEWEST: u16 = 0x0311;
/// Requests longer than 64 KB, and encryption.
pub const ABLE: u32 = 0x44;
const SIGNS: u16 = 1;

pub const LARGE: u32 = 4;
pub const ENCRYPTS: u32 = 0x40;

/// Access: to read a file or folder, to write a file, to give it another name or remove it.
pub const READS: u32 = 0x0012_0089;
pub const WRITES: u32 = 0x0012_0196;
pub const MOVES: u32 = 0x0011_0080;
/// To write, and then to give it its name.
pub const WRITES_AND_MOVES: u32 = WRITES | MOVES;
/// Others may do with it: read, everything.
pub const SHARE_READ: u32 = 1;
pub const SHARE_ALL: u32 = 7;
/// Only what is there, only what isn't, or whatever was there becomes empty.
pub const OPEN: u32 = 1;
pub const MAKE: u32 = 2;
pub const EMPTY: u32 = 5;
/// It has to be a folder, or mustn't be one.
pub const FOLDER: u32 = 1;
pub const NO_FOLDER: u32 = 0x40;
pub const ANY: u32 = 0;

fn ask(command: u16, body: Writer) -> Ask {
    Ask::new(command, body)
}

/// `random`: a number of this device, and salt.
pub fn negotiate(guid: &Id, salt: &[u8; 32], server: &str) -> Ask {
    let w = Writer::default().u16(36).u16(DIALECTS.len() as u16).u16(SIGNS).u16(0).u32(ABLE).bytes(guid);
    // The dialects are 8 bytes.
    let w = w.u32((HEAD + 36 + 8 + 4) as u32).u16(4).u16(0);
    let w = DIALECTS.iter().fold(w, |w, d| w.u16(*d)).zeros(4);
    let context = |w: Writer, kind: u16, data: Writer| w.even().u16(kind).u16(data.0.len() as u16).u32(0).bytes(&data.0);
    // SHA-512 over all that is said before the login; GCM before CCM; HMAC-SHA256 before CMAC, which is slow without instructions for AES.
    let w = context(w, 1, Writer::default().u16(1).u16(32).u16(1).bytes(salt));
    let w = context(w, 2, Writer::default().u16(2).u16(2).u16(1));
    let w = context(w, 8, Writer::default().u16(2).u16(0).u16(1));
    ask(line::NEGOTIATE, context(w, 5, Writer::default().bytes(&utf16(server))))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Negotiated {
    pub mode: u16,
    pub dialect: u16,
    pub guid: Id,
    pub able: u32,
    pub most_list: u32,
    pub most_read: u32,
    pub most_write: u32,
    /// Its clock.
    pub time: u64,
    /// Only in 3.1.1.
    pub hash: Option<u16>,
    pub cipher: Option<u16>,
    pub signing: Option<u16>,
}

pub fn negotiated(a: &Answer) -> Option<Negotiated> {
    let mut r = a.body(2)?;
    let mut n = Negotiated { mode: r.u16()?, dialect: r.u16()?, ..Negotiated::default() };
    let count = r.u16()?;
    (n.guid, n.able, n.most_list, n.most_read, n.most_write, n.time) = (r.array()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u64()?);
    let (_, _, _, contexts) = (r.u64()?, r.u16()?, r.u16()?, r.u32()?);
    if n.dialect != NEWEST {
        return Some(n);
    }
    let mut from = contexts as usize;
    for _ in 0..count {
        let mut r = Reader(a.packet().get(from..)?);
        let (kind, len, _) = (r.u16()?, r.u16()? as usize, r.u32()?);
        let mut data = Reader(r.bytes(len)?);
        match kind {
            1 => {
                data.u32()?;
                n.hash = Some(data.u16()?);
            }
            2 | 8 => {
                data.u16()?;
                *(if kind == 2 { &mut n.cipher } else { &mut n.signing }) = Some(data.u16()?);
            }
            _ => {}
        }
        from = (from + 8 + len).next_multiple_of(8);
    }
    Some(n)
}

pub fn setup(token: &[u8]) -> Ask {
    ask(line::SETUP, Writer::default().u16(25).u8(0).u8(SIGNS as u8).u32(0).u32(0).u16(HEAD as u16 + 24).u16(token.len() as u16).u64(0).bytes(token))
}

/// Flags, and what the server says for the login.
pub fn set_up(a: &Answer) -> Option<(u16, &[u8])> {
    let mut r = a.body(2)?;
    let (flags, from, len) = (r.u16()?, r.u16()?, r.u16()?);
    Some((flags, part(a.packet(), from as usize, len as usize)?))
}

pub fn session(a: &Answer) -> u64 {
    a.packet().get(40..48).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes)
}

/// `\\server\share`
pub fn tree(path: &str) -> Ask {
    let path = utf16(path);
    ask(line::TREE, Writer::default().u16(9).u16(0).u16(HEAD as u16 + 8).u16(path.len() as u16).bytes(&path))
}

/// Its number, what kind of share it is, and flags.
pub fn joined(a: &Answer) -> Option<(u32, u8, u32)> {
    let id = u32::from_le_bytes(a.packet().get(36..40)?.try_into().ok()?);
    let mut r = a.body(2)?;
    let [kind, _] = r.array()?;
    Some((id, kind, r.u32()?))
}

const VALIDATE: u32 = 0x0014_0204;

/// Whether both have heard the same when they chose a dialect. 3.1.1 has a hash over it instead.
pub fn validate(guid: &Id) -> Ask {
    let data = DIALECTS.iter().fold(Writer::default().u32(ABLE).bytes(guid).u16(SIGNS).u16(DIALECTS.len() as u16), |w, d| w.u16(*d)).0;
    let w = Writer::default().u16(57).u16(0).u32(VALIDATE).bytes(&SAME).u32(HEAD as u32 + 56).u32(data.len() as u32).u32(0).u32(0).u32(0).u32(24).u32(1).u32(0);
    ask(line::CONTROL, w.bytes(&data))
}

pub fn is_valid(a: &Answer, n: &Negotiated) -> Option<bool> {
    let mut r = a.body(32)?;
    let (from, len) = (r.u32()?, r.u32()?);
    let mut r = Reader(part(a.packet(), from as usize, len as usize)?);
    Some((r.u32()?, r.array()?, r.u16()?, r.u16()?) == (n.able, n.guid, n.mode, n.dialect))
}

pub fn echo() -> Ask {
    ask(line::ECHO, Writer::default().u16(4).u16(0))
}

pub fn logoff() -> Ask {
    ask(line::LOGOFF, Writer::default().u16(4).u16(0))
}

/// `path` as the server writes it, without a first `\`.
pub fn create(path: &str, access: u32, share: u32, what: u32, options: u32) -> Ask {
    let name = utf16(path);
    let w = Writer::default().u16(57).u8(0).u8(0).u32(2).u64(0).u64(0).u32(access).u32(0).u32(share).u32(what).u32(options);
    let w = w.u16(HEAD as u16 + 56).u16(name.len() as u16).u32(0).u32(0).bytes(&name);
    // It wants a byte there also for the first folder, which has no name.
    ask(line::CREATE, if name.is_empty() { w.u8(0) } else { w })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub id: Id,
    pub size: u64,
    /// When somebody wrote to it last, as the server counts.
    pub written: u64,
}

pub fn opened(a: &Answer) -> Option<Opened> {
    let mut r = a.body(24)?;
    let (written, _, _, size, _, _, id) = (r.u64()?, r.u64()?, r.u64()?, r.u64()?, r.u32()?, r.u32()?, r.array()?);
    Some(Opened { id, size, written })
}

pub fn close(id: &Id) -> Ask {
    ask(line::CLOSE, Writer::default().u16(24).u16(0).u32(0).bytes(id))
}

pub fn flush(id: &Id) -> Ask {
    ask(line::FLUSH, Writer::default().u16(24).u16(0).u32(0).bytes(id))
}

pub fn read(id: &Id, from: u64, len: usize) -> Ask {
    let w = Writer::default().u16(49).u8(0).u8(0).u32(len as u32).u64(from).bytes(id).u32(0).u32(0).u32(0).u32(0).u8(0);
    Ask { bytes: len, ..ask(line::READ, w) }
}

pub fn data(a: &Answer) -> Option<&[u8]> {
    let mut r = a.body(2)?;
    let ([from, _], len) = (r.array()?, r.u32()?);
    part(a.packet(), from as usize, len as usize)
}

pub fn write(id: &Id, from: u64, data: &[u8]) -> Ask {
    let mut w = Writer(Vec::with_capacity(48 + data.len()));
    w = w.u16(49).u16(HEAD as u16 + 48).u32(data.len() as u32).u64(from).bytes(id).u32(0).u32(0).u32(0).u32(0).bytes(data);
    Ask { bytes: data.len(), ..ask(line::WRITE, w) }
}

pub fn written(a: &Answer) -> Option<usize> {
    a.body(4)?.u32().map(|n| n as usize)
}

/// Entries of a folder, those that fit `pattern`.
pub fn list(id: &Id, pattern: &str, room: usize) -> Ask {
    let name = utf16(pattern);
    Ask { bytes: room, ..ask(line::LIST, Writer::default().u16(33).u8(1).u8(0).u32(0).bytes(id).u16(HEAD as u16 + 32).u16(name.len() as u16).u32(room as u32).bytes(&name)) }
}

/// One thing in a folder, as the server has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    /// When somebody wrote to it last, as the server counts; `seconds` makes something of it.
    pub written: u64,
}

fn buffer(a: &Answer) -> Option<&[u8]> {
    let mut r = a.body(2)?;
    let (from, len) = (r.u16()?, r.u32()?);
    part(a.packet(), from as usize, len as usize)
}

/// Seconds since 1970, out of tenths of microseconds since 1601.
pub fn seconds(time: u64) -> u64 {
    (time / 10_000_000).saturating_sub(11_644_473_600)
}

pub fn file_time(seconds: u64) -> u64 {
    seconds.saturating_add(11_644_473_600).saturating_mul(10_000_000)
}

/// A name with one of these would be a way to somewhere else, or nothing that can be shown.
fn is_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\']) && !name.chars().any(char::is_control)
}

pub fn listed(a: &Answer) -> Option<Vec<Named>> {
    let (all, mut from, mut out) = (buffer(a)?, 0, Vec::new());
    loop {
        let mut r = Reader(all.get(from..)?);
        let (next, _) = (r.u32()? as usize, r.u32()?);
        let (_, _, time, _) = (r.u64()?, r.u64()?, r.u64()?, r.u64()?);
        let (size, _, kind, len) = (r.u64()?, r.u64()?, r.u32()?, r.u32()?);
        let name = text(r.bytes(len as usize)?);
        if is_name(&name) {
            out.push(Named { name, folder: kind & 0x10 != 0, size: if kind & 0x10 != 0 { 0 } else { size }, written: time });
        }
        match next {
            0 => return Some(out),
            // Always forward.
            n if n >= 64 => from = from.checked_add(n)?,
            _ => return None,
        }
    }
}

/// How large the whole is and what is left for this user.
pub fn room(id: &Id) -> Ask {
    ask(line::QUERY, Writer::default().u16(41).u8(2).u8(7).u32(32).u16(0).u16(0).u32(0).u32(0).u32(0).bytes(id))
}

/// All and free, in bytes.
pub fn rooms(a: &Answer) -> Option<(u64, u64)> {
    let mut r = Reader(buffer(a)?);
    let (all, free, _, sectors, bytes) = (r.u64()?, r.u64()?, r.u64()?, r.u32()?, r.u32()?);
    let each = sectors as u64 * bytes as u64;
    Some((all.saturating_mul(each), free.saturating_mul(each)))
}

fn set(id: &Id, class: u8, data: Writer) -> Ask {
    let w = Writer::default().u16(33).u8(1).u8(class).u32(data.0.len() as u32).u16(HEAD as u16 + 32).u16(0).u32(0).bytes(id);
    ask(line::SET, w.bytes(&data.0))
}

/// `over`: a file that is there makes way.
pub fn rename(id: &Id, to: &str, over: bool) -> Ask {
    let name = utf16(to);
    set(id, 10, Writer::default().u8(over as u8).zeros(7).u64(0).u32(name.len() as u32).bytes(&name).zeros(8usize.saturating_sub(name.len())))
}

/// As if somebody had written to it last at that time.
pub fn set_written(id: &Id, time: u64) -> Ask {
    set(id, 4, Writer::default().u64(0).u64(0).u64(time).u64(0).u32(0).u32(0))
}

pub fn remove(id: &Id) -> Ask {
    set(id, 13, Writer::default().u8(1))
}
