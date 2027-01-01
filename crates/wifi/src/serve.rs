//! The flow as long as Wi-Fi is on: frames both ways, scans, and getting into a network and back into it.

use crate::bus::{Bus, Error, Slot};
use crate::desk::{Desk, Known, News, Wish};
use crate::found::{self, Lock};
use crate::frame;
use crate::start::{Files, SETTLE_US, UP, start};
use crate::talk::{Event, Talk};
use alloc::{boxed::Box, rc::Rc};
use core::{cell::RefCell, future::Future, pin::Pin};

const DOWN: u32 = 3;
const SET_NETWORK_KIND: u32 = 20;
const SET_WAY: u32 = 22;
const SET_NAME: u32 = 26;
const LEAVE: u32 = 52;
const SAVES_POWER: u32 = 86;
const SET_CIPHER: u32 = 134;
const SET_KEYS: u32 = 165;
const SET_PASSWORD: u32 = 268;
const AES: u32 = 4;
const WPA2: u32 = 0x80;

const SCAN_US: u64 = 15_000_000;
const JOIN_US: u64 = 12_000_000;
/// Until it tries again by itself: longer each time.
const AGAIN_US: [u64; 4] = [1_000_000, 5_000_000, 15_000_000, 60_000_000];

/// A cable that has been in for so long stays in. When its other end starts it comes and goes for a second or two.
const STEADY_US: u64 = 5_000_000;
/// So long it has to be out if it was never in for long: after a start it takes its time.
const OUT_US: u64 = 3_000_000;

/// Wi-Fi rests while the network goes over the cable: both radios have one antenna, and a controller that was switched on couldn't connect beside a Wi-Fi that was in a network.
struct Cable {
    is_in: bool,
    since: u64,
    was_steady: bool,
}

impl Cable {
    /// True: it was pulled out.
    fn look(&mut self, is_in: bool, now: u64) -> bool {
        if is_in == self.is_in {
            return false;
        }
        self.was_steady = self.is_in && now >= self.since + STEADY_US;
        (self.is_in, self.since) = (is_in, now);
        !is_in
    }

    fn is_out(&self, now: u64) -> bool {
        !self.is_in && (self.was_steady || now >= self.since + OUT_US)
    }

    /// `used`: when somebody wanted something of Wi-Fi.
    fn is_enough(&self, now: u64, used: u64) -> bool {
        self.is_in && now >= self.since.max(used) + STEADY_US
    }
}

/// Ends only when it doesn't work any more; the last news says why. Who drops it switches the chip off.
pub fn run(slot: Box<dyn Slot>, files: Files, desk: Rc<RefCell<Desk>>) -> Pin<Box<dyn Future<Output = ()>>> {
    Box::pin(async move {
        let Err(why) = serve(Bus::new(slot), files, &desk).await;
        let mut desk = desk.borrow_mut();
        desk.up(false);
        desk.tell(News::Failed(why));
    })
}

