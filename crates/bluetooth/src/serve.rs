//! What the radio does all day: it waits for devices that are known, connects them and passes on what they report.

use crate::attributes::Input;
use crate::channels::INTERRUPT;
use crate::classic::{CALLED, NO_CODE};
use crate::desk::{Desk, Found, News, Wish};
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
/// But a link that breaks before it is used is a matter of the radio (0x3E: nothing was heard in its first 70 ms). So often it is tried again at once.
const AT_ONCE: u8 = 10;
/// It called and then didn't answer: those that are paired with a computer that is on go back to that one.
pub(crate) const ELSEWHERE: &str = "it doesn't answer. Is it connected to another computer? Hold its small button until the light blinks fast, then choose it at once";
/// Devices at once: as many as there are players, a keyboard and a mouse.
const LINKS: usize = 6;
const FOUND: usize = 32;
/// The devices that are around, classic ones: the search is over, and what was found, with less and less about it.
const LOOKED: u8 = 0x01;
const AROUND_WITH_NAME: u8 = 0x2F;
const AROUND_WITH_STRENGTH: u8 = 0x22;
const AROUND: u8 = 0x02;

/// How the radio listens.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ears {
    Closed,
    /// For those that are known, beside those that are connected.
    Quiet,
    /// Nobody is, so nothing else needs the radio: perhaps it is the only keyboard.
    Alone,
    /// Everybody is asked for a name.
    Asking,
}

struct Servant {
    radio: Radio,
    us: Peer,
    ears: Ears,
    /// Classic devices that are known may call.
    hears: bool,
    /// Until then somebody looks at what is around.
    look: u64,
    /// Those that failed, and until when.
    sulks: Vec<(Peer, u64)>,
    /// Links in a row that broke at once.
    broken: u8,
}

