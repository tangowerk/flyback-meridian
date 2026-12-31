//! `md5sum`, `sha256sum` and `base64`, and what else makes bytes of bytes as they come.

use crate::{
    commands,
    parse::Word,
    streams::{Batch, Files, Input, Step, Stream},
    texts::Texts,
    work::{Ctx, Found, Res, pause, says},
    more::{Mouth, made},
};
use alloc::{boxed::Box, format, string::String, vec::Vec};
use core::mem::take;
use luneo_beam_home::Fault;
use sha2::{Digest, Sha256};

/// Of a file at a time: a turn of the main loop has time for it.
const PIECE: usize = 32 << 10;
/// Bytes that somebody at the end of a pipe gets at once.
const AT_ONCE: usize = 4096;

/// By an old recipe: good to see whether a file came over whole, and for nothing where somebody means harm.
pub struct Md5 {
    state: [u32; 4],
    rest: Vec<u8>,
    len: u64,
}

/// The whole part of 2^32 |sin(i + 1)|.
const SINES: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

impl Md5 {
    pub fn new() -> Self {
        Self { state: [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476], rest: Vec::new(), len: 0 }
    }

    fn block(state: &mut [u32; 4], block: &[u8; 64]) {
        const TURNS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
        let words = block.as_chunks::<4>().0;
        let [mut a, mut b, mut c, mut d] = *state;
        for i in 0..64 {
            let (f, k) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, 5 * i + 1),
                2 => (b ^ c ^ d, 3 * i + 5),
                _ => (c ^ (b | !d), 7 * i),
            };
            let sum = a.wrapping_add(f).wrapping_add(SINES[i]).wrapping_add(u32::from_le_bytes(words[k % 16]));
            (a, d, c, b) = (d, c, b, b.wrapping_add(sum.rotate_left(TURNS[i / 16][i % 4])));
        }
        state.iter_mut().zip([a, b, c, d]).for_each(|(s, n)| *s = s.wrapping_add(n));
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        if !self.rest.is_empty() {
            let (first, rest) = data.split_at(data.len().min(64 - self.rest.len()));
            self.rest.extend(first);
            data = rest;
            if let Some(block) = self.rest.first_chunk::<64>() {
                Self::block(&mut self.state, block);
                self.rest.clear();
            }
        }
        let (blocks, rest) = data.as_chunks::<64>();
        blocks.iter().for_each(|b| Self::block(&mut self.state, b));
        self.rest.extend(rest);
    }

    pub fn finish(mut self) -> Vec<u8> {
        let bits = self.len * 8;
        self.rest.push(0x80);
        self.rest.resize((self.rest.len() + 8).next_multiple_of(64) - 8, 0);
        self.rest.extend(bits.to_le_bytes());
        self.rest.as_chunks::<64>().0.iter().for_each(|b| Self::block(&mut self.state, b));
        self.state.iter().flat_map(|s| s.to_le_bytes()).collect()
    }
}

/// Which one, by the name of its command.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Md5,
    Sha256,
    /// `cksum`: the one of POSIX.
    Crc,
    /// `sum`: the oldest one.
    Old,
}

enum Sum {
    Md5(Md5),
    Sha256(Box<Sha256>),
    /// And how many bytes there were.
    Crc(u32, u64),
    Old(u16, u64),
}

/// Four bits further.
const STEPS: [u32; 16] = {
    let (mut all, mut i) = ([0; 16], 0);
    while i < 16 {
        let (mut n, mut k) = ((i as u32) << 28, 0);
        while k < 4 {
            n = if n >> 31 == 1 { n << 1 ^ 0x04c1_1db7 } else { n << 1 };
            k += 1;
        }
        all[i] = n;
        i += 1;
    }
    all
};

fn crc(sum: u32, data: &[u8]) -> u32 {
    data.iter().fold(sum, |sum, b| {
        let half = sum << 4 ^ STEPS[(sum >> 28 ^ u32::from(b >> 4)) as usize];
        half << 4 ^ STEPS[(half >> 28 ^ u32::from(b & 15)) as usize]
    })
}

