use crate::text;
use alloc::{string::String, vec::Vec};

/// Of all lines before the body.
const LONGEST: usize = 16 << 10;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub status: u16,
    /// Names in small letters.
    pub lines: Vec<(String, String)>,
}

impl Head {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.lines.iter().find(|l| l.0 == name).map(|l| &l.1[..])
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        let all = text(bytes);
        let mut lines = all.lines();
        let mut words = lines.next()?.split_ascii_whitespace();
        // Old radio servers call themselves ICY.
        words.next().filter(|w| w.starts_with("HTTP/") || *w == "ICY")?;
        let status = words.next()?.parse().ok().filter(|s| (100..600).contains(s))?;
        let lines = lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().into())).collect();
        Some(Self { status, lines })
    }
}

#[derive(Clone, Debug)]
enum Step {
    Head,
    /// So many bytes are missing.
    Counted(u64),
    /// Until the other side hangs up.
    Open,
    /// The line with the size of the next piece.
    Size,
    Chunk(u64),
    /// The end of the line behind a piece.
    Behind,
    Trailer,
    Done,
}

/// Takes the answer of a server apart, in whatever pieces it comes.
#[derive(Clone, Debug)]
pub struct Reader {
    step: Step,
    held: Vec<u8>,
    pub head: Option<Head>,
}

impl Default for Reader {
    fn default() -> Self {
        Self { step: Step::Head, held: Vec::new(), head: None }
    }
}

impl Reader {
    pub fn is_done(&self) -> bool {
        matches!(self.step, Step::Done)
    }

    /// The other side has hung up. False: that isn't all.
    pub fn end(&self) -> bool {
        matches!(self.step, Step::Done | Step::Open)
    }

