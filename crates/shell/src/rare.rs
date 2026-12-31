//! What old scripts and old files want now and then: `iconv`, `dd`, `expand` and `unexpand`, `ts`, `pathchk`, `getconf`.

use crate::{
    more::{Pace, made},
    path,
    safe::Pen,
    streams::{self, Bytes, Files, Input},
    sums::through,
    texts::Texts,
    when,
    work::{Ctx, NULL, Res, says},
};
use alloc::{format, string::String, vec::Vec};
use luneo_beam_home::Fault;

/// How the letters of a file are written.
enum Letters {
    Utf8,
    /// With the larger half first. `None`: the first two bytes say it.
    Utf16(Option<bool>),
    /// One byte each: those above 127.
    Table(Vec<char>),
}

/// Mac OS before X.
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{A0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{F8FF}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
/// Windows, where it isn't Latin-1.
const WINDOWS: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8D}Ž\u{8F}\u{90}‘’“”•–—˜™š›œ\u{9D}žŸ";
pub const NAMES: &str = "UTF-8 UTF-16 UTF-16LE UTF-16BE ASCII ISO-8859-1 ISO-8859-15 CP1252 CP437 MACINTOSH";

impl Letters {
    fn named(name: &str) -> Res<Self> {
        let bare: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
        let latin = || (0x80..=0xFFu8).map(char::from);
        Ok(match bare.as_str() {
            "UTF8" => Self::Utf8,
            "UTF16" => Self::Utf16(None),
            "UTF16LE" => Self::Utf16(Some(false)),
            "UTF16BE" => Self::Utf16(Some(true)),
            "ASCII" | "USASCII" | "ANSIX341968" => Self::Table(Vec::new()),
            "ISO88591" | "LATIN1" | "L1" => Self::Table(latin().collect()),
            "ISO885915" | "LATIN9" => Self::Table(latin().map(|c| "¤€¦Š¨š´Ž¸ž¼Œ½œ¾Ÿ".chars().skip_while(|o| *o != c).nth(1).filter(|_| "¤¦¨´¸¼½¾".contains(c)).unwrap_or(c)).collect()),
            "CP1252" | "WINDOWS1252" => Self::Table(WINDOWS.chars().chain(latin().skip(32)).collect()),
            "CP437" | "IBM437" | "437" => Self::Table(luneo_beam_files::CP437.chars().collect()),
            "MACINTOSH" | "MAC" | "MACROMAN" => Self::Table(MAC.chars().collect()),
            _ => return Err(format!("iconv: {name} isn't among {NAMES}")),
        })
    }

    /// The first letter in there and its bytes; no letter: that isn't one. `None`: more has to come.
    fn read(&mut self, bytes: &[u8], ends: bool) -> Option<(Option<char>, usize)> {
        let first = *bytes.first()?;
        match self {
            Self::Table(_) if first < 128 => Some((Some(first.into()), 1)),
            Self::Table(above) => Some((above.get(first as usize - 128).copied(), 1)),
            Self::Utf8 => {
                let some = &bytes[..bytes.len().min(4)];
                let good = match core::str::from_utf8(some) {
                    Ok(good) => good,
                    Err(e) if e.valid_up_to() > 0 => core::str::from_utf8(&some[..e.valid_up_to()]).unwrap_or(""),
                    Err(e) if e.error_len().is_none() && !ends => return None,
                    Err(_) => "",
                };
                Some(good.chars().next().map_or((None, 1), |c| (Some(c), c.len_utf8())))
            }
            Self::Utf16(large) => {
                let unit = |i: usize| bytes.get(i..i + 2).map(|b| if *large == Some(true) { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) });
                let Some(first) = unit(0) else { return ends.then_some((None, 1)) };
                if large.is_none() {
                    *large = Some(first == 0xFFFE);
                    // Nothing says it: as Windows has it.
                    return if matches!(first, 0xFEFF | 0xFFFE) { Some((Some('\u{FEFF}'), 2)) } else { self.read(bytes, ends) };
                }
                if !matches!(first, 0xD800..0xDC00) {
                    return Some((char::from_u32(first.into()), 2));
                }
                match unit(2) {
                    None if !ends => None,
                    second => Some(char::decode_utf16([first, second.unwrap_or(0)]).next().and_then(Result::ok).map_or((None, 2), |c| (Some(c), 4))),
                }
            }
        }
    }

    /// False: it has no such letter.
    fn write(&self, c: char, out: &mut Vec<u8>) -> bool {
        match self {
            Self::Utf8 => out.extend(c.encode_utf8(&mut [0; 4]).bytes()),
            Self::Utf16(large) => c.encode_utf16(&mut [0; 2]).iter().for_each(|u| out.extend(if *large == Some(true) { u.to_be_bytes() } else { u.to_le_bytes() })),
            Self::Table(_) if c.is_ascii() => out.push(c as u8),
            Self::Table(above) => match above.iter().position(|a| *a == c) {
                Some(i) => out.push(i as u8 + 128),
                None => return false,
            },
        }
        true
    }
}

