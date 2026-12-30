use alloc::{format, string::{String, ToString}};

/// Longer ones are no address of anything.
const LONGEST: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    /// https
    pub secure: bool,
    pub host: String,
    pub port: u16,
    /// With the question behind it.
    pub path: String,
}

impl Url {
    /// `http://` may be missing. The error is for a person.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        const BAD: &str = "that is no address";
        let text = text.trim();
        if text.is_empty() || text.len() > LONGEST || text.chars().any(|c| c.is_control() || c == ' ') {
            return Err(BAD);
        }
        let (secure, rest) = match text.split_once("://") {
            Some((kind, rest)) if kind.eq_ignore_ascii_case("http") => (false, rest),
            Some((kind, rest)) if kind.eq_ignore_ascii_case("https") => (true, rest),
            Some((kind, _)) if kind.bytes().all(|b| b.is_ascii_alphanumeric()) => return Err("only addresses with http can be reached"),
            _ => (false, text),
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (place, path) = rest.split_at(end);
        // Names and passwords in an address are only there to deceive.
        if place.contains('@') {
            return Err(BAD);
        }
        let (host, port) = match place.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok().filter(|p| *p > 0).ok_or(BAD)?),
            None => (place, if secure { 443 } else { 80 }),
        };
        if host.is_empty() || host.len() > 253 || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b)) {
            return Err(BAD);
        }
        let path = path.split('#').next().unwrap_or("");
        let mut safe = String::new();
        for c in path.chars() {
            if c.is_ascii() { safe.push(c) } else { safe += &encode(c.encode_utf8(&mut [0; 4])) }
        }
        if !safe.starts_with('/') {
            safe.insert(0, '/');
        }
        Ok(Self { secure, host: host.to_ascii_lowercase(), port, path: safe })
    }

    /// Where an answer from here says that it is.
    pub fn follow(&self, to: &str) -> Result<Self, &'static str> {
        let to = to.trim();
        let kind = if self.secure { "https" } else { "http" };
        if let Some(rest) = to.strip_prefix("//") {
            return Self::parse(&format!("{kind}://{rest}"));
        }
        if to.contains("://") {
            return Self::parse(to);
        }
        let folder = self.path.split('?').next().unwrap_or("/").rsplit_once('/').map_or("", |(f, _)| f);
        let path = if to.starts_with('/') { to.to_string() } else { format!("{folder}/{to}") };
        Self::parse(&format!("{kind}://{}:{}{path}", self.host, self.port))
    }

    /// The same without https, if it is where such pages usually are.
    pub fn without_tls(&self) -> Option<Self> {
        (self.secure && self.port == 443).then(|| Self { secure: false, port: 80, ..self.clone() })
    }

    /// As the server is told: the port only if it isn't the usual one.
    pub fn place(&self) -> String {
        if self.port == if self.secure { 443 } else { 80 } { self.host.clone() } else { format!("{}:{}", self.host, self.port) }
    }
}

impl core::fmt::Display for Url {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{}://{}{}", if self.secure { "https" } else { "http" }, self.place(), self.path)
    }
}

/// A word for the question of an address.
pub fn encode(word: &str) -> String {
    word.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (text, whole) in [
            ("http://A.example", "http://a.example/"), ("a.example:8000/live.mp3?x=1#y", "http://a.example:8000/live.mp3?x=1"), ("HTTPS://a.example?q", "https://a.example/?q"), ("http://a.example:80/ä", "http://a.example/%C3%A4"),
            (" 93.184.216.34:8000 ", "http://93.184.216.34:8000/"),
        ] {
            let url = Url::parse(text).unwrap();
            assert_eq!(url.to_string(), whole);
            assert_eq!(Url::parse(whole), Ok(url));
        }
        for bad in ["", "http://", "ftp://a.example", "http://me:secret@a.example/", "http://a example/", "http://a.example:0/", "http://a.example:99999/", "http://a.example/\r\nHost: b", "http://[::1]/", &"x".repeat(3000)] {
            assert!(Url::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(encode("São Paulo&x"), "S%C3%A3o%20Paulo%26x");
    }

    #[test]
    fn answers_that_lead_elsewhere() {
        let from = Url::parse("http://a.example:8000/radio/list?x=/y").unwrap();
        for (to, whole) in [
            ("/live", "http://a.example:8000/live"), ("live", "http://a.example:8000/radio/live"), ("//b.example/x", "http://b.example/x"), ("https://b.example/x", "https://b.example/x"), ("?z", "http://a.example:8000/radio/?z"),
        ] {
            assert_eq!(from.follow(to).unwrap().to_string(), whole);
        }
        assert!(from.follow("mailto://x").is_err());
    }
}
