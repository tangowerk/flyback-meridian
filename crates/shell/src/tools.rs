//! Small commands that scripts need: `test`, `printf`, `seq`.

use crate::{
    calc,
    format::{self, Spec},
    parse, path,
    purse::MOST_TEXT,
    streams::{Batch, Input, Step, Stream},
    text,
    work::{Ctx, Res, Thing, pause},
};
use alloc::{boxed::Box, collections::VecDeque, format, string::String, vec::Vec};
use luneo_beam_home::Ink;

/// Whether what stands in `[ ]` is true.
pub async fn test(ctx: &Ctx, args: &[&str]) -> Res<bool> {
    if args.len() > 200 {
        return Err("test: too many words".into());
    }
    // `-o` is the loosest, then `-a`; not those in ( ).
    let split = |by: &str| {
        let mut open = 0;
        args.iter().enumerate().position(|(i, a)| {
            open += (*a == "(") as i32 - (*a == ")") as i32;
            *a == by && open == 0 && i > 0 && i + 1 < args.len()
        })
    };
    if args.len() > 3 {
        for (sign, or) in [("-o", true), ("-a", false)] {
            if let Some(i) = split(sign) {
                let left = Box::pin(test(ctx, &args[..i])).await?;
                return if left == or { Ok(or) } else { Box::pin(test(ctx, &args[i + 1..])).await };
            }
        }
    }
    match args {
        [] => Ok(false),
        [a] => Ok(!a.is_empty()),
        ["(", inner @ .., ")"] if inner.len() != 1 || !["=", "==", "!="].contains(&inner[0]) => Box::pin(test(ctx, inner)).await,
        ["!", rest @ ..] if rest.len() != 2 || rest[0].starts_with('-') => Ok(!Box::pin(test(ctx, rest)).await?),
        [what, name] => match *what {
            "-z" => Ok(name.is_empty()),
            "-n" => Ok(!name.is_empty()),
            "-e" | "-f" | "-d" | "-s" | "-r" | "-w" | "-x" => {
                // A folder on the way that isn't there is a no, too.
                let found = if name.is_empty() { None } else { ctx.look(&ctx.whole(name)).await.ok().flatten() };
                Ok(found.is_some_and(|f| match *what {
                    "-f" => !f.is_folder(),
                    "-d" => f.is_folder(),
                    "-s" => f.entry.size > 0,
                    _ => true,
                }))
            }
            // There are no such things.
            "-L" | "-h" | "-k" | "-p" | "-S" | "-b" | "-c" | "-u" | "-g" => Ok(false),
            // Whether somebody sits there.
            "-t" => Ok(ctx.screen && !ctx.elsewhere),
            _ => Err(format!("test: {what} isn't known")),
        },
        [a, "-ef", b] => {
            let (a, b) = (ctx.look(&ctx.whole(a)).await.ok().flatten(), ctx.look(&ctx.whole(b)).await.ok().flatten());
            Ok(a.zip(b).is_some_and(|(a, b)| path::same(&a.path, &b.path)))
        }
        [a, sign @ ("-nt" | "-ot"), b] => {
            let mut times = [None; 2];
            for (time, name) in times.iter_mut().zip([a, b]) {
                *time = ctx.look(&ctx.whole(name)).await.ok().flatten().map(|f| f.entry.time);
            }
            Ok(if *sign == "-nt" { times[0] > times[1] } else { times[0] < times[1] })
        }
        [a, sign, b] => {
            let number = |t: &str| calc::value(t).filter(|_| !t.trim().is_empty()).ok_or_else(|| format!("test: {t} isn't a number"));
            Ok(match *sign {
                "=" | "==" => a == b,
                "!=" => a != b,
                "<" => a < b,
                ">" => a > b,
                "-eq" => number(a)? == number(b)?,
                "-ne" => number(a)? != number(b)?,
                "-lt" => number(a)? < number(b)?,
                "-le" => number(a)? <= number(b)?,
                "-gt" => number(a)? > number(b)?,
                "-ge" => number(a)? >= number(b)?,
                _ => return Err(format!("test: {sign} isn't known")),
            })
        }
        _ => Err("test: too many words. A value with spaces needs quotes: \"$x\"".into()),
    }
}

