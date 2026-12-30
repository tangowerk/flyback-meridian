//! Classic devices (BR/EDR): most keyboards, the controllers of PlayStation and Switch. The chip does the pairing and the encryption itself; it asks what we know and
//! what we want. Here are the answers, the way in and out, and what a device is asked when it is new.

use crate::attributes::Input;
use crate::channels::{CONTROL, Channels, INTERRUPT, SDP, SIGNALS};
use crate::desk::News;
use crate::link::{BY_US, DISCONNECT, Link, Peer};
use crate::pairing::{Bond, Proof, WRONG_CODE};
use crate::radio::{Error, Radio};
use crate::sdp::{self, Answer};
use crate::serve::ELSEWHERE;
use crate::typed::Typed;
use alloc::vec::Vec;

const INQUIRE: u16 = 0x0401;
const STOP_INQUIRY: u16 = 0x0402;
const CONNECT: u16 = 0x0405;
const STOP_CONNECT: u16 = 0x0408;
const ACCEPT: u16 = 0x0409;
const REJECT: u16 = 0x040A;
const AUTHENTICATE: u16 = 0x0411;
const ENCRYPT: u16 = 0x0413;
const SET_SCANS: u16 = 0x0C1A;
const SET_GONE: u16 = 0x0C37;
const READ_KEY_SIZE: u16 = 0x1408;

const CONNECTED: u8 = 0x03;
pub const CALLED: u8 = 0x04;
const AUTHENTICATED: u8 = 0x06;

// What the chip asks while two devices prove who they are, and our answers: yes and no.
const PIN: (u8, u16, u16) = (0x16, 0x040D, 0x040E);
const KEY: (u8, u16, u16) = (0x17, 0x040B, 0x040C);
const HOW: (u8, u16, u16) = (0x31, 0x042B, 0x0434);
const CONFIRM: (u8, u16, u16) = (0x33, 0x042C, 0x042D);
const TYPE: (u8, u16, u16) = (0x34, 0x042E, 0x042F);
const NEW_KEY: u8 = 0x18;
const CODE: u8 = 0x3B;
/// What the other side says that it has, for a code: 0 a screen, 1 a screen and yes or no, 2 keys, 3 nothing.
const SAYS: u8 = 0x32;
/// With all but keys the chips have no code that could be typed there. Apple's keyboards say 1.
const WITHOUT_KEYS: [u8; 3] = [0, 1, 3];
/// Nobody in between, please; and the same without that.
const PROTECTED: u8 = 5;
const PLAIN: u8 = 4;

/// 0.625 ms each: 5 s. A device that is still connected to us when we start anew comes back soon.
const GONE: [u8; 2] = 8000u16.to_le_bytes();
/// For all who can be found, 12.8 s.
const LOOK: [u8; 5] = [0x33, 0x8B, 0x9E, 10, 0];
const PATIENCE_US: u64 = 6_000_000;
/// The chips give up over a code after 30 s.
const TYPING_US: u64 = 40_000_000;
/// So long a device that came back by itself has for opening its channels itself.
const ITS_TURN_US: u64 = 2_000_000;
/// Two began to prove who they are at the same moment. The other one goes on.
const COLLISION: [u8; 2] = [0x23, 0x2A];
const WHOLE: u8 = 16;

/// For a keyboard that doesn't describe itself: 1 the simple reports of a keyboard, 2 those of a mouse.
pub const SIMPLE: &[u8] = &[
    0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x95, 1, 0x75, 8, 0x81, 1, //
    0x95, 6, 0x75, 8, 0x15, 0, 0x26, 0xFF, 0, 0x05, 7, 0x19, 0, 0x29, 0xFF, 0x81, 0, 0xC0, //
    0x05, 1, 0x09, 2, 0xA1, 1, 0x85, 2, 0x05, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 3, 0x81, 2, 0x95, 1, 0x75, 5, 0x81, 1, //
    0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 2, 0x81, 6, 0xC0,
];
const USE_SIMPLE: u8 = 0x70;
const USE_OWN: u8 = 0x71;
/// Apple's keyboards with Touch ID send only the simple reports until they are told otherwise, as patches for BlueZ say (github.com/aurora-silicon/fedora-aurora, 836 and 848).
/// By the number of the maker for Bluetooth, or that for USB.
const APPLE: [u16; 2] = [0x004C, 0x05AC];
const BEGIN_SIMPLE: [u16; 4] = [0x029A, 0x029F, 0x0321, 0x0322];

