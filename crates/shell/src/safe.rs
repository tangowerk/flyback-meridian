//! Writes files so that an old one stays until the new one is whole: whenever the power goes or somebody stops it, one of them is there.

use crate::{
    path,
    work::{Ctx, Res, says},
};
use alloc::{format, rc::Rc, string::String, vec::Vec};
use core::{
    cell::Cell,
    future::poll_fn,
    task::Poll::{Pending, Ready},
};
use flyback_home::Fault;

/// A file that somebody writes, as long as it is held. Two who begin it anew would each write into what the other has, so the second one hears of it;
/// those who write behind its end share that.
pub struct End {
    path: String,
    /// For more than one.
    shared: bool,
    at: Cell<u64>,
    busy: Cell<bool>,
}

impl End {
    fn of(ctx: &Ctx, path: &str, at: u64, shared: bool) -> Result<Rc<Self>, Fault> {
        let writes = &mut ctx.port.borrow_mut().writes;
        writes.retain(|w| w.strong_count() > 0);
        match writes.iter().filter_map(|w| w.upgrade()).find(|e| path::same(&e.path, path)) {
            Some(end) if shared && end.shared => Ok(end),
            Some(_) => Err(Fault::Other("is being written by the same line".into())),
            None => {
                let end = Rc::new(Self { path: path.into(), shared, at: Cell::new(at), busy: Cell::new(false) });
                writes.push(Rc::downgrade(&end));
                Ok(end)
            }
        }
    }
}

/// Whether somebody in this line writes it now.
pub fn is_written(ctx: &Ctx, path: &str) -> bool {
    ctx.port.borrow().writes.iter().filter_map(|w| w.upgrade()).any(|e| path::same(&e.path, path))
}

/// One after the other: free again when it was written, also if nobody waits for that any more.
struct Turn(Rc<End>);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.busy.set(false);
    }
}

/// Writes behind the end of a file, wherever that is by then.
pub struct Behind {
    ctx: Ctx,
    end: Rc<End>,
    /// There was no such file: it goes away again if nothing comes of it.
    new: bool,
    begun: bool,
}

impl Behind {
    /// `size`: how long it is, if nobody else writes there; `None`: there is none yet.
    pub fn on(ctx: &Ctx, path: &str, size: Option<u64>) -> Result<Self, Fault> {
        let end = End::of(ctx, path, size.unwrap_or(0), true)?;
        if size.is_none() {
            ctx.port.borrow_mut().unfinished.push(end.path.clone());
        }
        Ok(Self { ctx: ctx.clone(), end, new: size.is_none(), begun: false })
    }

    /// All of it is written.
    pub async fn finish(&mut self) -> Result<(), Fault> {
        if self.new && !self.begun {
            self.write(Vec::new()).await?;
        }
        self.forget();
        Ok(())
    }

    /// Takes away what there is of a new one, unless somebody else has written there, too.
    pub async fn give_up(&mut self) {
        if core::mem::take(&mut self.new) {
            self.forget();
            if self.begun && Rc::strong_count(&self.end) == 1 {
                let _ = self.ctx.remove(&self.end.path).await;
            }
        }
    }

    fn forget(&mut self) {
        let all = &mut self.ctx.port.borrow_mut().unfinished;
        if let Some(i) = all.iter().position(|p| *p == self.end.path) {
            all.remove(i);
        }
    }

    pub async fn write(&mut self, data: Vec<u8>) -> Result<(), Fault> {
        self.begun = true;
        poll_fn(|_| if self.end.busy.replace(true) { Pending } else { Ready(()) }).await;
        let turn = Turn(self.end.clone());
        self.ctx.world(move |w| {
            let end = &turn.0;
            w.write(&end.path, end.at.get(), &data).map_ok(|()| end.at.set(end.at.get() + data.len() as u64))
        }).await
    }
}

pub struct Writer {
    ctx: Ctx,
    /// Where it is to be in the end.
    to: String,
    /// Where it is written: beside an old one or its own place in the network, or there at once.
    path: String,
    /// There is an old one.
    over: bool,
    at: u64,
    begun: bool,
    /// `Err`: somebody else writes it. `None`: it is done.
    end: Option<Result<Rc<End>, Fault>>,
}

