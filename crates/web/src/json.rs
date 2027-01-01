use alloc::{string::String, vec::Vec};

/// Lists in lists. Deeper ones are only made to do harm.
const DEEPEST: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

/// What [`Json::item`] finds.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    One(Json),
    /// That was the whole list.
    End,
    /// Damaged, or no list.
    Bad,
}

impl Json {
    /// The next value of a list, for whoever can't read a long one at once. `at`: 0 at first, then as it was left.
    pub fn item(bytes: &[u8], at: &mut usize) -> Item {
        let mut r = Reader { all: bytes, at: *at };
        let first = *at == 0;
        if first && !r.is(b'[') {
            return Item::Bad;
        }
        if r.is(b']') {
            r.space();
            return if r.at == bytes.len() { Item::End } else { Item::Bad };
        }
        if !first && !r.is(b',') {
            return Item::Bad;
        }
        let Some(value) = r.value(1) else { return Item::Bad };
        *at = r.at;
        Item::One(value)
    }

    /// `None`: damaged. It takes some times the memory of the text.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader { all: bytes, at: 0 };
        let value = r.value(0)?;
        r.space();
        (r.at == bytes.len()).then_some(value)
    }

    /// Of a map; anything else has none.
    pub fn get(&self, name: &str) -> Option<&Json> {
        let Json::Map(all) = self else { return None };
        all.iter().find(|e| e.0 == name).map(|e| &e.1)
    }

    pub fn list(&self) -> &[Json] {
        if let Json::List(all) = self { all } else { &[] }
    }

    pub fn text(&self) -> Option<&str> {
        if let Json::Text(text) = self { Some(text) } else { None }
    }

    pub fn number(&self) -> Option<f64> {
        if let Json::Number(n) = self { Some(*n) } else { None }
    }
}

