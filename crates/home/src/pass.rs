//! What an app may do beside what is its own, as a person has said: each thing is asked for once, at the TV set, when the app wants it for the first
//! time. The answer is kept, and can be taken back.
//!
//! What is said about an app of others holds for this one program. If the file has another one the next day it asks again, and says that it is new.

use alloc::{format, string::String, vec::Vec};

/// SHA-256 of a program.
pub type Sum = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Internet,
    /// Files that nobody has given it.
    Files,
}

/// Somebody else than Flyback has made it. All of this is what the author says, but for the sum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub sum: Sum,
}

/// An app that is at work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caller {
    /// As its folder is called. A game whose machine has a modem: the system's folder, a slash and its name.
    pub app: String,
    pub title: String,
    /// `None`: it is one of Flyback's.
    pub by: Option<Author>,
}

/// What was said once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub app: String,
    pub what: Use,
    /// `None`: of the one that Flyback has made, whichever version that is.
    pub sum: Option<Sum>,
    pub may: bool,
}

/// What a person is to be asked now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub who: Caller,
    pub what: Use,
    /// Another program of this name was asked for before.
    pub is_new: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum May {
    Yes,
    No,
    /// For a person, or the card.
    Waits,
}

/// An app that is there, and what it may ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wants {
    pub app: String,
    pub uses: Vec<Use>,
    /// It is one of others.
    pub is_other: bool,
}

/// Why nobody can say something about an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaid {
    /// There is none of this name that wants this.
    Nobody,
    /// It is by others and hasn't been at work yet: nobody knows which program is in the file.
    Unseen,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passes {
    pub given: Vec<Pass>,
    /// Which app opens links of a kind: `https`, and the name of its folder.
    pub openers: Vec<(String, String)>,
    /// One of them is to be written to the card.
    pub changed: bool,
    /// All that there are.
    pub apps: Vec<Wants>,
    pub asks: Option<Question>,
    /// What a person said to that; `None`: neither yes nor no, it asks again the next time.
    pub told: Option<Option<bool>>,
    front: Caller,
    /// For now it was told to wait.
    later: Vec<Use>,
    /// The programs of others that were at work.
    seen: Vec<(String, Sum)>,
}

/// So long the card may take to tell what a person has said before.
const CARD_US: u64 = 8_000_000;
/// More nobody has said something about.
const MOST: usize = 200;

impl Use {
    pub const ALL: [Use; 2] = [Use::Internet, Use::Files];

    /// For people, and in the file.
    pub fn word(self) -> &'static str {
        match self {
            Use::Internet => "internet",
            Use::Files => "files",
        }
    }
}

impl Passes {
    pub const fn new() -> Self {
        let front = Caller { app: String::new(), title: String::new(), by: None };
        Self { given: Vec::new(), openers: Vec::new(), changed: false, apps: Vec::new(), asks: None, told: None, front, later: Vec::new(), seen: Vec::new() }
    }

    /// The app in front, in every turn. True: another one was there before.
    pub fn enter(&mut self, who: &Caller) -> bool {
        if self.front == *who {
            return false;
        }
        self.front = who.clone();
        self.leave();
        if let Some(by) = &who.by {
            self.seen.retain(|(app, _)| *app != who.app);
            self.seen.push((who.app.clone(), by.sum));
        }
        true
    }

    /// It is gone: whatever it asked for nobody needs to answer.
    pub fn leave(&mut self) {
        (self.asks, self.told) = (None, None);
        self.later.clear();
    }

    /// Whether the app in front may do this. `ready`: what is on the card is known; `since`: when it wanted it.
    pub fn ask(&mut self, what: Use, ready: bool, since: u64, now: u64) -> May {
        if self.asks.as_ref().is_some_and(|q| q.what == what)
            && let Some(told) = self.told.take()
        {
            self.asks = None;
            match told {
                Some(may) => {
                    let who = self.front.clone();
                    self.keep(&who.app, what, who.by.map(|b| b.sum), Some(may));
                }
                None => self.later.push(what),
            }
        }
        let may = match self.of(&self.front, what) {
            Some(true) => May::Yes,
            Some(false) => May::No,
            // The card may still say it.
            None if !ready && now < since + CARD_US => return May::Waits,
            None if self.later.contains(&what) => May::No,
            None => {
                if self.asks.is_none() {
                    let is_new = self.given.iter().any(|p| p.what == what && p.app == self.front.app && p.sum.is_some());
                    self.asks = Some(Question { who: self.front.clone(), what, is_new });
                }
                return May::Waits;
            }
        };
        self.forget(what);
        may
    }

