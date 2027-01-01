//! The key of this device and those who may come in, on the card. One question to the world at a time, asked until it is answered.

use crate::{keys, shares};
use alloc::{collections::VecDeque, format, string::String, vec, vec::Vec};
use core::task::Poll;
use flyback_home::{Door, Fault, Paired, World, places::{FOLDERS, HOST, HOSTS, KNOWN, LOGIN, NETWORK, PAIRED, PERMISSIONS, SHARES, STAN, VISITS, WIFI}};
use sunset::{KeyType, SignKey, ed25519_dalek::SigningKey};

/// More would be another file.
const LARGEST: usize = 64 << 10;
/// Without a card it is tried again after this long.
const AGAIN_US: u64 = 5_000_000;

enum Ask {
    /// `HOST` or `LOGIN`.
    Secret(&'static str),
    /// `KNOWN`, `HOSTS`, `SHARES`, `PERMISSIONS`, `VISITS`, `PAIRED`, `WIFI` or `STAN`, and what was read of it so far.
    List(&'static str, Vec<u8>),
    Folder(&'static str),
    WriteSecret(&'static str, [u8; 32]),
    /// First beside the old one.
    WriteList(&'static str, String),
    Replace(&'static str),
}

#[derive(Default)]
pub struct Store {
    asks: VecDeque<Ask>,
    /// When it was begun.
    from: Option<u64>,
    /// To make a key without being asked, once: whoever can't store it would try for ever.
    tried: bool,
    pub host: Option<SignKey>,
    pub login: Option<[u8; 32]>,
    pub log: Vec<String>,
}

/// Usually both are there.
const SYSTEM: Ask = Ask::Folder(FOLDERS[0]);
const SSH: Ask = Ask::Folder(FOLDERS[1]);

fn key(seed: &[u8; 32]) -> SignKey {
    SignKey::Ed25519(SigningKey::from_bytes(seed))
}

fn public(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

fn new(path: &str) -> String {
    format!("{path}.new")
}

impl Store {
    pub fn poll(&mut self, world: &mut dyn World, now: u64) {
        if self.from.is_none_or(|at| now >= at + AGAIN_US && !world.door().ready && self.asks.is_empty()) {
            self.from = Some(now);
            // The one that makes the door ready is the last.
            self.asks = [Ask::Secret(HOST), Ask::Secret(LOGIN), Ask::List(HOSTS, Vec::new()), Ask::List(SHARES, Vec::new()), Ask::List(PERMISSIONS, Vec::new()), Ask::List(VISITS, Vec::new()), Ask::List(PAIRED, Vec::new()), Ask::List(WIFI, Vec::new()), Ask::List(STAN, Vec::new()), Ask::List(KNOWN, Vec::new())].into();
        }
        let door = world.door();
        door.looking = !door.ready && !self.asks.is_empty();
        if door.ready && self.asks.is_empty() {
            if core::mem::take(&mut door.changed) {
                self.asks = [SYSTEM, SSH, Ask::WriteList(KNOWN, keys::write(&door.known, door.off)), Ask::Replace(KNOWN)].into();
            } else if core::mem::take(&mut door.hosts_changed) {
                self.asks = [SYSTEM, SSH, Ask::WriteList(HOSTS, keys::write_hosts(&door.hosts)), Ask::Replace(HOSTS)].into();
            } else if core::mem::take(&mut door.shares_changed) {
                self.asks = [SYSTEM, SSH, Ask::WriteList(SHARES, shares::write(&door.shares)), Ask::Replace(SHARES)].into();
            } else if core::mem::take(&mut door.passes.changed) {
                self.asks = [SYSTEM, SSH, Ask::WriteList(PERMISSIONS, door.passes.text()), Ask::Replace(PERMISSIONS)].into();
            } else if core::mem::take(&mut door.visits.changed) {
                self.asks = [SYSTEM, Ask::WriteList(VISITS, door.visits.text()), Ask::Replace(VISITS)].into();
            } else if core::mem::take(&mut door.wired.changed) {
                self.asks = [SYSTEM, Ask::WriteList(NETWORK, door.wired.kept.text()), Ask::Replace(NETWORK)].into();
            } else if core::mem::take(&mut door.air.changed) {
                let text = door.air.paired.iter().map(|p| format!("{}\n", p.line)).collect();
                self.asks = [SYSTEM, SSH, Ask::WriteList(PAIRED, text), Ask::Replace(PAIRED)].into();
            } else if core::mem::take(&mut door.wifi.changed) {
                self.asks = [SYSTEM, Ask::WriteList(WIFI, door.wifi.text()), Ask::Replace(WIFI)].into();
            } else if core::mem::take(&mut door.stan.changed) {
                self.asks = [SYSTEM, Ask::WriteList(STAN, door.stan.text()), Ask::Replace(STAN)].into();
            } else if self.host.is_none() && (door.pairing || !door.off && !door.known.is_empty() && !core::mem::replace(&mut self.tried, true)) {
                // Also if somebody put `authorized_keys` on the card: a device without a screen can be reached that way.
                match generate() {
                    Some(seed) => self.asks = [SYSTEM, SSH, Ask::WriteSecret(HOST, seed)].into(),
                    None => {
                        self.log.push("ssh: no random numbers, so no key".into());
                        door.shut();
                    }
                }
            } else if core::mem::take(&mut door.wants_login)
                && self.login.is_none()
                && let Some(seed) = generate()
            {
                self.asks = [SYSTEM, SSH, Ask::WriteSecret(LOGIN, seed)].into();
            }
        }
        let door = world.door();
        door.storing = door.ready && !self.asks.is_empty();
        let Some(ask) = self.asks.front_mut() else { return };
        let done = match ask {
            Ask::Secret(path) => {
                let mut data = [0; 80];
                match world.read(path, 0, &mut data) {
                    Poll::Pending => return,
                    Poll::Ready(Ok(n)) => {
                        match core::str::from_utf8(&data[..n]).ok().and_then(|t| from_hex(t.trim())) {
                            Some(seed) => take(path, &seed, &mut self.host, &mut self.login, world.door()),
                            None => self.log.push(format!("{path} is damaged")),
                        }
                        Ok(())
                    }
                    Poll::Ready(Err(why)) => none_is_fine(why),
                }
            }
            Ask::List(path, text) => {
                let mut data = vec![0; 4096];
                match world.read(path, text.len() as u64, &mut data) {
                    Poll::Pending => return,
                    Poll::Ready(Ok(n)) if n > 0 && text.len() < LARGEST => {
                        text.extend(&data[..n]);
                        return;
                    }
                    Poll::Ready(result) => {
                        let text = String::from_utf8_lossy(text);
                        result.map(|_| ()).or_else(none_is_fine).map(|()| {
                            let door = world.door();
                            if *path == HOSTS {
                                door.hosts = keys::read_hosts(&text);
                            } else if *path == SHARES {
                                // Without a card it is read again and again: what somebody has done since stays.
                                if !core::mem::replace(&mut door.shares_known, true) {
                                    door.shares = shares::read(&text);
                                }
                            } else if *path == PERMISSIONS {
                                door.passes.read(&text);
                            } else if *path == VISITS {
                                door.visits.read(&text);
                            } else if *path == PAIRED {
                                if !core::mem::replace(&mut door.air.known, true) {
                                    door.air.paired = text.lines().filter_map(Paired::read).collect();
                                }
                            } else if *path == WIFI {
                                if !core::mem::replace(&mut door.wifi.known, true) {
                                    door.wifi.read(&text);
                                }
                            } else if *path == STAN {
                                // Somebody may have been quicker than the card.
                                if !core::mem::replace(&mut door.stan.known, true) && !door.stan.changed {
                                    door.stan.read(&text);
                                }
                            } else {
                                (door.known, door.off) = keys::read(&text);
                                door.ready = true;
                            }
                        })
                    }
                }
            }
            Ask::Folder(path) => match world.make_folder(path) {
                Poll::Pending => return,
                Poll::Ready(Err(Fault::Exists)) => Ok(()),
                Poll::Ready(done) => done,
            },
            Ask::WriteSecret(path, seed) => {
                let text = seed.iter().map(|b| format!("{b:02x}")).collect::<String>() + "\n";
                match world.write(path, 0, text.as_bytes()) {
                    Poll::Pending => return,
                    Poll::Ready(done) => done.map(|()| take(path, seed, &mut self.host, &mut self.login, world.door())),
                }
            }
            Ask::WriteList(path, text) => match world.write(&new(path), 0, text.as_bytes()) {
                Poll::Pending => return,
                Poll::Ready(done) => done,
            },
            Ask::Replace(path) => match world.replace(&new(path), path) {
                Poll::Pending => return,
                Poll::Ready(done) if *path == NETWORK => done.map(|()| self.log.push("net: address and name are on the card".into())),
                Poll::Ready(done) => done.map(|()| self.log.push(format!("ssh: who {} is on the card", match *path { KNOWN => "may come in", HOSTS => "others are", SHARES => "has storage for us", PAIRED => "is paired", WIFI => "has Wi-Fi for us", STAN => "answers for Stan", VISITS => "at home may be called", _ => "of the apps may do what" }))),
            },
        };
        let is_network = matches!(ask, Ask::Replace(NETWORK));
        self.asks.pop_front();
        if let Err(why) = done {
            self.log.push(format!("ssh: the card: {why}"));
            if self.asks.iter().any(|a| matches!(a, Ask::Replace(NETWORK))) || is_network {
                world.door().wired.failed = Some(format!("{why}"));
            }
            self.asks.clear();
            // Without a key of its own nobody can come.
            if self.host.is_none() {
                world.door().shut();
            }
        }
    }
}

fn generate() -> Option<[u8; 32]> {
    match SignKey::generate(KeyType::Ed25519, None) {
        Ok(SignKey::Ed25519(ref k)) => Some(k.to_bytes()),
        _ => None,
    }
}

/// A secret is there: from now on it is used, and the door shows its other half.
fn take(path: &str, seed: &[u8; 32], host: &mut Option<SignKey>, login: &mut Option<[u8; 32]>, door: &mut Door) {
    if path == HOST {
        door.host = Some(keys::print(&public(seed)));
        *host = Some(key(seed));
    } else {
        door.login = Some(keys::line(&public(seed), "flyback"));
        *login = Some(*seed);
    }
}

fn none_is_fine(why: Fault) -> Result<(), Fault> {
    if why == Fault::NotFound { Ok(()) } else { Err(why) }
}

pub fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let bytes = text.as_bytes();
    let mut out = [0; N];
    if bytes.len() != 2 * N {
        return None;
    }
    for (o, two) in out.iter_mut().zip(bytes.chunks(2)) {
        *o = (char::from(two[0]).to_digit(16)? * 16 + char::from(two[1]).to_digit(16)?) as u8;
    }
    Some(out)
}
