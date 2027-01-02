//! Commands of Flyback that aren't in the kernel: `news`, `irc`, `gopher`, `gemini`, `ftp`, `finger`, `whois`, `art`, `get`, `ed`, `patch`, `cpio`, `ask`, `screen`, `press`, `part`, `hdimage`, `diff`, `bc`, `man` with the manual, text adventures, and what
//! `curl` and `wget` do with ftp://. All of them are
//! in one program, `/apps/commands.app` (crates/commands), that comes with the kernel as the helper for https does.
//!
//! Their code is the same as if they were built in: it has a `Ctx`, a `Port` and a `World`. `there` makes these for them inside of the program, and says with one call of
//! its own (`flyback_process::FLYBACK`) what is new; `here` is the shell's side of it. What goes to and fro is in `talk`.
//!
//! Such a program does what a command may do, without a question. So it has to be Flyback's own: the kernel knows its SHA-256, or a signed update has brought it. All
//! others never get to say a word here. And as it still reads what strangers send, nothing that it says is believed: `here` checks sizes and numbers.

pub(crate) mod here;
mod leave;
mod ways;
pub mod pack;
pub mod talk;
pub mod there;

use crate::work::{Ctx, Res};
pub(crate) use leave::{is_beams, leads, starts, stem};
use alloc::{string::String, vec::Vec};
use core::{future::poll_fn, task::Poll::{Pending, Ready}};
use flyback_home::{Ipv4Addr, SocketAddrV4};

/// The file's name in `/apps`, and what it is called in its head.
pub use flyback_package::COMMANDS as FILE;
/// Grows with every change of `talk`, or of what the commands expect of each other, and *with every mend of a hole* in one of them or here: the kernel also knows the sums
/// of files that older updates have brought, and one of those could be put back.
pub const VERSION: u32 = 24;
/// A story isn't a command of its own.
pub(crate) const STORY: &str = "story";

/// What only the shell itself can do for a command, with the whole screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Favour {
    /// A text to be written, as `edit` does it.
    Edit(String),
    /// Something that Flyback shows, or a game.
    Launch(String),
    /// After the person has said yes. `name`: as people call it. `login`: what they are to say there, if anything.
    Telnet { address: String, port: u16, name: String, login: String },
    /// `get` has put a file where it belongs that was here already.
    Placed(String),
    /// A link that a person has chosen in it.
    Open(String),
    /// What Stan proposes. Nothing of it happens without a person; the answer is `GOES` if something of it runs now.
    Offer(Plan),
    /// Runs a command that only looks, and tells what it said. The shell decides whether it is one.
    See(String),
    /// What Flyback itself knows of a command: what would be lost. For whoever has no screen, where `Offer` says it.
    Weigh(String),
    /// Looks for these words in the web, where the person has said. `TO_SEARCH` has the answer then.
    Search(String),
    /// He wants to read a page out there: its computer may be called then.
    Page(String),
    /// A disk is to be changed, with words that say how. The shell asks a person, twice, and then its blocks may be written until it is given back.
    Takes(u32, String),
    /// The same with an image, a file: once, and not at all as long as nothing is on it.
    Alters(String, String),
    /// Whether what a command is for is there. Otherwise: what is called like it.
    Check(String),
}

/// What is to be done, in this order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// A text that is to be written: where, and its words.
    pub file: Option<(String, String)>,
    pub lines: Vec<String>,
    /// He wants to know what came of it, and goes on then.
    pub more: bool,
    /// The person wants it done, and not only to know how.
    pub does: bool,
}

pub(crate) const GOES: &str = "goes";

/// `ask` opens these, and the shell a line to the computer that the person has named. Neither is an address that anybody has.
pub(crate) const TO_TALK: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 1);
pub(crate) const TO_MODELS: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 2);
pub(crate) const TO_SEARCH: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 3);

/// For commands: ends when the person is back.
pub(crate) async fn favour(ctx: &Ctx, what: Favour) -> Res<()> {
    asks(ctx, what).await.map(drop)
}

/// The same for what has words as its answer.
pub(crate) async fn asks(ctx: &Ctx, what: Favour) -> Res<String> {
    ctx.port.borrow_mut().favour = Some(what);
    poll_fn(|_| ctx.port.borrow_mut().favoured.take().map_or(Pending, Ready)).await
}
