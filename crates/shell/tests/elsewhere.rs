//! Lines from elsewhere, and who may come in.
mod common;

use common::{Desk, Fake};
use flyback_home::{Kind, Known};
use flyback_shell::{Button, Heard, Key};

fn exec(desk: &mut Desk, line: &str) -> (String, String, i32) {
    assert!(desk.shell.exec(line), "{line}");
    let mut all = Heard::default();
    for _ in 0..200_000 {
        desk.turn();
        let heard = desk.shell.hear();
        all.out.extend(heard.out);
        all.errors.extend(heard.errors);
        if let Some(code) = heard.done {
            return (String::from_utf8(all.out).unwrap(), String::from_utf8(all.errors).unwrap(), code);
        }
    }
    panic!("{line} never ends");
}

#[test]
fn lines_give_text() {
    let mut d = Desk::new(Fake::new(), "/", 40);
    let (out, errors, code) = exec(&mut d, "ls /games/c64");
    assert_eq!((out.as_str(), errors.as_str(), code), ("Galaga.d64\nGiana Sisters.d64\nHessian.crt\nKrakout.d64\nÜberfall.d64\n", "", 0));
    // On the screen, too.
    assert!(d.last().contains("Krakout.d64"));
    assert_eq!(exec(&mut d, "cat '/home/Ein Brief.txt'").0, "Schöne Grüße\n");
    assert_eq!(exec(&mut d, "echo -n ab; exit 3"), ("ab".into(), "".into(), 3));
    let (out, errors, code) = exec(&mut d, "cat nothing");
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(errors.contains("not found"), "{errors}");
    assert_eq!(exec(&mut d, "echo a >&2; echo b"), ("b\n".into(), "a\n".into(), 0));
    assert_eq!(exec(&mut d, "if").2, 2);
    // Nobody is asked, and the prompt stays where it is.
    assert_eq!(exec(&mut d, "cd /home; rm notes.txt; pwd").0, "/home\n");
    assert!(!d.world.has("/home/notes.txt") && d.shell.folder() == "/");
    // All of it goes back, the screen has less.
    let (out, ..) = exec(&mut d, "seq 5000");
    assert_eq!(out.lines().count(), 5000);
    assert!(d.last().lines().count() < 300);
}

/// What isn't a text goes back as it is, and is one line on the screen.
#[test]
fn bytes_are_only_counted_on_the_screen() {
    let mut d = Desk::new(Fake::new(), "/home", 40);
    let photo: Vec<u8> = [0xFF, 0xD8, 0xFF, 0xE0, 0, 16].into_iter().chain((0..43_002u32).map(|i| (i * 7 + i / 251) as u8)).collect();
    d.world.put("/home/photo.jpg", Kind::File, &photo);
    let bytes = |d: &mut Desk, line: &str| {
        assert!(d.shell.exec(line));
        let mut out = Vec::new();
        for _ in 0..200_000 {
            d.turn();
            let heard = d.shell.hear();
            out.extend(heard.out);
            if heard.done.is_some() {
                return out;
            }
        }
        panic!("{line} never ends");
    };
    assert_eq!(bytes(&mut d, "cat photo.jpg"), photo);
    assert_eq!(d.last(), "42k, not text");
    // The text in front of it is there.
    let both = bytes(&mut d, "echo first; echo -n second; cat photo.jpg");
    assert!(both.starts_with(b"first\nsecond\xFF\xD8") && both.ends_with(&photo));
    assert_eq!(d.last(), "first\nsecond\n42k, not text");
    // Letters of another time and colours are text.
    d.world.put("/home/old.txt", Kind::File, b"Sch\xF6n\n\x1B[1mbold\x1B[m\n");
    assert_eq!(bytes(&mut d, "cat old.txt").len(), 18);
    assert!(d.last().starts_with("Schön"), "{}", d.last());
}

