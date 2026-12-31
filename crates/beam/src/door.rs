//! Who may come in from the network, and what this device needs to go to others. The shell shows and changes it, the server (`crates/remote`) opens and closes by it and keeps it on
//! the card.

use crate::Air;
use alloc::{string::String, vec::Vec};

/// A computer that is let in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    /// ed25519
    pub key: [u8; 32],
    /// For people, as OpenSSH shows it: `SHA256:...`.
    pub print: String,
    pub name: String,
}

/// Another computer where somebody went from here, and said that it is the right one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    /// As it was called, with its port if that isn't the usual one: `name`, `[name]:2222`.
    pub name: String,
    /// ed25519
    pub key: [u8; 32],
    pub print: String,
}

/// Storage in the network that comes back after each start.
#[derive(Clone, PartialEq, Eq)]
pub struct Share {
    /// Its folder in `/net`.
    pub name: String,
    pub server: String,
    pub port: Option<u16>,
    pub share: String,
    /// With the hash of the password: whoever has it gets in as if it was the password.
    pub user: Option<(String, [u8; 16])>,
}

impl core::fmt::Debug for Share {
    /// Without the secret.
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{} //{}/{}", self.name, self.server, self.share)
    }
}

/// Whether an app may use the network, as a person has said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    /// As its folder is called. A game whose machine has a modem: the system's folder, a slash and its name.
    pub app: String,
    pub may: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Door {
    /// The card was read: before that nobody knows anything.
    pub ready: bool,
    /// Switched off by a person.
    pub off: bool,
    /// What it is called in the network.
    pub name: String,
    /// Where to call.
    pub address: Option<String>,
    /// What a computer sees of this device when it comes for the first time.
    pub host: Option<String>,
    pub known: Vec<Known>,
    /// `known` or `off` are to be written to the card.
    pub changed: bool,
    /// One that nobody knows may ask to be let in.
    pub pairing: bool,
    /// It did, and proved that the key is its own.
    pub asks: Option<Known>,
    /// What a person at the device said to that.
    pub answer: Option<bool>,
    /// Who works in the shell from elsewhere.
    pub here: Option<String>,
    /// Who records what is on the screen and what is heard.
    pub records: Option<String>,
    pub hosts: Vec<Host>,
    /// `hosts` are to be written to the card.
    pub hosts_changed: bool,
    /// Storage in the network, and whether it was read from the card.
    pub shares: Vec<Share>,
    pub shares_known: bool,
    /// `shares` are to be written to the card.
    pub shares_changed: bool,
    /// The lists are just read from the card.
    pub looking: bool,
    /// The public half of the key this device shows others, as a line for their `authorized_keys`. Set `wants_login` to have one made.
    pub login: Option<String>,
    pub wants_login: bool,
    /// The apps there are that want to use the network.
    pub apps: Vec<String>,
    /// What was said about them. One that is missing asks.
    pub passes: Vec<Pass>,
    /// `passes` are to be written to the card.
    pub passes_changed: bool,
    /// The app in front, which asks right now.
    pub app_asks: Option<String>,
    /// What a person said to that; `None`: neither yes nor no, it asks again the next time.
    pub app_told: Option<Option<bool>>,
    /// Controllers without a cable.
    pub air: Air,
}

impl Door {
    /// Whether anybody listens at all.
    pub fn is_open(&self) -> bool {
        self.ready && (self.pairing || !self.off && !self.known.is_empty())
    }

    pub fn finds(&self, key: &[u8; 32]) -> Option<&Known> {
        self.known.iter().find(|k| k.key == *key).filter(|_| !self.off)
    }

    /// Whether this app may use the network. `None`: nobody has said anything yet.
    pub fn may_call(&self, app: &str) -> Option<bool> {
        self.passes.iter().find(|p| p.app.eq_ignore_ascii_case(app)).map(|p| p.may)
    }

    /// All that have asked for the network or may do so: apps, and games with a modem that a person has answered.
    pub fn callers(&self) -> Vec<String> {
        let games = self.passes.iter().map(|p| &p.app).filter(|p| p.contains('/'));
        self.apps.iter().chain(games).cloned().collect()
    }

    /// `None`: it asks again.
    pub fn set_pass(&mut self, app: &str, may: Option<bool>) {
        self.passes.retain(|p| !p.app.eq_ignore_ascii_case(app));
        self.passes.extend(may.map(|may| Pass { app: app.to_ascii_lowercase(), may }));
        self.passes_changed = true;
    }

    /// Nobody can ask any more.
    pub fn shut(&mut self) {
        (self.pairing, self.asks, self.answer) = (false, None, None);
    }
}
