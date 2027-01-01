//! `wifi`, against a radio that the test plays.
mod common;

use common::{Desk, Fake};
use flyback_home::{BY_AIR, Setting, Tune, Wave};
use flyback_shell::Button;

fn desk() -> Desk {
    let mut w = Fake::new();
    w.values.insert("wifi", Setting { value: 0, min: 0, max: 1, words: &["off", "on"] });
    Desk::new(w, "/", 80)
}

fn line(d: &mut Desk, text: &str, turns: usize) {
    d.shell.text(text);
    d.shell.text("\n");
    (0..turns).for_each(|_| d.turn());
}

fn wave(name: &str, strength: i8, lock: &'static str) -> Wave {
    Wave { name: name.into(), strength, channel: 6, lock, needs_password: lock != "open", is_ours: lock == "open" || lock == "WPA2" }
}

/// The radio has started and looked around.
fn looks(d: &mut Desk) {
    d.world.door.wifi.works = true;
    d.world.door.wifi.state = "is on".into();
    (0..20).for_each(|_| d.turn());
    assert!(d.world.door.wifi.tune.take() == Some(Tune::Look));
    d.world.door.wifi.near = vec![wave("Light House", -45, "WPA2"), wave("Harbour", -70, "open"), wave("New One", -85, "only WPA3")];
    d.world.door.wifi.looked = true;
    (0..20).for_each(|_| d.turn());
}

#[test]
fn a_network_is_joined_and_kept() {
    let mut d = desk();
    assert_eq!(d.run("wifi"), "Wi-Fi is off\nNo network is kept. wifi scan shows those around, wifi join NAME goes to one");
    line(&mut d, "wifi scan", 20);
    assert_eq!(d.world.values["wifi"].value, 1);
    looks(&mut d);
    d.settle();
    assert_eq!(d.last(), "strong  WPA2          Light House\ngood    open          Harbour\nweak    only WPA3     New One");

    // A wrong password isn't kept, and none is ever seen.
    line(&mut d, "wifi join Light House", 20);
    looks(&mut d);
    line(&mut d, "not the one", 20);
    let Some(Tune::Join(to)) = d.world.door.wifi.tune.take() else { panic!("{}", d.last()) };
    assert!(to.name == "Light House" && to.password == "not the one");
    d.world.door.wifi.why = Some(("Light House".into(), "it doesn't let us in".into()));
    d.settle();
    assert!(d.last().contains("wifi: Light House: it doesn't let us in") && !d.last().contains("not the one"), "{}", d.last());
    assert!(d.world.door.wifi.kept.is_empty() && !d.world.door.wifi.changed);

    line(&mut d, "wifi join 'Light House'", 20);
    looks(&mut d);
    line(&mut d, "the right one", 20);
    assert!(matches!(d.world.door.wifi.tune.take(), Some(Tune::Join(_))));
    (d.world.door.wifi.inside, d.world.door.wifi.done) = (Some("Light House".into()), true);
    (d.world.door.wired.cable, d.world.door.address) = (Some((BY_AIR, true)), Some("192.0.2.7".into()));
    d.settle();
    assert!(d.last().contains("In Light House, with the address 192.0.2.7") && !d.last().contains("the right one"), "{}", d.last());
    assert!(d.world.door.wifi.text() == "Light House\tthe right one\n" && d.world.door.wifi.changed);
    assert_eq!(d.run("wifi"), "Wi-Fi is on, in Light House\nGoes by itself to Light House");
    assert!(d.run("ip").contains("link     Wi-Fi"), "{}", d.last());

    assert!(d.run("wifi remove Harbour").contains("Harbour isn't kept"));
    assert_eq!(d.run("wifi forget Light House"), "Light House is forgotten");
    assert!(d.world.door.wifi.kept.is_empty() && d.world.door.wifi.tune.take() == Some(Tune::Leave));
    assert_eq!((d.run("wifi off"), d.world.values["wifi"].value), ("Wi-Fi is off".into(), 0));
}

