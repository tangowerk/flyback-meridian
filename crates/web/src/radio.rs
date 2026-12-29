use crate::{Url, plain, text};
use alloc::{format, string::String, vec::Vec};

/// Of a list.
const MOST: usize = 500;
const LETTERS: usize = 80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub name: String,
    pub url: String,
}

/// The stations in a list, M3U or PLS. What is no address with http is left out.
pub fn read_list(bytes: &[u8]) -> Vec<Station> {
    let all = text(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes));
    let mut list: Vec<Station> = Vec::new();
    let mut add = |name: &str, url: &str| {
        let Ok(url) = Url::parse(url) else { return };
        let name = if name.trim().is_empty() { &url.host } else { name };
        if list.len() < MOST {
            list.push(Station { name: plain(name, LETTERS), url: format!("{url}") });
        }
    };
    let pls = all.lines().any(|l| l.trim().eq_ignore_ascii_case("[playlist]"));
    if pls {
        let value = |line: &str, key: &str| {
            let (name, value) = line.split_once('=')?;
            let number: usize = name.trim().get(key.len()..).filter(|_| name.trim()[..key.len()].eq_ignore_ascii_case(key))?.parse().ok()?;
            Some((number, String::from(value.trim())))
        };
        let titles: Vec<_> = all.lines().filter(|l| l.is_ascii() || l.len() > 5 && l.is_char_boundary(5)).filter_map(|l| value(l, "Title")).take(MOST).collect();
        for (number, url) in all.lines().filter(|l| l.trim().len() > 4 && l.trim().is_char_boundary(4)).filter_map(|l| value(l, "File")).take(MOST) {
            add(titles.iter().find(|t| t.0 == number).map_or("", |t| &t.1), &url);
        }
        return list;
    }
    let mut name = "";
    for line in all.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            // Values in quotes may have commas, too.
            let mut quoted = false;
            name = info.char_indices().find(|(_, c)| {
                quoted ^= *c == '"';
                *c == ',' && !quoted
            }).map_or("", |(i, _)| &info[i + 1..]);
        } else if !line.starts_with('#') {
            add(name, line);
            name = "";
        }
    }
    list
}

/// As M3U, which every player reads.
pub fn write_list(list: &[Station]) -> String {
    let mut all = String::from("#EXTM3U\n");
    list.iter().for_each(|s| all += &format!("#EXTINF:-1,{}\n{}\n", plain(&s.name, LETTERS), s.url));
    all
}

/// Takes the titles out of the sound: after every so many bytes there is a text, mostly an empty one.
#[derive(Clone, Debug)]
pub struct Icy {
    every: usize,
    /// Bytes until the next text.
    left: usize,
    /// Of the text that is just coming.
    missing: usize,
    held: Vec<u8>,
}

impl Icy {
    /// `every`: what the server says as `icy-metaint`. `None`: it sends no titles.
    pub fn new(every: Option<&str>) -> Option<Self> {
        let every = every?.parse().ok().filter(|n| (1..=1 << 20).contains(n))?;
        Some(Self { every, left: every, missing: 0, held: Vec::new() })
    }

    /// The sound in `data` goes behind `sound`. The last title in it; an empty one says that there is none any more.
    pub fn feed(&mut self, mut data: &[u8], sound: &mut Vec<u8>) -> Option<String> {
        let mut title = None;
        while !data.is_empty() {
            if self.missing > 0 {
                let (some, rest) = data.split_at(self.missing.min(data.len()));
                self.held.extend_from_slice(some);
                (self.missing, data) = (self.missing - some.len(), rest);
                if self.missing == 0 {
                    title = read_title(&self.held).or(title);
                    self.held.clear();
                }
            } else if self.left == 0 {
                (self.missing, self.left) = (data[0] as usize * 16, self.every);
                data = &data[1..];
            } else {
                let (some, rest) = data.split_at(self.left.min(data.len()));
                sound.extend_from_slice(some);
                (self.left, data) = (self.left - some.len(), rest);
            }
        }
        title
    }
}

/// `StreamTitle='Somebody - Something';StreamUrl='';`
fn read_title(bytes: &[u8]) -> Option<String> {
    let all = text(bytes);
    let rest = all.split_once("StreamTitle='")?.1;
    // A title may have a ' in it.
    let end = rest.find("';").or_else(|| rest.rfind('\''))?;
    Some(plain(&rest[..end], 2 * LETTERS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn station(name: &str, url: &str) -> Station {
        Station { name: name.into(), url: url.into() }
    }

    #[test]
    fn lists() {
        let m3u = b"\xEF\xBB\xBF#EXTM3U\r\n#EXTINF:-1 logo=\"a,b\",One, two\r\nhttp://one.example/live\r\n\r\n# x\r\nhttp://b.example:8000\r\nsong.mp3 x\r\nC:\\music\\a.mp3\r\n";
        let list = read_list(m3u);
        assert_eq!(list, [station("One, two", "http://one.example/live"), station("b.example", "http://b.example:8000/")]);
        assert_eq!(read_list(write_list(&list).as_bytes()), list);
        let pls = b"[Playlist]\nNumberOfEntries=2\nTitle2=Zwei \xFC\nFile1=http://one.example/\nFile2=https://two.example/x\nLength1=-1\nVersion=2\n";
        assert_eq!(read_list(pls), [station("one.example", "http://one.example/"), station("Zwei ü", "https://two.example/x")]);
        for bad in [&b"[playlist]\n\xC3\xA4\xC3\xA4\xC3\xA4=1\nFile=\nFil\xC3\xA4\nTit\xE4\xE4\xE4\xE4=5\nFile1=\n"[..], b"#EXTINF:\n", b"\0\0\0", b""] {
            assert_eq!(read_list(bad), []);
        }
        assert_eq!(read_list("http://a.example/\n".repeat(9999).as_bytes()).len(), MOST);
    }

    #[test]
    fn titles_between_the_sound() {
        let text = b"StreamTitle='Rock 'n' Roll';StreamUrl='x';\0\0\0\0\0\0";
        let mut all = vec![7; 100];
        all.push(3);
        all.extend(&text[..]);
        all.extend(vec![8; 100]);
        all.push(0);
        all.extend(vec![9; 50]);
        for piece in 1..260 {
            let (mut icy, mut sound) = (Icy::new(Some("100")).unwrap(), Vec::new());
            let titles: Vec<_> = all.chunks(piece).filter_map(|c| icy.feed(c, &mut sound)).collect();
            assert_eq!((titles, sound.len(), sound.iter().map(|b| *b as usize).sum::<usize>()), (vec![String::from("Rock 'n' Roll")], 250, 700 + 800 + 450), "{piece}");
        }
        assert!([None, Some("0"), Some("x"), Some("99999999999")].into_iter().all(|e| Icy::new(e).is_none()));
        assert_eq!(read_title(b"StreamTitle='"), None);
        assert_eq!(read_title(b"StreamTitle='J\xF6rg\x01  x';"), Some("Jörg x".into()));
    }
}