/// What its call says about paging it: how it repeats its scans, and its clock.
pub type Page = [u8; 3];

/// Somebody new, whom a person has chosen.
pub struct Stranger {
    address: [u8; 6],
    /// It calls itself a keyboard: without digits there is no pairing.
    types: bool,
    /// What it has, by its own word: the first one counts.
    says: Option<u8>,
    has_code: bool,
    /// What we ask of the chips.
    asks: u8,
    /// We have agreed to a key without a code.
    said_yes: bool,
    /// It wanted none, although it could have one.
    wants_none: bool,
    /// The key, and what it is worth.
    key: Option<([u8; 16], u8)>,
}

impl Stranger {
    fn is_without_keys(&self) -> bool {
        self.says.is_some_and(|s| WITHOUT_KEYS.contains(&s))
    }
}

impl Radio {
    /// Answers what the chip asks. Only who is known, or is being paired right now, hears anything but no.
    async fn answer_chip(&mut self) -> Result<(), Error> {
        self.hear_what_it_has();
        for (code, yes, no) in [KEY, PIN, HOW, CONFIRM, TYPE] {
            while let Some(data) = self.event(&|c, _| c == code) {
                // Always comes before the question that it matters for.
                self.hear_what_it_has();
                let Some(address) = data.first_chunk::<6>() else { continue };
                let stranger = self.stranger.as_mut().filter(|s| s.address == *address);
                let answer = match (code, stranger) {
                    (0x17, None) => self.desk.borrow().bonds.iter().find(|b| b.peer == Peer::classic(*address)).map(|b| b.key.to_vec()),
                    // It wants to be sure, too, once there is a key.
                    (0x17, Some(s)) => s.key.map(|k| k.0.to_vec()),
                    // One key is enough.
                    (0x16 | 0x31 | 0x33, Some(s)) if s.key.is_some() => None,
                    // From before 2.1: any digits will do, and we make them up.
                    (0x16, Some(s)) if s.types => {
                        let code = crate::pairing::code()?;
                        s.has_code = true;
                        self.desk.borrow_mut().tell(News::Code(Some(code)));
                        let mut pin = Vec::from([6]);
                        pin.extend(alloc::format!("{code:06}").bytes().chain([0; 10]));
                        Some(pin)
                    }
                    // We have a screen, or nothing; no other way; keep the key, and a code is a must, or not.
                    (0x31, Some(s)) => Some(Vec::from(if s.types { [0, 0, s.asks] } else { [3, 0, PLAIN] })),
                    // A keyboard without keys, to believe it: then our own digits have to be typed. One that has keys must use them.
                    (0x33, Some(s)) => {
                        s.wants_none = s.types && !s.is_without_keys();
                        s.said_yes = !s.wants_none;
                        (!s.wants_none).then(Vec::new)
                    }
                    _ => None,
                };
                let mut with = address.to_vec();
                // Why not: pairing isn't allowed.
                with.extend_from_slice(answer.as_deref().unwrap_or(if code == HOW.0 { &[0x18] } else { &[] }));
                self.or_refused(if answer.is_some() { yes } else { no }, &with).await?;
            }
        }
        while let Some(data) = self.event(&|c, _| c == CODE) {
            if let Some(([a, b, c, d, e, f, code @ ..], _)) = data.split_first_chunk::<10>()
                && let Some(s) = self.stranger.as_mut().filter(|s| s.address == [*a, *b, *c, *d, *e, *f])
            {
                s.has_code = true;
                self.desk.borrow_mut().tell(News::Code(Some(u32::from_le_bytes(*code))));
            }
        }
        while let Some(data) = self.event(&|c, _| c == NEW_KEY) {
            let (Some(address), Some(key), Some(&worth)) = (data.first_chunk::<6>(), data.get(6..).and_then(|k| k.first_chunk()), data.get(22)) else { continue };
            if let Some(s) = self.stranger.as_mut().filter(|s| s.address == *address) {
                s.key = Some((*key, worth));
            }
        }
        Ok(())
    }

