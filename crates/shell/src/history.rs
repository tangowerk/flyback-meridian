//! The lines from before, kept on the card: whoever switches the device on again still has them.

use crate::{
    path,
    safe::Writer,
    text,
    work::{Ctx, Res},
};
use alloc::{string::String, vec::Vec};
use luneo_beam_home::Fault;

pub const FILE: &str = "/home/.history";
/// Larger than this it is written anew, with only the lines that are still known.
const LARGE: u64 = 32 << 10;
const PIECE: usize = 8 << 10;

/// Oldest first. `None`: there is no card, or it can't be read.
pub async fn load(ctx: Ctx) -> Option<Vec<String>> {
    let from = match size(&ctx, FILE).await {
        Ok(size) => size.unwrap_or(0).saturating_sub(2 * LARGE),
        Err(_) => return None,
    };
    let mut data = Vec::new();
    // Not after one that somebody makes longer all the time.
    while (data.len() as u64) < 3 * LARGE && size(&ctx, FILE).await.ok().flatten().is_some_and(|s| s > from + data.len() as u64) {
        let piece = ctx.read(FILE, from + data.len() as u64, PIECE).await.ok()?;
        if piece.is_empty() {
            break;
        }
        data.extend(piece);
    }
    let text = text::decode(&data);
    // The first line may be only the end of one.
    Some(text.lines().skip((from > 0) as usize).map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
}

/// `None`: there is none yet.
pub async fn size(ctx: &Ctx, file: &'static str) -> Result<Option<u64>, Fault> {
    match ctx.world(|w| w.entry(file)).await {
        Ok(e) => Ok(Some(e.size)),
        Err(Fault::NotFound | Fault::NotAFolder) => Ok(None),
        Err(why) => Err(why),
    }
}

/// Writes `new` behind the others. `all`: what is known, with the new ones.
pub async fn add(ctx: Ctx, new: String, all: String) -> Res<()> {
    let fault = |_| String::new();
    match size(&ctx, FILE).await.map_err(fault)? {
        None => {
            // A new card has no home yet. If there is one, or none can be made, the writing tells.
            let _ = ctx.make_folder(path::HOME).await;
            ctx.write(FILE, 0, new.into_bytes()).await
        }
        Some(size) if size > LARGE => {
            let mut writer = Writer::on(&ctx, FILE, true).await;
            let mut done = writer.write(all.into_bytes()).await;
            if done.is_ok() {
                done = writer.finish().await;
            }
            if done.is_err() {
                writer.give_up().await;
            }
            done.map_err(fault)
        }
        Some(size) => ctx.write(FILE, size, new.into_bytes()).await,
    }
}
