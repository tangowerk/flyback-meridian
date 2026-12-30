//! The file that runs with the start.
mod common;

use common::{Desk, Fake};
use luneo_beam_home::Kind;
use luneo_beam_shell::Key;

const FILE: &str = "/home/autoexec.sh";

fn with(text: &str) -> Desk {
    let mut d = Desk::new(Fake::new(), "/", 80);
    d.world.put(FILE, Kind::File, text.as_bytes());
    d.shell.startup(FILE);
    d
}

fn wait(d: &mut Desk) {
    for _ in 0..10_000 {
        d.turn();
        if !d.shell.is_in_startup() {
            return;
        }
    }
    panic!("it never ends");
}

#[test]
fn what_it_sets_stays() {
    let mut d = with("x=5\nalias hey='echo hey'\ngreet() { echo \"hi $1\"; nosuch; }\ncd /games\nset -e\n");
    // What somebody types meanwhile comes after it.
    d.shell.text("greet $x; pwd\n");
    wait(&mut d);
    // Somebody is there again: an error is told as ever, and ends nothing.
    d.settle();
    assert_eq!(d.last(), "hi 5\nnosuch: no such command. help shows them all\n/games");
    assert_eq!(d.run("hey you"), "hey you");
}

#[test]
fn an_error_says_where() {
    let mut d = with("echo one\nnosuch\n\nif true; then\n  cat /none\nfi\n. /home/more.sh\nrm /home/notes.txt\nsh /home/more.sh\ncat /none\necho last\n");
    d.world.put("/home/more.sh", Kind::File, b"# more\ncat /gone\n");
    wait(&mut d);
    let said = d.last();
    let want = "one\nautoexec.sh, line 2: nosuch: no such command. help shows them all\nautoexec.sh, line 5: cat: /none: not found\nmore.sh, line 2: cat: /gone: not found\nmore.sh, line 2: cat: /gone: not found\nautoexec.sh, line 10: cat: /none: not found\nlast";
    assert_eq!(said, want);
    // Nobody was asked.
    assert!(!d.world.has("/home/notes.txt"));
    // One that can't be read as a whole does nothing.
    let mut d = with("echo one\nif true\n");
    wait(&mut d);
    assert_eq!(d.last(), "autoexec.sh, line 3: if: then is missing");
    d.world.put("/home/more.txt", Kind::File, b"x");
    let mut d = Desk::new(Fake::new(), "/", 80);
    d.shell.startup("/home/gone.sh");
    wait(&mut d);
    assert!(d.last().contains("not found"));
}

#[test]
fn ctrl_c_ends_it() {
    let mut d = with("while true; do sleep 1; done\necho never\n");
    for _ in 0..50 {
        d.turn();
    }
    assert!(d.shell.is_in_startup());
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    d.settle();
    assert!(!d.shell.is_in_startup() && d.last().ends_with("stopped"), "{}", d.last());
    // From now on questions are asked again.
    assert!(d.run("rm /home/notes.txt").contains("?") && d.world.has("/home/notes.txt"), "{}", d.last());
}

#[test]
fn it_may_start_a_game() {
    let mut d = with("echo off we go\nrun galaga\n");
    wait(&mut d);
    assert!(d.world.guest.is_some());
    // More behind it waits until the game is left.
    let mut d = with("run galaga\necho back > /home/back.txt\n");
    for _ in 0..200 {
        d.turn();
    }
    assert!(d.world.guest.is_some() && !d.world.has("/home/back.txt") && d.shell.is_in_startup());
    d.world.guest = None;
    wait(&mut d);
    assert!(d.world.has("/home/back.txt"));
}