    fn hear_what_it_has(&mut self) {
        while let Some(said) = self.event(&|c, _| c == SAYS) {
            if let Some(s) = self.stranger.as_mut().filter(|s| said.starts_with(&s.address)) {
                s.says = s.says.or(said.get(6).copied());
            }
        }
    }

    /// Whatever may come from any device at any time, also while another one is being paired.
    pub(crate) async fn attend(&mut self) -> Result<(), Error> {
        self.answer_chip().await?;
        self.answer_signals().await?;
        while let Some((handle, message)) = self.links.iter_mut().find_map(|l| Some((l.handle, l.out.pop_front()?))) {
            self.tell(handle, SIGNALS, &message).await;
        }
        self.send_messages().await;
        Ok(())
    }

    /// Waits for what `look` finds, and attends to the others. `None`: it took too long, or the link is gone.
    async fn attended<T>(&mut self, us: u64, handle: Option<u16>, look: &mut dyn FnMut(&mut Self) -> Option<T>) -> Result<Option<T>, Error> {
        let end = self.wire.now() + us;
        loop {
            self.attend().await?;
            let found = look(self);
            if found.is_some() || self.wire.now() >= end || handle.is_some_and(|h| !self.is_linked(h)) {
                return Ok(found);
            }
            self.turn().await;
        }
    }

    fn classic(&mut self, handle: u16) -> Option<&mut Link> {
        self.links.iter_mut().find(|l| l.handle == handle && !l.is_gone && l.classic.is_some())
    }

    fn channels(&mut self, handle: u16) -> Option<&mut Channels> {
        self.classic(handle)?.classic.as_mut()
    }

    pub async fn inquire(&mut self, yes: bool) -> Result<(), Error> {
        // It may have ended by itself.
        if yes { self.command(INQUIRE, &LOOK).await.map(|_| ()) } else { self.or_refused(STOP_INQUIRY, &[]).await }
    }

    /// Whether those that are known may call us. Nobody else ever sees us.
    pub async fn hear_calls(&mut self, yes: bool) -> Result<(), Error> {
        self.command(SET_SCANS, &[if yes { 2 } else { 0 }]).await.map(|_| ())
    }

    pub async fn reject(&mut self, address: [u8; 6]) -> Result<(), Error> {
        const NOT_YOU: u8 = 0x0F;
        self.or_refused(REJECT, &[&address[..], &[NOT_YOU]].concat()).await
    }

    async fn connected(&mut self, address: [u8; 6]) -> Result<u16, Error> {
        let is = |code, data: &[u8]| code == CONNECTED && data.get(3..9) == Some(&address);
        let event = self.attended(PATIENCE_US, None, &mut |r| r.event(&is)).await?;
        let Some([0, a, b, ..]) = event.as_deref() else {
            if event.is_none() {
                self.or_refused(STOP_CONNECT, &address).await?;
            }
            return Err(Error::Gone);
        };
        let handle = u16::from_le_bytes([*a, *b]);
        let mut link = Link::new(handle);
        link.classic = Some(Channels::new());
        self.links.push(link);
        self.or_refused(SET_GONE, &[*a, *b, GONE[0], GONE[1]]).await?;
        Ok(handle)
    }

