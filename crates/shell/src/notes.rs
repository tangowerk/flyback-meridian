//! Small lists that commands keep as texts of the user: they can be changed with `edit`, too.

use crate::{
    history, path,
    safe::Writer,
    text,
    work::{Ctx, Res, says},
};
use alloc::{format, string::String, vec::Vec};

/// Nobody's list is longer.
const LARGEST: u64 = 256 << 10;

/// `None`: there is none yet.
pub async fn load(ctx: &Ctx, file: &'static str) -> Res<Option<String>> {
    let Some(size) = history::size(ctx, file).await.map_err(|f| says(file, &f))? else { return Ok(None) };
    if size > LARGEST {
        return Err(format!("{} is too long", path::shown(file)));
    }
    let mut data = Vec::new();
    while (data.len() as u64) < size {
        let piece = ctx.read(file, data.len() as u64, 8 << 10).await?;
        if piece.is_empty() {
            break;
        }
        data.extend(piece);
    }
    Ok(Some(text::decode(&data)))
}

pub async fn save(ctx: &Ctx, file: &'static str, all: String) -> Res<()> {
    // A new card has no home yet. If none can be made the writing tells.
    let _ = ctx.make_folder(path::HOME).await;
    let mut writer = Writer::on(ctx, file, true).await;
    let mut done = writer.write(all.into_bytes()).await;
    if done.is_ok() {
        done = writer.finish().await;
    }
    if done.is_err() {
        writer.give_up().await;
    }
    done.map_err(|f| says(file, &f))
}
