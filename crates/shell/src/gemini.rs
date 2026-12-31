//! The way to the servers of Gemini, for `gopher.rs`, which shows what comes. Nobody vouches for their certificates: the one that a server shows the first
//! time is kept, and another one later is only taken if somebody agrees.

use crate::{
    board::Board,
    cable::Cable,
    gopher::reach,
    notes,
    work::{Ctx, Res},
};
use alloc::{format, string::String, vec::Vec};
use core::future::Future;
use luneo_beam_classic::{gemini::{Head, join, with_answer}, gopher::Address};
use luneo_beam_home::{Way, places};

/// `host:port` and the fingerprint of its certificate, a line for each.
const FILE: &str = places::GEMINI;
const MOST_KNOWN: usize = 1000;
/// Bytes of a fingerprint.
const PRINT: usize = 32;
const MOST_WAYS: usize = 6;

/// A line on which a file comes.
pub struct Came {
    pub cable: Cable,
    pub outside: bool,
    /// Where it was in the end.
    pub at: Address,
    /// Like `text/gemini`.
    pub kind: String,
    /// What came of it already.
    pub first: Vec<u8>,
    /// Its certificate was never seen before.
    pub is_new: bool,
}

/// `None`: somebody didn't want to wait.
async fn wait<T>(board: &mut Option<&mut Board>, work: impl Future<Output = T>) -> Option<T> {
    match board {
        Some(board) => board.until(work).await,
        None => Some(work.await),
    }
}

/// Nothing was sent yet when the fingerprint is here.
async fn meet(ctx: &Ctx, a: &Address, from: Option<bool>) -> Res<(Cable, bool, String)> {
    let (to, outside) = reach(ctx, a, from).await?;
    let mut cable = Cable::on(ctx, &a.place(), to, Way::Trust { to, host: a.host.clone() }).await?;
    let mut print = Vec::new();
    while print.len() < PRINT && !cable.over {
        print.extend(cable.turn().await?);
    }
    if print.len() != PRINT {
        return Err(cable.says("it doesn't speak Gemini"));
    }
    Ok((cable, outside, print.iter().map(|b| format!("{b:02x}")).collect()))
}

async fn answer(cable: &mut Cable, a: &Address) -> Res<(Head, Vec<u8>)> {
    cable.send(&a.request().ok_or("that is no address")?);
    let mut data = Vec::new();
    loop {
        if let Some((head, n)) = Head::read(&data).map_err(|why| cable.says(why))? {
            return Ok((head, data.split_off(n)));
        }
        if cable.over {
            return Err(cable.says("it hangs up without an answer"));
        }
        data.extend(cable.turn().await?);
    }
}

/// Goes there, and on to wherever it is led. Without a board nobody can be asked. `None`: somebody has said no.
pub async fn travel(ctx: &Ctx, mut a: Address, mut from: Option<bool>, mut board: Option<&mut Board>) -> Res<Option<Came>> {
    let mut is_new = false;
    for _ in 0..MOST_WAYS {
        let Some(met) = wait(&mut board, meet(ctx, &a, from)).await else { return Ok(None) };
        let (mut cable, outside, print) = met?;
        let known = notes::load(ctx, FILE).await?.unwrap_or_default();
        let place = format!("{}:{}", a.host, a.port);
        let is_it = |line: &&str| line.split(' ').next() == Some(&place);
        let before = known.lines().rfind(is_it).map(|l| l[place.len()..].trim());
        if before != Some(&print) {
            if before.is_some() {
                let why = format!("{} shows another certificate than the last time. Its owner may have made a new one, or somebody else answers in its place", a.place());
                let Some(board) = &mut board else { return Err(format!("{why}. gemini on the screen asks whether to take it")) };
                if board.choose("Is it still the same?", &format!("{why}."), &["Not now", "Take the new one"]).await != Some(1) {
                    return Ok(None);
                }
            }
            let mut all: Vec<&str> = known.lines().filter(|l| !is_it(l)).collect();
            let line = format!("{place} {print}");
            all.push(&line);
            let all = all[all.len().saturating_sub(MOST_KNOWN)..].join("\n") + "\n";
            notes::save(ctx, FILE, all).await?;
            is_new = before.is_none();
            if !is_new {
                // It won't have waited for that.
                continue;
            }
        }
        let Some(said) = wait(&mut board, answer(&mut cable, &a)).await else { return Ok(None) };
        let (head, first) = said?;
        match (head.code / 10, &mut board) {
            (1, Some(board)) => {
                let question = if head.meta.is_empty() { "It asks:" } else { &head.meta };
                let Some(words) = board.ask(question, "", head.code == 11).await else { return Ok(None) };
                a = with_answer(&a, &words).ok_or("that is too long")?;
            }
            (1, None) => return Err(cable.says(&format!("it asks: {}. The answer goes behind the address and a ?", head.meta))),
            (2, _) => return Ok(Some(Came { cable, outside, at: a, kind: head.kind(), first, is_new })),
            (3, _) => {
                a = join(&a, &head.meta).filter(|a| a.gemini).ok_or_else(|| cable.says(&format!("it leads to {}, and that isn't in Gemini", head.meta)))?;
                from = Some(outside);
            }
            (6, _) => return Err(cable.says("it wants a certificate of yours, and Beam has none")),
            _ => return Err(cable.says(&format!("{} {}", head.code, head.meta))),
        }
    }
    Err(format!("{}: it leads in circles", a.place()))
}
