//! whois (RFC 3912): a line there, a text back. No server knows all, but most name the one that knows more.

use crate::{is_host, text};
use alloc::string::String;

pub const PORT: u16 = 43;
/// Knows who knows more, for every ending.
pub const FIRST: &str = "whois.iana.org";

/// How this server wants to be asked.
pub fn question(server: &str, name: &str) -> String {
    let front = match server {
        "whois.denic.de" => "-T dn,ace ",
        "whois.verisign-grs.com" => "domain ",
        _ => "",
    };
    alloc::format!("{front}{name}")
}

/// The server that knows more, if the answer names one.
pub fn next(answer: &str) -> Option<String> {
    const NAMES: [&str; 5] = ["refer", "whois", "registrar whois server", "referralserver", "whois server"];
    answer.lines().take(500).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !NAMES.iter().any(|n| name.trim().eq_ignore_ascii_case(n)) {
            return None;
        }
        let value = value.trim();
        let value = value.split_once("://").map_or(value, |v| v.1);
        let host = value.split([':', '/']).next().unwrap_or_default();
        (host.contains('.') && is_host(host)).then(|| host.to_ascii_lowercase())
    })
}

/// A line that can be asked: a name, an address, a number of a network.
pub fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 250 && text::is_one_line(name) && !name.starts_with('-') && !name.chars().any(char::is_control)
}

#[test]
fn who_knows_more() {
    assert_eq!(next("% IANA\nrefer:        whois.verisign-grs.com\n\nwhois: whois.other.example").as_deref(), Some("whois.verisign-grs.com"));
    assert_eq!(next("   Registrar WHOIS Server: WHOIS.registrar.example\r\n").as_deref(), Some("whois.registrar.example"));
    assert_eq!(next("ReferralServer: rwhois://rwhois.a.example:4321/x").as_deref(), Some("rwhois.a.example"));
    for no in ["", "whois:", "whois: a b.c", "refer: \x1b[31m.x", "other: whois.a.example", "refer: localhost"] {
        assert_eq!(next(no), None, "{no}");
    }
    assert!(is_name("example.org") && !is_name("a\r\nb") && !is_name(" ") && !is_name("-h x"));
}