impl Sum {
    fn new(kind: Kind) -> Self {
        match kind {
            Kind::Md5 => Self::Md5(Md5::new()),
            Kind::Sha256 => Self::Sha256(Box::default()),
            Kind::Crc => Self::Crc(0, 0),
            Kind::Old => Self::Old(0, 0),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Md5(sum) => sum.update(data),
            Self::Sha256(sum) => sum.update(data),
            Self::Crc(sum, len) => (*sum, *len) = (crc(*sum, data), *len + data.len() as u64),
            Self::Old(sum, len) => (*sum, *len) = (data.iter().fold(*sum, |s, b| s.rotate_right(1).wrapping_add(u16::from(*b))), *len + data.len() as u64),
        }
    }

    fn finish(self) -> String {
        let bytes = match self {
            Self::Md5(sum) => sum.finish(),
            Self::Sha256(sum) => sum.finalize().to_vec(),
            Self::Crc(sum, len) => {
                // The length counts, too, without the zeros in front of it.
                let bytes = len.to_le_bytes();
                let used = 8 - len.leading_zeros() as usize / 8;
                return format!("{} {len}", !crc(sum, &bytes[..used]));
            }
            Self::Old(sum, len) => return format!("{sum:05} {:5}", len.div_ceil(1024)),
        };
        hex(&bytes)
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn of_file(ctx: &Ctx, kind: Kind, file: &Found) -> Res<String> {
    if file.is_folder() {
        return Err(says(&file.path, &Fault::IsAFolder));
    }
    let (mut sum, mut at) = (Sum::new(kind), 0);
    loop {
        let data = ctx.read(&file.path, at, PIECE).await?;
        if data.is_empty() {
            return Ok(sum.finish());
        }
        at += data.len() as u64;
        sum.update(&data);
    }
}

async fn of_pipe(kind: Kind, input: &mut Input) -> Res<String> {
    let mut sum = Sum::new(kind);
    while let Some(batch) = input.next().await? {
        sum.update(&batch.bytes());
    }
    Ok(sum.finish())
}

/// The files that a word means, or what comes through the pipe.
enum From {
    Pipe(Input),
    Files(Vec<Found>),
}

async fn from(ctx: &Ctx, word: &Word, input: &mut Option<Input>) -> Res<From> {
    if word.text == "-" && !word.quoted {
        return input.take().map(From::Pipe).ok_or_else(|| "- is the pipe, and there is none".into());
    }
    commands::starts(ctx, core::slice::from_ref(word)).await.map(From::Files)
}

/// `md5sum`, `sha256sum` and the old ones of files, or with `check` of those that are named in lists.
pub fn sums(ctx: &Ctx, kind: Kind, check: bool, words: Vec<Word>, input: Option<Input>) -> Input {
    let ctx = ctx.clone();
    made(move |mouth| async move {
        let (mut words, mut input) = (words, input);
        let old = matches!(kind, Kind::Crc | Kind::Old);
        if words.is_empty() {
            words.push(Word { text: "-".into(), quoted: false });
        }
        let (mut seen, mut listed) = (Seen::default(), false);
        for word in &words {
            // One that is missing doesn't stop the others.
            match from(&ctx, word, &mut input).await {
                Err(why) => ctx.fault(why),
                Ok(From::Pipe(input)) if check => {
                    seen.list(&ctx, kind, input, &mouth).await?;
                    listed = true;
                }
                Ok(From::Pipe(mut input)) => {
                    let sum = of_pipe(kind, &mut input).await?;
                    mouth.line(&if old { sum } else { sum + "  -" }).await;
                }
                Ok(From::Files(files)) if check => {
                    seen.list(&ctx, kind, Files::of(&ctx, files)?, &mouth).await?;
                    listed = true;
                }
                Ok(From::Files(files)) => for f in files {
                    match of_file(&ctx, kind, &f).await {
                        Ok(sum) => mouth.line(&format!("{sum} {}{}", if old { "" } else { " " }, f.entry.name)).await,
                        Err(why) => ctx.fault(why),
                    }
                },
            }
        }
        if listed && let Some(why) = seen.wrong() {
            ctx.fault(why);
        }
        Ok(())
    })
}

#[derive(Default)]
struct Seen {
    all: usize,
    other: usize,
    missing: usize,
}

impl Seen {
    async fn list(&mut self, ctx: &Ctx, kind: Kind, input: Input, mouth: &Mouth) -> Res<()> {
        let mut lines = Texts::on(input);
        while let Some(line) = lines.next().await? {
            pause().await;
            let line = line.trim_end_matches('\r');
            let len = if kind == Kind::Md5 { 32 } else { 64 };
            // Two spaces, or one and a * for a file that isn't a text.
            let Some((sum, name)) = line.split_at_checked(len).filter(|(s, _)| s.bytes().all(|b| b.is_ascii_hexdigit())) else { continue };
            let Some(name) = name.strip_prefix("  ").or(name.strip_prefix(" *")) else { continue };
            self.all += 1;
            let now = match ctx.look(&ctx.whole(name)).await {
                Ok(Some(file)) => of_file(ctx, kind, &file).await,
                Ok(None) => Err(String::new()),
                Err(why) => Err(why),
            };
            let said = match now {
                Ok(now) if now.eq_ignore_ascii_case(sum) => "OK",
                Ok(_) => {
                    self.other += 1;
                    "FAILED"
                }
                Err(_) => {
                    self.missing += 1;
                    "FAILED open or read"
                }
            };
            mouth.line(&format!("{name}: {said}")).await;
        }
        Ok(())
    }

    fn wrong(&self) -> Option<String> {
        let of = self.all;
        match (self.other, self.missing) {
            _ if of == 0 => Some("no line in there is a sum and a name".into()),
            (0, 0) => None,
            (0, n) => Some(format!("{n} of {of} can't be read")),
            (n, 0) => Some(format!("{n} of {of} aren't what they were")),
            (n, m) => Some(format!("{n} of {of} aren't what they were, {m} can't be read")),
        }
    }
}

type Work = Box<dyn FnMut(&[u8], &mut Vec<u8>) -> Res<()>>;

/// Bytes in, bytes out, piece by piece. The last piece is empty: the end.
struct Through {
    input: Input,
    work: Work,
    out: Vec<u8>,
    given: usize,
    ended: bool,
    failed: Option<String>,
    open: bool,
}

pub fn through(input: Input, work: impl FnMut(&[u8], &mut Vec<u8>) -> Res<()> + 'static) -> Input {
    Box::new(Through { input, work: Box::new(work), out: Vec::new(), given: 0, ended: false, failed: None, open: false })
}

impl Stream for Through {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while self.given == self.out.len() {
                self.out.clear();
                self.given = 0;
                if let Some(why) = take(&mut self.failed) {
                    self.ended = true;
                    return Err(why);
                }
                if self.ended {
                    return Ok(None);
                }
                let bytes = match self.input.next().await? {
                    Some(batch) => batch.bytes(),
                    None => {
                        self.ended = true;
                        Vec::new()
                    }
                };
                // A text may be large that was in one piece in the memory already.
                for piece in bytes.chunks(AT_ONCE).chain(self.ended.then_some(&[][..])) {
                    if let Err(why) = (self.work)(piece, &mut self.out) {
                        self.failed = Some(why);
                        break;
                    }
                    if bytes.len() > AT_ONCE {
                        pause().await;
                    }
                }
            }
            if self.given > 0 {
                pause().await;
            }
            let some = &self.out[self.given..self.out.len().min(self.given + 4 * AT_ONCE)];
            self.given += some.len();
            self.open = !some.ends_with(b"\n");
            Ok(Some(Batch::Bytes(some.into())))
        })
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Lines of `width` letters, 0: all in one.
pub fn encode(input: Input, width: usize) -> Input {
    let (mut rest, mut column) = (Vec::new(), 0);
    through(input, move |bytes, out| {
        rest.extend(bytes);
        let whole = if bytes.is_empty() { rest.len() } else { rest.len() / 3 * 3 };
        for three in rest[..whole].chunks(3) {
            let n = three.iter().chain(&[0; 2]).take(3).fold(0u32, |n, b| n << 8 | u32::from(*b));
            for i in 0..4 {
                out.push(if i > three.len() { b'=' } else { LETTERS[(n >> (18 - 6 * i) & 63) as usize] });
                column += 1;
                if column == width {
                    out.push(b'\n');
                    column = 0;
                }
            }
        }
        rest.drain(..whole);
        if bytes.is_empty() && column > 0 && width > 0 {
            out.push(b'\n');
        }
        Ok(())
    })
}

/// `any`: whatever doesn't belong there is left out.
pub fn decode(input: Input, any: bool) -> Input {
    // Bits that wait, how many letters they are from, and how many = came.
    let (mut bits, mut n, mut ends) = (0u32, 0, 0);
    through(input, move |bytes, out| {
        let wrong = || Err("that isn't base64".into());
        for b in bytes {
            match LETTERS.iter().position(|l| l == b) {
                Some(value) if ends == 0 => {
                    (bits, n) = (bits << 6 | value as u32, n + 1);
                    if n == 4 {
                        out.extend(&bits.to_be_bytes()[1..]);
                        (bits, n) = (0, 0);
                    }
                }
                None if *b == b'=' && n >= 2 => {
                    ends += 1;
                    if n + ends == 4 {
                        out.extend(&(bits << (6 * ends)).to_be_bytes()[1..n]);
                        (bits, n, ends) = (0, 0, 0);
                    }
                }
                None if any || matches!(b, b'\n' | b'\r') => (),
                _ => return wrong(),
            }
        }
        if bytes.is_empty() && n > 0 { wrong() } else { Ok(()) }
    })
}

/// A file as letters, as mail had it before base64: `begin 644 name`, lines of 45 bytes with their length in front, `end`.
pub fn uuencode(input: Input, name: &str) -> Input {
    let (mut rest, mut head) = (Vec::new(), format!("begin 644 {name}\n"));
    let letter = |n: u32| if n & 63 == 0 { b'`' } else { 32 + (n & 63) as u8 };
    through(input, move |bytes, out| {
        out.extend(take(&mut head).into_bytes());
        rest.extend(bytes);
        let whole = if bytes.is_empty() { rest.len() } else { rest.len() / 45 * 45 };
        for line in rest[..whole].chunks(45) {
            out.push(letter(line.len() as u32));
            for three in line.chunks(3) {
                let n = three.iter().chain(&[0; 2]).take(3).fold(0u32, |n, b| n << 8 | u32::from(*b));
                out.extend((0..4).map(|i| letter(n >> (18 - 6 * i))));
            }
            out.push(b'\n');
        }
        rest.drain(..whole);
        if bytes.is_empty() {
            out.extend(b"`\nend\n");
        }
        Ok(())
    })
}

/// Back into bytes, and the name that is in there. What stands in front of it and behind it may be the letter it came in.
pub async fn uudecode(input: Input) -> Res<(String, Input)> {
    let mut lines = Texts::on(input);
    let name = loop {
        let line = lines.next().await?.ok_or("uudecode: there is no line begin 644 name")?;
        let mut words = line.trim_end().splitn(3, ' ');
        if words.next() == Some("begin") && words.next().is_some_and(|m| m.len() >= 3 && m.bytes().all(|b| (b'0'..b'8').contains(&b))) && let Some(name) = words.next() {
            break String::from(name);
        }
        pause().await;
    };
    let bytes = move |mouth: Mouth| async move {
        while let Some(line) = lines.next().await? {
            let line = line.trim_end_matches('\r');
            if line == "end" {
                return Ok(());
            }
            let value = |b: u8| u32::from(b.wrapping_sub(32) & 63);
            let mut all = line.bytes();
            let len = all.next().map_or(0, value) as usize;
            // Whatever sent it may have cut off blanks at the end.
            let letters: Vec<u8> = all.chain(core::iter::repeat(b' ')).take(len.div_ceil(3) * 4).collect();
            if line.bytes().any(|b| !(32..=96).contains(&b)) || line.len() > 70 {
                return Err("uudecode: that isn't as it should be".into());
            }
            let mut out: Vec<u8> = letters.chunks(4).flat_map(|c| c.iter().fold(0u32, |n, b| n << 6 | value(*b)).to_be_bytes().into_iter().skip(1)).collect();
            out.truncate(len);
            mouth.bytes(&out).await;
        }
        Err("uudecode: it ends too early".into())
    };
    Ok((name, made(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_sums() {
        let sum = |md5, data: &[u8], piece| {
            let mut sum = Sum::new(if md5 { Kind::Md5 } else { Kind::Sha256 });
            data.chunks(piece).for_each(|d| sum.update(d));
            sum.finish()
        };
        assert_eq!(sum(true, b"", 1), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(sum(true, b"abc", 2), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(sum(false, b"abc", 2), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let long = b"1234567890".repeat(8);
        for piece in [1, 7, 63, 64, 65, 80] {
            assert_eq!(sum(true, &long, piece), "57edf4a22be3c955ac49da2e2107b67a");
        }
    }
}
