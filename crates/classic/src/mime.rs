//! What mails and articles are made of: headers, letters of all kinds of old computers, and parts in parts (RFC 2045 to 2047, 3676).

use crate::text::{decode, latin};
use alloc::{format, string::{String, ToString}, vec::Vec};

/// From 0x80 on.
const LATIN2: &str = "�������������������������������� Ą˘Ł¤ĽŚ§¨ŠŞŤŹ-ŽŻ°ą˛ł´ľśˇ¸šşťź˝žżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";
const WINDOWS2: &str = "€�‚�„…†‡�‰Š‹ŚŤŽŹ�‘’“”•–—�™š›śťžź ˇ˘Ł¤Ą¦§¨©Ş«¬-®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";
const WINDOWS5: &str = "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–—�™љ›њќћџ ЎўЈ¤Ґ¦§Ё©Є«¬-®Ї°±Ііґµ¶·ё№є»јЅѕїАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя";
const KOI8: &str = "─│┌┐└┘├┤┬┴┼▀▄█▌▐░▒▓⌠■∙√≈≤≥ ⌡°²·÷═║╒ё╓╔╕╖╗╘╙╚╛╜╝╞╟╠╡Ё╢╣╤╥╦╧╨╩╪╫╬©юабцдефгхийклмнопярстужвьызшэщчъЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЫЗШЭЩЧЪ";
const WINDOWS7: &str = "€�‚ƒ„…†‡�‰�‹�����‘’“”•–—�™�›���� ΅Ά£¤¥¦§¨©�«¬-®―°±²³΄µ¶·ΈΉΊ»Ό½ΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡ�ΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ�";
const PC: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■ ";

/// Lines of a head, and how deep parts may be in parts.
const MOST_HEADERS: usize = 500;
const DEEP: usize = 5;

/// The letters of a text, by the name of their set. What nobody knows is read as most of it is.
pub fn letters(set: &str, bytes: &[u8]) -> String {
    let set = set.to_ascii_lowercase();
    let table = match set.trim() {
        "iso-8859-2" | "latin2" => LATIN2,
        "windows-1250" | "cp1250" => WINDOWS2,
        "windows-1251" | "cp1251" => WINDOWS5,
        "koi8-r" | "koi8-u" => KOI8,
        "windows-1253" | "iso-8859-7" => WINDOWS7,
        "ibm437" | "cp437" => PC,
        "iso-8859-1" | "latin1" | "windows-1252" | "cp1252" => return bytes.iter().map(|b| latin(*b)).collect(),
        "iso-8859-15" | "latin9" => {
            let other = |b: u8| match b {
                0xA4 => '€',
                0xA6 => 'Š',
                0xA8 => 'š',
                0xB4 => 'Ž',
                0xB8 => 'ž',
                0xBC => 'Œ',
                0xBD => 'œ',
                0xBE => 'Ÿ',
                b => latin(b),
            };
            return bytes.iter().map(|b| other(*b)).collect();
        }
        "iso-8859-5" => {
            let other = |b: u8| match b {
                0xA0 => ' ',
                0xAD => '-',
                0xF0 => '№',
                0xFD => '§',
                0xA1.. => char::from_u32(0x360 + b as u32).unwrap_or('?'),
                b => b.into(),
            };
            return bytes.iter().map(|b| other(*b)).collect();
        }
        "utf-8" | "utf8" => return String::from_utf8_lossy(bytes).into(),
        _ => return decode(bytes),
    };
    let table: Vec<char> = table.chars().collect();
    bytes.iter().map(|b| if *b < 0x80 { *b as char } else { table[*b as usize - 0x80] }).collect()
}

/// Whatever isn't one of its letters is left out.
pub fn base64(text: &[u8]) -> Vec<u8> {
    let (mut out, mut bits, mut n) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0);
    for b in text {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        (bits, n) = (bits << 6 | value as u32, n + 6);
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out
}

