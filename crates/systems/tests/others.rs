//! Apps of others get a place in the list as soon as their file was looked at. All in one test, as the places are there for everybody.

use flyback_systems::{System, others::{MOST, Why, learn}};

fn said(name: &str, more: &str) -> String {
    format!("name: {name}\ntitle: The {name}\nversion: 1\nauthor: Somebody\nlicence: MIT\n{more}")
}

#[test]
fn they_get_a_place() {
    assert!(System::OTHERS.iter().all(|s| s.is_other() && !s.is_built_in() && !s.is_extra() && s.name().is_empty() && s.other().is_none() && !s.about().alone));
    assert!(System::ALL.iter().all(|s| !s.is_other() && s.other().is_none() && core::ptr::eq(s.about(), s.known())));
    assert_eq!((System::every().count(), System::alone("notes")), (System::ALL.len(), None));

    let notes = learn(&said("notes", "endings: txt nts\noption: letters = small *large\nuses: internet")).unwrap();
    assert_eq!((notes.name(), notes.folder(), notes.about().title), ("NOTES", "notes", "The notes"));
    assert_eq!((System::alone("Notes"), System::of_path("/apps/NOTES"), System::of_folder("notes")), (Some(notes), Some(notes), Some(notes)));
    assert_eq!((notes.standard().collect::<Vec<_>>(), notes.options()[0].values, notes.may_call()), (vec![1], &["small", "large"][..], true));
    assert_eq!((notes.other().unwrap().author, System::every().last()), ("Somebody", Some(notes)));
    // Kinds of files that Flyback knows stay with Flyback.
    assert!(!notes.takes_words() && notes.opens().is_empty());
    let web = learn(&said("mine", "opens: http https")).unwrap();
    assert!(web.takes_words() && web.opens() == ["http", "https"]);
    learn(&said("mine", "endings: xm nes own")).unwrap();
    assert!(!web.takes_words());
    let sure = System::sure_endings();
    assert!(["d64", "nes", "zip"].iter().all(|e| sure.iter().any(|s| s == e)) && !["bin", "dat", "txt", "own"].iter().any(|e| sure.iter().any(|s| s == e)), "{sure:?}");
    assert!(sure.len() <= 100 && sure.iter().all(|e| e.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())), "{sure:?}");
    assert_eq!((System::of_file("a.nts"), System::of_file("a.XM"), System::of_path("/games/nes/a.nes"), System::of_file("a.own")), (Some(notes), Some(System::Player), Some(System::Nes), System::of_folder("mine")));

    for name in ["a.nts", "a.TXT", "a.own", "a.nothing", "nts", "a.dat"] {
        assert_eq!(System::is_known(name), System::of_file(name).is_some(), "{name}");
    }

    // The same again, and another version of it.
    assert_eq!(learn(notes.other().unwrap().text), Ok(notes));
    let before = notes.about();
    assert_eq!(learn(&said("notes", "")), Ok(notes));
    assert_eq!((notes.options().len(), before.options.len(), notes.may_call(), System::of_file("a.nts")), (0, 1, false, None));

    // Nobody is taken for one of Flyback's.
    for name in ["weather", "rad1o", "p1ayer", "saves", "neogeo", "c64"] {
        assert_eq!(learn(&said(name, "")), Err(Why::Taken), "{name}");
    }
    assert_eq!((learn("name: x"), learn(&said("x", "uses: wings"))), (Err(Why::Unclear), Err(Why::Newer)));

    let more = (0..20).map(|i| learn(&said(&format!("x{}", (b'a' + i) as char), ""))).collect::<Vec<_>>();
    assert_eq!((more.iter().filter(|m| m.is_ok()).count(), more[19]), (MOST - 2, Err(Why::Full)));
    assert_eq!(learn(&said("mine", "")).map(System::folder), Ok("mine"));
    // Whoever says something new for ever doesn't get all memory.
    assert!((0..1000).any(|i| learn(&said("mine", &format!("source: {i}"))) == Err(Why::Full)));
    assert_eq!(System::of_folder("mine").map(System::folder), Some("mine"));
}
