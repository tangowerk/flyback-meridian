//! `ip` and `hostname`: what people and scripts read and type. How a change is done and comes back is tested in crates/net.
mod common;

use common::{Desk, Fake};
use flyback_home::*;
use std::cell::RefCell;

thread_local!(static LINK: RefCell<Option<Link>> = const { RefCell::new(None) });

const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 1);

fn link(address: [u8; 4]) -> Link {
    Link { address: address.into(), prefix: 24, router: Some(ROUTER), names: vec![ROUTER], mac: [2, 0, 0, 0, 0, 9] }
}

/// Only knows where it is.
struct Cable;

impl Net for Cable {
    fn link(&self) -> Option<Link> {
        LINK.with_borrow(Clone::clone)
    }
    fn open(&mut self, _: Way) -> Result<LineId, Fault> {
        Err(Fault::NotFound)
    }
    fn stage(&mut self, _: LineId) -> Stage {
        Stage::Failed(Fault::NotFound)
    }
    fn send(&mut self, _: LineId, _: &[u8]) -> usize {
        0
    }
    fn send_to(&mut self, _: LineId, _: SocketAddrV4, _: &[u8], _: Option<u8>) -> Option<u64> {
        None
    }
    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }
    fn news(&mut self, _: LineId) -> Option<News> {
        None
    }
    fn finish(&mut self, _: LineId) {}
    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
    fn close(&mut self, _: LineId) {}
}

/// What the main loop does with a wish, at once.
fn done(world: &mut Fake, now: u64) {
    let door = &mut world.door;
    let w = &mut door.wired;
    // The card takes it.
    w.changed = false;
    match w.wish.take() {
        Some(Move::To(to, keeps)) => {
            let back = w.trial.take().map_or(w.fixed.clone(), |t| t.back);
            w.trial = (!keeps && back != to).then_some(Trial { back, until: now + TRIAL_US });
            if keeps {
                w.kept.fixed.clone_from(&to);
            }
            w.fixed = to;
        }
        Some(Move::Back) => w.fixed = w.trial.take().and_then(|t| t.back),
        Some(Move::Keep) => {
            w.trial = None;
            w.kept.fixed.clone_from(&w.fixed);
        }
        Some(Move::Name(name)) => {
            door.name = name.clone().unwrap_or("beam".into());
            w.kept.name = name;
        }
        Some(Move::Renew) => w.server = Some(ROUTER),
        None => return,
    }
    let link = match &w.fixed {
        Some(f) => Link { address: f.address, prefix: f.prefix, router: f.router, names: f.names.clone(), mac: [2, 0, 0, 0, 0, 9] },
        None => link([192, 168, 7, 30]),
    };
    LINK.set(Some(link));
}

fn desk() -> Desk {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    LINK.set(Some(link([192, 168, 7, 30])));
    d.world.net = Box::new(Cable);
    d.world.door.wired = Wired { mac: [2, 0, 0, 0, 0, 9], cable: Some((1000, true)), server: Some(ROUTER), ..Wired::default() };
    d.after = Some(done);
    d
}

#[test]
fn how_it_stands() {
    let mut d = desk();
    let all = "address  192.168.7.30/24\nmask     255.255.255.0\ngateway  192.168.7.1\nnames    192.168.7.1\nfrom     the network, DHCP of 192.168.7.1\nlink     Ethernet, 1000 Mbit/s\nmac      02:00:00:00:00:09\nname     beam";
    for line in ["ip", "ip a", "ip addr", "ip r", "ip route show", "ipconfig", "ipconfig /all", "ifconfig", "route"] {
        assert_eq!(d.run(line), all, "{line}");
    }
    let values: Vec<String> = ["address", "mask", "gateway", "names", "from", "link", "mac", "name"].iter().map(|w| d.run(&format!("ip get {w}"))).collect();
    assert_eq!(values, ["192.168.7.30/24", "255.255.255.0", "192.168.7.1", "192.168.7.1", "dhcp 192.168.7.1", "1000", "02:00:00:00:00:09", "beam"]);
    assert_eq!(d.run("ip get left; echo $?"), "1");
    assert_eq!(d.run("a=$(ip get address); echo ${a%/*}"), "192.168.7.30");
    assert!(d.run("ip get x").starts_with("ip: get what? One of address mask"));
    LINK.set(None);
    d.world.door.wired.server = None;
    assert!(d.run("ip").starts_with("address  none yet: the network is asked\nfrom     the network, DHCP\n"), "{}", d.last());
    d.world.door.wired.cable = None;
    assert!(d.run("ip").starts_with("address  none: there is no cable\n") && d.last().contains("link     no cable"), "{}", d.last());
    assert_eq!(d.run("ip renew"), "ip: there is no cable");
}