/// Everything about the radio, from its start on. It never ends. Boxed, wire and flow: nothing here may depend on a type of the kernel's, or all of it
/// is compiled there, for speed, and is twice as large.
pub fn run(wire: Box<dyn Wire>, patch: Vec<u8>, address: [u8; 6], desk: Rc<RefCell<Desk>>) -> Pin<Box<dyn Future<Output = ()>>> {
    let radio = Radio::new(wire, desk.clone());
    let mut backwards = address;
    backwards.reverse();
    let mut servant = Servant { radio, us: Peer { random: false, classic: false, address: backwards }, ears: Ears::Closed, hears: false, look: 0, sulks: Vec::new(), broken: 0 };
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
        (self.ears, self.hears, self.look) = (Ears::Closed, false, 0);
        self.radio.desk.borrow_mut().tell(News::Ready(about));
        self.radio.lines = LINES;
        loop {
            self.bury();
            self.radio.attend().await?;
            self.answer_questions().await;
            self.close_open_doors().await?;
            let wish = self.radio.desk.borrow_mut().wish.take();
            match wish {
                Some(Wish::Look(seconds)) => {
                    self.radio.desk.borrow_mut().found.clear();
                    self.radio.lines = LINES;
                    self.look = self.radio.wire.now() + u64::from(seconds) * 1_000_000;
                }
                Some(Wish::Pair(place)) => {
                    let found = self.radio.desk.borrow().found.get(place).map(|f| (f.peer, f.name.clone(), f.kind, f.page));
                    if let Some((peer, title, kind, page)) = found {
                        self.look = 0;
                        self.listen(Ears::Closed).await?;
                        let result = if peer.classic { self.meet_classic(peer, page, title, kind == Kind::Keyboard).await } else { self.meet(peer, title, kind).await };
                        if let Err(why) = mild(result)? {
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
                    (self.ears, self.hears) = (Ears::Closed, false);
                }
                None => {}
            }

            let is_away = |classic: bool| {
                let desk = self.radio.desk.borrow();
                self.radio.links.len() < LINKS && desk.bonds.iter().any(|b| b.peer.classic == classic && !self.radio.links.iter().any(|l| l.peer == Some(b.peer)))
            };
            let (calls, waits) = (is_away(true), is_away(false));
            let ears = match () {
                () if self.radio.wire.now() < self.look => Ears::Asking,
                () if !waits => Ears::Closed,
                () if self.radio.links.is_empty() => Ears::Alone,
                () => Ears::Quiet,
            };
            self.listen(ears).await?;
            if calls != self.hears {
                self.radio.hear_calls(calls).await?;
                self.hears = calls;
            }
            if self.radio.event(&|code, _| code == LOOKED).is_some() && ears == Ears::Asking {
                self.radio.inquire(true).await?;
            }
            if let Some(data) = self.radio.event(&|code, _| code == CALLED) {
                self.answer_call(&data).await?;
            }
            for code in [AROUND, AROUND_WITH_STRENGTH, AROUND_WITH_NAME] {
                if let Some(data) = self.radio.event(&|c, _| c == code)
                    && ears == Ears::Asking
                {
                    around(code, &data, &mut |call| self.note(&call));
                }
            }
            // Not a whole turn without a look at the rest.
            let Some(call) = self.radio.event(&|code, data| code == LE_EVENT && data.first() == Some(&LE_REPORT)).and_then(|data| Call::read(&data)) else {
                self.radio.turn().await;
                continue;
            };
            if ears == Ears::Asking {
                self.note(&call);
            }
            if let Some(bond) = self.known(&call) {
                self.listen(Ears::Closed).await?;
                match mild(self.greet(call.peer, &bond).await)? {
                    Ok(()) => self.broken = 0,
                    Err(Error::Gone) if self.broken < AT_ONCE => self.broken += 1,
                    Err(_) => {
                        self.broken = 0;
                        self.sulk(call.peer);
                    }
                }
            }
        }
    }

    fn sulk(&mut self, peer: Peer) {
        let now = self.radio.wire.now();
        self.sulks.retain(|s| now < s.1);
        self.sulks.push((peer, now + SULK_US));
    }

    fn sulks(&self, peer: Peer) -> bool {
        self.sulks.iter().any(|s| s.0 == peer && self.radio.wire.now() < s.1)
    }

    /// Somebody wants to connect to us: a classic device that is known, or a stranger.
    async fn answer_call(&mut self, data: &[u8]) -> Result<(), Error> {
        const FOR_DATA: u8 = 1;
        let Some((address, [_, _, _, kind, ..])) = data.split_first_chunk() else { return Ok(()) };
        let peer = Peer::classic(*address);
        let bond = if *kind == FOR_DATA && !self.sulks(peer) { self.away(|b| b.peer == peer) } else { None };
        let Some(bond) = bond else {
            // A line for the log every time would push out what matters.
            return self.radio.reject(*address).await;
        };
        self.listen(Ears::Closed).await?;
        if mild(self.greet_classic(&bond).await)?.is_err() {
            self.sulk(peer);
        }
        Ok(())
    }

    /// One that is known, isn't connected, and has room.
    fn away(&self, is: impl Fn(&Bond) -> bool) -> Option<Bond> {
        let desk = self.radio.desk.borrow();
        let has_room = self.radio.links.len() < LINKS;
        desk.bonds.iter().find(|b| has_room && is(b) && !self.radio.links.iter().any(|l| l.peer == Some(b.peer))).cloned()
    }

    /// A device in use whose link isn't encrypted any more, or that has closed its channel for reports.
    async fn close_open_doors(&mut self) -> Result<(), Error> {
        let is_open = |l: &&crate::link::Link| l.peer.is_some() && !l.is_gone && (!l.is_private || l.classic.as_ref().is_some_and(|c| !c.has(INTERRUPT)));
        while let Some(handle) = self.radio.links.iter().find(is_open).map(|l| l.handle) {
            self.close(handle).await?;
        }
        Ok(())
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
        if self.ears == Ears::Asking {
            self.radio.inquire(false).await?;
        }
        if self.ears != Ears::Closed {
            self.radio.command(LE_SCAN, &[0, 0]).await?;
        }
        self.ears = Ears::Closed;
        if ears != Ears::Closed {
            // 30 of 100 ms: the rest of the time is for those that are connected.
            // Each call again, not only the first: a device that is known may have been out of reach.
            let share = if ears == Ears::Alone { 0xA0 } else { 0x30 };
            self.radio.commands(&[(LE_SCAN_HOW, &[(ears == Ears::Asking) as u8, 0xA0, 0, share, 0, 0, 0]), (LE_SCAN, &[1, 0])]).await?;
            self.ears = ears;
            if ears == Ears::Asking {
                self.radio.inquire(true).await?;
            }
        }
        Ok(())
    }

    /// The device that calls, if it is known, not in use, and wants to be connected.
    fn known(&self, call: &Call) -> Option<Bond> {
        if call.connects && !self.sulks(call.peer) { self.away(|b| !b.peer.classic && b.is(call.peer)) } else { None }
    }

    fn note(&self, call: &Call) {
        let mut desk = self.radio.desk.borrow_mut();
        let found = &mut desk.found;
        let is_new = match found.iter_mut().find(|f| f.peer == call.peer) {
            Some(f) => {
                (f.strength, f.page) = (call.strength, call.page);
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
                let new = Found { peer: call.peer, kind: call.kind, name: call.name.clone(), strength: call.strength, page: call.page };
                // The others keep their places: somebody may be choosing. One that is of no use makes room.
                let place = if found.len() < FOUND { Some(found.len()) } else { found.iter().position(|f| f.kind == Kind::Other).filter(|_| call.kind != Kind::Other) };
                match place.filter(|_| call.connects) {
                    Some(at) if at < found.len() => found[at] = new,
                    Some(_) => found.push(new),
                    None => return,
                }
                true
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
            Ok(true) => self.learn(handle, bond, false).await,
            Ok(false) => Err(Error::Pairing("it doesn't know the key any more")),
            Err(why) => Err(why),
        };
        self.or_close(handle, result).await
    }

    /// Pairs a new one.
    async fn meet(&mut self, peer: Peer, title: String, kind: Kind) -> Result<(), Error> {
        let handle = self.radio.connect(peer, PATIENCE_US).await?.ok_or(Error::Pairing(ELSEWHERE))?;
        let result = match self.radio.pair(handle, self.us, peer, kind == Kind::Pad).await {
            Ok(bond) if kind == Kind::Keyboard && !bond.types() => Err(Error::Pairing(NO_CODE)),
            Ok(bond) => {
                let bond = Bond { title, ..bond };
                self.remember(bond.clone());
                self.learn(handle, &bond, true).await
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

    async fn learn(&mut self, handle: u16, bond: &Bond, is_new: bool) -> Result<(), Error> {
        let input: Input = self.radio.learn(handle).await?;
        if input.reports.is_empty() {
            return Err(Error::Pairing("it has no reports"));
        }
        self.use_it(handle, bond, input, is_new);
        Ok(())
    }

    fn use_it(&mut self, handle: u16, bond: &Bond, input: Input, is_new: bool) {
        let (who, reports) = (bond.who(), input.reports.clone());
        self.radio.desk.borrow_mut().tell(News::Opened { link: handle, who, input, is_new, types: bond.types() });
        self.radio.begin(handle, bond.peer, reports);
    }

    async fn meet_classic(&mut self, peer: Peer, page: [u8; 3], title: String, types: bool) -> Result<(), Error> {
        let (handle, bond) = self.radio.pair_classic(peer, page, types).await?;
        let bond = Bond { title, ..bond };
        self.remember(bond.clone());
        self.use_it(handle, &bond, bond.classic.clone().unwrap_or_default(), true);
        Ok(())
    }

    async fn greet_classic(&mut self, bond: &Bond) -> Result<(), Error> {
        let input = bond.classic.clone().unwrap_or_default();
        let handle = self.radio.welcome(bond, &input).await?;
        self.use_it(handle, bond, input, false);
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
}

/// What a device calls out.
struct Call {
    peer: Peer,
    /// It wants to be connected.
    connects: bool,
    kind: Kind,
    name: String,
    strength: i8,
    page: [u8; 3],
}

impl Call {
    fn read(data: &[u8]) -> Option<Self> {
        let [LE_REPORT, _, rest @ ..] = data else { return None };
        let ([how, random, address @ .., len], rest) = rest.split_first_chunk::<9>()?;
        let (call, rest) = rest.split_at_checked((*len).into())?;
        Some(Self {
            peer: Peer { random: random & 1 != 0, classic: false, address: *address },
            connects: *how < 2,
            kind: Kind::of_call(call),
            name: name(call),
            strength: rest.first().map_or(i8::MIN, |s| *s as i8),
            page: [0; 3],
        })
    }
}

/// Classic devices that want to be found. The chips tell of one at a time, although their lists have room for more.
fn around(code: u8, data: &[u8], tell: &mut dyn FnMut(Call)) {
    let Some(([1, address @ .., repeats, _], rest)) = data.split_first_chunk::<9>() else { return };
    // The first kind has one more byte that says nothing.
    let rest = if code == AROUND { rest.get(1..).unwrap_or(&[]) } else { rest };
    let Some(([a, b, c, d, e], rest)) = rest.split_first_chunk() else { return };
    let (strength, words) = rest.split_first().map_or((i8::MIN, &[][..]), |(s, words)| (*s as i8, words));
    tell(Call { peer: Peer::classic(*address), connects: true, kind: Kind::of_class([*a, *b, *c]), name: name(words), strength, page: [*repeats, *d, *e] });
}