    /// `None`: the link went away, or it took too long. Else the chip's word for it: 0 is good.
    async fn authenticate(&mut self, handle: u16, us: u64) -> Result<Option<u8>, Error> {
        let [a, b] = handle.to_le_bytes();
        self.command(AUTHENTICATE, &[a, b]).await?;
        let is = |code, data: &[u8]| code == AUTHENTICATED && data.get(1..3) == Some(&[a, b]);
        self.attended(us, Some(handle), &mut |r| match r.event(&is) {
            Some(event) => Some(event[0]),
            // Somebody has given up over it.
            None if us == TYPING_US && r.desk.borrow().wish.is_some() => Some(0xFF),
            None => None,
        })
        .await
    }

    /// Nothing counts before this.
    async fn make_private(&mut self, handle: u16) -> Result<(), Error> {
        let [a, b] = handle.to_le_bytes();
        let is_on = |r: &mut Self| r.classic(handle)?.is_encrypted.then_some(());
        if is_on(self).is_none() {
            self.or_refused(ENCRYPT, &[a, b, 1]).await?;
        }
        if self.attended(PATIENCE_US, Some(handle), &mut { is_on }).await?.is_none() {
            return Err(Error::Pairing("no encryption"));
        }
        // Somebody between the two could have talked them into a short one.
        if self.command(READ_KEY_SIZE, &[a, b]).await?.get(2) != Some(&WHOLE) {
            return Err(Error::Pairing("it wants a short key"));
        }
        if let Some(link) = self.classic(handle) {
            link.is_private = true;
            let out = link.classic.as_mut().map(Channels::let_in);
            link.out.extend(out.into_iter().flatten());
        }
        Ok(())
    }

    /// Until this channel is open. The device may open it itself, for so long.
    async fn opened(&mut self, handle: u16, what: u16, its_turn_us: u64) -> Result<u16, Error> {
        let (mut ours, start) = (false, self.wire.now());
        let mut look = |r: &mut Self| {
            let is_late = r.wire.now() >= start + its_turn_us;
            let link = r.classic(handle)?;
            let channels = link.classic.as_mut()?;
            if !channels.has(what) && is_late {
                if ours {
                    return Some(None);
                }
                ours = true;
                link.out.push_back(channels.ask(what));
            }
            channels.open(what).map(Some)
        };
        self.attended(PATIENCE_US, Some(handle), &mut look).await?.flatten().ok_or(Error::Pairing("it opens no channel"))
    }

    /// What a new device says of itself.
    async fn ask_classic(&mut self, handle: u16, types: bool) -> Result<Input, Error> {
        let mut answers = [Answer::default(), Answer::default()];
        if let Ok(there) = self.opened(handle, SDP, 0).await {
            let here = self.channels(handle).and_then(|c| c.here(SDP)).unwrap_or(0);
            for (answer, service) in answers.iter_mut().zip([sdp::INPUT, sdp::MAKER]) {
                loop {
                    let question = answer.ask(service);
                    self.tell(handle, there, &question).await;
                    let said = self.attended(PATIENCE_US, Some(handle), &mut |r| r.pick(Some(handle), here)).await?;
                    if said.and_then(|(_, message)| answer.take(&message)) != Some(true) {
                        break;
                    }
                }
            }
            if let Some(link) = self.classic(handle) {
                let close = link.classic.as_mut().and_then(|c| c.close(SDP));
                link.out.extend(close);
            }
        }
        let [vendor, product] = sdp::maker(&answers[1].bytes);
        let description = sdp::description(&answers[0].bytes).filter(|d| !d.is_empty() && d.len() <= crate::attributes::MOST).map(<[u8]>::to_vec);
        let country = sdp::country(&answers[0].bytes);
        self.say(format_args!("of the maker {vendor:04x}:{product:04x}, country {country} (13: ISO, 33: US), describes itself with {} bytes", description.as_ref().map_or(0, Vec::len)));
        let description = description.or(types.then(|| SIMPLE.to_vec())).ok_or(Error::Pairing("it doesn't say what it is"))?;
        Ok(Input { vendor, product, country, description, ..Input::default() })
    }

