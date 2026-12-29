//! `%-5d|%08.3f`: how `printf` and `awk` write numbers and words.

use alloc::{format, string::String};
use core::{iter::Peekable, str::Chars};

/// The widest, and the most digits.
const MOST: usize = 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spec {
    left: bool,
    zero: bool,
    plus: bool,
    space: bool,
    other: bool,
    pub width: usize,
    pub digits: Option<usize>,
    pub kind: char,
}

impl Spec {
    /// Behind the `%`. `star`: the number for a `*`.
    pub fn read(rest: &mut Peekable<Chars>, mut star: impl FnMut() -> i64) -> Self {
        let mut s = Self::default();
        while let Some(c) = rest.next_if(|c| "-0+ #".contains(*c)) {
            match c {
                '-' => s.left = true,
                '0' => s.zero = true,
                '+' => s.plus = true,
                ' ' => s.space = true,
                _ => s.other = true,
            }
        }
        let mut number = |rest: &mut Peekable<Chars>| {
            if rest.next_if_eq(&'*').is_some() {
                return star();
            }
            let mut n = 0;
            while let Some(d) = rest.peek().and_then(|c| c.to_digit(10)) {
                n = (n * 10 + d as i64).min(MOST as i64);
                rest.next();
            }
            n
        };
        let width = number(rest);
        s.left |= width < 0;
        s.width = (width.unsigned_abs() as usize).min(MOST);
        if rest.next_if_eq(&'.').is_some() {
            s.digits = usize::try_from(number(rest)).ok().map(|n| n.min(MOST));
        }
        // As in C; it changes nothing.
        while rest.next_if(|c| "hlLqjzt".contains(*c)).is_some() {}
        s.kind = rest.next().unwrap_or(' ');
        s
    }

    fn filled(&self, sign: &str, body: &str, zeros: bool) -> String {
        let gap = self.width.saturating_sub(sign.chars().count() + body.chars().count());
        match (self.left, zeros && self.zero) {
            (true, _) => format!("{sign}{body}{:gap$}", ""),
            (_, true) => format!("{sign}{}{body}", "0".repeat(gap)),
            _ => format!("{:gap$}{sign}{body}", ""),
        }
    }

    fn sign(&self, less: bool) -> &'static str {
        match (less, self.plus, self.space) {
            (true, ..) => "-",
            (_, true, _) => "+",
            (_, _, true) => " ",
            _ => "",
        }
    }

    pub fn text(&self, text: &str) -> String {
        let text: String = text.chars().take(self.digits.unwrap_or(usize::MAX)).collect();
        self.filled("", &text, false)
    }

    /// `d i u x X o c`
    pub fn whole(&self, n: i64) -> String {
        let (sign, mut body) = match self.kind {
            'x' => (if self.other && n != 0 { "0x" } else { "" }, format!("{n:x}")),
            'X' => (if self.other && n != 0 { "0X" } else { "" }, format!("{n:X}")),
            'o' => (if self.other && n != 0 { "0" } else { "" }, format!("{n:o}")),
            'u' => ("", format!("{}", n as u64)),
            _ => (self.sign(n < 0), format!("{}", n.unsigned_abs())),
        };
        let digits = self.digits.unwrap_or(1);
        if digits > body.len() {
            body = format!("{}{body}", "0".repeat(digits - body.len()));
        }
        self.filled(sign, &body, self.digits.is_none())
    }

    /// `e f g`, also as large letters
    pub fn real(&self, n: f64) -> String {
        let sign = self.sign(n.is_sign_negative() && !n.is_nan());
        let large = self.kind.is_ascii_uppercase();
        let n = if n < 0.0 { -n } else { n };
        if !n.is_finite() {
            let word = match (n.is_nan(), large) {
                (true, false) => "nan",
                (true, true) => "NAN",
                (_, false) => "inf",
                _ => "INF",
            };
            return self.filled(sign, word, false);
        }
        // -0
        let n = if n == 0.0 { 0.0 } else { n };
        let digits = self.digits.unwrap_or(6);
        let exponent = |digits: usize| {
            let text = format!("{n:.digits$e}");
            let (body, e) = text.split_once('e').unwrap_or((&text, "0"));
            (String::from(body), e.parse::<i32>().unwrap_or(0))
        };
        let long = |body: &str, e: i32| format!("{body}e{}{:02}", if e < 0 { '-' } else { '+' }, e.unsigned_abs());
        let body = match self.kind.to_ascii_lowercase() {
            'f' => format!("{n:.digits$}"),
            'e' => {
                let (body, e) = exponent(digits);
                long(&body, e)
            }
            _ => {
                let digits = digits.max(1);
                let (body, e) = exponent(digits - 1);
                let short = |body: &str| if body.contains('.') && !self.other { String::from(body.trim_end_matches('0').trim_end_matches('.')) } else { body.into() };
                if e < -4 || e >= digits as i32 { long(&short(&body), e) } else { short(&format!("{n:.*}", (digits as i32 - 1 - e) as usize)) }
            }
        };
        self.filled(sign, &if large { body.to_ascii_uppercase() } else { body }, true)
    }
}

/// The number that a text begins with, and how long it is; 0 if there is none.
pub fn number(text: &str) -> (f64, usize) {
    let bytes = text.as_bytes();
    let blanks = bytes.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let digits = |mut i: usize| {
        let from = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        (i, i - from)
    };
    let start = blanks + matches!(bytes.get(blanks), Some(b'-' | b'+')) as usize;
    let (mut end, whole) = digits(start);
    let mut part = 0;
    if bytes.get(end) == Some(&b'.') {
        let (e, n) = digits(end + 1);
        part = n;
        if whole + part > 0 {
            end = e;
        }
    }
    if whole + part == 0 {
        return (0.0, 0);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = matches!(bytes.get(end + 1), Some(b'-' | b'+')) as usize;
        let (e, n) = digits(end + 1 + sign);
        if n > 0 {
            end = e;
        }
    }
    (text[blanks..end].parse().unwrap_or(0.0), end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        for (text, n, len) in [("12", 12.0, 2), (" -3.5x", -3.5, 5), ("1e3", 1000.0, 3), ("1e", 1.0, 1), (".5", 0.5, 2), ("5.", 5.0, 2), (".", 0.0, 0), ("x", 0.0, 0), ("+7", 7.0, 2), ("", 0.0, 0), ("0x1f", 0.0, 1)] {
            assert_eq!(number(text), (n, len), "{text}");
        }
    }

    #[test]
    fn written() {
        let of = |spec: &str, n: f64| Spec::read(&mut spec.chars().peekable(), || 9).real(n);
        for (spec, n, text) in [
            ("g", 100000.0, "100000"), ("g", 1e6, "1e+06"), ("g", 0.1, "0.1"), (".6g", 2.7182818, "2.71828"), ("g", 0.0, "0"), (".0f", 2.5, "2"), ("e", 0.0, "0.000000e+00"), ("08.2f", -1.0, "-0001.00"), ("*g", 1.0, "        1"),
            ("f", f64::INFINITY, "inf"), ("g", f64::NAN, "nan"), ("+.1f", 1.0, "+1.0"), ("g", 1e300, "1e+300"), (".3G", 1e-10, "1E-10"), ("#g", 1.0, "1.00000"), ("g", -0.0, "-0"),
        ] {
            assert_eq!(of(spec, n), text, "{spec} {n}");
        }
        assert_eq!(Spec::read(&mut "99999999999d".chars().peekable(), || 0).whole(1).len(), MOST);
        assert_eq!(Spec::read(&mut "d".chars().peekable(), || 0).whole(i64::MIN), "-9223372036854775808");
    }
}