/// `\374` is a byte, not a letter: until the text is whole it stands among those that nobody uses.
const BYTES: u32 = 0x10_FF00;

/// Up to `most` digits behind the first one.
fn code(rest: &mut core::iter::Peekable<impl Iterator<Item = char>>, first: u32, base: u32, most: usize) -> char {
    let mut n = first;
    for _ in 0..most {
        let Some(d) = rest.peek().and_then(|c| c.to_digit(base)) else { break };
        rest.next();
        n = n * base + d;
    }
    let is_byte = base == 8 || most == 2;
    char::from_u32(if is_byte && n & 0xFF > 127 { BYTES + (n & 0xFF) } else { n }).unwrap_or('?')
}

/// A text with its bytes.
fn bytes(text: String) -> Vec<u8> {
    if !text.contains(|c| u32::from(c) >= BYTES) {
        return text.into_bytes();
    }
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match u32::from(c).checked_sub(BYTES) {
            Some(n) => out.push(n as u8),
            None => out.extend(c.encode_utf8(&mut [0; 4]).bytes()),
        }
    }
    out
}

/// What its bytes are together, for whoever goes on with the text.
pub fn joined(text: String) -> String {
    if text.contains(|c| u32::from(c) >= BYTES) { crate::text::decode(&bytes(text)) } else { text }
}

/// What a `\` makes of the letters behind it.
pub fn escape(rest: &mut core::iter::Peekable<impl Iterator<Item = char>>, out: &mut String) {
    match rest.next() {
        Some('n') => out.push('\n'),
        Some('t') => out.push('\t'),
        Some('r') => out.push('\r'),
        Some('a') => out.push('\x07'),
        Some('b') => out.push('\x08'),
        Some('e') => out.push('\x1B'),
        Some('f') => out.push('\x0C'),
        Some('v') => out.push('\x0B'),
        Some('\\') | None => out.push('\\'),
        // `\033` and, as `echo -e` and %b have it, `\0033`.
        Some('0') => out.push(code(rest, 0, 8, 3)),
        Some(c @ '1'..='7') => out.push(code(rest, c as u32 - 48, 8, 2)),
        Some('x') if rest.peek().is_some_and(char::is_ascii_hexdigit) => out.push(code(rest, 0, 16, 2)),
        Some('u') if rest.peek().is_some_and(char::is_ascii_hexdigit) => out.push(code(rest, 0, 16, 4)),
        Some(c) if c == '"' || c == '\'' => out.push(c),
        Some(c) => {
            out.push('\\');
            out.push(c);
        }
    }
}

pub fn unescape(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text.chars().peekable());
    while let Some(c) = rest.next() {
        if c == '\\' { escape(&mut rest, &mut out) } else { out.push(c) }
    }
    out
}

pub fn printf(args: &[&str]) -> Res<String> {
    let (pattern, mut args) = args.split_first().ok_or("printf: which text? Use: printf \"%s\\n\" a b")?;
    let mut out = String::new();
    loop {
        let before = args.len();
        let mut rest = pattern.chars().peekable();
        while let Some(c) = rest.next() {
            if out.len() > MOST_TEXT {
                return Err("printf: that is too much text".into());
            }
            match c {
                '\\' => escape(&mut rest, &mut out),
                '%' if rest.next_if_eq(&'%').is_some() => out.push('%'),
                '%' => {
                    let mut next = || {
                        args.split_first().map_or("", |(a, more)| {
                            args = more;
                            a
                        })
                    };
                    let spec = Spec::read(&mut rest, || calc::value(next()).unwrap_or(0));
                    let arg = next();
                    // `'A` is the number of the letter.
                    let letter = arg.strip_prefix(['\'', '"']).and_then(|l| l.chars().next()).map(|c| c as i64);
                    let wrong = || format!("printf: {arg} isn't a number");
                    out += &match spec.kind {
                        's' => spec.text(arg),
                        'b' => spec.text(&unescape(arg)),
                        'q' => spec.text(&parse::quote(arg, false)),
                        'c' => spec.text(arg.get(..arg.chars().next().map_or(0, char::len_utf8)).unwrap_or("")),
                        'd' | 'i' | 'u' | 'x' | 'X' | 'o' => spec.whole(letter.or_else(|| calc::value(arg)).ok_or_else(wrong)?),
                        'e' | 'f' | 'g' | 'E' | 'F' | 'G' => {
                            let (n, len) = format::number(arg);
                            if len < arg.trim_end().len() {
                                return Err(wrong());
                            }
                            spec.real(n)
                        }
                        c => return Err(format!("printf: %{c} isn't known")),
                    };
                }
                c => out.push(c),
            }
        }
        // Once more for what is left, if it took any.
        if args.is_empty() || args.len() == before {
            return Ok(out);
        }
    }
}