/// `skips`: what doesn't go is left out.
pub fn iconv(input: Input, from: &str, to: &str, skips: bool) -> Res<Input> {
    let (name, how) = to.split_once("//").unwrap_or((to, ""));
    let (mut from, to) = (Letters::named(from)?, Letters::named(name)?);
    let (skips, close) = (skips || how == "IGNORE", how == "TRANSLIT");
    let (mut rest, mut at, mut begun): (Vec<u8>, u64, bool) = (Vec::new(), 0, false);
    let name = String::from(name);
    Ok(through(input, move |bytes, out| {
        rest.extend(bytes);
        let mut used = 0;
        while let Some((c, len)) = from.read(&rest[used..], bytes.is_empty()) {
            used += len;
            let place = at + used as u64 - len as u64;
            let Some(c) = c else {
                if skips {
                    continue;
                }
                return Err(format!("iconv: byte {place} is no letter there. -c leaves out what doesn't go"));
            };
            let first = !core::mem::replace(&mut begun, true);
            // The mark of UTF-16 says how it is written, and is none of its letters.
            if first && matches!(from, Letters::Utf16(_)) && c == '\u{FEFF}' {
                begun = false;
                continue;
            }
            if first && matches!(to, Letters::Utf16(None)) {
                to.write('\u{FEFF}', out);
            }
            if !to.write(c, out) {
                if close {
                    out.push(b'?');
                } else if !skips {
                    return Err(format!("iconv: {name} has no {c}. -c leaves it out, -t {name}//TRANSLIT makes a ? of it"));
                }
            }
        }
        rest.drain(..used);
        at += used as u64;
        Ok(())
    }))
}

/// `if=a of=b bs=512 count=1 skip=2 seek=3 conv=notrunc`
pub struct Dd {
    pub from: Option<String>,
    to: Option<String>,
    skip: u64,
    most: u64,
    seek: u64,
    /// What stands behind it in the old file stays.
    stays: bool,
}

impl Dd {
    pub fn read(words: &[&str]) -> Res<Self> {
        let mut dd = Self { from: None, to: None, skip: 0, most: u64::MAX, seek: 0, stays: false };
        let (mut read, mut written, mut count, mut skip, mut seek) = (512, 512, None, 0, 0);
        for word in words {
            let wrong = || format!("dd: {word} isn't like if=a of=b bs=512 count=1 skip=2 seek=3 conv=notrunc");
            let (name, value) = word.split_once('=').ok_or_else(wrong)?;
            let number = || {
                let (digits, unit) = [("KB", 1000), ("MB", 1_000_000), ("k", 1 << 10), ("K", 1 << 10), ("M", 1 << 20), ("G", 1 << 30), ("b", 512), ("c", 1), ("w", 2)].iter().find_map(|(u, n)| Some((value.strip_suffix(u)?, *n))).unwrap_or((value, 1));
                digits.parse::<u64>().ok().and_then(|n| n.checked_mul(unit)).ok_or_else(wrong)
            };
            match name {
                "if" => dd.from = Some(value.into()),
                "of" => dd.to = Some(value.into()),
                "bs" => (read, written) = (number()?, number()?),
                "ibs" => read = number()?,
                "obs" => written = number()?,
                "count" => count = Some(number()?),
                "skip" | "iseek" => skip = number()?,
                "seek" | "oseek" => seek = number()?,
                "conv" if value.split(',').all(|c| matches!(c, "notrunc" | "sync" | "noerror" | "fsync" | "fdatasync")) => dd.stays = value.contains("notrunc"),
                "status" => (),
                _ => return Err(wrong()),
            }
        }
        if read == 0 || written == 0 {
            return Err("dd: pieces of 0 bytes never end".into());
        }
        let bytes = |n: u64, size: u64| n.checked_mul(size).ok_or("dd: that is too much");
        (dd.skip, dd.seek) = (bytes(skip, read)?, bytes(seek, written)?);
        dd.most = count.map_or(Ok(u64::MAX), |n| bytes(n, read))?;
        Ok(dd)
    }

    pub async fn run(self, ctx: &Ctx, input: Input) -> Res<Input> {
        let mut input = Bytes::on(input, self.skip, self.most);
        let Some(to) = self.to else { return Ok(input) };
        let there = ctx.look(&ctx.whole(&to)).await?.filter(|_| self.stays || self.seek > 0);
        if there.is_none() && self.seek == 0 || ctx.whole(&to) == NULL {
            return streams::store(ctx, input, &to, false).await.map(|()| crate::commands::none());
        }
        let path = there.as_ref().map_or(ctx.whole(&to), |f| f.path.clone());
        if there.as_ref().is_some_and(|f| f.is_folder()) {
            return Err(says(&path, &Fault::IsAFolder));
        }
        let size = there.as_ref().map_or(0, |f| f.entry.size);
        // All of it is written anew, so that the old one stays if something happens meanwhile.
        if self.seek > size {
            crate::home::fits(ctx, "dd", self.seek, path::parent(&path)).await?;
        }
        let mut pen = Pen::on(ctx, &path, there.is_some(), 32 << 10).await;
        let old = |skip, most| there.clone().map(|f| Files::of(ctx, alloc::vec![f]).map(|i| Bytes::on(i, skip, most))).transpose();
        let done = async {
            let mut at = 0;
            if let Some(front) = &mut old(0, self.seek)? {
                at += copy(front, &mut pen).await?;
            }
            pen.zeros(self.seek - at).await?;
            at = self.seek + copy(&mut input, &mut pen).await?;
            if self.stays && at < size && let Some(behind) = &mut old(at, u64::MAX)? {
                copy(behind, &mut pen).await?;
            }
            pen.finish().await
        }
        .await;
        if done.is_err() {
            pen.give_up().await;
        }
        done.map(|()| crate::commands::none())
    }
}