    /// Whether a person has already allowed the app in front to do this. Nobody is asked.
    pub fn has(&self, what: Use) -> bool {
        self.of(&self.front, what) == Some(true)
    }

    /// The app that a person has chosen for links of this kind.
    pub fn opener(&self, kind: &str) -> Option<&str> {
        self.openers.iter().find(|o| o.0 == kind).map(|o| &*o.1)
    }

    /// `None`: nobody any more.
    pub fn open_with(&mut self, kind: &str, app: Option<&str>) {
        self.openers.retain(|o| o.0 != kind);
        if self.openers.len() < MOST {
            self.openers.extend(app.map(|app| (kind.into(), app.to_ascii_lowercase())));
        }
        self.changed = true;
    }

    pub fn forget_openers(&mut self) {
        self.openers.clear();
        self.changed = true;
    }

    /// Whether this tool of the shell may do that; `None`: nobody has said it of this program.
    pub fn of_tool(&self, name: &str, sum: &Sum, what: Use) -> Option<bool> {
        let name = word(name);
        self.given.iter().find(|p| p.what == what && p.sum.as_ref() == Some(sum) && p.app == name).map(|p| p.may)
    }

    /// `None`: it is to ask again.
    pub fn say_of_tool(&mut self, name: &str, sum: Sum, what: Use, may: Option<bool>) {
        self.keep(&word(name), what, Some(sum), may);
    }

    /// The same for one whose file is gone, or has another program now: only about what was said before. False: nothing was.
    pub fn say_of_old_tool(&mut self, name: &str, what: Option<Use>, may: Option<bool>) -> bool {
        let name = word(name);
        let old: Vec<(Use, Sum)> = self.tools().filter(|p| p.app.eq_ignore_ascii_case(&name) && what.is_none_or(|w| w == p.what)).filter_map(|p| Some((p.what, p.sum?))).collect();
        old.iter().for_each(|(what, sum)| self.keep(&name, *what, Some(*sum), may));
        !old.is_empty()
    }

    /// Those that aren't apps, with what was said last.
    pub fn tools(&self) -> impl Iterator<Item = &Pass> {
        self.given.iter().filter(|p| p.sum.is_some() && !self.apps.iter().any(|a| a.app.eq_ignore_ascii_case(&p.app)))
    }

    /// Nobody needs an answer to this any more.
    pub fn forget(&mut self, what: Use) {
        if self.asks.as_ref().is_some_and(|q| q.what == what) {
            (self.asks, self.told) = (None, None);
        }
    }

    fn of(&self, who: &Caller, what: Use) -> Option<bool> {
        let sum = who.by.as_ref().map(|b| b.sum);
        self.given.iter().find(|p| p.what == what && p.sum == sum && p.app.eq_ignore_ascii_case(&who.app)).map(|p| p.may)
    }

    fn keep(&mut self, app: &str, what: Use, sum: Option<Sum>, may: Option<bool>) {
        // Of two programs of one name only the last one counts.
        self.given.retain(|p| !(p.app.eq_ignore_ascii_case(app) && p.what == what && p.sum.is_some() == sum.is_some()));
        if self.given.len() >= MOST {
            self.given.remove(0);
        }
        self.given.extend(may.map(|may| Pass { app: app.to_ascii_lowercase(), what, sum, may }));
        self.changed = true;
    }

    /// Each app with each thing that it wants, and whether it may. `None`: it asks. Of an app of others it is what was said last; if its file has another
    /// program meanwhile it asks nevertheless. Behind them the games whose modem has dialled and somebody has answered.
    pub fn rows(&self) -> impl Iterator<Item = (&str, Use, Option<bool>)> {
        let games = self.given.iter().filter(|p| is_game(p)).map(|p| (&*p.app, p.what, Some(p.may)));
        self.apps.iter().flat_map(|a| a.uses.iter().map(move |what| (a, *what))).map(|(a, what)| {
            let may = self.given.iter().find(|p| p.what == what && p.sum.is_some() == a.is_other && p.app.eq_ignore_ascii_case(&a.app)).map(|p| p.may);
            (&*a.app, what, may)
        }).chain(games)
    }

