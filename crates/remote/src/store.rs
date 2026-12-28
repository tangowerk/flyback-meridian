//! The key of this device and those who may come in, on the card. One question to the world at a time, asked until it is answered.

use crate::keys;
use alloc::{collections::VecDeque, format, string::String, vec, vec::Vec};
use core::task::Poll;
use luneo_beam_home::{Fault, World};
use sunset::{KeyType, SignKey, ed25519_dalek::SigningKey};

pub const FOLDER: &str = "/ssh";
/// The secret half: nobody gets to read it, see the kernel's `World`.
pub const HOST: &str = "/ssh/host";
pub const KNOWN: &str = "/ssh/authorized_keys";
const NEW: &str = "/ssh/authorized_keys.new";
/// More would be another file.
const LARGEST: usize = 64 << 10;
/// Without a card it is tried again after this long.
const AGAIN_US: u64 = 5_000_000;

enum Ask {
    Host,
    Known(Vec<u8>),
    Folder,
    WriteHost([u8; 32]),
    WriteKnown(String),
    Replace,
}

#[derive(Default)]
pub struct Store {
    asks: VecDeque<Ask>,
    /// When it was begun.
    from: Option<u64>,
    pub host: Option<SignKey>,
    pub log: Vec<String>,
}

fn key(seed: &[u8; 32]) -> SignKey {
    SignKey::Ed25519(SigningKey::from_bytes(seed))
}

fn show(seed: &[u8; 32]) -> String {
    keys::print(&SigningKey::from_bytes(seed).verifying_key().to_bytes())
}

impl Store {
    pub fn poll(&mut self, world: &mut dyn World, now: u64) {
        if self.from.is_none_or(|at| now >= at + AGAIN_US && !world.door().ready && self.asks.is_empty()) {
            self.from = Some(now);
            self.asks = [Ask::Host, Ask::Known(Vec::new())].into();
        }
        let door = world.door();
        if door.ready && self.asks.is_empty() {
            if core::mem::take(&mut door.changed) {
                self.asks = [Ask::Folder, Ask::WriteKnown(keys::write(&door.known, door.off)), Ask::Replace].into();
            } else if door.pairing && self.host.is_none() {
                match &SignKey::generate(KeyType::Ed25519, None) {
                    Ok(SignKey::Ed25519(k)) => self.asks = [Ask::Folder, Ask::WriteHost(k.to_bytes())].into(),
                    _ => {
                        self.log.push("ssh: no random numbers, so no key".into());
                        door.shut();
                    }
                }
            }
        }
        let Some(ask) = self.asks.front_mut() else { return };
        let done = match ask {
            Ask::Host => {
                let mut data = [0; 80];
                match world.read(HOST, 0, &mut data) {
                    Poll::Pending => return,
                    Poll::Ready(Ok(n)) => {
                        match core::str::from_utf8(&data[..n]).ok().and_then(|t| from_hex(t.trim())) {
                            Some(seed) => {
                                world.door().host = Some(show(&seed));
                                self.host = Some(key(&seed));
                            }
                            None => self.log.push(format!("{HOST} is damaged")),
                        }
                        Ok(())
                    }
                    Poll::Ready(Err(why)) => none_is_fine(why),
                }
            }
            Ask::Known(text) => {
                let mut data = vec![0; 4096];
                match world.read(KNOWN, text.len() as u64, &mut data) {
                    Poll::Pending => return,
                    Poll::Ready(Ok(n)) if n > 0 && text.len() < LARGEST => {
                        text.extend(&data[..n]);
                        return;
                    }
                    Poll::Ready(result) => {
                        let (known, off) = keys::read(&String::from_utf8_lossy(text));
                        result.map(|_| ()).or_else(none_is_fine).map(|()| {
                            let door = world.door();
                            (door.known, door.off, door.ready) = (known, off, true);
                        })
                    }
                }
            }
            Ask::Folder => match world.make_folder(FOLDER) {
                Poll::Pending => return,
                Poll::Ready(Err(Fault::Exists)) => Ok(()),
                Poll::Ready(done) => done,
            },
            Ask::WriteHost(seed) => {
                let text = seed.iter().map(|b| format!("{b:02x}")).collect::<String>() + "\n";
                match world.write(HOST, 0, text.as_bytes()) {
                    Poll::Pending => return,
                    Poll::Ready(done) => done.map(|()| {
                        world.door().host = Some(show(seed));
                        self.host = Some(key(seed));
                    }),
                }
            }
            Ask::WriteKnown(text) => match world.write(NEW, 0, text.as_bytes()) {
                Poll::Pending => return,
                Poll::Ready(done) => done,
            },
            Ask::Replace => match world.replace(NEW, KNOWN) {
                Poll::Pending => return,
                Poll::Ready(done) => done.map(|()| self.log.push("ssh: who may come in is on the card".into())),
            },
        };
        self.asks.pop_front();
        if let Err(why) = done {
            self.log.push(format!("ssh: the card: {why}"));
            self.asks.clear();
            // Without a key of its own nobody can come.
            if self.host.is_none() {
                world.door().shut();
            }
        }
    }
}

fn none_is_fine(why: Fault) -> Result<(), Fault> {
    if why == Fault::NotFound { Ok(()) } else { Err(why) }
}

fn from_hex(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    let mut out = [0; 32];
    if bytes.len() != 64 {
        return None;
    }
    for (o, two) in out.iter_mut().zip(bytes.chunks(2)) {
        *o = (char::from(two[0]).to_digit(16)? * 16 + char::from(two[1]).to_digit(16)?) as u8;
    }
    Some(out)
}