async fn copy(from: &mut Input, to: &mut Pen) -> Res<u64> {
    let mut n = 0;
    while let Some(batch) = from.next().await? {
        let bytes = batch.bytes();
        n += bytes.len() as u64;
        to.add(&bytes).await?;
    }
    Ok(n)
}

/// `expand`, or `unexpand` if `back`. `only`: only those before the first letter.
pub fn tabs(input: Input, width: usize, back: bool, only: bool) -> Input {
    made(move |mouth| async move {
        let (mut texts, mut pace) = (Texts::on(input), Pace::default());
        while let Some(line) = texts.next().await? {
            pace.step(line.len()).await;
            let (mut out, mut at, mut blanks, mut begun) = (String::new(), 0, 0, false);
            for c in line.chars().chain(['\n']) {
                let next = match c {
                    ' ' => at + 1,
                    '\t' => at / width * width + width,
                    _ => {
                        // The blanks before it, all at once.
                        let mut from = at - blanks;
                        while back && !(begun && only) && blanks > 1 && from / width * width + width <= at {
                            out.push('\t');
                            from = from / width * width + width;
                        }
                        out.extend(core::iter::repeat_n(' ', at - from));
                        blanks = 0;
                        begun = true;
                        out.push(c);
                        at += 1;
                        continue;
                    }
                };
                if c == '\t' && begun && only {
                    out.extend(core::iter::repeat_n(' ', core::mem::take(&mut blanks)));
                    out.push(c);
                } else {
                    blanks += next - at;
                }
                at = next;
                if out.len() + blanks > crate::purse::MOST_TEXT {
                    return Err("expand: a line gets too long".into());
                }
            }
            if texts.open {
                out.pop();
            }
            mouth.say(&out).await;
        }
        Ok(())
    })
}

/// Each line with the time at which it came.
pub fn stamped(ctx: &Ctx, input: Input, pattern: Option<&str>) -> Res<Input> {
    let (ctx, pattern) = (ctx.clone(), String::from(pattern.unwrap_or("%b %d %H:%M:%S").trim_start_matches('+')));
    when::date(&pattern, 0, luneo_beam_home::Zone::Utc)?;
    Ok(made(move |mouth| async move {
        let mut texts = Texts::on(input);
        while let Some(line) = texts.next().await? {
            let (now, zone) = ctx.now(|w| (w.now(), w.zone())).await;
            mouth.line(&format!("{} {line}", when::date(&pattern, now, zone)?)).await;
        }
        Ok(())
    }))
}

/// Why this can't be the name of a file.
pub fn unfit(name: &str, portable: bool) -> Option<&'static str> {
    let mut parts = name.split('/').filter(|p| !p.is_empty() && !matches!(*p, "." | ".."));
    if name.is_empty() {
        return Some("is no name");
    }
    if portable {
        return parts.any(|p| p.len() > 14 || p.starts_with('-') || p.contains(|c: char| !c.is_ascii_alphanumeric() && !"._-".contains(c))).then_some("isn't portable: 14 letters, A-Z a-z 0-9 . _ -");
    }
    parts.any(|p| !luneo_beam_files::is_name(p)).then_some("can't be a name on the card")
}

pub fn getconf(name: &str) -> Option<String> {
    Some(match name.trim_start_matches('_') {
        "NAME_MAX" => "255".into(),
        "PATH_MAX" | "PAGESIZE" | "PAGE_SIZE" => "4096".into(),
        "ARG_MAX" => format!("{}", crate::purse::MOST_TEXT),
        "LINE_MAX" => "2048".into(),
        "CHAR_BIT" => "8".into(),
        "INT_MAX" => "2147483647".into(),
        "OPEN_MAX" => "20".into(),
        "NPROCESSORS_ONLN" | "NPROCESSORS_CONF" => "4".into(),
        "POSIX_VERSION" => "200809".into(),
        "PATH" => crate::script::PATH.into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables() {
        for name in NAMES.split(' ') {
            if let Letters::Table(above) = Letters::named(name).unwrap() {
                assert!(above.len() == 128 || name == "ASCII", "{name}");
            }
        }
        assert!(Letters::named("EBCDIC").is_err());
    }
}