pub fn to_base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let bits = three.iter().enumerate().fold(0u32, |all, (i, b)| all | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= three.len() { LETTERS[(bits >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// `head`: as in a header, where `_` is a space and nothing goes on in the next line.
pub fn quoted_printable(text: &[u8], head: bool) -> Vec<u8> {
    let (mut out, mut rest) = (Vec::with_capacity(text.len()), text);
    while let Some((b, more)) = rest.split_first() {
        rest = more;
        if *b == b'_' && head {
            out.push(b' ');
        } else if *b != b'=' {
            out.push(*b);
        } else if let Some(code) = more.get(..2).and_then(|d| core::str::from_utf8(d).ok()).and_then(|d| u8::from_str_radix(d, 16).ok()) {
            out.push(code);
            rest = &more[2..];
        } else {
            // The line goes on, perhaps behind spaces that got there on the way.
            let end = more.iter().position(|b| !matches!(b, b' ' | b'\t' | b'\r')).unwrap_or(more.len());
            match more.get(end) {
                Some(b'\n') => rest = &more[end + 1..],
                None => rest = &[],
                _ => out.push(b'='),
            }
        }
    }
    out
}

/// A line of a head with all its letters: `=?utf-8?Q?Gr=C3=BC=C3=9Fe?=`.
pub fn words(raw: &[u8]) -> String {
    let (mut out, mut rest, mut coded) = (String::new(), raw, false);
    // Bytes of letters that go on in the next word.
    while let Some(at) = rest.windows(2).position(|w| w == b"=?") {
        let word = &rest[at + 2..];
        let mut parts = word.splitn(4, |b| *b == b'?');
        let (set, kind, text) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let end = at + 2 + set.len() + 1 + kind.len() + 1 + text.len();
        let bytes = match kind {
            b"q" | b"Q" if rest[end.min(rest.len())..].starts_with(b"?=") => quoted_printable(text, true),
            b"b" | b"B" if rest[end.min(rest.len())..].starts_with(b"?=") => base64(text),
            _ => {
                out += &decode(&rest[..at + 2]);
                (rest, coded) = (word, false);
                continue;
            }
        };
        // Spaces between two of them are only there to part them.
        if !(coded && rest[..at].iter().all(u8::is_ascii_whitespace)) {
            out += &decode(&rest[..at]);
        }
        let set = String::from_utf8_lossy(set);
        out += &letters(set.split('*').next().unwrap_or_default(), &bytes);
        (rest, coded) = (&rest[end + 2..], true);
    }
    out + &decode(rest)
}

/// The other way round, for a head that is sent.
pub fn to_words(text: &str) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if text.is_ascii() {
        return text;
    }
    let (mut out, mut some) = (Vec::new(), String::new());
    for c in text.chars() {
        // A word may have 75 letters in all.
        if some.len() + c.len_utf8() > 42 {
            out.push(core::mem::take(&mut some));
        }
        some.push(c);
    }
    out.push(some);
    out.iter().map(|s| format!("=?UTF-8?B?{}?=", to_base64(s.as_bytes()))).collect::<Vec<_>>().join("\r\n ")
}

/// Head and body of a mail or an article, or of a part of one.
pub struct Message<'a> {
    pub headers: Vec<(String, Vec<u8>)>,
    pub body: &'a [u8],
}

impl<'a> Message<'a> {
    pub fn read(raw: &'a [u8]) -> Self {
        let (mut headers, mut rest): (Vec<(String, Vec<u8>)>, _) = (Vec::new(), raw);
        while !rest.is_empty() {
            let end = rest.iter().position(|b| *b == b'\n').map_or(rest.len(), |n| n + 1);
            let line = rest[..end].trim_ascii_end();
            rest = &rest[end..];
            if line.is_empty() {
                break;
            }
            if line[0].is_ascii_whitespace() {
                if let Some(last) = headers.last_mut() {
                    last.1.push(b' ');
                    last.1.extend(line.trim_ascii());
                }
            } else if let Some(colon) = line.iter().position(|b| *b == b':').filter(|_| headers.len() < MOST_HEADERS) {
                headers.push((decode(&line[..colon]).to_ascii_lowercase(), line[colon + 1..].trim_ascii().to_vec()));
            }
        }
        Self { headers, body: rest }
    }

    pub fn raw(&self, name: &str) -> Option<&[u8]> {
        self.headers.iter().find(|h| h.0 == name).map(|h| &h.1[..])
    }

    /// With all its letters, for the screen.
    pub fn header(&self, name: &str) -> String {
        self.raw(name).map_or(String::new(), |raw| crate::text::clean(&words(raw)))
    }

    /// What to read of it, and the names of what else there is.
    pub fn text(&self) -> (String, Vec<String>) {
        let (mut found, mut others) = (None, Vec::new());
        self.look(DEEP, &mut found, &mut others);
        (found.map(|f| f.1).unwrap_or_default(), others)
    }

    /// `found`: whether it is plain, and the text.
    fn look(&self, deep: usize, found: &mut Option<(bool, String)>, others: &mut Vec<String>) {
        let kind = self.raw("content-type").map_or("text/plain".into(), decode);
        let name = kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        if name.starts_with("multipart/") && deep > 0 {
            let Some(mark) = option(&kind, "boundary").filter(|m| !m.is_empty()) else { return };
            for part in parts(self.body, mark.as_bytes()) {
                Message::read(part).look(deep - 1, found, others);
            }
            return;
        }
        let place = self.raw("content-disposition").map_or(String::new(), decode);
        let is_plain = name == "text/plain" || name.is_empty() || !name.contains('/');
        let is_text = is_plain || name == "text/html";
        // A page for the web is only read if there is nothing better.
        if !is_text || place.trim_start().to_ascii_lowercase().starts_with("attachment") || found.as_ref().is_some_and(|f| f.0 || !is_plain) {
            let known = option(&place, "filename").or(option(&kind, "name")).map(|n| crate::text::clean(&words(n.as_bytes())));
            if !is_text || known.is_some() {
                others.push(known.unwrap_or(crate::text::clean(&name)));
            }
            return;
        }
        let coding = self.raw("content-transfer-encoding").map_or(String::new(), decode).trim().to_ascii_lowercase();
        let decoded;
        let bytes = match coding.as_str() {
            "quoted-printable" => {
                decoded = quoted_printable(self.body, false);
                &decoded
            }
            "base64" => {
                decoded = base64(self.body);
                &decoded
            }
            _ => self.body,
        };
        let text = match option(&kind, "charset") {
            Some(set) => letters(&set, bytes),
            None => decode(bytes),
        };
        let text = match () {
            _ if !is_plain => strip(&text),
            _ if option(&kind, "format").is_some_and(|f| f.eq_ignore_ascii_case("flowed")) => flowed(&text, option(&kind, "delsp").is_some_and(|d| d.eq_ignore_ascii_case("yes"))),
            _ => text,
        };
        *found = Some((is_plain, text));
    }
}

/// `name="value"` behind a kind.
fn option(line: &str, wanted: &str) -> Option<String> {
    let mut rest = line.split_once(';')?.1;
    loop {
        let (name, more) = rest.split_once('=')?;
        let more = more.trim_start();
        let (value, after) = match more.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => more.split_at(more.find(';').unwrap_or(more.len())),
        };
        // `name*=utf-8\'\'a%20b`, the newer way.
        if let Some(name) = name.trim().trim_start_matches(';').trim().strip_suffix('*') && name.eq_ignore_ascii_case(wanted) {
            return Some(decode(&crate::unescaped(value.trim().rsplit('\'').next().unwrap_or_default())));
        }
        if name.trim().trim_start_matches(';').trim().eq_ignore_ascii_case(wanted) {
            return Some(value.trim().to_string());
        }
        rest = after;
    }
}

/// What lies between lines with this mark.
fn parts<'a>(body: &'a [u8], mark: &[u8]) -> Vec<&'a [u8]> {
    let (mut all, mut from, mut at) = (Vec::new(), None, 0);
    while at < body.len() && all.len() < 100 {
        let end = body[at..].iter().position(|b| *b == b'\n').map_or(body.len(), |n| at + n + 1);
        if let Some(rest) = body[at..end].strip_prefix(b"--").and_then(|l| l.strip_prefix(mark)) {
            if let Some(from) = from.replace(end) {
                all.push(&body[from..at]);
            }
            if rest.starts_with(b"--") {
                return all;
            }
        }
        at = end;
    }
    all.extend(from.map(|from: usize| &body[from.min(body.len())..]));
    all
}