#[test]
fn lines_can_be_given_up() {
    let mut d = Desk::new(Fake::new(), "/", 40);
    assert!(d.shell.exec("while true; do true; done") && !d.shell.exec("ls"));
    (0..100).for_each(|_| d.turn());
    d.shell.hang_up();
    d.settle();
    assert!(!d.shell.is_busy());
    assert!(d.shell.exec("while true; do true; done"));
    (0..100).for_each(|_| d.turn());
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    assert_eq!(d.shell.hear().done, Some(130));
    // Not while a text is open.
    d.run("edit /home/notes.txt");
    assert!(!d.shell.exec("ls"));
}

/// Whoever was asked has hung up: nobody else has to wait for the answer.
#[test]
fn a_question_ends_with_whoever_was_asked() {
    let ask = |d: &mut Desk, line: &str| {
        for c in line.chars() {
            d.shell.press_key(Key::Char(c), false, false, false);
        }
        d.shell.press_key(Key::Enter, false, false, false);
        (0..200).for_each(|_| d.turn());
        assert!(d.shell.is_asking(), "{line}: {}", d.last());
    };
    for line in ["rm -i /home/notes.txt", "read x; echo got $x", "read -s x; echo got $x"] {
        let mut d = Desk::new(Fake::new(), "/", 40);
        d.shell.set_terminal(Some((80, 24)));
        ask(&mut d, line);
        // Somebody else waits behind it, and gets what they asked for.
        assert!(d.shell.exec("echo mine") && d.shell.is_exec_waiting());
        d.shell.set_terminal(None);
        assert!(!d.shell.is_asking() && d.last().ends_with("stopped"), "{line}: {}", d.last());
        d.settle();
        let heard = d.shell.hear();
        assert_eq!((&heard.out[..], heard.done), (&b"mine\n"[..], Some(0)), "{line}");
        assert!(d.world.has("/home/notes.txt"));

        // Somebody at the device has gone on with it: now it is their question.
        d.shell.set_terminal(Some((80, 24)));
        ask(&mut d, line);
        d.press(0x04);
        d.shell.set_terminal(None);
        assert!(d.shell.is_asking(), "{line}");
        // And one that was asked here stays, too.
        let mut d = Desk::new(Fake::new(), "/", 40);
        d.shell.text(&format!("{line}\n"));
        (0..200).for_each(|_| d.turn());
        d.shell.set_terminal(Some((80, 24)));
        d.shell.set_terminal(None);
        assert!(d.shell.is_asking(), "{line}");
    }
    // Nothing is lost with a text that is only read; one that is written stays open.
    let mut d = Desk::new(Fake::new(), "/", 40);
    for (line, stays) in [("less /home/notes.txt", false), ("edit /home/notes.txt", true)] {
        d.shell.set_terminal(Some((80, 24)));
        line.chars().for_each(|c| d.shell.press_key(Key::Char(c), false, false, false));
        d.shell.press_key(Key::Enter, false, false, false);
        (0..200).for_each(|_| d.turn());
        assert!(d.shell.is_writing(), "{line}");
        d.shell.set_terminal(None);
        (0..200).for_each(|_| d.turn());
        assert_eq!(d.shell.is_writing(), stays, "{line}");
    }
}

#[test]
fn nobody_there_can_write_in_the_editor() {
    let lines = ["edit notes.txt", "edit notes.txt 2>/dev/null", "vi notes.txt 2>&1", "edit notes.txt 2>why.txt", ". ./e.sh 2>&1", "./e.sh 2>/dev/null", "f() { edit notes.txt; }; f 2>&1", "echo $(edit notes.txt 2>/dev/null)"];
    for line in lines {
        let mut d = Desk::new(Fake::new(), "/home", 80);
        d.world.put("/home/e.sh", Kind::File, b"edit notes.txt\n");
        let (out, errors, _) = exec(&mut d, line);
        let why = "only somebody in the shell can write there";
        let told = match line {
            _ if line.contains("why.txt") => exec(&mut d, "cat why.txt").0,
            _ if line.contains("/dev/null") => why.into(),
            _ => out + &errors,
        };
        assert!(told.contains(why), "{line}: {told}");
        assert!(!d.shell.is_busy() && exec(&mut d, "echo on").0 == "on\n", "{line}");
    }
}

