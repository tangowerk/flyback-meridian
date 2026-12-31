//! Where a program writes besides what it says: a file, or a command that takes its words out of a pipe. Both go on whenever enough has come together.

use crate::{
    more::Mouth,
    streams::{self, Batch, Input, Step, Stream},
    work::{Ctx, Res},
};
use alloc::{boxed::Box, rc::Rc, string::String, vec::Vec};
use core::{cell::RefCell, future::{Future, poll_fn}, mem::take, pin::Pin, task::Poll};

/// Bytes that wait.
const PIECE: usize = 8 << 10;

pub type Going = Pin<Box<dyn Future<Output = Res<i32>>>>;
/// Runs a line of the shell with what it reads and where it speaks, and tells its code.
pub type Runs = Rc<dyn Fn(String, Input, Mouth) -> Going>;

/// What a command needs that has a shell inside.
#[derive(Clone)]
pub struct Inner {
    pub runs: Runs,
    /// `NAME=value`
    pub exported: Vec<String>,
}

/// The bytes, and whether more come.
type Fed = Rc<RefCell<(Vec<u8>, bool)>>;

struct Feed(Fed);

impl Stream for Feed {
    fn next(&mut self) -> Step<'_> {
        Box::pin(poll_fn(|_| {
            let (bytes, more) = &mut *self.0.borrow_mut();
            match bytes.is_empty() {
                true if *more => Poll::Pending,
                true => Poll::Ready(Ok(None)),
                false => Poll::Ready(Ok(Some(Batch::Bytes(take(bytes))))),
            }
        }))
    }
}

pub struct Outlet {
    fed: Fed,
    going: Option<Going>,
    code: i32,
}

impl Outlet {
    fn on(make: impl FnOnce(Input) -> Going) -> Self {
        let fed = Fed::new(RefCell::new((Vec::new(), true)));
        Self { going: Some(make(Box::new(Feed(fed.clone())))), fed, code: 0 }
    }

    pub fn file(ctx: &Ctx, name: String, append: bool) -> Self {
        let ctx = ctx.clone();
        Self::on(|input| Box::pin(async move { streams::store(&ctx, input, &name, append).await.map(|()| 0) }))
    }

    pub fn command(runs: &Runs, line: String, mouth: Mouth) -> Self {
        Self::on(|input| runs(line, input, mouth))
    }

    pub async fn add(&mut self, some: &[u8]) -> Res<()> {
        self.fed.borrow_mut().0.extend_from_slice(some);
        poll_fn(|cx| {
            let Some(going) = &mut self.going else {
                // Whoever has ended takes no more.
                self.fed.borrow_mut().0.clear();
                return Poll::Ready(Ok(()));
            };
            if self.fed.borrow().0.len() < PIECE {
                return Poll::Ready(Ok(()));
            }
            let Poll::Ready(code) = going.as_mut().poll(cx) else { return if self.fed.borrow().0.len() < PIECE { Poll::Ready(Ok(())) } else { Poll::Pending } };
            self.going = None;
            self.code = code?;
            Poll::Ready(Ok(()))
        })
        .await
    }

    /// Nothing more comes. Gives the code of the command.
    pub async fn end(mut self) -> Res<i32> {
        self.fed.borrow_mut().1 = false;
        match self.going.take() {
            Some(going) => going.await,
            None => Ok(self.code),
        }
    }
}
