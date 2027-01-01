//! Where this device is in the network: asks for an address there (DHCP) or takes the one that a person has given, and puts the one before back if nobody
//! keeps a new one. All that holds an address follows from what `poll` tells.

use alloc::{boxed::Box, format, string::String, vec::Vec};
use flyback_home::{Door, Fixed, Kept, Link, Move, TRIAL_US, Trial, is_name};
use smoltcp::iface::{Interface, SocketHandle, SocketSet};
use smoltcp::socket::dhcpv4;
use smoltcp::time::Duration;
use smoltcp::wire::{DhcpOption, EthernetAddress, IpCidr, Ipv4Cidr};

/// The DHCP option for what a device is called.
const HOST_NAME: u8 = 12;
/// Whoever has asked for another address hears first that it comes: the answer may go over the one that goes.
const LEAVE_US: u64 = 1_000_000;
/// Asked again, the network has so long to answer until the address is given up.
const RENEW_US: u64 = 15_000_000;
/// A switch may drop the first question right after the cable came to life, and the default is to wait 10 s.
const AGAIN: Duration = Duration::from_secs(2);

/// What changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moved {
    /// Another address, another router or other servers for names. `None`: there is none now.
    To(Option<Link>),
    /// For the person in front of it.
    Said(String),
}

pub struct Addresses {
    mac: [u8; 6],
    /// Of config.txt.
    usual: String,
    dhcp: Option<SocketHandle>,
    /// What it asks the network with, if that is what is wanted.
    begun: bool,
    /// The address in use.
    link: Option<Link>,
    /// Since when a wish waits.
    asked: Option<u64>,
    /// Until then the old address goes on, though the network hasn't said yes again.
    renews: Option<u64>,
    pub log: Vec<String>,
}

impl Addresses {
    /// `usual`: the name without another one. What was kept is taken as it is: it was on trial once.
    pub fn new(mac: [u8; 6], usual: String, kept: Kept, door: &mut Door) -> Self {
        door.name = kept.name.clone().unwrap_or_else(|| usual.clone());
        let w = &mut door.wired;
        (w.mac, w.fixed) = (mac, kept.fixed.clone());
        w.kept = kept;
        Self { mac, usual, dhcp: None, begun: false, link: None, asked: None, renews: None, log: Vec::new() }
    }

    /// Another cable, or none: maybe another network. `mac`: ours there.
    pub fn plugged(&mut self, cable: Option<(u32, bool)>, mac: [u8; 6], interface: &mut Interface, sockets: &mut SocketSet, door: &mut Door) {
        (door.wired.cable, door.wired.mac) = (cable, mac);
        if self.mac != mac {
            self.mac = mac;
            interface.set_hardware_addr(EthernetAddress(mac).into());
        }
        self.renews = None;
        if let Some(dhcp) = self.dhcp {
            sockets.get_mut::<dhcpv4::Socket>(dhcp).reset();
        }
    }

    /// Call in every turn.
    pub fn poll(&mut self, now: u64, interface: &mut Interface, sockets: &mut SocketSet, door: &mut Door) -> Option<Moved> {
        if let Some(said) = self.wish(now, sockets, door) {
            return Some(Moved::Said(said));
        }
        if let Some(trial) = door.wired.trial.take_if(|t| now >= t.until) {
            self.log.push(format!("net: nobody has kept {}", shown(&door.wired.fixed)));
            let said = format!("Nobody has kept the new address: {} is back", shown(&trial.back));
            self.turn(trial.back, sockets, door);
            return Some(Moved::Said(said));
        }
        if !self.begun {
            self.begun = true;
            if door.wired.fixed.is_none() {
                self.dhcp = Some(sockets.add(asking(&door.name)));
            }
        }
        let link = self.link(now, sockets, door)?;
        if link == self.link {
            return None;
        }
        self.link.clone_from(&link);
        set(interface, &link);
        door.address = link.as_ref().map(|l| format!("{}", l.address));
        if let Some(l) = &link {
            self.log.push(format!("net: {}/{} {}", l.address, l.prefix, if door.wired.fixed.is_some() { "as it was set" } else { "from the network" }));
        }
        Some(Moved::To(link))
    }

