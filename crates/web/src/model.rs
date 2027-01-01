//! A language model that speaks OpenAI's interface, as llama.cpp, vLLM, Ollama and others do: how it is asked, and what it says, piece by piece.

use crate::{Json, json::quoted};
use alloc::{format, string::String, vec::Vec};

const RUBBISH: &str = "it answers with something that isn't a talk";
/// Of a line of an answer that comes in pieces, and of one that comes at once.
const LONGEST: usize = 256 << 10;
/// Whatever it is, more than this is no answer to anybody.
const MOST: usize = 8 << 20;
/// Of its words.
const MOST_WORDS: usize = 24 << 10;
/// Models of a server, and letters of a name.
const MOST_MODELS: usize = 200;
const NAME: usize = 400;

/// The body of a question. `talk`: who says what, `system`, `user` and `assistant`. `plain`: nothing that not every server knows.
/// `picture`: a PNG in base64, that belongs to the last words.
pub fn question(model: &str, talk: &[(&str, &str)], picture: Option<&str>, tokens: usize, plain: bool) -> String {
    let said: Vec<String> = talk.iter().enumerate().map(|(i, (who, words))| {
        let words = match picture.filter(|_| i + 1 == talk.len()) {
            None => quoted(words),
            Some(data) => format!("[{{\"type\":\"text\",\"text\":{}}},{{\"type\":\"image_url\",\"image_url\":{{\"url\":\"data:image/png;base64,{data}\"}}}}]", quoted(words)),
        };
        format!("{{\"role\":{},\"content\":{words}}}", quoted(who))
    }).collect();
    // Those that think aloud first take a minute for it, and nobody reads that here.
    let quick = if plain { "" } else { ",\"chat_template_kwargs\":{\"enable_thinking\":false}" };
    format!("{{\"model\":{},\"stream\":true,\"temperature\":0.4,\"max_tokens\":{tokens}{quick},\"messages\":[{}]}}", quoted(model), said.join(","))
}

/// The names of what a server has.
pub fn models(body: &[u8]) -> Option<Vec<String>> {
    let all = Json::parse(body)?;
    let names = all.get("data")?.list().iter().take(MOST_MODELS).filter_map(|m| m.get("id")?.text());
    Some(names.filter(|n| (1..=NAME).contains(&n.len()) && !n.chars().any(char::is_control)).map(String::from).collect())
}

/// Takes the body of an answer apart, whether it comes in pieces (`data: {...}`) or at once.
#[derive(Default)]
pub struct Answer {
    held: Vec<u8>,
    heard: usize,
    said: usize,
    /// It comes at once. `None`: nothing came yet.
    whole: Option<bool>,
    /// It thinks aloud, until `</think>`.
    thinks: bool,
    /// What may be the beginning of such a mark.
    mark: String,
    /// It has said that this was all.
    pub is_done: bool,
    /// And that it had no room for more.
    pub is_cut: bool,
}

impl Answer {
    /// Its words go behind `out`. The error is for a person, and may be the server's own.
    pub fn feed(&mut self, data: &[u8], out: &mut String) -> Result<(), String> {
        self.heard += data.len();
        if self.heard > MOST {
            return Err("it never comes to an end".into());
        }
        let mut data = data;
        if self.whole.is_none() {
            let from = data.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(data.len());
            data = &data[from..];
            self.whole = data.first().map(|b| *b == b'{');
        }
        if self.whole != Some(false) {
            self.held.extend_from_slice(data);
            return if self.held.len() > LONGEST { Err(RUBBISH.into()) } else { Ok(()) };
        }
        while let Some(end) = data.iter().position(|b| *b == b'\n') {
            self.held.extend_from_slice(&data[..end]);
            data = &data[end + 1..];
            let line = core::mem::take(&mut self.held);
            self.line(line.trim_ascii_end(), out)?;
        }
        self.held.extend_from_slice(data);
        if self.held.len() > LONGEST { Err(RUBBISH.into()) } else { Ok(()) }
    }

    /// The other side has nothing more.
    pub fn end(&mut self, out: &mut String) -> Result<(), String> {
        let held = core::mem::take(&mut self.held);
        match self.whole {
            Some(true) => self.piece(&held, "message", out)?,
            // Who has heard enough stops in the middle of a line.
            Some(false) if !self.is_full() => self.line(held.trim_ascii_end(), out)?,
            _ => (),
        }
        self.over(out);
        Ok(())
    }

    /// Words that have no end are cut.
    pub fn is_full(&self) -> bool {
        self.said > MOST_WORDS
    }

