//! Writes files so that an old one stays until the new one is whole: whenever the power goes or somebody stops it, one of them is there.

use crate::{
    path,
    work::{Ctx, Res, says},
};
use alloc::{format, string::String, vec::Vec};
use luneo_beam_home::Fault;

pub struct Writer {
    ctx: Ctx,
    /// Where it is to be in the end.
    to: String,
    /// Where it is written: beside an old one or its own place in the network, or there at once.
    path: String,
    at: u64,
    begun: bool,
}

impl Writer {
    /// `over`: there is a file already, and it makes way.
    pub async fn on(ctx: &Ctx, to: &str, over: bool) -> Self {
        let p = String::from(to);
        // A guest's disk takes a file in one piece, or leaves it as it was.
        let guests = ctx.now(move |w| w.guest().is_some_and(|g| path::inside(&p, &g.folder).is_some())).await;
        // What is lost on its way there stays, and mustn't look whole.
        let far = path::inside(to, crate::share::NET).is_some();
        let path = if (over || far) && !guests { beside(ctx, to) } else { to.into() };
        if !(over && guests) {
            ctx.port.borrow_mut().unfinished.push(path.clone());
        }
        Self { ctx: ctx.clone(), to: to.into(), path, at: 0, begun: false }
    }

    /// Beside its place as `name.part`, and behind the first `from` bytes that are there of it. If it isn't finished it stays, for the next time.
    pub async fn part(ctx: &Ctx, to: &str, over: bool, from: u64) -> Self {
        let mut writer = Self::on(ctx, to, over).await;
        // Not on a guest's disk, which can't have half a file.
        let p = String::from(to);
        if !ctx.now(move |w| w.guest().is_some_and(|g| path::inside(&p, &g.folder).is_some())).await {
            writer.forget();
            (writer.path, writer.at, writer.begun) = (format!("{to}.part"), from, from > 0);
            if from == 0 && ctx.look(&writer.path).await.is_ok_and(|f| f.is_some()) {
                let _ = ctx.remove(&writer.path).await;
            }
        }
        writer
    }

    pub async fn write(&mut self, data: Vec<u8>) -> Result<(), Fault> {
        let (p, at, len) = (self.path.clone(), self.at, data.len() as u64);
        self.begun = true;
        self.ctx.world(move |w| w.write(&p, at, &data)).await?;
        self.at += len;
        Ok(())
    }

    /// Where it is until `finish`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// All of it is written.
    pub async fn finish(&mut self) -> Result<(), Fault> {
        if !self.begun {
            self.write(Vec::new()).await?;
        }
        if self.path != self.to {
            // A disk stores in an order of its own: the new name mustn't be there before what it names.
            let p = self.path.clone();
            self.ctx.world(move |w| w.settle(&p)).await?;
            let (from, to) = (self.path.clone(), self.to.clone());
            self.ctx.world(move |w| w.replace(&from, &to)).await?;
        }
        self.forget();
        Ok(())
    }

    /// Takes away what there is of it.
    pub async fn give_up(&mut self) {
        if self.forget() && self.begun {
            let _ = self.ctx.remove(&self.path).await;
        }
    }

    fn forget(&self) -> bool {
        let all = &mut self.ctx.port.borrow_mut().unfinished;
        let n = all.len();
        all.retain(|p| *p != self.path);
        all.len() < n
    }
}

/// The name for the new one. Nobody else gives such names: what has it was left when the power went, and is written over.
fn beside(ctx: &Ctx, to: &str) -> String {
    let stem: String = path::name(to).chars().take(100).collect();
    let mut new = path::join(path::parent(to), &format!("{stem}.new~"));
    // The same line may write the same file twice.
    let all = &ctx.port.borrow().unfinished;
    let mut n = 1;
    while all.contains(&new) {
        n += 1;
        new = path::join(path::parent(to), &format!("{stem}.new{n}~"));
    }
    new
}

/// A [`Writer`] that puts small pieces together, so that a card gets large ones.
pub struct Pen {
    writer: Writer,
    piece: usize,
    data: Vec<u8>,
}

impl Pen {
    pub async fn on(ctx: &Ctx, to: &str, over: bool, piece: usize) -> Self {
        Self { writer: Writer::on(ctx, to, over).await, piece, data: Vec::new() }
    }

    pub async fn part(ctx: &Ctx, to: &str, over: bool, piece: usize, from: u64) -> Self {
        Self { writer: Writer::part(ctx, to, over, from).await, piece, data: Vec::new() }
    }

    /// Of a part, what is here of it stays; so many bytes.
    pub async fn keep(&mut self) -> u64 {
        if !self.data.is_empty() {
            let _ = self.store().await;
        }
        if self.writer.path.ends_with(".part") { self.writer.at } else {
            self.writer.give_up().await;
            0
        }
    }

    fn says(&self, fault: &Fault) -> String {
        says(&self.writer.to, fault)
    }

    pub async fn add(&mut self, mut data: &[u8]) -> Res<()> {
        while !data.is_empty() {
            let (now, rest) = data.split_at(data.len().min(self.piece - self.data.len()));
            self.data.extend_from_slice(now);
            data = rest;
            if self.data.len() == self.piece {
                self.store().await?;
            }
        }
        Ok(())
    }

    pub async fn zeros(&mut self, mut n: u64) -> Res<()> {
        while n > 0 {
            let len = n.min((self.piece - self.data.len()) as u64);
            self.data.resize(self.data.len() + len as usize, 0);
            n -= len;
            if self.data.len() == self.piece {
                self.store().await?;
            }
        }
        Ok(())
    }

    async fn store(&mut self) -> Res<()> {
        let data = core::mem::take(&mut self.data);
        self.writer.write(data).await.map_err(|f| self.says(&f))
    }

    pub async fn finish(&mut self) -> Res<()> {
        if !self.data.is_empty() {
            self.store().await?;
        }
        self.writer.finish().await.map_err(|f| self.says(&f))
    }

    pub async fn give_up(&mut self) {
        self.writer.give_up().await;
    }
}
