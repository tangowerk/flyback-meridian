//! Which file counts.

use flyback_package::{CONTRACT, Error, HEAD, Head, Parts, SMALL, choice::{self, Choice, Chore, File, Place, Step, had, had_text, left_out, left_out_text}, write};

fn app(name: &str, build: u64) -> Vec<u8> {
    app_with(name, build, 0)
}

fn app_with(name: &str, build: u64, needs: u32) -> Vec<u8> {
    write(&Parts { name, title: "Test", version: "1", build, picture: &[], picture_size: (0, 0), licence: "", about: "", code: &[0; 64], constants: &[], data: &[], zeros: 0, entry: 0, makes_code: false, needs, own: 0 }).unwrap()
}

fn file(name: &str, place: Place, data: &[u8]) -> File {
    File::new(name, place, data.len() as u64, &data[..data.len().min(HEAD)], Some("NEOGEO"))
}

fn made(name: &str, place: Place, build: u64) -> File {
    file(name, place, &app("NEOGEO", build))
}

fn of_contract(name: &str, place: Place, contract: u32) -> File {
    let mut data = app("NEOGEO", 9);
    data[8..12].copy_from_slice(&contract.to_le_bytes());
    file(name, place, &data)
}

fn chosen(files: &[File]) -> Option<(String, Place)> {
    Choice { files: files.to_vec(), ..Choice::default() }.of("neogeo").map(|f| (f.name.clone(), f.place))
}

#[test]
fn the_newest_that_fits() {
    use Place::{Card, Home};
    let is = |name: &str, place| Some((name.to_string(), place));
    assert_eq!(chosen(&[]), None);
    assert_eq!(chosen(&[made("neogeo.app", Card, 5)]), is("neogeo.app", Card));
    // Wherever it is, and in whatever order they were found.
    for (card, home, want) in [(5, 6, Home), (6, 5, Card), (5, 5, Home), (0, 0, Home)] {
        let mut files = [made("NeoGeo.APP", Card, card), made("neogeo.app", Home, home)];
        assert_eq!(chosen(&files).unwrap().1, want, "{card} {home}");
        files.reverse();
        assert_eq!(chosen(&files).unwrap().1, want, "{home} {card}");
    }
    // One that doesn't fit is in nobody's way, however new it is.
    let old = of_contract("neogeo.app", Home, CONTRACT - 1);
    assert_eq!(chosen(&[made("neogeo.app", Card, 1), old.clone()]), is("neogeo.app", Card));
    assert_eq!(chosen(&[of_contract("neogeo.app", Card, CONTRACT + 1), old]), is("neogeo.app", Home));
    // Those of others aren't looked at.
    assert_eq!(chosen(&[made("pc.app", Card, 5), made("neogeo.txt", Card, 5), made(".app", Card, 5)]), None);
}

#[test]
fn an_update_and_the_way_back() {
    use Place::Card;
    let names = |files: &[File]| chosen(files).unwrap().0;
    // The kernel before the last one finds the one that it had.
    let (newer, last) = (of_contract("neogeo.app", Card, CONTRACT + 1), made("neogeo.last", Card, 5));
    assert_eq!(names(&[newer, last.clone()]), "neogeo.last");
    assert_eq!(names(&[made("neogeo.app", Card, 6), last.clone()]), "neogeo.app");
    // Removed is removed. But the power may go while one takes the other's place.
    assert_eq!(chosen(core::slice::from_ref(&last)), None);
    assert_eq!(names(&[last, of_contract("neogeo.next", Card, CONTRACT + 1)]), "neogeo.last");
}