    fn line(&mut self, line: &[u8], out: &mut String) -> Result<(), String> {
        if self.is_done {
            return Ok(());
        }
        // Others are `event:`, `id:` and remarks that only keep the line awake.
        let Some(data) = line.strip_prefix(b"data:") else {
            return if line.is_empty() || line.starts_with(b":") || line.contains(&b':') { Ok(()) } else { Err(RUBBISH.into()) };
        };
        let data = data.trim_ascii();
        if data == b"[DONE]" {
            self.over(out);
            return Ok(());
        }
        if data.is_empty() { Ok(()) } else { self.piece(data, "delta", out) }
    }

    fn over(&mut self, out: &mut String) {
        if !core::mem::replace(&mut self.is_done, true) {
            let rest = core::mem::take(&mut self.mark);
            if !self.thinks {
                self.say(&rest, out);
            }
        }
    }

    fn piece(&mut self, data: &[u8], name: &str, out: &mut String) -> Result<(), String> {
        let piece = Json::parse(data).ok_or(RUBBISH)?;
        if let Some(why) = complaint(&piece) {
            return Err(why);
        }
        // The last one only counts words.
        let Some(choice) = piece.get("choices").ok_or(RUBBISH)?.list().first() else { return Ok(()) };
        self.is_cut |= choice.get("finish_reason").and_then(Json::text) == Some("length");
        if let Some(words) = choice.get(name).and_then(|d| d.get("content")).and_then(Json::text) {
            self.words(words, out);
        }
        Ok(())
    }

    fn say(&mut self, words: &str, out: &mut String) {
        if !self.is_full() {
            self.said += words.len();
            out.push_str(words);
        }
    }

    /// Without what stands between `<think>` and `</think>`: the marks may come in pieces.
    fn words(&mut self, words: &str, out: &mut String) {
        for c in words.chars() {
            let mark = if self.thinks { "</think>" } else { "<think>" };
            self.mark.push(c);
            if self.mark == mark {
                self.mark.clear();
                self.thinks = !self.thinks;
            }
            while !mark.starts_with(&*self.mark) {
                let first = self.mark.remove(0);
                if !self.thinks {
                    self.say(first.encode_utf8(&mut [0; 4]), out);
                }
            }
        }
    }
}

/// What a server says instead of an answer. Each has another way to.
pub(crate) fn complaint(body: &Json) -> Option<String> {
    let error = body.get("error").filter(|e| **e != Json::Null);
    let words = match error {
        Some(e) => e.text().or_else(|| e.get("message")?.text()),
        None => body.get("detail").or_else(|| body.get("message")).and_then(Json::text).filter(|_| body.get("choices").is_none()),
    };
    (error.is_some() || words.is_some()).then(|| crate::plain(words.unwrap_or("it says no"), 200))
}

