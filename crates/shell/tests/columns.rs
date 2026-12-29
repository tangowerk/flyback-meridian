//! `columns`: the size of the letters by what comes of it.
mod common;

use common::{Desk, Fake};
use luneo_beam_home::Setting;

/// What the kernel does: the setting counts from the next turn on, and `widest` is what the picture has room for.
fn run(d: &mut Desk, line: &str, widest: usize) -> String {
    d.shell.text(&format!("{line}\n"));
    for _ in 0..100 {
        let large = d.world.values["letters"].value == 2;
        d.shell.set_screen(if large { widest.min(40) } else { widest });
        d.turn();
    }
    d.last()
}

fn desk() -> Desk {
    let mut world = Fake::new();
    world.values.insert("letters", Setting { value: 1, min: 1, max: 2, words: &[] });
    Desk::new(world, "/", 80)
}

#[test]
fn it_switches_and_tells() {
    let mut d = desk();
    assert_eq!(run(&mut d, "columns", 80), "80");
    assert_eq!(run(&mut d, "columns 40", 80), "");
    assert_eq!(d.world.values["letters"].value, 2);
    assert_eq!(run(&mut d, "columns", 80), "40");
    assert_eq!(run(&mut d, "columns 80", 80), "");
    assert_eq!(d.world.values["letters"].value, 1);
}

#[test]
fn narrow_pictures() {
    let mut d = desk();
    assert_eq!(run(&mut d, "columns 80", 40), "40: this picture has no room for 80");
    assert_eq!(run(&mut d, "columns", 40), "40: this picture has no room for 80");
    assert_eq!(run(&mut d, "columns 40", 24), "24: this picture has no room for 40");
}

#[test]
fn nonsense() {
    let mut d = desk();
    for line in ["columns 60", "columns -40", "columns 40 80", "columns -x"] {
        assert!(run(&mut d, line, 80).starts_with("columns: "), "{line}: {}", d.last());
        assert_eq!(d.world.values["letters"].value, 1);
    }
    assert!(Desk::new(Fake::new(), "/", 80).run("columns 40").contains("can't be set now"));
    assert!(run(&mut d, "help columns", 80).contains("256 or 320"));
}
