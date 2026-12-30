//! What the radio does all day: it waits for devices that are known, connects them and passes on what they report.

use crate::attributes::Input;
use crate::desk::{Desk, Found, News, Wish, first};
use crate::link::Peer;
use crate::pairing::Bond;
use crate::radio::{Error, LINES, Radio, Wire};
use crate::scan::{Kind, LE_EVENT, LE_REPORT, LE_SCAN, LE_SCAN_HOW, name};
use alloc::{boxed::Box, rc::Rc, string::String, vec::Vec};
use core::{cell::RefCell, future::Future, pin::Pin};

/// After the chip has failed.
const AGAIN_US: u64 = 10_000_000;
/// How long a device that called may take to answer.
const PATIENCE_US: u64 = 3_000_000;
/// One that couldn't be connected isn't tried again before.
const SULK_US: u64 = 5_000_000;
/// It called and then didn't answer: those that are paired with a computer that is on go back to that one.
const ELSEWHERE: &str = "it doesn't answer. Is it connected to another computer? Hold its small button until the light blinks fast, then choose it at once";
/// Devices at once: as many as there are players.
const LINKS: usize = 4;
const FOUND: usize = 32;

/// How the radio listens.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ears {
    Closed,
    /// For those that are known.
    Quiet,
    /// Everybody is asked for a name.
    Asking,
}

struct Servant {
    radio: Radio,
    us: Peer,
    ears: Ears,
    /// Until then somebody looks at what is around.
    look: u64,
    /// The last that failed, and until when.
    sulks: Option<(Peer, u64)>,
}

/// Everything about the radio, from its start on. It never ends. Boxed, wire and flow: nothing here may depend on a type of the kernel's, or all of it
/// is compiled there, for speed, and is twice as large.
pub fn run(wire: Box<dyn Wire>, patch: Vec<u8>, address: [u8; 6], desk: Rc<RefCell<Desk>>) -> Pin<Box<dyn Future<Output = ()>>> {
    let radio = Radio::new(wire, desk.clone());
    let mut backwards = address;
    backwards.reverse();
    let mut servant = Servant { radio, us: Peer { random: false, address: backwards }, ears: Ears::Closed, look: 0, sulks: None };
    Box::pin(async move {
        loop {
            let Err(why) = servant.work(&patch, address).await;
            servant.close_all();
            desk.borrow_mut().tell(News::Failed(why));
            servant.radio.wire.power(false);
            servant.radio.pause(AGAIN_US).await;
        }
    })
}

/// What goes wrong with one device is no reason to begin anew.
fn mild<T>(result: Result<T, Error>) -> Result<Result<T, Error>, Error> {
    match result {
        Err(why @ (Error::Silent(_) | Error::Broken(_))) => Err(why),
        other => Ok(other),
    }
}

