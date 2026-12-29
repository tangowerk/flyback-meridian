//! Small commands that scripts need: `test`, `printf`, `seq`, `date +%Y`.

use crate::{
    calc,
    purse::MOST_TEXT,
    streams::{Batch, Input, Step, Stream},
    text,
    work::{Ctx, Res, Thing, pause},
};
use alloc::{boxed::Box, collections::VecDeque, format, string::String, vec::Vec};
use luneo_beam_home::{Ink, Zone};

/// Whether what stands in `[ ]` is true.
pub async fn test(ctx: &Ctx, args: &[&str]) -> Res<bool> {
    if args.len() > 200 {
        return Err("test: too many words".into());
    }
    // `-o` is the loosest, then `-a`.
    let split = |by: &str| args.iter().enumerate().position(|(i, a)| *a == by && i > 0 && i + 1 < args.len() && !(args.len() == 3 && i == 1 && by == "="));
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
            _ => Err(format!("test: {what} isn't known")),
        },
        [a, sign, b] => {
            let number = |t: &str| calc::value(t).filter(|_| !t.trim().is_empty()).ok_or_else(|| format!("test: {t} isn't a number"));
            Ok(match *sign {
                "=" | "==" => a == b,
                "!=" => a != b,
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

/// What a `\` makes of the letters behind it.
fn escape(rest: &mut core::iter::Peekable<core::str::Chars>, out: &mut String) {
    match rest.next() {
        Some('n') => out.push('\n'),
        Some('t') => out.push('\t'),
        Some('r') => out.push('\r'),
        Some('\\') | None => out.push('\\'),
        Some('0') => out.push('\0'),
        Some(c) if c == '"' || c == '\'' => out.push(c),
        Some(c) => {
            out.push('\\');
            out.push(c);
        }
    }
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
                    let (mut left, mut zero) = (false, false);
                    while let Some(c) = rest.next_if(|c| "-0+ ".contains(*c)) {
                        left |= c == '-';
                        zero |= c == '0';
                    }
                    let mut number = || {
                        let mut n = None;
                        while let Some(d) = rest.peek().and_then(|c| c.to_digit(10)) {
                            n = Some((n.unwrap_or(0) * 10 + d as usize).min(1000));
                            rest.next();
                        }
                        n
                    };
                    let width = number().unwrap_or(0);
                    let longest = if rest.next_if_eq(&'.').is_some() {
                        let mut n = 0;
                        while let Some(d) = rest.peek().and_then(|c| c.to_digit(10)) {
                            n = (n * 10 + d as usize).min(1000);
                            rest.next();
                        }
                        Some(n)
                    } else {
                        None
                    };
                    let arg = args.split_first().map_or("", |(a, more)| {
                        args = more;
                        a
                    });
                    let kind = rest.next().unwrap_or(' ');
                    let n = || calc::value(arg).ok_or_else(|| format!("printf: {arg} isn't a number"));
                    let word = match kind {
                        's' => arg.chars().take(longest.unwrap_or(usize::MAX)).collect(),
                        'b' => {
                            let (mut text, mut rest) = (String::new(), arg.chars().peekable());
                            while let Some(c) = rest.next() {
                                if c == '\\' { escape(&mut rest, &mut text) } else { text.push(c) }
                            }
                            text
                        }
                        'c' => arg.chars().take(1).collect(),
                        'd' | 'i' | 'u' => format!("{}", n()?),
                        'x' => format!("{:x}", n()?),
                        'X' => format!("{:X}", n()?),
                        'o' => format!("{:o}", n()?),
                        c => return Err(format!("printf: %{c} isn't known")),
                    };
                    let gap = width.saturating_sub(word.chars().count());
                    match (left, zero && !matches!(kind, 's' | 'b' | 'c')) {
                        (true, _) => {
                            out += &word;
                            out.extend(core::iter::repeat_n(' ', gap));
                        }
                        (_, true) => {
                            let digits = word.trim_start_matches('-');
                            out += &word[..word.len() - digits.len()];
                            out.extend(core::iter::repeat_n('0', gap));
                            out += digits;
                        }
                        _ => {
                            out.extend(core::iter::repeat_n(' ', gap));
                            out += &word;
                        }
                    }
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
    Box::new(Raw(Some(text.into_bytes()), false))
}

struct Seq {
    at: i64,
    step: i64,
    last: i64,
    end: bool,
}

impl Stream for Seq {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            pause().await;
            let mut some = VecDeque::new();
            while some.len() < 256 && !self.end && if self.step > 0 { self.at <= self.last } else { self.at >= self.last } {
                some.push_back(Thing::Row(text::line(Ink::Normal, format!("{}", self.at)), None));
                match self.at.checked_add(self.step) {
                    Some(next) => self.at = next,
                    None => self.end = true,
                }
            }
            Ok((!some.is_empty()).then(|| Batch::Things(some.into())))
        })
    }
}

pub fn seq(args: &[&str]) -> Res<Input> {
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
    Ok(Box::new(Seq { at, step, last, end: false }))
}

/// `%Y-%m-%d`
pub fn date(pattern: &str, now: u64, zone: Zone) -> Res<String> {
    let (day, clock) = (text::date(zone.local(now)), text::clock(zone.local(now)));
    let mut out = String::new();
    let mut rest = pattern.chars();
    while let Some(c) = rest.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match rest.next() {
            Some('Y') => out += &day[..4],
            Some('m') => out += &day[5..7],
            Some('d') => out += &day[8..10],
            Some('F') => out += &day,
            Some('H') => out += &clock[..2],
            Some('M') => out += &clock[3..5],
            Some('S') => out += &format!("{:02}", now % 60),
            Some('T') => out += &format!("{}:{:02}", &clock[..5], now % 60),
            Some('s') => out += &format!("{now}"),
            Some('Z') => out += &zone.name(now),
            Some('z') => {
                let minutes = zone.offset(now) / 60;
                out += &format!("{}{:02}{:02}", if minutes < 0 { '-' } else { '+' }, minutes.abs() / 60, minutes.abs() % 60);
            }
            Some('%') => out.push('%'),
            c => return Err(format!("date: %{} isn't known", c.unwrap_or(' '))),
        }
    }
    Ok(out)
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
        assert!(printf(&["%d", "x"]).is_err() && printf(&["%q", "x"]).is_err() && printf(&[]).is_err());
        assert_eq!(date("%Y%m%d-%H%M%S %s%%", 1_798_416_061, Zone::Utc).as_deref(), Ok("20261228-000101 1798416061%"));
        assert_eq!(date("%F %T %Z %z", 1_798_416_061, Zone::Fixed(-210)).as_deref(), Ok("2026-12-27 20:31:01 UTC-3:30 -0330"));
    }
}
