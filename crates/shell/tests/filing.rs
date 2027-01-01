//! What is set in the menu or by a command gets into /home/autoexec.sh, and comes back from there: the whole way, as the kernel goes it.
mod common;

use common::{Desk, Fake};
use flyback_home::{Kind, Where};
use flyback_menu::{Menu, Settings, filing::{Filing, Said}, part::{BEGIN, END}};
use flyback_proto::Mode;
use flyback_shell::Key;

const FILE: &str = "/home/autoexec.sh";
const BESIDE: &str = "/home/autoexec.sh.new0~";
const OWN: &str = "# mine\nalias ll='ls -l'\necho hi > /home/out.txt\n";

struct Device {
    d: Desk,
    filing: Filing,
    /// Of the card: as they were last written, and how often that was.
    card: Settings,
    saved: usize,
    said: Vec<Said>,
    leaves: bool,
}

/// As the kernel does it with the first start after an update from 0.3.0.
#[test]
fn from_an_older_one() {
    let old = format!("{BEGIN}\nvolume 30\nmode start 480i60\n{END}\n{OWN}");
    let mut it = Device::start(Settings::default(), None);
    it.d.world.put(FILE, Kind::File, old.as_bytes());
    let settings = it.menu().settings;
    it.filing.renew(settings);
    it.turns(200);
    assert!(matches!(&it.said[..], [Said { written: true, words: None, fault: None }]), "{:?}", it.said);
    assert_eq!(it.d.world.data(FILE), old.replace("mode start", "mode -s"));
    let now = it.d.world.data(FILE);
    let mut it = Device::start(Settings::default(), Some(now.as_bytes()));
    assert!(it.menu().settings.start == Some("480i60") && !it.d.last().contains("mode"), "{}", it.d.last());
}

impl Device {
    /// Starts with these settings on the card, and runs the file if there is one.
    fn start(card: Settings, file: Option<&[u8]>) -> Self {
        let mut w = Fake::new();
        w.is_crt = true;
        w.real = Some((Menu::new(card), Mode::from_name("288p50").unwrap()));
        let mut it = Self { d: Desk::new(w, "/home", 80), filing: Filing::default(), card, saved: 0, said: Vec::new(), leaves: false };
        // The shell and the settings ask side by side.
        it.d.world.alone = false;
        if let Some(file) = file {
            it.d.world.put(FILE, Kind::File, file);
            it.d.shell.startup(FILE);
        }
        it.turns(600);
        it
    }

    fn turn(&mut self) {
        let starts = self.d.shell.is_in_startup();
        if starts {
            self.menu().by_file(true);
        }
        self.d.turn();
        if starts {
            self.menu().by_file(false);
        }
        if let Some(settings) = self.menu().unsaved(u64::MAX) {
            (self.card, self.saved) = (settings, self.saved + 1);
            let keys = self.menu().take_changed();
            self.filing.want(settings, keys);
        }
        let waits = self.d.shell.edits_start();
        self.said.extend(self.filing.poll(&mut self.d.world, waits, self.leaves));
    }

    fn turns(&mut self, n: usize) {
        (0..n).for_each(|_| self.turn());
    }

    fn menu(&mut self) -> &mut Menu {
        &mut self.d.world.real.as_mut().unwrap().0
    }

    fn types(&mut self, line: &str) {
        self.d.shell.text(line);
        self.d.shell.text("\n");
        self.turns(200);
    }

    fn file(&self) -> String {
        if self.d.world.has(FILE) { self.d.world.data(FILE) } else { String::new() }
    }

    fn words(&mut self) -> Vec<String> {
        self.said.drain(..).filter_map(|s| s.words).collect()
    }
}

fn part(lines: &str) -> String {
    format!("{BEGIN}\n# Flyback changes the lines of this part when you set something in the menu.\n# Your own lines go below it: they run later and win.\n{lines}{END}\n")
}

#[test]
fn it_is_set_and_comes_back() {
    let mut a = Device::start(Settings::default(), Some(OWN.as_bytes()));
    // Only because of a start nobody's file changes, nor is anything saved.
    assert_eq!((a.file().as_str(), a.saved, a.said.len()), (OWN, 0, 0));
    a.types("volume 40");
    assert_eq!((a.file(), a.saved), (part("volume 40\n") + OWN, 1));
    assert_eq!(a.words(), ["What you set in the menu also stands in /home/autoexec.sh from now on"]);
    a.types("keyboard us; tick beep pitch 800; zone cet; effect tube");
    let file = part("volume 40\nkeyboard US\ntick beep pitch 800\nzone cet\n") + OWN;
    assert_eq!(a.file(), file);
    assert!(a.words().is_empty() && !a.d.world.has(BESIDE));
    // The next start, with the settings of the card: it says the same, and nothing is written at all.
    let b = Device::start(a.card, Some(file.as_bytes()));
    assert_eq!((b.saved, b.said.len(), b.file()), (0, 0, file.clone()));
    assert_eq!(b.d.world.data("/home/out.txt"), "hi\n");
    // On another card everything comes from the file. It gets to the card, but the file stays.
    let mut c = Device::start(Settings::default(), Some(file.as_bytes()));
    assert_eq!((c.card.lines(true), c.saved > 0, c.said.len(), c.file()), (a.card.lines(true), true, 0, file.clone()));
    // What a person sets after that is all that changes.
    c.types("volume 41");
    assert_eq!(c.file(), file.replace("volume 40", "volume 41"));
    // Written by hand while it runs: the next start takes it, whatever is set meanwhile.
    let by_hand = c.file().replace("zone cet", "zone uk");
    c.d.world.put(FILE, Kind::File, by_hand.as_bytes());
    c.types("letters large");
    assert_eq!(c.file(), by_hand.replace("volume 41\n", "volume 41\nletters large\n"));
}