/// Lines that end in a space go on in the next one (RFC 3676).
fn flowed(text: &str, joins: bool) -> String {
    let (mut out, mut before) = (String::with_capacity(text.len()), None);
    for line in text.lines() {
        let deep = line.bytes().take_while(|b| *b == b'>').count();
        let rest = &line[deep..];
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        if before != Some(deep) {
            if before.is_some() {
                out.push('\n');
            }
            (0..deep).for_each(|_| out.push('>'));
            if deep > 0 {
                out.push(' ');
            }
        }
        let goes_on = rest.ends_with(' ') && rest != "-- ";
        out += if goes_on && joins { &rest[..rest.len() - 1] } else { rest };
        before = goes_on.then_some(deep);
        if !goes_on {
            out.push('\n');
        }
    }
    out
}

const BLOCKS: &[&str] = &["p", "br", "div", "tr", "li", "ul", "ol", "table", "hr", "pre", "h1", "h2", "h3", "h4", "h5", "h6", "title", "blockquote", "dt", "dd"];
const NAMED: &[(&str, char)] = &[
    ("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("nbsp", ' '), ("auml", 'ä'), ("ouml", 'ö'), ("uuml", 'ü'), ("Auml", 'Ä'), ("Ouml", 'Ö'), ("Uuml", 'Ü'), ("szlig", 'ß'), ("eacute", 'é'),
    ("egrave", 'è'), ("agrave", 'à'), ("ccedil", 'ç'), ("euro", '€'), ("copy", '©'), ("ndash", '–'), ("mdash", '—'), ("hellip", '…'), ("bull", '•'), ("laquo", '«'), ("raquo", '»'), ("ldquo", '“'), ("rdquo", '”'), ("lsquo", '‘'), ("rsquo", '’'),
];

/// Only the words of a page for the web.
pub fn strip(page: &str) -> String {
    let (mut out, mut rest) = (String::new(), page);
    let mut kept = false;
    while let Some(c) = rest.chars().next() {
        match c {
            '<' => {
                if let Some(more) = rest.strip_prefix("<!--") {
                    rest = more.split_once("-->").map_or("", |m| m.1);
                    continue;
                }
                let Some(end) = rest.find('>') else { break };
                let tag = rest[1..end].trim_start_matches('/');
                let name: String = tag.chars().take_while(char::is_ascii_alphanumeric).take(20).collect::<String>().to_ascii_lowercase();
                let opens = !rest.starts_with("</");
                rest = &rest[end + 1..];
                if opens && matches!(name.as_str(), "script" | "style") {
                    let close = rest.as_bytes().windows(2 + name.len()).position(|w| w[..2] == *b"</" && w[2..].eq_ignore_ascii_case(name.as_bytes()));
                    rest = close.map_or("", |n| &rest[n..]);
                } else if BLOCKS.contains(&name.as_str()) && !out.is_empty() && !out.ends_with("\n\n") {
                    out.truncate(out.trim_end_matches(' ').len());
                    if name == "p" && opens || !out.ends_with('\n') || name == "br" {
                        out.push('\n');
                    }
                }
                if name == "pre" {
                    kept = opens;
                }
                if name == "li" && opens {
                    out += "* ";
                }
            }
            '&' => {
                let name: &str = rest[1..].split(|c: char| !c.is_ascii_alphanumeric() && c != '#').next().unwrap_or_default();
                let number = name.strip_prefix('#').and_then(|n| n.strip_prefix(['x', 'X']).map_or(n.parse().ok(), |h| u32::from_str_radix(h, 16).ok()));
                let letter = NAMED.iter().find(|n| n.0 == name).map(|n| n.1).or(number.and_then(char::from_u32));
                rest = match letter {
                    Some(letter) => {
                        out.push(letter);
                        let more = &rest[1 + name.len()..];
                        more.strip_prefix(';').unwrap_or(more)
                    }
                    None => {
                        out.push('&');
                        &rest[1..]
                    }
                };
            }
            c => {
                if !c.is_whitespace() || kept {
                    out.push(c);
                } else if !out.ends_with([' ', '\n']) {
                    out.push(' ');
                }
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    // As any text it has nothing in it that a screen could obey.
    out.trim().lines().map(crate::text::clean).collect::<Vec<_>>().join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads() {
        for (raw, is) in [
            (&b"=?utf-8?Q?Gr=C3=BC=C3=9Fe_aus?= =?ISO-8859-1?q?_K=F6ln?="[..], "Grüße aus Köln"), (b"a =?koi8-r?B?8NLJ18XU?= b", "a Привет b"), (b"=?x?Q?bad", "=?x?Q?bad"), (b"=?utf-8?Z?a?= c", "=?utf-8?Z?a?= c"), (b"100=?", "100=?"),
            (b"Gr\xfc\xdfe", "Grüße"), (b"=?utf-8*de?Q?=FF?=", "\u{FFFD}"), (b"=?windows-1251?B?z/Do4uXy?=", "Привет"), (b"=?iso-8859-5?Q?=BF=E0?=", "Пр"), (b"=?iso-8859-15?Q?=A4?=", "€"), (b"=?iso-8859-2?Q?=B1?=", "ą"),
        ] {
            assert_eq!(words(raw), is);
        }
        let long = "Größe und Maße der äußeren Übergänge, für alle, die es nicht lassen können";
        assert!(to_words(long).split("\r\n ").all(|w| w.len() <= 75) && words(to_words(long).replace("\r\n", "").as_bytes()) == long);
        assert_eq!((to_words("a\r\nb"), to_base64(b"a"), to_base64(b"abc"), base64(b"YQ==\n"), to_base64(b"ab")), ("a  b".into(), "YQ==".into(), "YWJj".into(), b"a".to_vec(), "YWI=".into()));
    }

    #[test]
    fn bodies() {
        let read = |raw: &str| Message::read(raw.as_bytes()).text();
        assert_eq!(read("Subject: x\r\n y\r\n\r\nhello\r\n").0, "hello\r\n");
        assert_eq!(Message::read(b"Subject: x\r\n\ty\r\n\r\n").header("subject"), "x y");
        assert_eq!(read("Content-Type: text/plain; charset=\"utf-8\"\nContent-Transfer-Encoding: quoted-printable\n\nGr=C3=BC=\n=C3=9Fe =3D=ZZ\n").0, "Grüße ==ZZ\n");
        assert_eq!(read("Content-Type: text/plain; format=flowed\n\nthis goes \non\n> and \n> this\n>> not\n-- \nme\n").0, "this goes on\n> and this\n>> not\n-- \nme\n");
        let parts = "Content-Type: multipart/mixed; boundary=\"a b\"\n\nno\n--a b\nContent-Type: multipart/alternative; boundary=c\n\n--c\nContent-Type: text/html\n\n<p>page\n--c\n\nplain\n--c--\n--a b\nContent-Type: image/png; name=\"=?utf-8?Q?=C3=BC?=.png\"\n\nxx\n--a b--\nend";
        assert_eq!(read(parts), ("plain\n".into(), ["ü.png".into()].into()));
        // Parts in parts in parts end somewhere.
        let deep = "Content-Type: multipart/mixed; boundary=a\n\n--a\n".repeat(50) + "\nx";
        assert!(read(&deep).0.len() < 10);
    }

    #[test]
    fn pages() {
        for (page, text) in [
            ("<html><style>x{}</style><title>A</title><h1>B &amp; C</h1><p>one <b>two</b>\n three<br>four<script>bad()</script></html>", "A\nB & C\n\none two three\nfour\n"), ("a &uuml; &#8364; &#x41; &none; &", "a ü € A &none; &\n"),
            ("<ul><li>x<li>y</ul>", "* x\n* y\n"), ("<pre>a  b\nc</pre>", "a  b\nc\n"), ("a<b", "a\n"), ("x\x1b[2J&#27;[2J", "x\n"), ("<script>never", "\n"),
        ] {
            assert_eq!(strip(page), text);
        }
    }
}