impl Servant {
    async fn work(&mut self, patch: &[u8], address: [u8; 6]) -> Result<core::convert::Infallible, Error> {
        let about = crate::start(&mut self.radio, patch, address).await?;
        (self.ears, self.look) = (Ears::Closed, 0);
        self.radio.desk.borrow_mut().tell(News::Ready(about));
        self.radio.lines = LINES;
        loop {
            self.bury();
            self.radio.answer_signals().await?;
            self.answer_questions().await;
            self.send_messages().await;
            let wish = self.radio.desk.borrow_mut().wish.take();
            match wish {
                Some(Wish::Look(seconds)) => {
                    self.radio.desk.borrow_mut().found.clear();
                    self.radio.lines = LINES;
                    self.look = self.radio.wire.now() + u64::from(seconds) * 1_000_000;
                }
                Some(Wish::Pair(place)) => {
                    let found = self.radio.desk.borrow().found.get(place).map(|f| (f.peer, f.name.clone()));
                    if let Some((peer, title)) = found {
                        self.look = 0;
                        self.listen(Ears::Closed).await?;
                        if let Err(why) = mild(self.meet(peer, title).await)? {
                            self.radio.desk.borrow_mut().tell(News::NotPaired(why));
                        }
                    }
                }
                Some(Wish::Forget(place)) => {
                    let forgotten = self.forget(place);
                    if let Some(handle) = self.radio.links.iter().find(|l| l.peer.is_some() && l.peer == forgotten).map(|l| l.handle) {
                        self.close(handle).await?;
                    }
                }
                #[cfg(feature = "count")]
                Some(Wish::Count(seconds)) => {
                    self.listen(Ears::Closed).await?;
                    let mut can = Vec::new();
                    // Version, commands, features (also of LE), and the longest packets of LE.
                    for question in [0x1001, 0x1002, 0x1003, 0x2003, 0x202F] {
                        can.push((question, mild(self.radio.command(question, &[]).await)?.unwrap_or_default()));
                    }
                    self.radio.desk.borrow_mut().tell(News::Can(can));
                    let around = mild(crate::scan(&mut self.radio, seconds).await)?;
                    self.radio.desk.borrow_mut().tell(News::Counted(around));
                }
                #[cfg(feature = "count")]
                Some(Wish::Drill(times)) => {
                    let text = crate::start::drill(&mut self.radio, times, patch, address).await;
                    self.radio.desk.borrow_mut().tell(News::Drilled(text));
                    crate::start(&mut self.radio, patch, address).await?;
                    self.ears = Ears::Closed;
                }
                None => {}
            }

            let waits = self.radio.links.len() < LINKS && self.radio.desk.borrow().bonds.iter().any(|b| !self.radio.links.iter().any(|l| l.peer == Some(b.peer)));
            let ears = if self.radio.wire.now() < self.look { Ears::Asking } else if waits { Ears::Quiet } else { Ears::Closed };
            self.listen(ears).await?;
            // Not a whole turn without a look at the rest.
            let Some(call) = self.radio.event(&|code, _| code == LE_EVENT).and_then(|data| Call::read(&data)) else {
                self.radio.turn().await;
                continue;
            };
            if ears == Ears::Asking {
                self.note(&call);
            }
            if let Some(bond) = self.known(&call).await? {
                self.listen(Ears::Closed).await?;
                if mild(self.greet(call.peer, &bond).await)?.is_err() {
                    self.sulks = Some((call.peer, self.radio.wire.now() + SULK_US));
                }
            }
        }
    }

    async fn listen(&mut self, ears: Ears) -> Result<(), Error> {
        if ears == self.ears {
            return Ok(());
        }
        if self.ears == Ears::Asking {
            let count = |kind| self.radio.desk.borrow().found.iter().filter(|f| f.kind == kind).count();
            let (pads, inputs, others) = (count(Kind::Pad), count(Kind::Input), count(Kind::Other));
            self.radio.say(format_args!("heard: {pads} controllers, {inputs} other inputs, {others} others"));
        }
        if self.ears != Ears::Closed {
            self.radio.command(LE_SCAN, &[0, 0]).await?;
        }
        self.ears = Ears::Closed;
        if ears != Ears::Closed {
            // 30 of 100 ms: the rest of the time is for those that are connected.
            // Each call again, not only the first: a device that is known may have been out of reach.
            self.radio.commands(&[(LE_SCAN_HOW, &[(ears == Ears::Asking) as u8, 0xA0, 0, 0x30, 0, 0, 0]), (LE_SCAN, &[1, 0])]).await?;
            self.ears = ears;
        }
        Ok(())
    }

    /// The device that calls, if it is known, not in use, and wants to be connected.
    async fn known(&mut self, call: &Call) -> Result<Option<Bond>, Error> {
        if !call.connects || self.radio.links.len() >= LINKS || self.sulks.is_some_and(|(peer, until)| peer == call.peer && self.radio.wire.now() < until) {
            return Ok(None);
        }
        let bonds = self.radio.desk.borrow().bonds.clone();
        for bond in bonds {
            if !self.radio.links.iter().any(|l| l.peer == Some(bond.peer)) && bond.is(call.peer) {
                return Ok(Some(bond));
            }
        }
        Ok(None)
    }

    fn note(&self, call: &Call) {
        let mut desk = self.radio.desk.borrow_mut();
        let found = &mut desk.found;
        let is_new = match found.iter_mut().find(|f| f.peer == call.peer) {
            Some(f) => {
                f.strength = call.strength;
                let before = (f.kind, f.name.len());
                if f.kind == Kind::Other || f.kind == Kind::Input && call.kind != Kind::Other {
                    f.kind = call.kind;
                }
                if !call.name.is_empty() {
                    f.name.clone_from(&call.name);
                }
                before != (f.kind, f.name.len())
            }
            None => {
                let has_room = call.connects && found.len() < FOUND;
                if has_room {
                    found.push(Found { peer: call.peer, kind: call.kind, name: call.name.clone(), strength: call.strength });
                }
                has_room
            }
        };
        if is_new {
            desk.tell(News::Found);
        }
    }