impl Answer {
    /// Why it says no, as the body of an answer with an error has it. Empty: it doesn't say.
    pub fn why_not(body: &[u8]) -> String {
        Json::parse(body).and_then(|b| complaint(&b)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::ToString, vec};

    fn read(body: &[u8], piece: usize) -> Result<(String, Answer), String> {
        let (mut a, mut out) = (Answer::default(), String::new());
        for some in body.chunks(piece) {
            a.feed(some, &mut out)?;
        }
        a.end(&mut out)?;
        Ok((out, a))
    }

    fn says(words: &str) -> String {
        format!("data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":{}}},\"finish_reason\":null}}]}}\n\n", quoted(words))
    }

    #[test]
    fn in_any_pieces() {
        let body = format!(": hello\r\n\r\nevent: x\r\ndata: {{\"choices\":[{{\"delta\":{{\"role\":\"assistant\",\"content\":null}}}}]}}\r\n\r\n{}{}{}data: {{\"choices\":[],\"usage\":{{}}}}\n\ndata: [DONE]\n\n{}", says("Früher "), says("<b> und "), says("heute.\n"), says("no more"));
        for piece in 1..200 {
            let (said, a) = read(body.as_bytes(), piece).unwrap();
            assert_eq!((&*said, a.is_done, a.is_cut), ("Früher <b> und heute.\n", true, false), "{piece}");
        }
        // Broken off: what there is counts.
        assert_eq!(read(says("half").as_bytes(), 9).unwrap().0, "half");
        let whole = "\n {\"choices\":[{\"message\":{\"role\":\"assistant\",\"content\":\"all at once\"},\"finish_reason\":\"length\"}]}\n";
        let (said, a) = read(whole.as_bytes(), 7).unwrap();
        assert_eq!((&*said, a.is_cut), ("all at once", true));
        assert_eq!(read(b"", 1).unwrap().0, "");
    }

    #[test]
    fn nobody_hears_it_think() {
        for (words, is) in [("<think>hm\nhm</think>yes", "yes"), ("a<think>b</think>c<thin", "ac<thin"), ("<think>never ends", ""), ("<<think>x</</think>y", "<y"), ("</think>x", "</think>x"), ("a < b", "a < b")] {
            for piece in 1..9 {
                let chars: Vec<char> = words.chars().collect();
                let body: String = chars.chunks(piece).map(|c| says(&c.iter().collect::<String>())).collect();
                assert_eq!(read(body.as_bytes(), 50).unwrap().0, is, "{words} {piece}");
            }
        }
    }

    #[test]
    fn what_goes_wrong() {
        for (body, why) in [
            ("{\"error\":{\"message\":\"no such\\u001b[2J model\",\"type\":\"x\"}}", "no such [2J model"), ("{\"error\":\"model 'x' not found\"}", "model 'x' not found"), ("{\"detail\":\"Not Found\"}", "Not Found"), ("{\"error\":{}}", "it says no"),
            ("data: {\"error\":{\"message\":\"too long\"}}\n\n", "too long"), ("<html>\n<p>hello", RUBBISH), ("{\"a\":1}", RUBBISH), ("data: {\n", RUBBISH), ("{\"choices\"", RUBBISH),
        ] {
            assert_eq!(read(body.as_bytes(), 11).map(|a| a.0), Err(why.to_string()), "{body}");
        }
        assert_eq!(Answer::why_not(b"{\"error\":{\"message\":\"Invalid key\"}}"), "Invalid key");
        assert_eq!(Answer::why_not(b"<html>"), "");
    }

    #[test]
    fn too_much_has_an_end() {
        assert_eq!(read(&vec![b'x'; 1 << 20], 4096).err().unwrap(), RUBBISH);
        assert_eq!(read(&[b"{".to_vec(), vec![b' '; 1 << 20]].concat(), 4096).err().unwrap(), RUBBISH);
        assert!(read(&b": still here\n".repeat(1 << 20), 1 << 16).is_err());
        let (said, a) = read(says(&"word ".repeat(1000)).repeat(20).as_bytes(), 4096).unwrap();
        assert!(a.is_full() && said.len() < MOST_WORDS + 10);
        let (mut a, mut said) = (Answer::default(), String::new());
        for piece in says("more and more ").repeat(9000).as_bytes().chunks(97) {
            a.feed(piece, &mut said).unwrap();
            if a.is_full() {
                break;
            }
        }
        assert!(a.end(&mut said) == Ok(()) && a.is_full() && !a.held.starts_with(b"data"));
        // Any byte wrong.
        let body = [says("one"), says("<think>x</think>"), "data: [DONE]\n".into()].concat().into_bytes();
        for i in 0..body.len() {
            for b in [0, b'\n', b'"', b'{', b':', 0xFF] {
                let mut bad = body.clone();
                bad[i] = b;
                let _ = read(&bad, 13);
            }
        }
    }

    #[test]
    fn how_it_is_asked() {
        let q = question("a \"b\"", &[("system", "x\n"), ("user", "what's \\ this\u{1b}?")], None, 700, false);
        let q = Json::parse(q.as_bytes()).unwrap();
        assert_eq!((q.get("model").unwrap().text(), q.get("stream"), q.get("max_tokens").unwrap().number()), (Some("a \"b\""), Some(&Json::Bool(true)), Some(700.0)));
        let said = q.get("messages").unwrap().list();
        assert_eq!((said.len(), said[1].get("role").unwrap().text(), said[1].get("content").unwrap().text()), (2, Some("user"), Some("what's \\ this\u{1b}?")));
        // Only the last words have a picture with them.
        let seen = question("a", &[("user", "x"), ("user", "y")], Some("AAAA"), 1, true);
        assert!(seen.contains(r#"{"role":"user","content":"x"},{"role":"user","content":[{"type":"text","text":"y"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}]}"#), "{seen}");
        assert!(q.get("chat_template_kwargs").is_some() && !question("", &[], None, 1, true).contains("template"));
        assert_eq!(models(b"{\"object\":\"list\",\"data\":[{\"id\":\"one\"},{\"id\":\"b\\u001bad\"},{\"x\":1},{\"id\":\"two\"}]}"), Some(vec!["one".into(), "two".into()]));
        assert!(models(b"[]").is_none() && models(b"{}").is_none());
    }
}