/// The example in docs/shell.md.
#[test]
fn as_the_docs_say() {
    let mut a = Device::start(Settings::default(), Some(b"alias ll='ls -l'\nrun ringlet\n"));
    a.types("volume 40; keyboard us");
    let example = format!("```sh\n{}```", a.file());
    assert!(include_str!("../../../docs/shell.md").contains(&example), "{example}");
}

#[test]
fn a_file_of_its_own_if_there_is_none() {
    let mut a = Device::start(Settings::default(), None);
    a.types("volume 100");
    // As it was before.
    assert!(!a.d.world.has(FILE) && a.filing.is_done());
    a.types("volume 30");
    assert_eq!(a.file(), part("volume 30\n"));
    a.types("volume 100");
    assert_eq!(a.file(), part(""));
    // A card that was never used has no home either.
    let mut a = Device::start(Settings::default(), None);
    a.d.world.nodes.retain(|path, _| !path.starts_with("/home"));
    a.menu().change(0, |s| s.volume = 30);
    a.turns(200);
    assert_eq!((a.file(), a.words().len()), (part("volume 30\n"), 1));
}

#[test]
fn lines_of_ones_own_come_later() {
    let text = part("volume 40\n") + "volume 60\n";
    let mut a = Device::start(Settings::default(), Some(text.as_bytes()));
    assert_eq!((a.file(), a.card.volume), (text, 60));
    a.types("volume 30");
    assert_eq!(a.words(), ["Your own line 6 in autoexec.sh, volume 60, sets this back with each start"]);
    assert_eq!(a.file(), part("volume 30\n") + "volume 60\n");
    a.types("volume 60");
    assert!(a.words().is_empty());
    // A long one doesn't hide what the message is about.
    let text = format!("volume {} 60\n", " ".repeat(200));
    let mut b = Device::start(Settings::default(), Some(text.as_bytes()));
    b.types("volume 30");
    let words = b.words();
    assert!(words.iter().any(|w| w.ends_with(" ..., sets this back with each start")), "{words:?}");
    // Switched off it does nothing.
    a.types("set autoexec off");
    a.types("volume 30");
    assert!(a.words().is_empty() && a.file() == part("volume 30\n") + "volume 60\n");
}

#[test]
fn a_program_that_it_started_changes_nothing_about_that() {
    let mut a = Device::start(Settings::default(), Some(b"volume 50\nrun galaga\nvolume 60\n"));
    assert!(a.d.shell.is_in_startup() && a.d.world.guest.is_some() && a.file().starts_with("volume 50"));
    // Somebody does that over the game.
    a.menu().change(0, |s| s.large = true);
    a.turns(200);
    assert_eq!(a.file(), part("volume 50\nletters large\n") + "volume 50\nrun galaga\nvolume 60\n");
    a.d.world.guest = None;
    a.turns(600);
    assert!(!a.d.shell.is_in_startup() && a.card.volume == 60 && a.file().starts_with(&part("volume 50\nletters large\n")));
}

#[test]
fn an_open_editor_goes_first() {
    let mut a = Device::start(Settings::default(), Some(OWN.as_bytes()));
    a.types("edit autoexec.sh");
    assert!(a.d.shell.edits_start());
    a.d.shell.text("# more\n");
    a.menu().change(0, |s| s.volume = 20);
    a.turns(600);
    assert_eq!((a.file().as_str(), a.card.volume, a.filing.is_done()), (OWN, 20, false));
    a.d.shell.press_key(Key::Ctrl('s'), false, true, false);
    a.turns(200);
    assert_eq!(a.file(), format!("# more\n{OWN}"));
    a.d.press(0x29);
    a.turns(600);
    assert!(!a.d.shell.edits_start());
    assert_eq!(a.file(), part("volume 20\n") + "# more\n" + OWN);
    // Nobody waits for it when the device goes off.
    a.types("edit autoexec.sh");
    a.menu().change(0, |s| s.volume = 25);
    a.turns(50);
    assert!(a.file().contains("volume 20"));
    a.leaves = true;
    a.turns(200);
    assert!(a.file().contains("volume 25") && a.filing.is_done());
}