/// The files on a card while kernels of two contracts take turns: the name, and what is in it, contract and build.
type Card = Vec<(&'static str, u32, u64)>;

fn seen(card: &Card, contract: u32) -> Choice {
    // Each kernel only knows its own contract. `write` makes files of ours: whoever has it finds a fitting one, the other one doesn't.
    let file = |&(name, c, build): &(&str, u32, u64)| if c == contract { made(name, Place::Card, build) } else { of_contract(name, Place::Card, CONTRACT + 1) };
    Choice { files: card.iter().map(file).collect(), ..Choice::default() }
}

fn does(card: &mut Card, chore: Chore) {
    let known = |name: &str| ["neogeo.app", "neogeo.next", "neogeo.last"].into_iter().find(|n| *n == name).unwrap();
    match chore {
        Chore::Remove(name) => card.retain(|f| f.0 != name),
        Chore::Replace(from, to) => {
            card.retain(|f| f.0 != to);
            card.iter_mut().find(|f| f.0 == from).unwrap().0 = known(&to);
        }
    }
}

#[test]
fn the_power_may_go_at_any_time() {
    let builds = |card: &Card, contract| seen(card, contract).of("neogeo").and_then(|f| f.fits.ok());
    // The old kernel has contract 1, the new one 2. Before, with what was left of an older update, and with nothing.
    for before in [vec![("neogeo.app", 1, 5)], vec![("neogeo.app", 1, 5), ("neogeo.last", 0, 3)], vec![]] {
        let mut card: Card = before.clone();
        card.push(("neogeo.next", 2, 6));
        let old = builds(&before, 1);
        // While the new one is on trial nothing is touched, and both have theirs.
        assert_eq!((builds(&card, 1), builds(&card, 2)), (old, Some(6)));
        // It has failed: the old one tidies up, but not what has only just come.
        let mut failed = card.clone();
        assert_eq!(seen(&failed, 1).chore(false), None);
        let chore = seen(&failed, 1).chore(true).unwrap();
        does(&mut failed, chore);
        assert_eq!((&failed, seen(&failed, 1).chore(true)), (&before, None));
        // It has passed: after every step each finds its own.
        let mut steps = 0;
        while let Some(chore) = seen(&card, 2).chore(true) {
            does(&mut card, chore);
            steps += 1;
            assert_eq!((builds(&card, 1), builds(&card, 2)), (old, Some(6)), "after step {steps}: {card:?}");
            assert!(steps < 5, "never done");
        }
        assert!(card.contains(&("neogeo.app", 2, 6)) && !card.iter().any(|f| f.0 == "neogeo.next"));
        // Going back to the old kernel nothing is lost either.
        assert_eq!(seen(&card, 1).chore(true), None);
    }
    // A copy that was left over, and one that somebody has put there meanwhile.
    for now in [6, 7] {
        let mut card: Card = vec![("neogeo.app", 2, now), ("neogeo.next", 2, 6)];
        let chore = seen(&card, 2).chore(false).unwrap();
        does(&mut card, chore);
        assert_eq!(card, [("neogeo.app", 2, now)]);
    }
    // Those of the home are left alone.
    assert_eq!(Choice { files: vec![made("neogeo.next", Place::Home, 1)], ..Choice::default() }.chore(true), None);
}

/// The size is that of the whole file, the program is only its beginning.
#[test]
fn a_file_with_data_of_its_own() {
    let program = write(&Parts { name: "NEOGEO", title: "Test", version: "1", build: 5, own: 80 << 20, code: &[0; 64], ..Parts::default() }).unwrap();
    let head = Head::read(&program).unwrap();
    let seen = |size| File::new("neogeo.app", Place::Card, size, &program[..HEAD], Some("NEOGEO"));
    let file = seen(head.whole());
    assert_eq!((file.fits, file.parts), (Ok(5), choice::Parts { program: program.len(), own: (head.own_at(), 80 << 20), about: head.about }));
    // Still being copied, or its data is missing.
    for size in [0, program.len() as u64, head.whole() - 1, head.whole() + 1] {
        assert_eq!((seen(size).fits, seen(size).parts), (Err(Error::Damaged), choice::Parts::default()), "{size}");
    }
}

#[test]
fn what_people_are_told() {
    use Place::Card;
    let said = |files: &[File], left_out: &[(String, u64)]| Choice { files: files.to_vec(), left_out: left_out.to_vec(), only_small: false }.remark("neogeo");
    assert_eq!(said(&[made("neogeo.app", Card, 5)], &[]), None);
    assert_eq!(said(&[], &[]).unwrap(), "neogeo.app is missing: update Flyback again, or copy it into /apps");
    assert_eq!(choice::missing(&["pc", "radio"]), "pc.app, radio.app are missing: update Flyback again, or copy them into /apps");
    assert_eq!(said(&[of_contract("neogeo.app", Card, CONTRACT - 1)], &[]).unwrap(), "neogeo.app is for an older Flyback: copy the one of this Flyback into /apps");
    assert_eq!(said(&[of_contract("neogeo.app", Card, CONTRACT + 1)], &[]).unwrap(), "neogeo.app is for a newer Flyback: update Flyback");
    let good = app("NEOGEO", 5);
    assert_eq!(file("neogeo.app", Card, &good[..good.len() - 1]).fits, Err(Error::Damaged));
    assert_eq!(file("neogeo.app", Card, &app("PC", 5)).fits, Err(Error::Other));
    (0..HEAD).for_each(|n| assert!(file("neogeo.app", Card, &good[..n]).fits.is_err()));
    // Left out, until one is there that is as new.
    let left = [("neogeo".to_string(), 6)];
    assert!(said(&[], &left).unwrap().contains("no room") && said(&[made("neogeo.app", Card, 5)], &left).unwrap().contains("no room"));
    assert_eq!(said(&[made("neogeo.app", Card, 6)], &left), None);
    let all = Choice { files: vec![made("NEOGEO.APP", Card, 1), made("neogeo.last", Card, 1), made("notes.txt", Card, 1)], left_out: vec![("pc".into(), 1)], only_small: false };
    assert_eq!(all.apps(), ["neogeo", "pc"]);
}

#[test]
fn the_note_of_what_was_left_out() {
    let all = vec![("neogeo".to_string(), 1_767_000_000), ("pc".to_string(), 0)];
    assert_eq!(left_out(left_out_text(&all).as_bytes()), all);
    for bad in ["", "neogeo", "../../x 5", "neogeo five", "neogeo -1", "toolongname 5", " 5", "\0 5"] {
        assert_eq!(left_out(bad.as_bytes()), [], "{bad}");
    }
    assert_eq!(left_out(&[0xFF; 100]), []);
    assert_eq!(left_out("a 1\n".repeat(1000).as_bytes()).len(), 32);
}

/// A card that came through 0.3.0 has had three of them. That says nothing about those that left the kernel after it.
#[test]
fn the_note_of_what_a_card_has_had() {
    let old = b"The C64, the Amiga and the NES are files in /apps, no longer in the kernel. This card has had them.\n";
    let (first, later) = (["amiga", "c64", "nes"], ["player", "ringlet", "viewer"]);
    assert!(first.iter().all(|a| had(old, a)) && !later.iter().any(|a| had(old, a)));
    let new = had_text(&[first, later].concat());
    assert!(first.iter().chain(&later).all(|a| had(new.as_bytes(), a)), "{new}");
    assert!(!["pc", "neogeo", "play", "iewer"].iter().any(|a| had(new.as_bytes(), a)), "{new}");
    assert!(!had(b"", "nes") && !had(&[0xFF; 100], "nes"));
}

#[test]
fn names_of_files() {
    assert_eq!(Step::of("NeoGeo.APP"), Some(("NeoGeo", Step::Now)));
    assert_eq!([Step::of("a.next"), Step::of("a.last"), Step::of("a.b.app")], [Some(("a", Step::Next)), Some(("a", Step::Last)), Some(("a.b", Step::Now))]);
    assert_eq!([Step::of("app"), Step::of(".app"), Step::of("a.app.new"), Step::of("")], [None; 4]);
}

/// On a Pi with 1 GB only those that say that a small room is enough; the others stay where they are, for the day when the card goes into a larger one.
#[test]
fn a_pi_with_small_rooms() {
    let small = |name, build| file(name, Place::Card, &app_with("NEOGEO", build, SMALL));
    let of = |files: &[File], only_small| Choice { files: files.to_vec(), only_small, ..Choice::default() };
    let large = made("neogeo.app", Place::Home, 9);
    for (only_small, want) in [(false, 9), (true, 5)] {
        let choice = of(&[small("neogeo.app", 5), large.clone()], only_small);
        assert_eq!(choice.fits(choice.of("neogeo").unwrap()), Ok(want));
        assert_eq!(choice.remark("neogeo"), None);
    }
    let choice = of(&[made("neogeo.app", Place::Card, 9)], true);
    assert_eq!(choice.fits(choice.of("neogeo").unwrap()), Err(Error::Room));
    assert_eq!(choice.remark("neogeo").unwrap(), "neogeo.app needs a Pi with 2 GB or more");
    assert_eq!(choice.chore(true), None);
    let choice = of(&[made("neogeo.next", Place::Card, 9)], true);
    assert_eq!(choice.chore(true), Some(Chore::Replace("neogeo.next".into(), "neogeo.app".into())));
}

fn others(name: &str, place: Place, build: u64, about: &str) -> File {
    let stem = Step::of(name).unwrap().0.to_uppercase();
    let title = about.lines().find_map(|l| l.strip_prefix("title: ")).unwrap_or("Test");
    let data = write(&Parts { name: &stem, title, version: "1", build, picture: &[], picture_size: (0, 0), licence: "", about, code: &[0; 64], constants: &[], data: &[], zeros: 0, entry: 0, makes_code: false, needs: 0, own: 0 }).unwrap();
    let file = File::new(name, place, data.len() as u64, &data[..HEAD], Some(&stem));
    let (at, len) = file.parts.about;
    File { about: String::from_utf8(data[at..at + len].to_vec()).unwrap(), ..file }
}

#[test]
fn those_of_others_are_made_known() {
    use Place::{Card, Home};
    let about = |name: &str, title: &str| format!("name: {name}\ntitle: {title}\nversion: 1\nauthor: A\nlicence: MIT\n");
    let files = vec![
        others("notes.app", Card, 5, &about("notes", "Old")), others("notes.app", Home, 7, &about("notes", "New")), others("ball.app", Card, 5, &about("ball", "Bad")), others("ball.app", Home, 4, &about("ball", "Good")),
        others("quiet.app", Card, 5, ""), others("neogeo.app", Card, 9, &about("neogeo", "Fast")), made("neogeo.app", Home, 5), others("many.app", Card, 1, &about("many", "Many")),
    ];
    let mut all = Choice { files, ..Choice::default() };
    let mut known = Vec::new();
    all.introduce(|app| app == "neogeo", |text| match text.lines().nth(1).unwrap() {
        "title: Bad" => Err(Error::Damaged),
        "title: Many" => Err(Error::Many),
        title => {
            known.push(title.to_string());
            Ok(())
        }
    });
    // Only what the file says that counts; if it can't be known the other one counts.
    assert_eq!(known, ["title: Good", "title: New"]);
    let of = |app: &str| all.of(app).map(|f| (f.place, f.fits));
    assert_eq!((of("notes"), of("ball"), of("neogeo")), (Some((Home, Ok(7))), Some((Home, Ok(4))), Some((Home, Ok(5)))));
    assert_eq!((of("quiet"), of("many")), (Some((Card, Err(Error::Silent))), Some((Card, Err(Error::Many)))));
    assert!(all.remark("quiet").unwrap().contains("flyback app") && all.remark("notes").is_none());
    all.files.retain(|f| f.place == Card);
    assert!(all.remark("neogeo").unwrap().contains("a name of Flyback's"));
}