#[test]
fn another_address() {
    let mut d = desk();
    let trial = "On trial for 120 s: 192.168.7.50/24\nip keep keeps it. Without that the one from the network comes back by itself, and also with a restart";
    assert_eq!(d.run("ip set 192.168.7.50/24 192.168.7.1 9.9.9.9"), trial);
    let fixed = Fixed { address: [192, 168, 7, 50].into(), prefix: 24, router: Some(ROUTER), names: vec![[9, 9, 9, 9].into()] };
    assert_eq!((d.world.door.wired.fixed.as_ref(), &d.world.door.wired.kept), (Some(&fixed), &Kept::default()));
    assert!(d.run("ip | cat").contains("from     fixed\n         on trial: 120 s, then the one from the network is back. ip keep keeps it\n"), "{}", d.last());
    assert_eq!(d.run("ip keep"), "Kept: 192.168.7.50/24");
    assert_eq!((d.world.door.wired.kept.fixed.as_ref(), &d.world.door.wired.trial), (Some(&fixed), &None));
    assert_eq!(d.run("ip get from; ip keep; ip back; ip renew"), "fixed\nip: nothing is on trial\nip: nothing is on trial. ip dhcp takes the address from the network again\nip: the address is fixed. ip dhcp takes one from the network");
    assert_eq!(d.run("ip set 192.168.7.50/24 192.168.7.1 9.9.9.9"), "It is 192.168.7.50/24 already");
    // Back to the network: on trial, too, as it may have none for us.
    assert!(d.run("ip dhcp").starts_with("On trial for 120 s: the address from the network\nip keep keeps it. Without that 192.168.7.50 comes back"), "{}", d.last());
    assert_eq!(d.run("ip back; ip get address"), "Back to 192.168.7.50\n192.168.7.50/24");
    assert_eq!(d.run("ip dhcp -k; ip get address; ip renew"), "From now on it is the address from the network\n192.168.7.30/24\n192.168.7.30/24");
    assert_eq!(d.world.door.wired.kept, Kept::default());
}

#[test]
fn into_a_pipe() {
    let mut d = desk();
    assert_eq!(d.run("ip set 192.168.7.50 | head -n 1; ip back | cat"), "On trial for 120 s: 192.168.7.50/24\nBack to the one from the network");
}

#[test]
fn ways_to_say_it() {
    let mut d = desk();
    let got = |d: &mut Desk, line: &str| {
        d.run(line);
        let f = d.world.door.wired.fixed.clone().unwrap_or_else(|| panic!("{line}: {}", d.last()));
        d.run("ip back");
        format!("{}/{} {:?} {:?}", f.address, f.prefix, f.router, f.names)
    };
    for (line, said) in [
        // In the same network the rest stays.
        ("ip set 192.168.7.50", "192.168.7.50/24 Some(192.168.7.1) [192.168.7.1]"),
        ("ip set 192.168.7.50 255.255.255.0 192.168.7.2", "192.168.7.50/24 Some(192.168.7.2) [192.168.7.2]"),
        ("ip set 10.1.2.3/255.255.0.0", "10.1.2.3/16 None []"),
        ("ip set 10.1.2.3/8 none 10.0.0.1 10.0.0.2", "10.1.2.3/8 None [10.0.0.1, 10.0.0.2]"),
    ] {
        assert_eq!(got(&mut d, line), said, "{line}");
    }
    for (line, said) in [
        ("ip set 192.168.7.50/99", "ip: 99 isn't a mask like 24 or 255.255.255.0"),
        ("ip set 192.168.7.500", "ip: 192.168.7.500 isn't an address like 192.168.1.50"),
        ("ip set 192.168.7.255/24", "ip: the first and the last address of a network belong to no computer"),
        ("ip set 192.168.7.50/24 192.168.8.1", "ip: the gateway has to be another computer in the same network"),
        ("ip set 192.168.7.50/24 192.168.7.1 1.1.1.1 2.2.2.2 3.3.3.3 4.4.4.4", "ip: a name server has no such address, and more than 3 are too many"),
        ("ip set 127.0.0.1", "ip: no computer can have this address"),
    ] {
        assert_eq!(d.run(line), said, "{line}");
        assert_eq!((&d.world.door.wired.fixed, &d.world.door.wired.trial), (&None, &None));
    }
    for line in ["ip addr add 10.0.0.1/8 dev eth0", "ip x", "ip -k", "ip keep now"] {
        assert!(d.run(line).starts_with("ip: Use: ip [get value"), "{line}: {}", d.last());
    }
}

