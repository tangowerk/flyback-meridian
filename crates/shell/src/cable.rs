//! A line to a server that speaks as one could type it: what is to go there waits here, and who says nothing for too long is left.

use crate::{
    net::{PIECE, SECOND, Wire, find},
    work::{Ctx, Res},
};
use alloc::{format, string::{String, ToString}, vec::Vec};
use luneo_beam_home::{News, SocketAddrV4, Stage, Way, is_outside};

/// So long until somebody is there, and without a word from there.
const OPEN_US: u64 = 30 * SECOND;
pub const SILENT_US: u64 = 60 * SECOND;

pub struct Cable {
    ctx: Ctx,
    wire: Wire,
    pub to: SocketAddrV4,
    /// As a person calls it.
    place: String,
    out: Vec<u8>,
    /// When something moved last, and how long nothing may.
    moved: u64,
    pub patience: u64,
    /// The other side has hung up, and all that it said was given.
    pub over: bool,
}

impl Cable {
    /// `secure`: with TLS, for exactly this name.
    pub async fn open(ctx: &Ctx, host: &str, port: u16, secure: bool) -> Res<Self> {
        let address = find(ctx, host).await.map_err(|why| if why.starts_with(host) { why } else { format!("{host}: {why}") })?;
        let to = SocketAddrV4::new(address, port);
        Self::on(ctx, host, to, if secure { Way::Private { to, host: host.into() } } else { Way::Tcp(to) }).await
    }

    pub async fn on(ctx: &Ctx, place: &str, to: SocketAddrV4, way: Way) -> Res<Self> {
        let says = |why: &str| format!("{place}: {why}");
        let wire = Wire::open(ctx, way).await.map_err(|why| says(&why))?;
        let until = ctx.port.borrow().now + OPEN_US;
        if !wire.is_open(until).await.map_err(|why| says(&why))? {
            return Err(says("no answer"));
        }
        let moved = ctx.port.borrow().now;
        Ok(Self { ctx: ctx.clone(), wire, to, place: place.into(), out: Vec::new(), moved, patience: SILENT_US, over: false })
    }

    pub fn send(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    /// Bytes that still have to go out.
    pub fn waiting(&self) -> usize {
        self.out.len()
    }

    /// Sends some; what came.
    pub async fn turn(&mut self) -> Res<Vec<u8>> {
        let (sent, news, stage) = self.wire.turn(self.out[..self.out.len().min(PIECE)].to_vec()).await;
        self.out.drain(..sent);
        let mut came = Vec::new();
        for news in news {
            if let News::Bytes(bytes, _) = news {
                came.extend(bytes);
            }
        }
        let now = self.ctx.port.borrow().now;
        if sent > 0 || !came.is_empty() {
            self.moved = now;
            return Ok(came);
        }
        match stage {
            Stage::Failed(why) => Err(self.says(&why.to_string())),
            Stage::Ended(_) => {
                self.over = true;
                Ok(came)
            }
            _ if now > self.moved + self.patience => Err(self.says("it says nothing any more")),
            _ => Ok(came),
        }
    }

    /// Nothing more goes there; what comes is still taken.
    pub async fn finish(&mut self) {
        self.wire.finish().await;
    }

    pub fn says(&self, why: &str) -> String {
        format!("{}: {why}", self.place)
    }
}

/// Whether it is somewhere out there, and not at home.
pub async fn is_away(ctx: &Ctx, to: SocketAddrV4) -> bool {
    let link = ctx.now(|w| w.net().link_now()).await;
    is_outside(*to.ip(), link.as_ref())
}