/// A text as JSON has it, with its quotes.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            c if c.is_control() => out += &alloc::format!("\\u{:04x}", c as u32),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Reader<'a> {
    all: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.all.get(self.at).copied()
    }

    fn space(&mut self) {
        while self.peek().is_some_and(|b| b" \t\r\n".contains(&b)) {
            self.at += 1;
        }
    }

    fn is(&mut self, b: u8) -> bool {
        self.space();
        let is = self.peek() == Some(b);
        self.at += is as usize;
        is
    }

    fn word(&mut self, word: &str, value: Json) -> Option<Json> {
        self.all[self.at..].starts_with(word.as_bytes()).then(|| {
            self.at += word.len();
            value
        })
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > DEEPEST {
            return None;
        }
        self.space();
        match self.peek()? {
            b'{' => {
                self.at += 1;
                let mut all = Vec::new();
                if self.is(b'}') {
                    return Some(Json::Map(all));
                }
                loop {
                    self.space();
                    let name = self.text()?;
                    if !self.is(b':') {
                        return None;
                    }
                    all.push((name, self.value(depth + 1)?));
                    if self.is(b'}') {
                        return Some(Json::Map(all));
                    }
                    if !self.is(b',') {
                        return None;
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut all = Vec::new();
                if self.is(b']') {
                    return Some(Json::List(all));
                }
                loop {
                    all.push(self.value(depth + 1)?);
                    if self.is(b']') {
                        return Some(Json::List(all));
                    }
                    if !self.is(b',') {
                        return None;
                    }
                }
            }
            b'"' => self.text().map(Json::Text),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'n' => self.word("null", Json::Null),
            _ => {
                let from = self.at;
                while self.peek().is_some_and(|b| b.is_ascii_digit() || b"+-.eE".contains(&b)) {
                    self.at += 1;
                }
                let n: f64 = core::str::from_utf8(&self.all[from..self.at]).ok()?.parse().ok()?;
                n.is_finite().then_some(Json::Number(n))
            }
        }
    }

    fn text(&mut self) -> Option<String> {
        if !self.is(b'"') {
            return None;
        }
        let mut out = Vec::new();
        loop {
            let b = self.peek()?;
            self.at += 1;
            match b {
                b'"' => return Some(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => {
                    let b = self.peek()?;
                    self.at += 1;
                    let c = match b {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' | b'f' => ' ',
                        b'u' => self.letter()?,
                        b'"' | b'\\' | b'/' => b as char,
                        _ => return None,
                    };
                    out.extend(c.encode_utf8(&mut [0; 4]).bytes());
                }
                b => out.push(b),
            }
        }
    }

    fn four(&mut self) -> Option<u32> {
        let four = core::str::from_utf8(self.all.get(self.at..self.at + 4)?).ok()?;
        self.at += 4;
        u32::from_str_radix(four, 16).ok()
    }

    /// Two of them are one letter beyond the first 65536.
    fn letter(&mut self) -> Option<char> {
        let first = self.four()?;
        if !(0xD800..0xDC00).contains(&first) {
            return Some(char::from_u32(first).unwrap_or('?'));
        }
        if !self.all[self.at..].starts_with(b"\\u") {
            return Some('?');
        }
        self.at += 2;
        let second = self.four()?;
        Some(char::from_u32(0x10000 + ((first - 0xD800) << 10) + (second.wrapping_sub(0xDC00) & 0x3FF)).unwrap_or('?'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const GOOD: &str = r#" {"a": [1, -2.5e1, true, null, {}], "ü\u00fc\ud83d\ude00\n\"" : "x\/y", "b": {"c": []}} "#;

    #[test]
    fn values() {
        let j = Json::parse(GOOD.as_bytes()).unwrap();
        assert_eq!(j.get("a").unwrap().list(), [Json::Number(1.0), Json::Number(-25.0), Json::Bool(true), Json::Null, Json::Map(vec![])]);
        assert_eq!(j.get("üü😀\n\"").and_then(Json::text), Some("x/y"));
        assert_eq!((j.get("b").unwrap().get("c").unwrap().list().len(), j.get("d"), j.list().len()), (0, None, 0));
    }

    #[test]
    fn written_and_read() {
        for text in ["", "a", "\"\\/\n\t\r\0\u{7f}\u{85}\u{1b}[2J", "ü😀\u{2028}", "\\u0041"] {
            assert_eq!(Json::parse(quoted(text).as_bytes()), Some(Json::Text(text.into())), "{text:?}");
            assert!(!quoted(text).contains(char::is_control));
        }
    }

    #[test]
    fn one_by_one() {
        let read = |text: &str| {
            let (mut at, mut all) = (0, vec![]);
            loop {
                match Json::item(text.as_bytes(), &mut at) {
                    Item::One(value) => all.push(value),
                    end => return (all.len(), end == Item::End),
                }
            }
        };
        for (text, is) in [("[]", (0, true)), (" [ ] ", (0, true)), ("[1, [2, 3] ,{}]", (3, true)), ("[1,]", (1, false)), ("[1 2]", (1, false)), ("[1", (1, false)), ("[1] x", (1, false)), ("{}", (0, false)), ("", (0, false)), ("[", (0, false)), ("[,1]", (0, false))] {
            assert_eq!(read(text), is, "{text}");
        }
    }

    #[test]
    fn damaged_ones() {
        for bad in ["", "{", "[1,]", "{\"a\"}", "{\"a\":}", "[1 2]", "\"", "\"\\", "\"\\u12\"", "1e999", "nul", "{} x", "--1", "\"\\ud800\\u\""] {
            assert_eq!(Json::parse(bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(Json::parse("[".repeat(1 << 20).as_bytes()), None);
        assert!(Json::parse("\"\\ud800x\\udc00\"".as_bytes()).is_some());
        for i in 0..GOOD.len() {
            assert!(i > GOOD.len() - 2 || Json::parse(&GOOD.as_bytes()[..i]).is_none());
            for b in 0..=255 {
                let mut bad = GOOD.as_bytes().to_vec();
                bad[i] = b;
                let _ = Json::parse(&bad);
            }
        }
    }
}
