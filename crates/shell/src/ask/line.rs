//! The line to the computer with the model. The shell opens it, as only it knows where that is, and writes the first words of the question with the key in it.

use crate::{
    cable::Cable,
    errand::{TO_MODELS, TO_SEARCH, TO_TALK, talk::About},
    net::SECOND,
    work::{Ctx, Res, idle},
};
use alloc::{format, string::{String, ToString}, vec::Vec};
use flyback_home::{SocketAddrV4, Way};
use flyback_web::{Answer, Hit, Reader, hits, models as names, question};

/// A large model may have to be loaded from a disk first.
const FIRST_US: u64 = 180 * SECOND;
const THEN_US: u64 = 60 * SECOND;
/// Of an answer that isn't a talk.
const MOST: usize = 256 << 10;
/// Of a search.
const HITS: usize = 8;

/// Without a word for so long it says how long it has been.
const LONG: u64 = 3;
/// One that thinks aloud although nobody wants that gets so many times the room, once.
const ROOMIER: usize = 5;

/// What he is at while nobody hears anything, and since when.
#[derive(Clone, Copy)]
pub struct Waits {
    pub what: &'static str,
    pub since: u64,
}

impl Waits {
    /// The line that stands there until he speaks. `None`: it does already. `said`: the seconds in it.
    fn line(&self, now: u64, said: &mut Option<u64>) -> Option<String> {
        let seconds = now.saturating_sub(self.since) / 1_000_000;
        let seconds = if seconds < LONG { 0 } else { seconds };
        if said.replace(seconds) == Some(seconds) {
            return None;
        }
        Some(if seconds == 0 { self.what.into() } else { format!("{}  {seconds} s", self.what) })
    }
}

pub enum Heard {
    All,
    /// It had no more room: the last line may end in the middle.
    Cut,
    /// Somebody has pressed Escape.
    Left,
}

async fn open(ctx: &Ctx, about: &About, to: SocketAddrV4) -> Res<Cable> {
    let mut cable = Cable::on(ctx, &about.place, to, Way::Tcp(to)).await.map_err(|why| {
        // The shell's own words say more.
        if why.contains("ask setup") { why } else { format!("{why}. Is that computer on, and does the model run there? ask setup leads to another one") }
    })?;
    cable.patience = FIRST_US;
    Ok(cable)
}

fn left(ctx: &Ctx) -> bool {
    ctx.port.borrow().escape == Some(true)
}