async fn serve(bus: Bus, files: Files, desk: &Rc<RefCell<Desk>>) -> Result<core::convert::Infallible, Error> {
    let mut cable = Cable { is_in: false, since: bus.now(), was_steady: false };
    let (mut talk, about) = start(bus, &files, desk.clone()).await?;
    drop(files);
    let has_keys = about.has_keys;
    desk.borrow_mut().tell(News::Ready(about));
    // When it goes into a network by itself, and how often that went wrong.
    let (mut next, mut tries) = (0, 0);
    // How many didn't let us in since it was in one.
    let mut refused = 0;
    let (mut rests, mut used) = (false, 0);
    // What the chip was told of saving power.
    let mut saves = None;
    loop {
        talk.hear().await?;
        while talk.send_next().await? {}
        while let Some(event) = talk.take_event() {
            // One that is a network itself goes on when a guest leaves.
            if desk.borrow().is_up && next != u64::MAX && is_end(&event) {
                desk.borrow_mut().up(false);
                desk.borrow_mut().tell(News::Left);
                (next, tries) = (talk.bus.now() + AGAIN_US[0], 0);
            }
        }
        let now = talk.bus.now();
        let (is_in, shares, is_wanted) = {
            let desk = desk.borrow();
            (desk.cable, desk.shares, desk.wish.is_some())
        };
        if cable.look(is_in, now) && next != u64::MAX {
            (next, tries) = (0, 0);
        }
        if is_wanted {
            used = now;
        }
        if rests && (is_wanted || cable.is_out(now)) {
            talk.command(UP, true, &[]).await?;
            talk.wait(SETTLE_US).await?;
            (rests, saves) = (false, None);
        } else if !rests && next != u64::MAX && cable.is_enough(now, used) {
            leave(&mut talk).await?;
            talk.command(DOWN, true, &[]).await?;
            desk.borrow_mut().tell(News::Step("rests beside the cable"));
            rests = true;
        }
        if !rests && saves != Some(shares) {
            // Off the air between the network's beacons when nothing was to do for 0.2 s, as Linux has it. It costs no speed, and 1 ms for the first packet after a pause.
            const WHEN_IDLE: u32 = 2;
            talk.tell(SAVES_POWER, if shares { WHEN_IDLE } else { 0 }).await?;
            saves = Some(shares);
        }
        let wish = desk.borrow_mut().wish.take();
        let to = match wish {
            Some(Wish::Scan) => {
                scan(&mut talk).await?;
                used = talk.bus.now();
                desk.borrow_mut().tell(News::Scanned);
                continue;
            }
            Some(Wish::Leave) => {
                leave(&mut talk).await?;
                continue;
            }
            Some(Wish::Join(to)) => Some(to),
            #[cfg(feature = "host")]
            Some(Wish::Host(own, channel)) => {
                next = u64::MAX;
                leave(&mut talk).await?;
                host::start(&mut talk, &own, channel).await?;
                desk.borrow_mut().up(true);
                continue;
            }
            None if !desk.borrow().is_up && cable.is_out(now) && now >= next && !desk.borrow().known.is_empty() => {
                scan(&mut talk).await?;
                // The cable may have come back meanwhile.
                let to = choose(&desk.borrow(), refused).filter(|_| !desk.borrow().cable);
                if to.is_none() {
                    (next, tries) = later(&talk, tries);
                }
                to
            }
            None => None,
        };
        let Some(to) = to else {
            talk.bus.turn().await;
            continue;
        };
        leave(&mut talk).await?;
        let done = join(&mut talk, &to, has_keys).await?;
        // By hand beside the cable: whoever wanted it sees that it has worked, and then it rests.
        used = talk.bus.now();
        match done {
            Ok(()) => {
                let mut desk = desk.borrow_mut();
                desk.up(true);
                desk.tell(News::Joined(to.name.clone()));
                (tries, refused) = (0, 0);
            }
            Err(why) => {
                // Or it goes on trying.
                leave(&mut talk).await?;
                desk.borrow_mut().tell(News::NotJoined(to.name.clone(), why));
                (next, tries) = later(&talk, tries);
                refused += 1;
            }
        }
    }
}

fn later(talk: &Talk, tries: usize) -> (u64, usize) {
    (talk.bus.now() + AGAIN_US[tries.min(AGAIN_US.len() - 1)], tries + 1)
}

/// The first of those that are known and here; after one that didn't let us in the next one, and then the first one again.
fn choose(desk: &Desk, refused: usize) -> Option<Known> {
    let is_here = |k: &&Known| desk.found.iter().any(|f| f.name == k.name && f.lock.is_ours() && (f.lock == Lock::Open) == k.password.is_empty());
    let here = || desk.known.iter().filter(is_here);
    here().nth(refused.checked_rem(here().count())?).cloned()
}

/// The network is gone, or we are out of it.
fn is_end(event: &Event) -> bool {
    match event.kind {
        frame::LINK => event.flags & 1 == 0,
        frame::DEAUTH | frame::DEAUTH_BY | frame::LEFT | frame::LEFT_BY => true,
        _ => false,
    }
}

async fn leave(talk: &mut Talk) -> Result<(), Error> {
    let was_up = talk.desk.borrow().is_up;
    talk.desk.borrow_mut().up(false);
    match talk.command(LEAVE, true, &[]).await {
        // It was in none.
        Ok(_) | Err(Error::No(..)) => {}
        Err(e) => return Err(e),
    }
    if was_up {
        talk.desk.borrow_mut().tell(News::Left);
    }
    Ok(())
}

async fn scan(talk: &mut Talk) -> Result<(), Error> {
    {
        let mut desk = talk.desk.borrow_mut();
        desk.found.clear();
        desk.scan = None;
    }
    const ALL: [u8; 4] = [0xFF; 4];
    let mut wish = [0; 76];
    let mut at = 0;
    // Its version, to begin, a number; any name, any access point, every kind; by asking; times as it likes, and every channel.
    for part in [&[1, 0, 0, 0, 1, 0, 1, 0][..], &[0; 36], &[0xFF; 6], &[2, 0], &ALL, &ALL, &ALL, &ALL, &[0; 8]] {
        wish[at..at + part.len()].copy_from_slice(part);
        at += part.len();
    }
    match talk.set("escan", &wish[..at]).await {
        // It is busy, with joining for example: then nothing is found.
        Err(Error::No(..)) => return Ok(()),
        other => other?,
    }
    let end = talk.bus.now() + SCAN_US;
    while talk.desk.borrow().scan.is_none() && talk.bus.now() < end {
        talk.hear().await?;
        while talk.send_next().await? {}
        talk.bus.turn().await;
    }
    talk.desk.borrow_mut().found.sort_unstable_by_key(|f| -i16::from(f.strength));
    Ok(())
}