    /// Pairs a new one. The link stays, and its reports come.
    pub async fn pair_classic(&mut self, peer: Peer, page: Page, types: bool) -> Result<(u16, Bond), Error> {
        let (result, refuses) = self.try_classic(peer, page, types, PROTECTED).await?;
        if !refuses {
            return result;
        }
        self.say(format_args!("it doesn't take our yes: once more, without asking for protection"));
        match self.try_classic(peer, page, types, PLAIN).await?.0 {
            // What went wrong before says more.
            Err(Error::Pairing(ELSEWHERE)) => result,
            other => other,
        }
    }

    /// And whether it has refused a key that we had agreed to: it may not like what we ask for.
    async fn try_classic(&mut self, peer: Peer, [repeats, clock @ ..]: Page, types: bool, asks: u8) -> Result<(Result<(u16, Bond), Error>, bool), Error> {
        self.stranger = Some(Stranger { address: peer.address, types, says: None, asks, said_yes: false, has_code: false, wants_none: false, key: None });
        // All kinds of packets; it may become the one that sets the pace.
        self.command(CONNECT, &[&peer.address[..], &[0x18, 0xCC, repeats, 0, clock[0], clock[1] | 0x80, 1]].concat()).await?;
        let result = match self.connected(peer.address).await {
            Ok(handle) => match self.agree_classic(handle, peer, types).await {
                Ok(bond) => Ok((handle, bond)),
                Err(why) => {
                    self.hang_up(handle).await?;
                    Err(why)
                }
            },
            Err(Error::Gone) => Err(Error::Pairing(ELSEWHERE)),
            Err(why) => Err(why),
        };
        let stranger = self.stranger.take();
        if stranger.as_ref().is_some_and(|s| s.has_code) {
            self.desk.borrow_mut().tell(News::Code(None));
        }
        let is_given_up = self.desk.borrow().wish.is_some();
        let refuses = result.is_err() && !is_given_up && stranger.is_some_and(|s| types && s.said_yes && s.key.is_none());
        Ok((result, refuses))
    }

    /// Until the chip says that the link is gone: one that comes right behind may get the same number.
    async fn hang_up(&mut self, handle: u16) -> Result<(), Error> {
        let [a, b] = handle.to_le_bytes();
        self.or_refused(DISCONNECT, &[a, b, BY_US]).await?;
        self.attended(PATIENCE_US, Some(handle), &mut |_| None::<()>).await?;
        self.links.retain(|l| l.handle != handle);
        Ok(())
    }

    async fn agree_classic(&mut self, handle: u16, peer: Peer, types: bool) -> Result<Bond, Error> {
        let answer = self.authenticate(handle, TYPING_US).await?;
        let Some(stranger) = &self.stranger else { return Err(Error::Gone) };
        let (has_code, is_without_keys) = (stranger.has_code, stranger.is_without_keys());
        let why = match answer {
            Some(0) => None,
            Some(0xFF) => Some("given up"),
            _ if stranger.wants_none => Some(NO_CODE),
            // Both sides gave up.
            None | Some(0x08 | 0x10 | 0x13 | 0x22) if has_code => Some(NOBODY),
            Some(_) if has_code => Some(WRONG_CODE),
            Some(_) => Some("it says no"),
            None => Some("it doesn't go on"),
        };
        if let Some(why) = why {
            self.say(format_args!("pairing ended with {answer:02x?}"));
            return Err(Error::Pairing(why));
        }
        let (key, worth) = stranger.key.ok_or(Error::Pairing("it gave no key"))?;
        self.say(format_args!("a key of the kind {worth}"));
        // By digits that both had: the old way, and two newer ones. 3 is one that everybody knows.
        let proof = match worth {
            0 | 5 | 8 if has_code => Proof::Code,
            // Whatever the chips think of it: nobody has compared anything.
            4 | 5 | 7 | 8 if types && !has_code && is_without_keys => Proof::Keys,
            3 => return Err(Error::Pairing(NO_CODE)),
            _ if types => return Err(Error::Pairing(NO_CODE)),
            _ => Proof::None,
        };
        self.make_private(handle).await?;
        let input = self.ask_classic(handle, types).await?;
        self.start_reports(handle, &input, 0).await?;
        if proof == Proof::Keys {
            self.see_digits(handle, &input.description).await?;
        }
        Ok(Bond { key, proof, classic: Some(input), ..Bond::new(peer) })
    }

