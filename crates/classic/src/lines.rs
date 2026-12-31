use alloc::vec::Vec;

/// Takes bytes in pieces of any size and gives lines. What a line has more than `longest` is lost.
pub struct Lines {
    data: Vec<u8>,
    /// Up to here they were given.
    at: usize,
    /// Up to here there is no end of a line.
    seen: usize,
    longest: usize,
    /// The rest of a line that was too long.
    skips: bool,
}

impl Lines {
    pub fn new(longest: usize) -> Self {
        Self { data: Vec::new(), at: 0, seen: 0, longest, skips: false }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.data.drain(..self.at);
        self.seen -= self.at;
        self.at = 0;
        self.data.extend_from_slice(bytes);
    }

    /// The next whole line, without its end.
    pub fn line(&mut self) -> Option<Vec<u8>> {
        loop {
            let end = self.data[self.seen..].iter().position(|b| *b == b'\n').map(|n| self.seen + n);
            let Some(end) = end else {
                self.seen = self.data.len();
                if self.skips {
                    self.at = self.seen;
                } else if self.seen - self.at > self.longest {
                    self.skips = true;
                    return Some(self.cut(self.seen, self.seen));
                }
                return None;
            };
            if core::mem::take(&mut self.skips) {
                (self.at, self.seen) = (end + 1, end + 1);
                continue;
            }
            return Some(self.cut(end, end + 1));
        }
    }

    fn cut(&mut self, end: usize, next: usize) -> Vec<u8> {
        let mut line = &self.data[self.at..end];
        if next > end {
            line = line.strip_suffix(b"\r").unwrap_or(line);
        }
        let line = line[..line.len().min(self.longest)].to_vec();
        (self.at, self.seen) = (next, next);
        line
    }

    /// What is there without an end: the other side has hung up, or what comes now has no lines.
    pub fn rest(&mut self) -> Vec<u8> {
        let rest = if core::mem::take(&mut self.skips) { Vec::new() } else { self.data.split_off(self.at) };
        (self.at, self.seen) = (0, 0);
        self.data.clear();
        rest
    }

    /// Bytes that wait.
    pub fn len(&self) -> usize {
        self.data.len() - self.at
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[test]
fn lines_in_pieces() {
    let whole = b"one\r\ntwo\n\r\nmuch too long\nx\rend";
    for size in 1..whole.len() {
        let mut lines = Lines::new(8);
        let mut all = Vec::new();
        for piece in whole.chunks(size) {
            lines.feed(piece);
            all.extend(core::iter::from_fn(|| lines.line()));
        }
        assert_eq!(all, [&b"one"[..], b"two", b"", b"much too", ], "{size}");
        assert_eq!((lines.len(), lines.rest(), lines.is_empty()), (5, b"x\rend".to_vec(), true));
    }
    let mut lines = Lines::new(8);
    for _ in 0..1000 {
        lines.feed(&[b'a'; 100]);
        lines.line();
        assert!(lines.len() <= 100);
    }
}