/// It is proven that the password fits, and then the cable carries the network.
#[test]
fn beside_a_cable_it_rests() {
    let mut d = desk();
    d.world.door.wired.cable = Some((1000, true));
    line(&mut d, "wifi join 'Light House'", 20);
    looks(&mut d);
    line(&mut d, "the right one", 20);
    (d.world.door.wifi.inside, d.world.door.wifi.done) = (Some("Light House".into()), true);
    d.settle();
    assert!(d.last().contains("Light House lets us in") && d.last().contains("when the cable is pulled out"), "{}", d.last());
    d.world.door.wifi.inside = None;
    assert_eq!(d.run("wifi").replace('\n', " "), "Wi-Fi is on and rests as long as the cable is plugged in: so Bluetooth has the antenna for itself Goes by itself to Light House");
    d.world.door.wired.cable = None;
    assert!(d.run("wifi").starts_with("Wi-Fi is on\n"), "{}", d.last());
}

/// Elsewhere the password stands behind the name. Here it is asked for, and a line with one is forgotten.
#[test]
fn a_password_in_the_line_is_in_no_history() {
    let mut d = desk();
    d.run("echo one");
    line(&mut d, "wifi join Light House not-the-one", 20);
    looks(&mut d);
    d.settle();
    assert_eq!(d.last().trim(), "wifi: wifi join Light House is enough, it asks for the password. This line isn't kept in the history");
    d.run("echo two");
    assert_eq!((d.run("history"), d.world.data("/home/.history")), ("echo one\necho two".into(), String::from("echo one\necho two\nhistory\n")));
}

/// Its password is another one now: whoever only hears that it doesn't fit has nowhere to type the new one.
#[test]
fn a_kept_password_that_is_wrong_can_be_replaced() {
    let mut d = desk();
    d.world.door.wifi.keep("Light House", "the old one");
    line(&mut d, "wifi join Light House", 20);
    d.world.door.wifi.works = true;
    (0..20).for_each(|_| d.turn());
    assert!(matches!(d.world.door.wifi.tune.take(), Some(Tune::Join(_))));
    d.world.door.wifi.why = Some(("Light House".into(), "it doesn't let us in".into()));
    d.settle();
    assert!(d.last().contains("it doesn't let us in") && d.last().contains("after wifi remove it asks"), "{}", d.last());
}

#[test]
fn what_does_not_work_is_said() {
    let mut d = desk();
    for (name, want) in [("New One", "only WPA3, which Flyback can't do"), ("Nowhere", "Nowhere isn't here")] {
        line(&mut d, &format!("wifi join {name}"), 20);
        looks(&mut d);
        d.settle();
        assert!(d.last().contains(want), "{}", d.last());
    }
    line(&mut d, "wifi join Light House", 20);
    looks(&mut d);
    line(&mut d, "short", 20);
    d.settle();
    assert!(d.last().contains("8 to 63") && d.world.door.wifi.tune.is_none(), "{}", d.last());
    d.world.door.wifi = Default::default();
    line(&mut d, "wifi scan", 20);
    d.world.door.wifi.state = "needs a file from the maker of the radio's chip: x, see help wifi".into();
    d.settle();
    assert!(d.last().contains("wifi: Wi-Fi needs a file"), "{}", d.last());
    assert!(d.run("wifi remove").contains("wifi [on|off|scan|join [name]|remove name]"), "{}", d.last());
}

/// The files of the chip came after somebody had switched it on: then `wifi on` looks for them once more.
#[test]
fn on_tries_once_more_what_did_not_work() {
    let mut d = desk();
    d.run("wifi on");
    for text in ["wifi on", "wifi scan"] {
        d.world.door.wifi.state = "needs a file from the maker of the radio's chip: x, see help wifi".into();
        line(&mut d, text, 20);
        // So the radio hears of it.
        assert!(d.world.door.wifi.state.is_empty() && d.world.values["wifi"].value == 1, "{text}");
        for (key, down) in [(0xE0, true), (0x06, true), (0x06, false), (0xE0, false)] {
            d.shell.key(key, down);
        }
        d.settle();
    }
}

#[test]
fn without_a_name_it_asks() {
    let mut d = desk();
    line(&mut d, "wifi join", 20);
    looks(&mut d);
    let asked = d.last();
    assert!(asked.contains("Which network?") && asked.contains("Light House") && asked.contains("Harbour") && !asked.contains("New One"), "{asked}");
    d.push(Button::Right);
    d.push(Button::Ok);
    looks(&mut d);
    let Some(Tune::Join(to)) = d.world.door.wifi.tune.take() else { panic!("{}", d.last()) };
    // An open one: nobody is asked for a password.
    assert!(to.name == "Harbour" && to.password.is_empty());
}