    /// Does what somebody wants. What it says is for a person.
    fn wish(&mut self, now: u64, sockets: &mut SocketSet, door: &mut Door) -> Option<String> {
        let Some(wish) = &door.wired.wish else {
            self.asked = None;
            return None;
        };
        if matches!(wish, Move::To(..) | Move::Back | Move::Renew) && now < *self.asked.get_or_insert(now) + LEAVE_US {
            return None;
        }
        match door.wired.wish.take()? {
            Move::To(to, keeps) => {
                let before = door.wired.fixed.clone();
                // From where nobody has kept anything yet it goes back to what was before that.
                let back = door.wired.trial.take().map_or(before.clone(), |t| t.back);
                if to != before {
                    self.turn(to.clone(), sockets, door);
                }
                if keeps {
                    keep(door);
                } else if to != back {
                    door.wired.trial = Some(Trial { back, until: now + TRIAL_US });
                }
            }
            Move::Back => {
                if let Some(trial) = door.wired.trial.take() {
                    self.turn(trial.back, sockets, door);
                }
            }
            Move::Keep => {
                if door.wired.trial.take().is_some() {
                    keep(door);
                }
            }
            Move::Renew => self.renew(now, sockets, door),
            Move::Name(name) => {
                let name = name.filter(|n| is_name(n));
                door.name = name.clone().unwrap_or_else(|| self.usual.clone());
                self.log.push(format!("net: called {}", door.name));
                door.wired.kept.name = name;
                (door.wired.changed, door.wired.failed) = (true, None);
                // The router is to know it, too.
                if let Some(old) = self.dhcp.take() {
                    sockets.remove(old);
                    self.dhcp = Some(sockets.add(asking(&door.name)));
                    self.renews = Some(now + RENEW_US);
                }
            }
        }
        None
    }

    fn renew(&mut self, now: u64, sockets: &mut SocketSet, door: &mut Door) {
        if let (Some(dhcp), Some(_)) = (self.dhcp, door.wired.cable) {
            sockets.get_mut::<dhcpv4::Socket>(dhcp).reset();
            self.renews = Some(now + RENEW_US);
            // Until it has answered again nobody has given it.
            door.wired.server = None;
        }
    }

    /// From now on it is this one.
    fn turn(&mut self, to: Option<Fixed>, sockets: &mut SocketSet, door: &mut Door) {
        if let Some(dhcp) = self.dhcp.take() {
            sockets.remove(dhcp);
        }
        (self.begun, self.renews) = (false, None);
        (door.wired.fixed, door.wired.server) = (to, None);
    }

    /// Which address holds. `None`: as before.
    fn link(&mut self, now: u64, sockets: &mut SocketSet, door: &mut Door) -> Option<Option<Link>> {
        let w = &mut door.wired;
        if let Some(f) = &w.fixed {
            let holds = self.link.as_ref().is_some_and(|l| (l.address, l.prefix, l.router) == (f.address, f.prefix, f.router) && l.names == f.names);
            if self.link.is_some() == w.cable.is_some() && (holds || w.cable.is_none()) {
                return None;
            }
            return Some(w.cable.map(|_| Link { address: f.address, prefix: f.prefix, router: f.router, names: f.names.clone(), mac: self.mac }));
        }
        let event = self.dhcp.and_then(|dhcp| match sockets.get_mut::<dhcpv4::Socket>(dhcp).poll() {
            None => None,
            Some(dhcpv4::Event::Deconfigured) => Some(None),
            Some(dhcpv4::Event::Configured(lease)) => {
                let link = Link { address: lease.address.address(), prefix: lease.address.prefix_len(), router: lease.router, names: lease.dns_servers.to_vec(), mac: self.mac };
                Some(Some((link, lease.server.address)))
            }
        });
        match event {
            Some(Some((link, server))) => {
                (self.renews, w.server) = (None, Some(server));
                Some(Some(link))
            }
            Some(None) if self.renews.is_some() => None,
            Some(None) => {
                w.server = None;
                Some(None)
            }
            // Asked again, it doesn't answer any more.
            None if self.renews.take_if(|until| now >= *until).is_some() => {
                w.server = None;
                Some(None)
            }
            None => None,
        }
    }
}

fn set(interface: &mut Interface, link: &Option<Link>) {
    interface.update_ip_addrs(|a| {
        a.clear();
        if let Some(l) = link {
            let _ = a.push(IpCidr::Ipv4(Ipv4Cidr::new(l.address, l.prefix)));
        }
    });
    interface.routes_mut().remove_default_ipv4_route();
    // Lines of TCP that are open with the old address end by themselves: smoltcp looks before it sends.
    if let Some(router) = link.as_ref().and_then(|l| l.router) {
        let _ = interface.routes_mut().add_default_ipv4_route(router);
    }
}

fn keep(door: &mut Door) {
    let w = &mut door.wired;
    w.kept.fixed.clone_from(&w.fixed);
    (w.changed, w.failed) = (true, None);
}

fn shown(to: &Option<Fixed>) -> String {
    to.as_ref().map_or_else(|| "the one from the network".into(), |f| format!("{}", f.address))
}

/// Asks the network for an address, and says there what this device is called.
fn asking(name: &str) -> dhcpv4::Socket<'static> {
    let mut dhcp = dhcpv4::Socket::new();
    // The socket only borrows them. They are a few bytes, and nobody changes a name often.
    let name: &'static [u8] = Box::leak(Box::<[u8]>::from(name.as_bytes()));
    dhcp.set_outgoing_options(Box::leak(Box::new([DhcpOption { kind: HOST_NAME, data: name }])));
    let mut retry = dhcp.get_retry_config();
    retry.discover_timeout = AGAIN;
    dhcp.set_retry_config(retry);
    dhcp
}