    /// A line up to its end, if it is there.
    fn line(&mut self, data: &mut &[u8]) -> Result<Option<Vec<u8>>, &'static str> {
        let Some(n) = data.iter().position(|b| *b == b'\n') else {
            self.held.extend_from_slice(data);
            *data = &[];
            return if self.held.len() > LONGEST { Err("the server sends rubbish") } else { Ok(None) };
        };
        self.held.extend_from_slice(&data[..n]);
        *data = &data[n + 1..];
        let mut line = core::mem::take(&mut self.held);
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Ok(Some(line))
    }

    /// What belongs to the body goes behind `body`. The error is for a person.
    pub fn feed(&mut self, mut data: &[u8], body: &mut Vec<u8>) -> Result<(), &'static str> {
        const RUBBISH: &str = "the server sends rubbish";
        while !data.is_empty() {
            match &mut self.step {
                Step::Head => {
                    // The end of it may be in two pieces.
                    let from = self.held.len();
                    self.held.extend_from_slice(data);
                    let end = (from.saturating_sub(3)..self.held.len()).find_map(|i| match &self.held[i..] {
                        [b'\n', b'\n', ..] => Some(i + 2),
                        [b'\n', b'\r', b'\n', ..] => Some(i + 3),
                        _ => None,
                    });
                    let Some(end) = end else {
                        if self.held.len() > LONGEST || self.held.len() >= 4 && !self.held.starts_with(b"HTTP") && !self.held.starts_with(b"ICY ") {
                            return Err(RUBBISH);
                        }
                        return Ok(());
                    };
                    if end > LONGEST {
                        return Err(RUBBISH);
                    }
                    let head = Head::read(&self.held[..end]).ok_or(RUBBISH)?;
                    data = &data[end - from..];
                    self.held.clear();
                    // Something else is still to come.
                    if (100..200).contains(&head.status) {
                        continue;
                    }
                    self.step = if matches!(head.status, 204 | 304) {
                        Step::Done
                    } else if head.get("transfer-encoding").is_some_and(|e| e.to_ascii_lowercase().contains("chunked")) {
                        Step::Size
                    } else {
                        match head.get("content-length") {
                            Some(n) => match n.parse().map_err(|_| RUBBISH)? {
                                0 => Step::Done,
                                n => Step::Counted(n),
                            },
                            None => Step::Open,
                        }
                    };
                    self.head = Some(head);
                }
                Step::Counted(left) | Step::Chunk(left) => {
                    let n = (*left).min(data.len() as u64);
                    let (some, rest) = data.split_at(n as usize);
                    body.extend_from_slice(some);
                    data = rest;
                    *left -= n;
                    if *left == 0 {
                        self.step = if matches!(self.step, Step::Chunk(_)) { Step::Behind } else { Step::Done };
                    }
                }
                Step::Open => {
                    body.extend_from_slice(data);
                    return Ok(());
                }
                Step::Size => {
                    let Some(line) = self.line(&mut data)? else { return Ok(()) };
                    let size = core::str::from_utf8(&line).ok().and_then(|l| u32::from_str_radix(l.split(';').next()?.trim(), 16).ok()).ok_or(RUBBISH)?;
                    self.step = if size == 0 { Step::Trailer } else { Step::Chunk(size.into()) };
                }
                Step::Behind => {
                    let Some(line) = self.line(&mut data)? else { return Ok(()) };
                    if !line.is_empty() {
                        return Err(RUBBISH);
                    }
                    self.step = Step::Size;
                }
                Step::Trailer => {
                    let Some(line) = self.line(&mut data)? else { return Ok(()) };
                    if line.is_empty() {
                        self.step = Step::Done;
                    }
                }
                Step::Done => return Ok(()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8], piece: usize) -> Result<(Reader, Vec<u8>), &'static str> {
        let (mut r, mut body) = (Reader::default(), Vec::new());
        for some in bytes.chunks(piece) {
            r.feed(some, &mut body)?;
        }
        Ok((r, body))
    }

    const CHUNKED: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\nX: a:b\r\n\r\n5;x=y\r\nhello\r\n00c\r\n, with\r\nline\r\n0\r\nMore: x\r\n\r\nnot this";

    #[test]
    fn in_any_pieces() {
        for piece in 1..60 {
            let (r, body) = read(CHUNKED, piece).unwrap();
            assert_eq!((&body[..], r.is_done(), r.head.as_ref().unwrap().get("x")), (&b"hello, with\r\nline"[..], true, Some("a:b")), "{piece}");
            let (r, body) = read(b"HTTP/1.0 404 Not Found\nContent-Length: 3\n\nabcdef", piece).unwrap();
            assert_eq!((&body[..], r.is_done(), r.head.unwrap().status), (&b"abc"[..], true, 404));
            let (r, body) = read(b"ICY 200 OK\r\nicy-metaint:16000\r\n\r\nsound", piece).unwrap();
            assert_eq!((&body[..], r.is_done(), r.end(), r.head.unwrap().get("icy-metaint")), (&b"sound"[..], false, true, Some("16000")));
        }
        assert!(!read(&CHUNKED[..90], 7).unwrap().0.end());
        assert!(read(b"HTTP/1.1 204 No Content\r\n\r\n", 9).unwrap().0.is_done());
    }

    #[test]
    fn rubbish_has_an_end() {
        for bad in [&b"\x00\x01\x02\x03\x04"[..], b"SSH-2.0-x\r\n", b"HTTP/1.1 abc\r\n\r\n", b"HTTP/1.1 200 OK\r\nContent-Length: -5\r\n\r\nx", b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nxyz\r\n", b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nabc\r\n"] {
            assert!(read(bad, 3).is_err(), "{bad:?}");
        }
        assert!(read(&[b"HTTP/1.1 200 OK\r\n".to_vec(), alloc::vec![b'a'; 1 << 20]].concat(), 4096).is_err());
        assert!(read(&[b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(), alloc::vec![b'0'; 1 << 20]].concat(), 4096).is_err());
        // Any byte wrong, and cut off anywhere.
        for i in 0..CHUNKED.len() {
            let _ = read(&CHUNKED[..i], 5);
            for b in [0, b'\n', b'\r', b'0', b'f', b':', 255] {
                let mut bad = CHUNKED.to_vec();
                bad[i] = b;
                let _ = read(&bad, 11);
            }
        }
    }
}