/// Ok(Err): the network doesn't let us in, and why.
async fn join(talk: &mut Talk, to: &Known, has_keys: bool) -> Result<Result<(), &'static str>, Error> {
    let len = to.password.len();
    if to.name.is_empty() || to.name.len() > found::NAME || (len != 0 && !(8..=63).contains(&len)) {
        return Ok(Err("a password has 8 to 63 letters"));
    }
    let closed = len > 0;
    if closed && !has_keys {
        return Ok(Err("this firmware of the chip can't do WPA2 by itself"));
    }
    talk.tell(SET_NETWORK_KIND, 1).await?;
    talk.tell(SET_WAY, 0).await?;
    talk.tell(SET_CIPHER, if closed { AES } else { 0 }).await?;
    if has_keys {
        talk.set("bsscfg:sup_wpa", &pair(0, closed.into())).await?;
    }
    if closed {
        talk.set("bsscfg:sup_wpa2_eapver", &pair(0, !0)).await?;
        talk.set("bsscfg:sup_wpa_tmo", &pair(0, 2500)).await?;
        talk.set_word("mfp", 1).await?;
    }
    talk.tell(SET_KEYS, if closed { WPA2 } else { 0 }).await?;
    if closed {
        password(talk, &to.password).await?;
    }
    talk.forget_events();
    let mut name = [0; 4 + found::NAME];
    name[0] = to.name.len() as u8;
    name[4..][..to.name.len()].copy_from_slice(to.name.as_bytes());
    talk.command(SET_NAME, true, &name).await?;
    let end = talk.bus.now() + JOIN_US;
    let (mut is_in, mut has_key) = (false, !closed);
    while !(is_in && has_key) {
        if talk.bus.now() > end {
            return Ok(Err("it doesn't answer"));
        }
        talk.hear().await?;
        while let Some(event) = talk.take_event() {
            if let Some(why) = step(&event, &mut is_in, &mut has_key) {
                return Ok(Err(why));
            }
        }
        talk.bus.turn().await;
    }
    Ok(Ok(()))
}

/// What an event means while we join. Some: it is over, and why.
fn step(event: &Event, is_in: &mut bool, has_key: &mut bool) -> Option<&'static str> {
    const WRONG: &str = "it doesn't let us in: is the password right?";
    /// For an event of the keys: done, and: waits for the first word of the other end.
    const DONE: u32 = 6;
    const WAITS: u32 = 4;
    match (event.kind, event.status) {
        (frame::SET_NAME, 0) => *is_in = true,
        (frame::SET_NAME, 3) => return Some("it isn't here"),
        (frame::SET_NAME, _) => return Some("it refuses"),
        (frame::KEYS, DONE) if event.reason == 0 => *has_key = true,
        (frame::KEYS, WAITS) if event.reason == 0 => {}
        // Of an access point that we leave for another one.
        (frame::KEYS, _) if event.reason == 14 => {}
        (frame::KEYS, _) | (frame::DEAUTH_BY | frame::LEFT_BY, _) => return Some(WRONG),
        _ => {}
    }
    None
}

fn pair(a: u32, b: u32) -> [u8; 8] {
    let mut both = [0; 8];
    both[..4].copy_from_slice(&a.to_le_bytes());
    both[4..].copy_from_slice(&b.to_le_bytes());
    both
}

/// As it was typed: the chip makes a key of it.
async fn password(talk: &mut Talk, password: &str) -> Result<(), Error> {
    const AS_TYPED: u8 = 1;
    let mut data = [0; 4 + 64];
    (data[0], data[2]) = (password.len() as u8, AS_TYPED);
    data[4..][..password.len()].copy_from_slice(password.as_bytes());
    talk.command(SET_PASSWORD, true, &data).await.map(drop)
}

/// For tests: a network of our own, so that nobody else's is needed to try joining.
#[cfg(feature = "host")]
mod host {
    use super::*;

    const SET_CHANNEL: u32 = 30;
    const SET_HOST: u32 = 118;

    pub async fn start(talk: &mut Talk, own: &Known, channel: u8) -> Result<(), Error> {
        if own.name.is_empty() || own.name.len() > found::NAME || !(8..=63).contains(&own.password.len()) {
            return Ok(());
        }
        talk.command(DOWN, true, &[]).await?;
        talk.set("bsscfg:sup_wpa", &pair(0, 0)).await?;
        talk.set_word("apsta", 0).await?;
        talk.command(UP, true, &[]).await?;
        talk.tell(SET_WAY, 0).await?;
        talk.tell(SET_HOST, 1).await?;
        let mut name = [0; 8 + found::NAME];
        name[4] = own.name.len() as u8;
        name[8..][..own.name.len()].copy_from_slice(own.name.as_bytes());
        talk.set("bsscfg:ssid", &name).await?;
        talk.tell(SET_CHANNEL, channel.into()).await?;
        talk.set("bsscfg:wsec", &pair(0, AES)).await?;
        talk.set_word("mfp", 0).await?;
        talk.set("bsscfg:wpa_auth", &pair(0, WPA2)).await?;
        password(talk, &own.password).await?;
        talk.set("bss", &pair(0, 1)).await
    }
}

