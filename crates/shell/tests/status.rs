//! The status line: what it says, and when.
mod common;

use common::{Desk, Fake};
use flyback_home::{Playing, Setting, Status, StatusSpot, Wish};

fn desk() -> Desk {
    let mut w = Fake::new();
    w.values.insert("status", Setting { value: 1, min: 0, max: 1, words: &["off", "on"] });
    Desk::new(w, "/home", 80)
}

fn status(d: &mut Desk) -> Status {
    // It is looked at a few times in a second.
    (0..300).for_each(|_| d.turn());
    d.shell.transcript().status.clone()
}

#[test]
fn says_where_one_is_and_when() {
    let mut d = desk();
    assert_eq!(status(&mut d), Status { folder: "~".into(), clock: "00:00".into(), ..Status::default() });
    // The bar has no clock then, but where the line can't be seen.
    assert_eq!(d.shell.transcript().bar.clock, "");
    d.shell.set_over(true);
    d.turn();
    assert_eq!(d.shell.transcript().bar.clock, "00:00");
    d.shell.set_over(false);
    d.run("cd /games/c64");
    assert_eq!(d.shell.transcript().status.folder, "/games/c64");
    let t = d.shell.transcript();
    assert_eq!((t.folder.as_str(), t.prompt(&t.folder), t.prompt("/"), t.prompt("~")), ("/games/c64", "c64", "/", "~"));
    d.run("set status off");
    assert_eq!(status(&mut d), Status::default());
    let t = d.shell.transcript();
    assert_eq!((t.prompt(&t.folder), t.bar.clock.as_str()), ("/games/c64", "00:00"));
    d.run("status on");
    assert_eq!(status(&mut d).folder, "/games/c64");
}

#[test]
fn says_what_went_wrong_until_something_goes_well() {
    let mut d = desk();
    let mut notes = |line: &str| {
        d.run(line);
        status(&mut d).notes
    };
    assert_eq!(notes("true"), [""; 0]);
    assert_eq!(notes("echo a | grep b"), ["exit 1"]);
    assert_eq!(notes("nosuch"), ["exit 127"]);
    assert_eq!(notes("echo $?"), [""; 0]);
    assert_eq!(notes("sh -c 'exit 3'"), ["exit 3"]);
    // Nothing of it for one that was stopped.
    d.shell.text("sleep 1000\n");
    (0..50).for_each(|_| d.turn());
    for (usage, down) in [(0xE0, true), (0x06, true), (0x06, false), (0xE0, false)] {
        d.shell.key(usage, down);
    }
    d.settle();
    assert_eq!(status(&mut d).notes, [""; 0]);
    d.world.strain = Some("warm");
    assert_eq!(status(&mut d).notes, ["warm"]);
}

#[test]
fn says_what_is_open_and_what_plays() {
    let mut d = desk();
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    assert_eq!(status(&mut d).notes, ["1 open"]);
    // The player is no other one.
    let song = Playing { title: "Space Debris".into(), paused: false, at: 12, all: 290 };
    d.world.playing = Some(song.clone());
    assert_eq!((status(&mut d).notes, status(&mut d).playing), (vec![], Some(song)));
    let version = d.shell.transcript().version;
    d.world.playing.as_mut().unwrap().at += 1;
    assert_eq!(status(&mut d).playing.unwrap().at, 13);
    assert_eq!(d.shell.transcript().version, version, "nothing else is drawn for that");
    d.shell.status_down(StatusSpot::Pause);
    assert!(status(&mut d).playing.unwrap().paused);
    d.shell.status_down(StatusSpot::Ground);
    assert!(d.world.guest.as_ref().unwrap().frozen);
    d.shell.status_down(StatusSpot::Song);
    d.settle();
    assert!(!d.world.guest.as_ref().unwrap().frozen);
    assert!(!d.world.wishes.contains(&Wish::GoOn));
}
