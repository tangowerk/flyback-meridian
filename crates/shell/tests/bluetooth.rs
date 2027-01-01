//! `bluetooth`, against a radio that the test plays.
mod common;

use common::{Desk, Fake};
use flyback_home::{Near, Paired, Seek, Setting};
use flyback_shell::Button;

fn desk() -> Desk {
    let mut w = Fake::new();
    w.values.insert("bluetooth", Setting { value: 0, min: 0, max: 1, words: &["off", "on"] });
    Desk::new(w, "/", 80)
}

fn begin(d: &mut Desk, line: &str, turns: usize) {
    d.shell.text(line);
    d.shell.text("\n");
    (0..turns).for_each(|_| d.turn());
}

fn near(name: &str, strength: i8) -> Near {
    Near { kind: "controller", name: name.into(), strength }
}

fn paired(name: &str, here: bool) -> Paired {
    Paired { name: name.into(), what: Default::default(), here, battery: None, line: String::new() }
}

#[test]
fn a_controller_is_paired_by_the_one_who_holds_it() {
    let mut d = desk();
    assert_eq!(d.run("bluetooth"), "Bluetooth is off\nNothing is paired. bluetooth pair does it");
    begin(&mut d, "bluetooth pair", 20);
    assert_eq!((d.world.values["bluetooth"].value, d.world.door.air.seek.take()), (1, Some(Seek::Look(60))));
    d.world.door.air.works = true;
    d.world.door.air.near = vec![near("Far Pad", -80), near("My Pad", -45), near("", -90)];
    // It waits for others, and has the nearest in front.
    (0..2100).for_each(|_| d.turn());
    d.settle();
    let asked = d.last();
    assert!(asked.contains("Which one is yours?") && asked.find("My Pad") < asked.find("Far Pad") && asked.contains("a controller without a name"), "{asked}");
    assert_eq!(d.world.door.air.seek, None);
    d.push(Button::Ok);
    assert_eq!(d.world.door.air.seek.take(), Some(Seek::Pair(1)));
    d.world.door.air.paired = vec![paired("My Pad", true)];
    d.world.door.air.done = true;
    d.settle();
    assert!(d.last().contains("My Pad is paired"), "{}", d.last());

    d.world.door.air.state = "is on".into();
    d.world.door.air.paired.push(paired("Old Pad", false));
    assert_eq!(d.run("bluetooth"), "Bluetooth is on\n1  My Pad, here\n2  Old Pad");
    for (says, want) in [("80 %", "80 %"), ("medium, charging", "medium, charging")] {
        d.world.door.air.paired[0].battery = Some(says.into());
        assert_eq!(d.run("bluetooth"), format!("Bluetooth is on\n1  My Pad, here, battery {want}\n2  Old Pad"));
    }
    assert_eq!(d.run("bluetooth list"), d.run("bluetooth"));
    assert_eq!(d.run("bluetooth forget 1"), "bluetooth: that is now bluetooth remove 1");
    assert!(d.run("bluetooth remove 3").contains("which one") && d.run("bluetooth remove").contains("bluetooth [list|on|off|pair|remove n]"));
    assert_eq!((d.run("bluetooth remove 2"), d.world.door.air.seek.take()), ("Old Pad is forgotten".into(), Some(Seek::Forget(1))));
    assert_eq!((d.run("bluetooth off"), d.world.values["bluetooth"].value), ("Bluetooth is off".into(), 0));
}

#[test]
fn pairing_goes_wrong() {
    let mut d = desk();
    // Nobody calls.
    begin(&mut d, "bluetooth pair", 5);
    d.world.door.air.works = true;
    (0..60_100).for_each(|_| d.turn());
    assert!(d.last().contains("nothing called"), "{}", d.last());
    // The chip doesn't work.
    (d.world.door.air.works, d.world.door.air.state) = (false, "doesn't work: no answer".into());
    begin(&mut d, "bluetooth pair", 15_100);
    assert_eq!(d.last(), "bluetooth: doesn't work: no answer");
    // The controller says no.
    d.world.door.air.works = true;
    begin(&mut d, "bluetooth pair", 5);
    d.world.door.air.near = vec![near("My Pad", -45)];
    (0..2100).for_each(|_| d.turn());
    d.push(Button::Ok);
    d.world.door.air.why = Some("it says no".into());
    d.settle();
    assert!(d.last().ends_with("bluetooth: My Pad: it says no"), "{}", d.last());
}

#[test]
fn a_keyboard_is_paired_by_typing_on_it() {
    let mut d = desk();
    d.world.door.air.works = true;
    begin(&mut d, "bluetooth pair", 5);
    d.world.door.air.near = vec![Near { kind: "keyboard", ..near("", -50) }];
    (0..2100).for_each(|_| d.turn());
    d.settle();
    assert!(d.last().contains("a keyboard without a name"), "{}", d.last());
    d.push(Button::Ok);
    // The digits are there as long as they are of use; the zeros in front, too.
    let shows = |d: &mut Desk, what: &str| {
        (0..300).for_each(|_| d.turn());
        assert!(d.last().contains(what), "{what}: {}", d.last());
    };
    shows(&mut d, "pairing a keyboard");
    d.world.door.air.code = Some(7_042);
    shows(&mut d, "Type 007042 on a keyboard without a name, then Enter");
    // Longer than a controller would have.
    (0..45_000).for_each(|_| d.turn());
    shows(&mut d, "Type 007042");
    d.world.door.air.code = None;
    shows(&mut d, "pairing a keyboard");
    d.world.door.air.done = true;
    d.settle();
    assert!(d.last().contains("a keyboard without a name is paired"), "{}", d.last());
}