/// Puts a question. What is said comes as it is said, and `says` tells whether the person sees something of it now. `tokens`: words of it, by and large. `picture`: goes
/// along, until a model says that it takes none.
pub async fn ask(ctx: &Ctx, about: &About, talk: &[(&str, String)], picture: &mut Option<String>, mut tokens: usize, waits: Waits, mut says: impl FnMut(&str) -> bool) -> Res<Heard> {
    let talk: Vec<(&str, &str)> = talk.iter().map(|(who, words)| (*who, words.as_str())).collect();
    let mut model = about.model.clone();
    if model.is_empty() {
        model = models(ctx, about).await?.into_iter().next().unwrap_or_default();
    }
    let (mut plain, mut is_roomy) = (false, false);
    let (mut stands, mut is_seen) = (None, false);
    loop {
        let mut has_spoken = false;
        let body = question(&model, &talk, picture.as_deref(), tokens, plain);
        let mut cable = open(ctx, about, TO_TALK).await?;
        cable.send(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
        let (mut http, mut answer, mut body, mut words) = (Reader::default(), Answer::default(), Vec::new(), String::new());
        loop {
            if left(ctx) {
                return Ok(Heard::Left);
            }
            let now = ctx.port.borrow().now;
            if !is_seen && let Some(line) = waits.line(now, &mut stands) {
                ctx.status(line);
            }
            let came = cable.turn().await?;
            http.feed(&came, &mut body).map_err(|why| cable.says(why))?;
            let status = http.head.as_ref().map(|h| h.status);
            let is_over = http.is_done() || cable.over;
            if status == Some(200) {
                answer.feed(&core::mem::take(&mut body), &mut words).map_err(|why| cable.says(&why))?;
                if is_over && (http.is_done() || http.end()) || answer.is_full() {
                    answer.end(&mut words).map_err(|why| cable.says(&why))?;
                }
                if !words.is_empty() {
                    cable.patience = THEN_US;
                    has_spoken |= !words.trim().is_empty();
                    is_seen |= says(&core::mem::take(&mut words));
                }
                if answer.is_done {
                    // All of it went into thoughts.
                    if answer.is_cut && !has_spoken && !is_roomy {
                        (tokens, is_roomy) = (tokens * ROOMIER, true);
                        break;
                    }
                    return Ok(if answer.is_cut { Heard::Cut } else { Heard::All });
                }
                if is_over {
                    return Err(cable.says("it hung up in the middle of it"));
                }
            } else if is_over || body.len() > MOST {
                match status {
                    // Some don't even say that they take no pictures.
                    None if picture.take().is_some() => break,
                    None => return Err(cable.says("it hung up without an answer. Is that the computer with the model? ask setup leads to another one")),
                    Some(400 | 404 | 413 | 415 | 422 | 500 | 501) if picture.take().is_some() => break,
                    // It doesn't know what only some of them do.
                    Some(400 | 422) if !plain => {
                        plain = true;
                        break;
                    }
                    Some(status) => return Err(cable.says(&refused(status, &body))),
                }
            }
            if came.is_empty() {
                idle().await;
            }
        }
    }
}

fn refused(status: u16, body: &[u8]) -> String {
    let why = Answer::why_not(body);
    let more = if why.is_empty() { String::new() } else { format!(" ({why})") };
    match status {
        401 | 403 => format!("it wants another key{more}. ask setup key takes a new one"),
        404 => format!("there is no such model, or no talk at this address{more}. ask setup model shows what it has"),
        429 | 503 => format!("it has too much to do, or still loads the model{more}. Try it again in a minute"),
        300..=399 => "it leads somewhere else, and nobody goes there with the key. ask setup address takes the right one".to_string(),
        _ => format!("it says no, {status}{more}"),
    }
}

/// An answer as a whole; `None`: somebody has pressed Escape.
async fn whole(ctx: &Ctx, cable: &mut Cable) -> Res<Option<(Option<u16>, Vec<u8>)>> {
    let (mut http, mut body) = (Reader::default(), Vec::new());
    loop {
        if left(ctx) {
            return Ok(None);
        }
        let came = cable.turn().await?;
        http.feed(&came, &mut body).map_err(|why| cable.says(why))?;
        if http.is_done() || cable.over {
            break;
        }
        if body.len() > MOST {
            return Err(cable.says("it says far too much"));
        }
        if came.is_empty() {
            idle().await;
        }
    }
    Ok(Some((http.head.map(|h| h.status), body)))
}

/// What the web has for the words that the shell has been told.
pub async fn search(ctx: &Ctx) -> Res<Vec<Hit>> {
    let mut cable = Cable::on(ctx, "the search", TO_SEARCH, Way::Tcp(TO_SEARCH)).await?;
    cable.patience = THEN_US;
    let Some((status, body)) = whole(ctx, &mut cable).await? else { return Ok(Vec::new()) };
    match status {
        Some(200) => hits(&body, HITS).ok_or_else(|| cable.says("that is no answer of a search. A SearXNG has to have json among its formats")),
        Some(403) => Err(cable.says("it says no. A SearXNG has to have json among its formats, and another service may want a key that may search")),
        Some(status) => Err(cable.says(&format!("it says no, {status}"))),
        None => Err(cable.says("it hung up without an answer")),
    }
}

/// What the server has.
pub async fn models(ctx: &Ctx, about: &About) -> Res<Vec<String>> {
    ctx.status(format!("asking {} what it has", about.place));
    let mut cable = open(ctx, about, TO_MODELS).await?;
    cable.send(b"\r\n");
    let Some((status, body)) = whole(ctx, &mut cable).await? else { return Ok(Vec::new()) };
    match status {
        Some(200) => match names(&body) {
            Some(all) if !all.is_empty() => Ok(all),
            _ => Err(cable.says("it doesn't say which models it has. ask setup model NAME sets one")),
        },
        Some(status) => Err(cable.says(&refused(status, &body))),
        None => Err(cable.says("it hung up without an answer")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_lives() {
        let (waits, mut said) = (Waits { what: "Stan thinks", since: 5_000_000 }, None);
        let all: Vec<String> = (50..95).filter_map(|n| waits.line(n * 100_000, &mut said)).collect();
        assert_eq!(all, ["Stan thinks", "Stan thinks  3 s", "Stan thinks  4 s"]);
    }
}