/// Bytes that are known at once: no line of their own.
struct Raw(Option<Vec<u8>>, bool);

impl Stream for Raw {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            pause().await;
            Ok(self.0.take().filter(|b| !b.is_empty()).map(|b| {
                self.1 = !b.ends_with(b"\n");
                Batch::Bytes(b)
            }))
        })
    }

    fn is_open(&self) -> bool {
        self.1
    }
}

pub fn raw(text: String) -> Input {
    Box::new(Raw(Some(bytes(text)), false))
}

struct Seq {
    at: i64,
    step: i64,
    last: i64,
    width: usize,
    end: bool,
    /// What stands between them instead of the ends of lines, and whether one was said already.
    by: Option<String>,
    begun: bool,
}

impl Stream for Seq {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            pause().await;
            let mut some = VecDeque::new();
            let mut text = String::new();
            while some.len() < 256 && text.len() < 4096 && !self.end && if self.step > 0 { self.at <= self.last } else { self.at >= self.last } {
                let n = format!("{:01$}", self.at, self.width);
                match &self.by {
                    Some(by) => {
                        if self.begun {
                            text += by;
                        }
                        text += &n;
                        self.begun = true;
                    }
                    None => some.push_back(Thing::Row(text::line(Ink::Normal, n), None)),
                }
                match self.at.checked_add(self.step) {
                    Some(next) => self.at = next,
                    None => self.end = true,
                }
            }
            if text.is_empty() && self.begun {
                (text, self.begun) = ("\n".into(), false);
            }
            if !text.is_empty() {
                return Ok(Some(Batch::Bytes(text.into())));
            }
            Ok((!some.is_empty()).then(|| Batch::Things(some.into())))
        })
    }
}

/// `wide`: all as wide as the widest, with zeros in front.
pub fn seq(wide: bool, by: Option<String>, args: &[&str]) -> Res<Input> {
    let mut n = Vec::new();
    for a in args {
        n.push(calc::value(a).ok_or_else(|| format!("seq: {a} isn't a number"))?);
    }
    let (at, step, last) = match n[..] {
        [last] => (1, 1, last),
        [at, last] => (at, 1, last),
        [_, 0, _] => return Err("seq: a step of 0 never ends".into()),
        [at, step, last] => (at, step, last),
        _ => return Err("seq: from where to where? Use: seq [first [step]] last".into()),
    };
    let width = if wide { [at, last].iter().map(|n| format!("{n}").len()).max().unwrap_or(0) } else { 0 };
    Ok(Box::new(Seq { at, step, last, width, end: false, by, begun: false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printed() {
        for (args, text) in [
            (&["%s-%s\\n", "a", "b", "c"][..], "a-b\nc-\n"), (&["%5d|%-5s|%05d|%x", "7", "ab", "-42", "255"], "    7|ab   |-0042|ff"), (&["100%%"], "100%"), (&["a", "b"], "a"), (&["%.2s", "abc"], "ab"), (&["%d"], "0"),
            (&["%b", "a\\tb"], "a\tb"),
        ] {
            assert_eq!(printf(args).as_deref(), Ok(text));
        }
        assert!(printf(&["%d", "x"]).is_err() && printf(&["%y", "x"]).is_err() && printf(&[]).is_err());
    }
}