    /// Somebody says it without being asked. `None`: it is to ask again.
    pub fn say(&mut self, app: &str, what: Use, may: Option<bool>) -> Result<(), Unsaid> {
        if self.given.iter().any(|p| is_game(p) && p.what == what && p.app.eq_ignore_ascii_case(app)) {
            self.later.retain(|w| *w != what);
            self.keep(app, what, None, may);
            return Ok(());
        }
        let wants = self.apps.iter().find(|a| a.app.eq_ignore_ascii_case(app) && a.uses.contains(&what)).ok_or(Unsaid::Nobody)?;
        let sum = if wants.is_other {
            let seen = || self.seen.iter().find(|(a, _)| a.eq_ignore_ascii_case(app)).map(|s| s.1);
            let said = || self.given.iter().find(|p| p.what == what && p.app.eq_ignore_ascii_case(app)).and_then(|p| p.sum);
            match seen().or_else(said) {
                // To take something back nobody needs to know.
                None if may.is_some() => return Err(Unsaid::Unseen),
                sum => Some(sum.unwrap_or_default()),
            }
        } else {
            None
        };
        // Whoever was told to wait may ask now.
        self.later.retain(|w| *w != what);
        self.keep(app, what, sum, may);
        Ok(())
    }

    /// Lines `weather yes` for Flyback's own, which only ever want the internet, and `notes files yes SUM` for others. `open https flash`
    /// is who opens links: there is no app of this name, and what is said about a tool has four words.
    pub fn read(&mut self, text: &str) {
        self.given.clear();
        self.openers.clear();
        for line in text.lines() {
            if let ["open", kind, app] = line.split_whitespace().collect::<Vec<_>>()[..] {
                if self.openers.len() < MOST && self.opener(kind).is_none() {
                    self.openers.push((kind.into(), app.into()));
                }
                continue;
            }
            let mut words = line.split_whitespace();
            let (Some(app), Some(second)) = (words.next(), words.next()) else { continue };
            let may = |word: &str| match word {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            };
            let pass = match may(second) {
                Some(may) => Some((Use::Internet, None, may)),
                None => (|| Some((Use::ALL.into_iter().find(|u| u.word() == second)?, words.next().and_then(may)?, words.next().and_then(sum_of)?)))().map(|(what, may, sum)| (what, Some(sum), may)),
            };
            if let Some((what, sum, may)) = pass
                && self.given.len() < MOST
                && !self.given.iter().any(|p| p.app == app && p.what == what && p.sum.is_some() == sum.is_some())
            {
                self.given.push(Pass { app: app.into(), what, sum, may });
            }
        }
    }

    pub fn text(&self) -> String {
        let line = |p: &Pass| {
            let may = if p.may { "yes" } else { "no" };
            match &p.sum {
                None => format!("{} {may}\n", p.app),
                Some(sum) => format!("{} {} {may} {}\n", p.app, p.what.word(), sum.iter().map(|b| format!("{b:02x}")).collect::<String>()),
            }
        };
        self.given.iter().map(line).chain(self.openers.iter().map(|(kind, app)| format!("open {kind} {app}\n"))).collect()
    }
}

/// No app has a name like this: the folder of the system, a slash and the game.
fn is_game(p: &Pass) -> bool {
    p.sum.is_none() && p.app.contains('/')
}

/// The name of a file as one word, so that no name can say something else in the file with the answers.
fn word(name: &str) -> String {
    name.chars().map(|c| if c.is_whitespace() || c.is_control() { '_' } else { c.to_ascii_lowercase() }).collect()
}

