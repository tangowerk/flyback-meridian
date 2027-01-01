//! What can be heard of what the shell does.

mod common;

use common::{Desk, Fake};
use luneo_beam_home::{Event, TONES};
use luneo_beam_shell::Key;

fn desk() -> Desk {
    Desk::new(Fake::new(), "/home", 80)
}

fn heard(d: &mut Desk) -> Vec<Event> {
    d.turn();
    std::mem::take(&mut d.world.sounds).into_iter().map(|(event, _)| event).collect()
}

/// Until the command has ended.
fn wait(d: &mut Desk) {
    for _ in 0..100_000 {
        d.turn();
        if !d.shell.is_busy() {
            return;
        }
    }
    panic!("never ends");
}

#[test]
fn an_error_is_heard_once_and_a_result_that_is_only_no_isnt() {
    let mut d = desk();
    for line in ["nonsense", "cat nothing.txt", "ls -Q", "if", "for i in 1 2 3; do cat $i; done"] {
        d.run(line);
        assert_eq!(heard(&mut d), [Event::Error], "{line}");
    }
    for line in ["ls", "cat notes.txt", "grep nothing notes.txt", "false", "cat nothing.txt 2> /dev/null", "test 1 = 2"] {
        d.run(line);
        assert_eq!(heard(&mut d), [], "{line}");
    }
}

#[test]
fn what_took_long_says_that_it_is_over() {
    let mut d = desk();
    for (line, wanted) in [("sleep 3", vec![]), ("sleep 11", vec![Event::Done]), ("sleep 11; cat nothing.txt", vec![Event::Error])] {
        d.shell.text(line);
        d.shell.text("\n");
        wait(&mut d);
        assert_eq!(heard(&mut d), wanted, "{line}");
    }
    // Waiting for a person isn't work.
    d.run("read name");
    (0..15_000).for_each(|_| d.turn());
    d.shell.text("Kim\n");
    wait(&mut d);
    assert_eq!(heard(&mut d), []);
    // Whoever ends it knows.
    d.run("sleep 60");
    (0..15_000).for_each(|_| d.turn());
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    d.settle();
    assert_eq!(heard(&mut d), []);
}

#[test]
fn nobody_hears_what_somebody_elsewhere_does() {
    let mut d = desk();
    assert!(d.shell.exec("cat nothing.txt"));
    wait(&mut d);
    "nonsense\n".chars().for_each(|c| d.shell.press_key(if c == '\n' { Key::Enter } else { Key::Char(c) }, false, false, false));
    d.settle();
    assert_eq!(heard(&mut d), []);
}

#[test]
fn each_one_can_be_tried() {
    let mut d = desk();
    d.run("sound");
    assert_eq!(d.shell.transcript().blocks.last().unwrap().parts[0].choices(), Event::ALL.len() + TONES.len());
    assert_eq!(d.run("sound crash"), "");
    assert_eq!(std::mem::take(&mut d.world.sounds), [(Event::Crash, true)]);
    assert_eq!(d.run("sound boom"), "sound: boom: there is no such one. sound shows them all");
    heard(&mut d);
    // Test tones are no events.
    assert_eq!((d.run("sound left").as_str(), d.run("sound SWEEP; sound LOST").as_str(), &d.world.tones[..]), ("", "", &["left", "sweep"][..]));
    assert_eq!(std::mem::take(&mut d.world.sounds), [(Event::Lost, true)]);
    d.shell.text("sound all\n");
    wait(&mut d);
    let all: Vec<_> = d.world.sounds.iter().filter(|(_, trial)| *trial).map(|(event, _)| *event).collect();
    assert_eq!(all, Event::ALL);
    // For the names in the help and behind Tab.
    let help = d.run("help sound");
    assert!(help.contains("sound [name|all|left|right|both|sweep]"), "{help}");
}