/// Without words it asks for each, with what it is now.
#[test]
fn asked_one_by_one() {
    let mut d = desk();
    let typed = |d: &mut Desk, words: [&str; 3]| {
        d.run("ip set");
        for w in words {
            d.shell.text(&format!("{w}\n"));
            d.settle();
        }
        let f = d.world.door.wired.fixed.clone();
        d.run("ip back");
        f.map(|f| format!("{}/{} {:?} {:?}", f.address, f.prefix, f.router, f.names))
    };
    assert_eq!(typed(&mut d, ["192.168.7.60/24", "", ""]).as_deref(), Some("192.168.7.60/24 Some(192.168.7.1) [192.168.7.1]"));
    assert_eq!(typed(&mut d, ["", "", "none"]).as_deref(), Some("192.168.7.30/24 Some(192.168.7.1) []"));
    assert_eq!(typed(&mut d, ["10.0.0.2/8", "none", "none"]).as_deref(), Some("10.0.0.2/8 None []"));
    assert_eq!(typed(&mut d, ["10.0.0.2/8", "none", "10.0.0.1 9.9.9.9"]).as_deref(), Some("10.0.0.2/8 None [10.0.0.1, 9.9.9.9]"));
    assert_eq!(typed(&mut d, ["10.0.0.2/8", "", ""]), None);
}

/// Whoever came by SSH can't lock themselves out.
#[test]
fn from_elsewhere() {
    let mut d = desk();
    d.world.door.here = Some("pc".into());
    assert!(d.run("ip set 192.168.7.50 -k").starts_with("ip: without a trial a mistake would lock you out"), "{}", d.last());
    assert_eq!(d.world.door.wired.fixed, None);
    assert!(d.run("ip set 192.168.7.50").ends_with("Your connection ends now. Come back within that time: ssh to 192.168.7.50, and say ip keep there"), "{}", d.last());
    // In one line with it nobody can have seen whether it works: the main loop still has it before it.
    d.run("ip back");
    d.after = None;
    d.world.door.wired.wish = Some(Move::To(None, false));
    assert_eq!(d.run("ip keep"), "ip: the new address isn't there yet. Look first whether it works");
}

#[test]
fn a_name() {
    let mut d = desk();
    assert_eq!(d.run("hostname tv; hostname; ip get name; uname -n"), "tv\ntv\ntv\ntv");
    assert_eq!(d.world.door.wired.kept.name.as_deref(), Some("tv"));
    for name in ["-tv", "t.v", "tv-", "ä", &"a".repeat(33)] {
        assert!(d.run(&format!("hostname -- '{name}'")).contains("can't be a name"), "{name}: {}", d.last());
    }
    assert_eq!(d.run("hostname -r"), "beam");
    assert_eq!(d.world.door.wired.kept.name, None);
}

#[test]
fn the_card_doesnt_take_it() {
    let mut d = desk();
    fn fails(world: &mut Fake, now: u64) {
        let is_new = matches!(world.door.wired.wish, Some(Move::Keep));
        done(world, now);
        if is_new {
            world.door.wired.failed = Some("the card is full".into());
        }
    }
    d.after = Some(fails);
    d.run("ip set 192.168.7.50");
    assert_eq!(d.run("ip keep; echo $?; ip keep"), "ip: it holds until the next start, the card doesn't take it: the card is full\n1\nip: nothing is on trial");
}
