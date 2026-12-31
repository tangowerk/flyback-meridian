//! https: a line of TCP with TLS on it. TLS itself isn't here and not in the kernel, but in a helper that is a guest (`luneo_beam_secure`): `Lines`
//! hands out a question for it whenever one of its lines has something to do, one at a time, and takes the answer. As long as there is no helper
//! the lines wait, and whoever brings it says if there won't be one.

use super::*;
use luneo_beam_home::NO_HTTPS;
use luneo_beam_secure::{Answer, Ask as Question, FRESH, PIECE, Stage as Now, What, Wrong};

/// From the call to the end of the greeting.
const GREETING_US: u64 = 25_000_000;
/// The time comes from the network, too, and may be later than the first call.
const CLOCK_US: u64 = 5_000_000;

/// What is between a line and its connection.
pub(super) struct Secure {
    host: String,
    how: How,
    /// As whoever has the line sees it.
    pub(super) stage: Stage,
    /// The helper has heard of it.
    known: bool,
    /// Not encrypted yet.
    say: Vec<u8>,
    finish: Finish,
    /// Not fetched yet, and how many bytes that are.
    plain: VecDeque<Vec<u8>>,
    unread: usize,
}

/// What it is for, see `What`.
#[derive(Clone, Copy)]
pub(super) enum How {
    Web,
    Call,
    Trust,
}

#[derive(PartialEq, Eq)]
enum Finish {
    No,
    Wanted,
    Said,
}

/// What the helper has to do with all lines.
#[derive(Default)]
pub(super) struct Desk {
    /// It has a question of this line.
    asked: Option<u32>,
    /// Lines that it still has and nobody else.
    closing: Vec<u32>,
    /// The one that was served last: the next one is another's turn.
    last: u32,
}

impl Secure {
    pub(super) fn new(host: String, how: How) -> Self {
        Self { host, how, stage: Stage::Opening, known: false, say: Vec::new(), finish: Finish::No, plain: VecDeque::new(), unread: 0 }
    }

    pub(super) fn is_over(&self) -> bool {
        matches!(self.stage, Stage::Ended(_) | Stage::Failed(_))
    }

    pub(super) fn send(&mut self, data: &[u8]) -> usize {
        if !matches!(self.stage, Stage::Open(_)) || self.finish != Finish::No {
            return 0;
        }
        let n = data.len().min(SEND - self.say.len().min(SEND));
        self.say.extend_from_slice(&data[..n]);
        n
    }

    pub(super) fn news(&mut self) -> Option<News> {
        let bytes = self.plain.pop_front()?;
        self.unread -= bytes.len();
        Some(News::Bytes(bytes, false))
    }

    pub(super) fn finish(&mut self) {
        if self.finish == Finish::No {
            self.finish = Finish::Wanted;
        }
    }
}

impl Desk {
    pub(super) fn close(&mut self, line: LineId, secure: &Secure) {
        if secure.known {
            self.closing.push(line.0);
        }
    }

    /// What the connection says about a line. In every turn.
    pub(super) fn poll(&mut self, c: &mut Cable, now: u64) {
        // What has come is still worth reading.
        let cut = c.is_done() && c.news.is_empty();
        let Some(secure) = &mut c.secure else { return };
        if !secure.is_over() && self.asked != Some(c.line.0) {
            let opening = secure.stage == Stage::Opening;
            secure.stage = match &c.stage {
                Stage::Failed(why) if cut && !secure.known => Stage::Failed(why.clone()),
                _ if cut && opening => Stage::Failed(Fault::Secure("it hangs up instead of greeting".to_string())),
                // Nobody has said that this was all: somebody may have cut it off.
                _ if cut => Stage::Failed(fault("the connection was cut off")),
                _ if opening && now >= c.began + GREETING_US => Stage::Failed(fault(NO_ANSWER)),
                _ => return,
            };
        }
        if secure.is_over() {
            if core::mem::take(&mut secure.known) {
                self.closing.push(c.line.0);
            }
            secure.say.clear();
            c.news.clear();
            c.unread = 0;
            if let Kind::Tcp { finished, .. } = &mut c.kind {
                *finished = true;
            }
        }
    }
}

impl Cable {
    /// Its connection brings nothing any more.
    fn is_done(&self) -> bool {
        matches!(self.stage, Stage::Ended(_) | Stage::Failed(_))
    }

    /// Whether there is something for the helper to do.
    fn has_work(&self) -> bool {
        let Some(secure) = self.secure.as_ref().filter(|s| !s.is_over()) else { return false };
        if !secure.known {
            return matches!(self.stage, Stage::Open(_));
        }
        !self.news.is_empty() && secure.unread < UNREAD || matches!(secure.stage, Stage::Open(_)) && self.out.len() < SEND && (!secure.say.is_empty() || secure.finish == Finish::Wanted)
    }
}