fn sum_of(hex: &str) -> Option<Sum> {
    let digits: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    let mut sum = [0; 32];
    sum.iter_mut().zip(digits.as_chunks::<2>().0).for_each(|(s, [a, b])| *s = a << 4 | b);
    (digits.len() == 64).then_some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn by(sum: u8) -> Caller {
        Caller { app: "notes".into(), title: "Notes".into(), by: Some(Author { name: "Somebody".into(), sum: [sum; 32] }) }
    }

    fn ours(app: &str) -> Caller {
        Caller { app: app.into(), ..Caller::default() }
    }

    fn ask(p: &mut Passes, who: &Caller, what: Use) -> May {
        p.enter(who);
        p.ask(what, true, 0, 0)
    }

    #[test]
    fn links_have_an_app() {
        let mut p = Passes::default();
        p.say_of_tool("open", [1; 32], Use::Files, Some(true));
        p.open_with("https", Some("Flash"));
        p.open_with("http", Some("other"));
        p.open_with("https", Some("flash"));
        p.open_with("gopher", Some("other"));
        p.open_with("gopher", None);
        let mut q = Passes::default();
        q.read(&p.text());
        assert_eq!((&q.given, &q.openers), (&p.given, &p.openers));
        assert_eq!((q.opener("http"), q.opener("https"), q.opener("gopher"), q.opener("files")), (Some("other"), Some("flash"), None, None));
        q.forget_openers();
        assert!(q.changed && q.opener("http").is_none());
        // An older Flyback sees nothing in it.
        q.read("open https flash and more\nopen https\nopen");
        assert!(q.openers.is_empty() && q.given.is_empty());
    }

    #[test]
    fn tools_have_answers_of_their_own() {
        let mut p = Passes::default();
        p.say_of_tool("Wc2", [1; 32], Use::Files, Some(true));
        // Whoever is called like a line of the file says nothing with it.
        p.say_of_tool("weather yes", [2; 32], Use::Internet, Some(true));
        let mut q = Passes::default();
        q.read(&p.text());
        assert_eq!(q.given, p.given);
        assert_eq!((q.of_tool("wc2", &[1; 32], Use::Files), q.of_tool("wc2", &[2; 32], Use::Files)), (Some(true), None));
        assert_eq!((q.of_tool("weather yes", &[2; 32], Use::Internet), q.of_tool("weather yes", &[2; 32], Use::Files)), (Some(true), None), "one thing isn't the other");
        q.say_of_tool("wc2", [3; 32], Use::Files, None);
        assert_eq!(q.tools().count(), 1);
        // Taken back, though nobody has its file any more.
        assert!(!q.say_of_old_tool("weather yes", Some(Use::Files), None) && !q.say_of_old_tool("nothing", None, None));
        assert!(q.say_of_old_tool("weather yes", None, None));
        assert_eq!((q.tools().count(), q.of_tool("weather yes", &[2; 32], Use::Internet)), (0, None));
    }

    #[test]
    fn a_new_version_asks_again() {
        let mut p = Passes::default();
        assert_eq!((ask(&mut p, &by(1), Use::Files), p.asks.clone()), (May::Waits, Some(Question { who: by(1), what: Use::Files, is_new: false })));
        // One question after the other.
        assert_eq!((ask(&mut p, &by(1), Use::Internet), p.asks.as_ref().unwrap().what), (May::Waits, Use::Files));
        p.told = Some(Some(true));
        assert_eq!((ask(&mut p, &by(1), Use::Internet), p.told), (May::Waits, Some(Some(true))));
        assert_eq!((ask(&mut p, &by(1), Use::Files), p.asks.is_none(), p.changed), (May::Yes, true, true));
        assert_eq!((ask(&mut p, &by(1), Use::Internet), p.asks.as_ref().unwrap().what), (May::Waits, Use::Internet));
        assert_eq!((ask(&mut p, &by(2), Use::Files), p.asks.as_ref().unwrap().is_new), (May::Waits, true));
        p.told = Some(Some(false));
        assert_eq!((ask(&mut p, &by(2), Use::Files), p.given.len()), (May::No, 1));
        // And so does the old one: what was said last holds.
        assert_eq!(ask(&mut p, &by(1), Use::Files), May::Waits);
    }

    #[test]
    fn whoever_has_only_the_name_gets_nothing() {
        let mut p = Passes::default();
        p.read("weather yes\nnotes yes\n");
        let mut weather = by(1);
        weather.app = "weather".into();
        assert_eq!((ask(&mut p, &ours("weather"), Use::Internet), ask(&mut p, &weather, Use::Internet), ask(&mut p, &by(1), Use::Internet)), (May::Yes, May::Waits, May::Waits));
        assert!(!p.asks.as_ref().unwrap().is_new);
        // Flyback's own one keeps what it has.
        p.enter(&weather);
        p.ask(Use::Internet, true, 0, 0);
        p.told = Some(Some(false));
        assert_eq!((ask(&mut p, &weather, Use::Internet), ask(&mut p, &ours("weather"), Use::Internet)), (May::No, May::Yes));
    }

    #[test]
    fn not_now_holds_until_it_is_gone() {
        let mut p = Passes::default();
        ask(&mut p, &by(1), Use::Internet);
        p.told = Some(None);
        assert_eq!((ask(&mut p, &by(1), Use::Internet), ask(&mut p, &by(1), Use::Internet), p.asks.is_none(), p.changed), (May::No, May::No, true, false));
        ask(&mut p, &ours("radio"), Use::Internet);
        assert_eq!(ask(&mut p, &by(1), Use::Internet), May::Waits);
        // Without the card it isn't clear yet, for a while.
        let mut p = Passes::default();
        p.enter(&by(1));
        assert_eq!((p.ask(Use::Files, false, 5, 6), p.asks.is_none()), (May::Waits, true));
        assert_eq!((p.ask(Use::Files, false, 5, 6 + CARD_US), p.asks.is_none()), (May::Waits, false));
        p.forget(Use::Internet);
        assert!(p.asks.is_some());
        p.forget(Use::Files);
        assert!(p.asks.is_none());
    }

    #[test]
    fn it_can_be_said_before_and_taken_back() {
        let wants = |app: &str, uses: &[Use], is_other| Wants { app: app.into(), uses: uses.into(), is_other };
        let mut p = Passes { apps: vec![wants("weather", &[Use::Internet], false), wants("notes", &[Use::Internet, Use::Files], true)], ..Passes::default() };
        assert_eq!((p.say("Weather", Use::Internet, Some(true)), p.say("weather", Use::Files, Some(true)), p.say("x", Use::Files, None)), (Ok(()), Err(Unsaid::Nobody), Err(Unsaid::Nobody)));
        assert_eq!((p.say("notes", Use::Files, Some(true)), p.say("notes", Use::Files, None)), (Err(Unsaid::Unseen), Ok(())));
        p.enter(&by(3));
        assert_eq!(p.say("notes", Use::Files, Some(true)), Ok(()));
        assert_eq!(p.rows().collect::<Vec<_>>(), [("weather", Use::Internet, Some(true)), ("notes", Use::Internet, None), ("notes", Use::Files, Some(true))]);
        assert_eq!((ask(&mut p, &by(3), Use::Files), ask(&mut p, &by(4), Use::Files)), (May::Yes, May::Waits));
        p.say("notes", Use::Files, None).unwrap();
        assert_eq!(p.text(), "weather yes\n");
    }

    #[test]
    fn a_game_with_a_modem_is_asked_about_alone() {
        let mut p = Passes { apps: vec![Wants { app: "weather".into(), uses: vec![Use::Internet], is_other: false }], ..Passes::default() };
        let game = |name: &str| Caller { app: format!("c64/{name}"), title: "C64".into(), by: None };
        assert_eq!((ask(&mut p, &game("term"), Use::Internet), p.rows().count(), p.say("c64/term", Use::Internet, Some(true))), (May::Waits, 1, Err(Unsaid::Nobody)));
        p.told = Some(Some(true));
        assert_eq!((ask(&mut p, &game("term"), Use::Internet), ask(&mut p, &game("other"), Use::Internet)), (May::Yes, May::Waits));
        assert_eq!((p.rows().last(), p.text()), (Some(("c64/term", Use::Internet, Some(true))), "c64/term yes\n".into()));
        assert_eq!((p.say("C64/Term", Use::Internet, Some(false)), ask(&mut p, &game("term"), Use::Internet)), (Ok(()), May::No));
        assert_eq!((p.say("c64/term", Use::Internet, None), p.rows().count(), ask(&mut p, &game("term"), Use::Internet)), (Ok(()), 1, May::Waits));
    }

    #[test]
    fn all_comes_back_from_the_card() {
        let sum = "0f".repeat(32);
        let text = format!("weather yes\nradio no\nnotes files yes {sum}\nnotes internet no {sum}\n");
        let mut p = Passes::default();
        p.read(&format!("{text}radio yes\nnonsense\nother maybe\n\nnotes files no {sum}\nx files yes\nx files yes 0f\nx wings yes {sum}\nx files {sum} yes\n"));
        assert_eq!((p.text(), p.given[2].sum), (text, Some([15; 32])));
    }
}