#[test]
fn what_cant_be_written_stays_as_it_is() {
    let damaged = part("volume 40\n").replace(END, "") + OWN;
    let mut a = Device::start(Settings::default(), Some(damaged.as_bytes()));
    a.types("volume 30");
    assert_eq!((a.file(), a.card.volume), (damaged.clone(), 30));
    assert_eq!(a.words(), ["autoexec.sh is left as it is: the line behind the menu's settings is missing. It may set this back with the next start"]);
    // Once is enough.
    a.types("letters large");
    assert!(a.words().is_empty() && a.file() == damaged);
    // Mended, it gets everything that was set since.
    a.d.world.put(FILE, Kind::File, (part("volume 40\n") + OWN).as_bytes());
    a.types("status off");
    assert_eq!(a.file(), part("volume 30\nletters large\nstatus off\n") + OWN);

    // No room, and a disk that writes something else.
    for fault in [0, 1] {
        let mut a = Device::start(Settings::default(), Some(OWN.as_bytes()));
        if fault == 0 { a.d.world.room = 10 } else { a.d.world.garbles = true }
        a.types("volume 30");
        assert!(a.file() == OWN && !a.d.world.has(BESIDE) && a.words().len() == 1, "{fault}");
        (a.d.world.room, a.d.world.garbles) = (1 << 20, false);
        a.types("letters large");
        assert_eq!(a.file(), part("volume 30\nletters large\n") + OWN);
    }
    let mut a = Device::start(Settings::default(), None);
    a.d.world.put(FILE, Kind::Folder, b"");
    a.types("volume 30");
    assert_eq!(a.words().len(), 1);

    // The home isn't there: then there may be another file under that name.
    let mut a = Device::start(Settings::default(), Some(OWN.as_bytes()));
    a.d.world.home = Where::Missed("T7".into(), false);
    a.types("volume 30");
    assert_eq!((a.file().as_str(), a.words()), (OWN, vec!["T7 isn't there, and autoexec.sh is on it: it may set this back when it is there again".into()]));
    // It may still come.
    a.d.world.home = Where::Looks("T7".into());
    a.types("letters large");
    assert!(a.file() == OWN && !a.filing.is_done());
    a.d.world.home = Where::Disk("T7".into());
    a.turns(50);
    assert_eq!(a.file(), part("volume 30\nletters large\n") + OWN);
}

/// Another size of the picture may be one that the TV set can't show: with the start nobody is asked, and it isn't taken either.
#[test]
fn a_start_asks_nobody() {
    let text = part("geometry 288p50 x 2 width -1.2\nvolume 40\n");
    let mut a = Device::start(Settings::default(), Some(text.as_bytes()));
    assert!(!a.menu().is_open() && a.d.last().starts_with("autoexec.sh, line 4: geometry: "), "{}", a.d.last());
    assert_eq!((a.card.lines(true).join(" "), a.file()), ("volume 40".into(), text));
}

/// After every turn the file is the old one or the new one, and the same goes for a start from there.
#[test]
fn the_power_goes_at_any_time() {
    let (old, new) = (part("volume 40\n") + OWN, part("volume 30\n") + OWN);
    let mut seen = [0, 0];
    for n in 0..60 {
        let mut a = Device::start(Settings::default(), Some(old.as_bytes()));
        a.d.world.slow = 3;
        a.menu().change(0, |s| s.volume = 30);
        a.turns(n);
        let is_new = a.file() == new;
        assert!(is_new || a.file() == old, "{n}: {}", a.file());
        seen[is_new as usize] += 1;
        // What is left beside it doesn't matter for the next time.
        let (file, left) = (a.file(), a.d.world.has(BESIDE).then(|| a.d.world.data(BESIDE)));
        let mut b = Device::start(a.card, Some(file.as_bytes()));
        if let Some(left) = left {
            b.d.world.put(BESIDE, Kind::File, (left + "and more").as_bytes());
        }
        b.types("volume 20");
        assert_eq!(b.file(), part("volume 20\n") + OWN);
    }
    assert!(seen[0] > 5 && seen[1] > 5, "{seen:?}");
}

/// Somebody else writes the file at any time: none of it is lost.
#[test]
fn somebody_else_writes_it_meanwhile() {
    let text = part("volume 40\n") + OWN;
    for n in 0..60 {
        let mut a = Device::start(Settings::default(), Some(text.as_bytes()));
        a.d.world.slow = 3;
        a.menu().change(0, |s| s.volume = 30);
        a.turns(n);
        // One at a time changes something there.
        while a.d.world.is_asked("replace") {
            a.turn();
        }
        // By a line as long as the one before.
        let theirs = a.file().replace("# mine", "# hers");
        a.d.world.put(FILE, Kind::File, theirs.as_bytes());
        a.turns(300);
        assert_eq!(a.file(), part("volume 30\n") + &OWN.replace("# mine", "# hers"), "{n}");
        assert!(a.filing.is_done() && !a.d.world.has(BESIDE));
    }
}

/// Nothing that opens something is in the settings, and so nothing of it can get into the file.
#[test]
fn no_secrets() {
    let mut a = Device::start(Settings::default(), None);
    a.types("volume 30");
    a.types("wifi on");
    a.types("wifi join Harbour sesame-open-12345");
    assert!(a.file().contains("volume 30") && !a.file().contains("sesame") && !a.file().contains("Harbour"), "{}", a.file());
}
