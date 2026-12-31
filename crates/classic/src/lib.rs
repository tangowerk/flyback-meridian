//! The old services of the network, as whoever asks needs them: FTP, Gopher, news (NNTP), IRC, TFTP. Only bytes in and values out: the shell carries
//! them. All of it comes from strangers, and most of it without encryption: everything has a limit, nothing is believed, and what is meant for the
//! screen comes without anything that a screen could obey.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod flow;
pub mod ftp;
pub mod gemini;
pub mod gopher;
mod lines;
pub mod irc;
pub mod mime;
pub mod nntp;
pub mod tftp;
pub mod whois;
pub mod text;

pub use lines::Lines;

/// Host, port if there is one, and the rest, of what stands behind `://`. The error is for a person.
pub(crate) fn place(text: &str) -> Result<(alloc::string::String, Option<u16>, &str), &'static str> {
    const BAD: &str = "that is no address";
    let (place, rest) = text.split_at(text.find('/').unwrap_or(text.len()));
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) => (host, Some(port.parse().ok().filter(|p| *p > 0).ok_or(BAD)?)),
        None => (place, None),
    };
    if is_host(host) { Ok((host.to_ascii_lowercase(), port, rest)) } else { Err(BAD) }
}

pub fn is_host(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
}

/// `%20` becomes a space.
pub(crate) fn unescaped(text: &str) -> alloc::vec::Vec<u8> {
    let (mut out, mut rest) = (alloc::vec::Vec::new(), text.as_bytes());
    while let Some((b, more)) = rest.split_first() {
        rest = more;
        let code = more.get(..2).and_then(|d| core::str::from_utf8(d).ok()).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|d| u8::from_str_radix(d, 16).ok());
        match code.filter(|_| *b == b'%') {
            Some(code) => {
                out.push(code);
                rest = &more[2..];
            }
            None => out.push(*b),
        }
    }
    out
}

/// The other way round; `/` and what needs nothing stay.
pub(crate) fn escaped(bytes: &[u8]) -> alloc::string::String {
    let mut out = alloc::string::String::new();
    for b in bytes {
        if b.is_ascii_alphanumeric() || b"-._~/:,;=+@!$&'()*".contains(b) {
            out.push(*b as char);
        } else {
            out += &alloc::format!("%{b:02X}");
        }
    }
    out
}