#[test]
fn a_game_goes_on_while_somebody_works() {
    let mut d = Desk::new(Fake::new(), "/", 40);
    d.run("run galaga");
    d.shell.text("echo one\n");
    d.settle();
    assert!(!d.last().contains("one"));
    d.shell.set_apart(true);
    d.settle();
    assert_eq!(d.last(), "one");
    d.run("freeze");
    assert!(d.world.guest.as_ref().unwrap().frozen);
    assert_eq!(d.run("go; echo two").lines().last(), Some("two"));
    assert!(!d.world.guest.as_ref().unwrap().frozen);
    let guests = d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).filter(|p| matches!(p, flyback_home::Part::Guest { stands: flyback_home::Stands::Here, .. })).count();
    assert_eq!(guests, 1);
}

#[test]
fn letting_in() {
    let who = Known { key: [7; 32], print: "SHA256:pc".into(), name: "me@pc".into() };
    let mut d = Desk::new(Fake::new(), "/", 80);
    assert!(d.run("ssh").contains("off: nobody"));
    d.shell.text("ssh pair\n");
    (0..100).for_each(|_| d.turn());
    assert!(d.world.door.pairing && d.last().contains("ssh 192.0.2.17") && d.last().contains("SHA256:device"), "{}", d.last());
    d.world.door.asks = Some(who.clone());
    (0..100).for_each(|_| d.turn());
    assert!(d.last().contains("me@pc wants to come in. Its key is SHA256:pc."), "{}", d.last());
    d.shell.button(Button::Ok, true);
    d.shell.button(Button::Ok, false);
    (0..100).for_each(|_| d.turn());
    assert_eq!(d.world.door.answer, Some(true));
    d.world.door.known.push(who);
    d.world.door.answer = None;
    d.settle();
    assert!(!d.world.door.pairing && d.last().ends_with("me@pc may come in from now on."), "{}", d.last());
    assert!(d.run("ssh off").contains("ssh on lets them in"));
    assert!(d.world.door.off && d.world.door.changed && !d.world.door.is_open());
    d.run("ssh on");
    assert!(d.world.door.is_open());
    assert!(d.run("ssh remove 2").contains("nobody like this"));
    assert!(d.run("ssh forget 1").contains("goes with ssh remove") && d.world.door.known.len() == 1);
    assert_eq!(d.run("ssh remove 1"), "me@pc can't come in any more.");
    // Whoever stops it closes the door.
    d.shell.text("ssh pair\n");
    (0..100).for_each(|_| d.turn());
    assert!(d.world.door.pairing);
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    d.settle();
    assert!(!d.world.door.pairing);
    // Nobody comes.
    d.shell.text("ssh pair\n");
    (0..130_000).for_each(|_| d.turn());
    assert!(!d.world.door.pairing && d.last().contains("Nobody asked"), "{}", d.last());
}

#[test]
fn much_text_waits_for_its_reader() {
    let mut d = Desk::new(Fake::new(), "/", 40);
    for line in ["seq 40000", "seq 40000 >&2"] {
        assert!(d.shell.exec(line));
        (0..5000).for_each(|_| d.turn());
        let heard = d.shell.hear();
        assert!(heard.done.is_none() && heard.out.len() + heard.errors.len() < 40_000, "{line}");
        let mut n = heard.out.len() + heard.errors.len();
        while d.shell.is_busy() || n == 0 {
            d.turn();
            let heard = d.shell.hear();
            n += heard.out.len() + heard.errors.len();
        }
        assert_eq!(n, 228_894, "{line}");
        assert!(d.last().lines().count() < 300);
    }
}

/// A disk image, for example: the PC gets all of it, the screen the start of some lines.
#[test]
fn a_file_without_lines_stays_off_the_screen() {
    for byte in [0, b'x'] {
        let mut world = Fake::new();
        world.put("/home/big.bin", Kind::File, &vec![byte; 3 << 20]);
        let mut d = Desk::new(world, "/home", 40);
        let (out, errors, code) = exec(&mut d, "cat big.bin");
        assert_eq!((out.len(), errors.as_str(), code), (3 << 20, "", 0));
        let shown = d.last();
        assert!(shown.len() < 300_000 && shown.lines().all(|l| l.chars().count() <= 1000), "{}", shown.len());
    }
}