    /// Connects a device that is known.
    async fn greet(&mut self, peer: Peer, bond: &Bond) -> Result<(), Error> {
        let handle = self.radio.connect(peer, PATIENCE_US).await?.ok_or(Error::Gone)?;
        let result = match self.radio.encrypt(handle, &bond.key, &bond.name).await {
            Ok(true) => self.use_it(handle, bond.peer).await,
            Ok(false) => Err(Error::Pairing("it doesn't know the key any more")),
            Err(why) => Err(why),
        };
        self.or_close(handle, result).await
    }

    /// Pairs a new one.
    async fn meet(&mut self, peer: Peer, title: String) -> Result<(), Error> {
        let handle = self.radio.connect(peer, PATIENCE_US).await?.ok_or(Error::Pairing(ELSEWHERE))?;
        let result = match self.radio.pair(handle, self.us, peer).await {
            Ok(bond) => {
                let peer = bond.peer;
                self.remember(Bond { title, ..bond });
                self.use_it(handle, peer).await
            }
            Err(why) => Err(why),
        };
        self.or_close(handle, result).await
    }

    fn remember(&self, bond: Bond) {
        let mut desk = self.radio.desk.borrow_mut();
        desk.bonds.retain(|b| b.peer != bond.peer);
        desk.bonds.push(bond);
        desk.tell(News::Bonds);
    }

    fn forget(&self, place: usize) -> Option<Peer> {
        let mut desk = self.radio.desk.borrow_mut();
        let bond = (place < desk.bonds.len()).then(|| desk.bonds.remove(place))?;
        desk.tell(News::Bonds);
        Some(bond.peer)
    }

    async fn or_close(&mut self, handle: u16, result: Result<(), Error>) -> Result<(), Error> {
        if result.is_err() {
            self.radio.disconnect(handle).await?;
        }
        result
    }

    async fn use_it(&mut self, handle: u16, peer: Peer) -> Result<(), Error> {
        let input: Input = self.radio.learn(handle).await?;
        if input.reports.is_empty() {
            return Err(Error::Pairing("it has no reports"));
        }
        let link = self.radio.links.iter_mut().find(|l| l.handle == handle).ok_or(Error::Gone)?;
        (link.peer, link.reports) = (Some(peer), input.reports.clone());
        let who = Bond::who_is(peer);
        self.radio.desk.borrow_mut().tell(News::Opened { link: handle, who, input });
        Ok(())
    }

    async fn close(&mut self, handle: u16) -> Result<(), Error> {
        self.radio.disconnect(handle).await?;
        self.radio.desk.borrow_mut().tell(News::Closed { link: handle });
        Ok(())
    }

    /// Those that have gone by themselves.
    fn bury(&mut self) {
        let desk = &self.radio.desk;
        self.radio.links.retain(|l| {
            if l.is_gone && l.peer.is_some() {
                desk.borrow_mut().tell(News::Closed { link: l.handle });
            }
            !l.is_gone
        });
    }

    fn close_all(&mut self) {
        self.radio.links.iter_mut().for_each(|l| l.is_gone = true);
        self.bury();
    }

    async fn answer_questions(&mut self) {
        // Nobody is pairing now.
        while self.radio.pick(None, crate::link::PAIRING).is_some() {}
        if let Some((handle, question)) = self.radio.pick(None, crate::link::ATTRIBUTES) {
            self.radio.refuse(handle, &question).await;
        }
    }

    async fn send_messages(&mut self) {
        let message = first(&mut self.radio.desk.borrow_mut().messages);
        if let Some((link, at, report)) = message
            && self.radio.is_linked(link)
        {
            self.radio.write(link, at, &report).await;
        }
    }
}

/// What a device calls out.
struct Call {
    peer: Peer,
    /// It wants to be connected.
    connects: bool,
    kind: Kind,
    name: String,
    strength: i8,
}

impl Call {
    fn read(data: &[u8]) -> Option<Self> {
        let [LE_REPORT, _, rest @ ..] = data else { return None };
        let ([how, random, address @ .., len], rest) = rest.split_first_chunk::<9>()?;
        let (call, rest) = rest.split_at_checked((*len).into())?;
        Some(Self {
            peer: Peer { random: random & 1 != 0, address: *address },
            connects: *how < 2,
            kind: Kind::of_call(call),
            name: name(call),
            strength: rest.first().map_or(i8::MIN, |s| *s as i8),
        })
    }
}