impl Writer {
    /// `over`: there is a file already, and it makes way.
    pub async fn on(ctx: &Ctx, to: &str, over: bool) -> Self {
        let end = End::of(ctx, to, 0, false);
        let p = String::from(to);
        // A guest's disk takes a file in one piece, or leaves it as it was.
        let guests = ctx.now(move |w| w.guest_at().is_some_and(|folder| path::inside(&p, &folder).is_some())).await;
        let path = if (over || is_far(to)) && !guests { beside(ctx, to) } else { to.into() };
        if !(over && guests) && end.is_ok() {
            ctx.port.borrow_mut().unfinished.push(path.clone());
        }
        Self { ctx: ctx.clone(), to: to.into(), path, over, at: 0, begun: false, end: Some(end) }
    }

    /// Beside its place as `name.part`, and behind the first `from` bytes that are there of it. If it isn't finished it stays, for the next time.
    pub async fn part(ctx: &Ctx, to: &str, over: bool, from: u64) -> Self {
        let mut writer = Self::on(ctx, to, over).await;
        // Not on a guest's disk, which can't have half a file.
        let p = String::from(to);
        if !ctx.now(move |w| w.guest_at().is_some_and(|folder| path::inside(&p, &folder).is_some())).await {
            writer.forget();
            (writer.path, writer.at, writer.begun) = (format!("{to}.part"), from, from > 0);
            if from == 0 && ctx.look(&writer.path).await.is_ok_and(|f| f.is_some()) {
                let _ = ctx.remove(&writer.path).await;
            }
        }
        writer
    }

    pub async fn write(&mut self, data: Vec<u8>) -> Result<(), Fault> {
        if let Some(Err(why)) = &self.end {
            return Err(why.clone());
        }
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
            let (from, to) = (self.path.clone(), self.to.clone());
            // In the network a new one only needs its name when it has come there whole. Storing it takes the server's disk a second, if that is busy.
            let done = if self.over { Err(Fault::Exists) } else { self.ctx.world(move |w| w.rename(&from, &to)).await };
            match done {
                Err(Fault::Exists) => {
                    // A disk stores in an order of its own: the new name mustn't be there before what it names.
                    let p = self.path.clone();
                    self.ctx.world(move |w| w.settle(&p)).await?;
                    let (from, to) = (self.path.clone(), self.to.clone());
                    self.ctx.world(move |w| w.replace(&from, &to)).await?;
                }
                done => done?,
            }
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

    fn forget(&mut self) -> bool {
        let all = &mut self.ctx.port.borrow_mut().unfinished;
        self.end = None;
        let n = all.len();
        all.retain(|p| *p != self.path);
        all.len() < n
    }
}

/// In the network: what is lost on its way there stays, and mustn't look whole.
pub fn is_far(path: &str) -> bool {
    path::inside(path, crate::share::NET).is_some()
}

/// Letters of the old name in the new one: no disk takes any length.
const STEM: usize = 100;

/// The name for the new one. Nobody else gives such names: what has it was left when the power went, and is written over.
fn beside(ctx: &Ctx, to: &str) -> String {
    let stem: String = path::name(to).chars().take(STEM).collect();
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

/// Whether somebody writes `to` in a file of this name, until it is whole.
pub(crate) fn is_beside(name: &str, to: &str) -> bool {
    let stem = to.char_indices().nth(STEM).map_or(to, |(i, _)| &to[..i]);
    path::behind(name, stem).is_some_and(is_end_of_new)
}

/// Whether it is any such name.
pub(crate) fn is_new(name: &str) -> bool {
    name.rfind(".new").is_some_and(|i| is_end_of_new(&name[i..]))
}

fn is_end_of_new(text: &str) -> bool {
    text.strip_prefix(".new").and_then(|n| n.strip_suffix('~')).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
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

    /// All of it is there, but doesn't have its name yet. Gives the one that it has until `finish`.
    pub async fn close(&mut self) -> Res<&str> {
        if !self.data.is_empty() || !self.writer.begun {
            self.store().await?;
        }
        Ok(&self.writer.path)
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