    /// The person types digits of ours on it. Its reports go nowhere else before.
    async fn see_digits(&mut self, handle: u16, description: &[u8]) -> Result<(), Error> {
        let code = crate::pairing::code()?;
        let mut typed = Typed::new(description, code).ok_or(Error::Pairing("it has no keys to type with"))?;
        // What was typed before nobody could know.
        self.classic(handle).ok_or(Error::Gone)?.early.clear();
        if let Some(s) = &mut self.stranger {
            s.has_code = true;
        }
        self.desk.borrow_mut().tell(News::Code(Some(code)));
        let mut look = |r: &mut Self| {
            if r.desk.borrow().wish.is_some() {
                return Some(Err("given up"));
            }
            let link = r.classic(handle)?;
            if !link.is_private {
                return Some(Err("no encryption"));
            }
            core::mem::take(&mut link.early).iter().find_map(|(_, data)| typed.report(data)).map(Ok)
        };
        let is_right = self.attended(TYPING_US, Some(handle), &mut look).await?;
        self.say(format_args!("digits: {} reports, {} of them of no known kind", typed.reports[0], typed.reports[1]));
        match is_right {
            Some(Ok(true)) => Ok(()),
            Some(Ok(false)) => Err(Error::Pairing(WRONG_CODE)),
            Some(Err(why)) => Err(Error::Pairing(why)),
            None => Err(Error::Pairing(NOBODY)),
        }
    }

    async fn start_reports(&mut self, handle: u16, input: &Input, its_turn_us: u64) -> Result<(), Error> {
        let control = self.opened(handle, CONTROL, its_turn_us).await?;
        self.opened(handle, INTERRUPT, its_turn_us).await?;
        let begins_simple = APPLE.contains(&input.vendor) && BEGIN_SIMPLE.contains(&input.product);
        let how = if input.description == SIMPLE { Some(USE_SIMPLE) } else { begins_simple.then_some(USE_OWN) };
        if let Some(how) = how {
            self.tell(handle, control, &[how]).await;
        }
        Ok(())
    }

    /// One that is known calls.
    pub async fn welcome(&mut self, bond: &Bond, input: &Input) -> Result<u16, Error> {
        // We set the pace, for all.
        const SET_PACE: u8 = 0;
        self.command(ACCEPT, &[&bond.peer.address[..], &[SET_PACE]].concat()).await?;
        let handle = self.connected(bond.peer.address).await?;
        let result = self.let_back_in(handle, input).await;
        if result.is_err() {
            self.disconnect(handle).await?;
        }
        result.map(|()| handle)
    }

    async fn let_back_in(&mut self, handle: u16, input: &Input) -> Result<(), Error> {
        match self.authenticate(handle, PATIENCE_US).await? {
            Some(why) if why == 0 || COLLISION.contains(&why) => {}
            Some(why) => {
                self.say(format_args!("no proof: {why:#x}"));
                return Err(Error::Pairing("it doesn't know the key any more"));
            }
            None => return Err(Error::Gone),
        }
        self.make_private(handle).await?;
        self.start_reports(handle, input, ITS_TURN_US).await
    }
}

const NOBODY: &str = "nobody typed the code";
pub(crate) const NO_CODE: &str = "it wants no code, so nobody could tell whose keys these are";
