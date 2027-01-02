//! Who may come in from the network, and what this device needs to go to others. The shell shows and changes it, the server (`crates/remote`) opens and closes by it and keeps it on
//! the card.

use crate::{Air, Gift, Passes, Stan, Visits, Wifi, Wired};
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
    /// Something of it is on its way to the card.
    pub storing: bool,
    /// The lists are just read from the card.
    pub looking: bool,
    /// The public half of the key this device shows others, as a line for their `authorized_keys`. Set `wants_login` to have one made.
    pub login: Option<String>,
    pub wants_login: bool,
    /// What apps may do.
    pub passes: Passes,
    /// Whom at home the commands for the old services may call.
    pub visits: Visits,
    /// What an app hands over, until the command has it that asks about it.
    pub gift: Option<Gift>,
    /// Its address in the network, and what is to become of it.
    pub wired: Wired,
    /// Controllers without a cable.
    pub air: Air,
    /// The network without one.
    pub wifi: Wifi,
    /// Which computer answers for him.
    pub stan: Stan,
    pub steer: Steer,
}

/// Why he neither sees nor presses anything then.
pub const TAKEN: &str = "a program on a PC has the screen and the keys";

/// Stan at the screen and the keys, as a program on a PC has them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Steer {
    /// A person has given him the keys, for what he does just now.
    pub on: bool,
    /// And has pressed something since: they are theirs again.
    pub touched: bool,
    /// A page of the menu is open, or the bar: a question of the shell's would stand behind it.
    pub menu: bool,
    /// A program on a PC has screen and keys: neither he nor anybody he asks can change that.
    pub taken: bool,
    /// A message of `flyback_control` from him, and what came of it.
    pub asks: Option<Vec<u8>>,
    pub answer: Option<Vec<u8>>,
}

impl Door {
    /// Whether anybody listens at all.
    pub fn is_open(&self) -> bool {
        self.ready && (self.pairing || !self.off && !self.known.is_empty())
    }

    /// Whether the card has all that was changed here.
    pub fn is_stored(&self) -> bool {
        !self.ready || !(self.storing || self.changed || self.hosts_changed || self.shares_changed || self.passes.changed || self.visits.changed || self.air.changed || self.wifi.changed || self.stan.changed || self.wired.changed)
    }

    pub fn finds(&self, key: &[u8; 32]) -> Option<&Known> {
        self.known.iter().find(|k| k.key == *key).filter(|_| !self.off)
    }

    /// Nobody can ask any more.
    pub fn shut(&mut self) {
        (self.pairing, self.asks, self.answer) = (false, None, None);
    }
}