impl Lines {
    /// Whether anybody has a line that needs the helper.
    pub fn wants_helper(&self) -> bool {
        self.cables.iter().any(|c| c.secure.as_ref().is_some_and(|s| !s.is_over()))
    }

    /// The next question for the helper, which has answered the last one. `now`: seconds since 1970, if anybody knows. `fresh`: random numbers of the chip.
    pub fn question(&mut self, now: Option<u64>, fresh: impl FnOnce() -> Option<[u8; FRESH]>, out: &mut Vec<u8>) -> bool {
        if self.desk.asked.is_some() {
            return false;
        }
        if self.desk.closing.is_empty() && !self.cables.iter().any(Cable::has_work) {
            return false;
        }
        let micros = (self.clock)();
        let Some(now) = now.filter(|now| *now > 0) else {
            let late = self.cables.iter_mut().filter(|c| c.has_work() && micros >= c.began + CLOCK_US);
            late.for_each(|c| fail(c, Fault::Secure(format!("{NO_HTTPS}nobody has told Beam the time yet"))));
            return false;
        };
        let Some(fresh) = fresh() else {
            self.cables.iter_mut().for_each(|c| fail(c, Fault::Secure(format!("{NO_HTTPS}the chip gives no random numbers"))));
            return false;
        };
        let mut ask = |call: u32, what: What| {
            self.desk.asked = Some(call);
            Question { fresh, now, call, what }.put(out);
            true
        };
        if let Some(line) = self.desk.closing.pop() {
            return ask(line, What::Close);
        }
        let next = |c: &Cable| (c.line.0 <= self.desk.last, c.line.0);
        let Some(c) = self.cables.iter_mut().filter(|c| c.has_work()).min_by_key(|c| next(c)) else { return false };
        self.desk.last = c.line.0;
        let Some(secure) = &mut c.secure else { return false };
        if !core::mem::replace(&mut secure.known, true) {
            return ask(c.line.0, match secure.how {
                How::Web => What::Open(&secure.host),
                How::Call => What::Call(&secure.host),
                How::Trust => What::Trust(&secure.host),
            });
        }
        let mut heard = Vec::new();
        while heard.len() < PIECE && secure.unread < UNREAD && let Some(News::Bytes(mut bytes, _)) = c.news.pop_front() {
            let rest = bytes.split_off(bytes.len().min(PIECE - heard.len()));
            if !rest.is_empty() {
                c.news.push_front(News::Bytes(rest, false));
            }
            heard.append(&mut bytes);
        }
        c.unread -= heard.len();
        let open = matches!(secure.stage, Stage::Open(_)) && c.out.len() < SEND;
        let say: Vec<u8> = secure.say.drain(..if open { secure.say.len().min(PIECE) } else { 0 }).collect();
        let finish = open && secure.say.is_empty() && secure.finish == Finish::Wanted;
        if finish {
            secure.finish = Finish::Said;
        }
        ask(c.line.0, What::Go { heard: &heard, say: &say, finish })
    }

    /// What it has answered. An error: it makes no sense, and `lose` is next.
    pub fn answered(&mut self, bytes: &[u8]) -> Result<(), Wrong> {
        let answer = Answer::read(bytes)?;
        if self.desk.asked != Some(answer.call) {
            return Err(Wrong::Damaged);
        }
        self.desk.asked = None;
        // Nobody may have the line any more.
        let Some(c) = self.cables.iter_mut().find(|c| c.line.0 == answer.call) else { return Ok(()) };
        let Some(secure) = c.secure.as_mut().filter(|s| !s.is_over()) else { return Ok(()) };
        c.out.extend(answer.send);
        if !answer.plain.is_empty() {
            secure.unread += answer.plain.len();
            secure.plain.push_back(answer.plain.to_vec());
        }
        secure.stage = match answer.stage {
            // Once it is open it stays that.
            Now::Opening => return if secure.stage == Stage::Opening { Ok(()) } else { Err(Wrong::Damaged) },
            Now::Open => Stage::Open(if let Kind::Tcp { to, .. } = c.kind { to } else { None }),
            Now::Ended => Stage::Ended(None),
            Now::Failed(why) if why.is_certificate() => Stage::Failed(Fault::Certificate(why.text().to_string())),
            Now::Failed(why) => Stage::Failed(Fault::Secure(why.text().to_string())),
        };
        Ok(())
    }

    /// The helper is gone, with everything that it knew, or (`all`) there is none, and nobody needs to wait for it.
    pub fn lose(&mut self, why: &str, all: bool) {
        (self.desk.asked, self.desk.closing) = (None, Vec::new());
        for c in &mut self.cables {
            if let Some(secure) = &mut c.secure
                && (core::mem::take(&mut secure.known) || all)
            {
                fail(c, Fault::Secure(why.to_string()));
            }
        }
    }
}

fn fail(c: &mut Cable, why: Fault) {
    if let Some(secure) = c.secure.as_mut().filter(|s| !s.is_over()) {
        secure.stage = Stage::Failed(why);
    }
}
