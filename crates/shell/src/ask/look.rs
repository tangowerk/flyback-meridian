//! What Stan may look up: how a command is used, and the pages of the manual. He gets the part that matters, and never a long page as a whole.

use crate::{help, manual::{self, Book, Hit}, text};
use alloc::{format, string::String, vec::Vec};

/// Bytes for the help of a command, for what there is of a page, and for all of a question.
const EACH: usize = 6000;
const PAGE: usize = 3000;
const ALL: usize = 12_000;
const THINGS: usize = 4;
/// What is found without that he has asked for it.
const NEAR: usize = 1800;

/// `help cp, man usb-disks eject, man -k hard disk`: what is found for each. `asked`: what the person wants, for the parts of a page that he hasn't said.
pub fn up(wanted: &str, books: &[Book], asked: &str) -> String {
    let mut all = String::new();
    for thing in things(wanted) {
        let (kind, rest) = thing.split_once(' ').unwrap_or(("help", &thing));
        let rest = rest.trim();
        let found = match kind {
            "man" => match rest.strip_prefix("-k ") {
                Some(words) => Some(hits(words, books)),
                None => part(rest, books, asked).or_else(|| about(rest)),
            },
            _ => about(rest).or_else(|| part(rest, books, asked)),
        };
        let mut found = found.unwrap_or_else(|| format!("there is nothing of this name. {}", hits(rest, books)));
        found.truncate(found.floor_char_boundary(EACH));
        all += &format!("[{thing}]\n{}\n", found.trim_end());
        if all.len() > ALL {
            all.truncate(all.floor_char_boundary(ALL));
            break;
        }
    }
    all
}

/// As somebody would type it: each begins with `man` or `help`.
pub fn things(wanted: &str) -> Vec<String> {
    let all = wanted.split([',', ';', '\n']).map(|t| t.trim().trim_start_matches(['$', '`', ' ']).trim_end_matches('`')).filter(|t| !t.is_empty());
    all.map(|thing| {
        let (kind, rest) = thing.split_once(' ').unwrap_or(("", thing));
        match kind.to_ascii_lowercase().as_str() {
            "man" | "manual" => format!("man {}", rest.trim()),
            "help" => format!("help {}", rest.trim()),
            "-k" | "search" => format!("man -k {}", rest.trim()),
            _ if help::known(thing.split(' ').next().unwrap_or_default(), 200).is_some() => format!("help {thing}"),
            _ => format!("man {thing}"),
        }
    }).take(THINGS).collect()
}

fn about(name: &str) -> Option<String> {
    let lines = help::known(name.split(' ').next()?, 200)?;
    Some(lines.iter().map(|l| text::flat(l) + "\n").collect())
}

/// Of a page what has to do with the words behind its name, else with what the person wants. All of it if it is short.
fn part(wanted: &str, books: &[Book], asked: &str) -> Option<String> {
    let (name, rest) = wanted.split_once(' ').unwrap_or((wanted, ""));
    let whole = manual::page(books, wanted);
    let book = whole.or_else(|| manual::page(books, name))?;
    if book.text.len() <= PAGE {
        return Some(book.text.into());
    }
    let sections = book.sections();
    let titles: Vec<&str> = sections.iter().map(|s| s.title).filter(|t| !t.is_empty()).collect();
    let mut all = format!("Its parts: {}\n", titles.join("; "));
    let mut words = if whole.is_some() { Vec::new() } else { manual::words(rest) };
    if words.is_empty() {
        words = topics(asked);
    }
    let hits = manual::search(core::slice::from_ref(book), &words, false);
    let found: Vec<_> = if hits.is_empty() { sections } else { hits.iter().map(|h| h.section).collect() };
    for section in found {
        let next = format!("# {}\n{}\n", section.title, section.text);
        if all.len() + next.len() > PAGE {
            // One that is too long alone is cut. What doesn't fit behind another one he can ask for.
            if all.matches("\n# ").count() == 0 {
                all += &next[..next.floor_char_boundary(PAGE.saturating_sub(all.len()))];
            }
            break;
        }
        all += &next;
    }
    Some(all)
}

fn place(hit: &Hit) -> String {
    if hit.section.title.is_empty() { format!("man {}", hit.book.name) } else { format!("man {} {}", hit.book.name, hit.section.title) }
}

/// Where these words are: the best place as a whole, others by name, and the commands.
fn hits(wanted: &str, books: &[Book]) -> String {
    let words = manual::words(wanted);
    let mut found = manual::search(books, &words, true);
    if found.is_empty() {
        found = manual::search(books, &words, false);
    }
    let commands: Vec<String> = help::named(wanted, 200).iter().take(8).map(text::flat).collect();
    let mut all = told(&found, PAGE);
    if !commands.is_empty() {
        all += &format!("Commands: {}\n", commands.join("; "));
    }
    if all.is_empty() { format!("nothing has to do with {wanted}") } else { all }
}

/// The best one, and the names of some more.
fn told(hits: &[Hit], most: usize) -> String {
    let Some(best) = hits.first() else { return String::new() };
    // A short page is one way from its beginning to its end: a part of that leads nowhere.
    let (name, text) = if best.book.text.len() <= PAGE { (format!("man {}", best.book.name), best.book.text) } else { (place(best), best.section.text) };
    let most = if text.len() <= PAGE { PAGE } else { most };
    let mut all = format!("[{name}]\n{}\n", &text[..text.floor_char_boundary(most)]);
    let more: Vec<String> = hits[1..].iter().filter(|h| h.book.name != best.book.name || best.book.text.len() > PAGE).take(5).map(place).collect();
    if !more.is_empty() {
        all += &format!("Also there: {}\n", more.join("; "));
    }
    all
}

/// What the manual has about a question, if that is clearly something: he gets it also if he hasn't thought of looking.
pub fn near(question: &str, books: &[Book]) -> String {
    let words = topics(question);
    let mut hits = manual::search(books, &words, false);
    hits.retain(|h| h.named > 1 || h.found > 2 || h.found > 1 && h.named > 0);
    told(&hits, NEAR)
}

/// What says nothing about what somebody wants.
const EMPTY: &str = " a an the this that these those some any all one two it its i you me my your we he his is are was be been do does did done have has had can could will would should may must want wants need please let get got go going give take make made put use using work works working run start play show tell look see say know think there here where when what which who how why not no yes ok to of in on at by for from with and or but so if as into out up off over again still just only now then than too very much more most new old fresh game games file files folder thing things way something anything nothing flyback stan computer \
    ich du er sie es wir ihr mir mich dir dich mein meine meinen meinem meiner dein deine der die das den dem des ein eine einen einem einer ist sind war sein hat habe haben hast kann kannst könntest will möchte soll muss brauche bitte mal doch schon noch nicht kein keine nein ja und oder aber wenn dass ob als wie was wer wo warum wieso weshalb welche welcher welches zu zum zur in im an am auf aus bei mit nach von vom für um über hier da dort jetzt dann nur auch so sehr mehr alle alles etwas was neu neue neues neuen frisch spiel spiele spiels datei dateien ordner starte starten start mach mache machen zeig geht gehen gibt liegen liegt fähigkeiten system ";

/// The manual is in English, and not everybody who asks is. How a word begins, and what the manual calls it.
const MEANS: [(&str, &str); 60] = [
    ("festplatte", "hard disk"), ("diskettenlaufwerk", "floppy drive"), ("diskette", "disk"), ("laufwerk", "drive"), ("ton", "sound"), ("klang", "sound"), ("höre", "sound"), ("lautst", "volume"), ("lauter", "volume"), ("leise", "volume"), ("netzlaufwerk", "network drive nas"), ("netz", "network"), ("freigabe", "share"), ("nas", "nas share network drive"), ("samba", "samba share network drive"),
    ("bildschirmschoner", "screen saver"), ("bildschirm", "screen"), ("bild", "picture"), ("ränder", "black borders"), ("schwarz", "black"), ("dunkel", "dark"), ("flacker", "flicker"), ("flimmer", "flicker"), ("maus", "mouse"), ("tastatur", "keyboard"), ("taste", "keys"), ("formatier", "format"), ("partition", "partition"), ("install", "install"), ("einricht", "set"), ("spielst", "states"), ("speicherst", "states"), ("speicher", "save"),
    ("wlan", "wifi wi fi"), ("drahtlos", "wifi wi fi"), ("passw", "password"), ("uhr", "clock"), ("zeit", "time"), ("wetter", "weather"), ("aktualisier", "update"), ("schlüssel", "key"), ("verbind", "connect"), ("karte", "card"), ("sicher", "save copy"), ("röhre", "tv"), ("fernseh", "tv"), ("absturz", "crash"), ("abgestürzt", "crash"), ("wechsel", "change"), ("einleg", "insert change"),
    ("zurückspul", "rewind"), ("kopier", "copy"), ("zweite", "second"), ("leer", "empty"), ("schrift", "letters"), ("langsam", "slow"), ("ruckel", "slow"), ("internetseite", "web pages"), ("webseite", "web pages"), ("kassette", "tape"),
];

/// The words of a question that can be looked for.
fn topics(question: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for word in manual::words(question) {
        let means = MEANS.iter().find(|m| word.starts_with(m.0)).map(|m| m.1);
        for word in means.unwrap_or(&word).split(' ') {
            if word.len() > 1 && !EMPTY.contains(&format!(" {word} ")) && !all.iter().any(|w| w == word) {
                all.push(word.into());
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(name: &'static str, title: &'static str, text: &'static str) -> Book {
        Book { name, title, part: "Any", about: "", text }
    }

    fn books() -> [Book; 3] {
        let long: &'static str = String::leak(format!("It begins.\n\n# Copying\n\nwith cp\n\n# A hard disk\n\nmkdisk makes one\n\n# Other\n{}", "y ".repeat(2000)));
        [book("usb-disks", "USB disks", "They are in /usb.\n"), book("disks", "Disks", "F9."), book("shell", "The shell", long)]
    }

    #[test]
    fn what_is_found() {
        let books = books();
        let found = up("help cp, manual usb-disks; man Disks\nLOOK nonsense, wifi", &books, "");
        assert!(found.contains("[help cp]\ncp [") && found.contains("[man usb-disks]\nThey are in /usb.") && found.contains("[man Disks]\nF9.") && !found.contains("wifi"), "{found}");
        assert!(up("manual usb", &books, "").contains("/usb") && up("usb-disks", &books, "").contains("/usb") && up("$ man usb-disks", &books, "").contains("/usb"));
        assert!(up("nonsense", &books, "").contains("there is nothing of this name"));
        assert_eq!(up("", &books, ""), "");
        assert!(up(&"help ls,".repeat(1000), &books, "").len() < ALL + 100);
    }

    #[test]
    fn of_a_long_one_the_part_that_matters() {
        let books = books();
        for (wanted, asked) in [("man shell copying", ""), ("man shell", "how do I copy it?"), ("man shell", "wie kopiere ich das?")] {
            let found = up(wanted, &books, asked);
            assert!(found.contains("# Copying\nwith cp") && found.contains("Its parts: Copying; A hard disk; Other") && found.len() <= PAGE + 100, "{wanted}: {found}");
        }
        let found = up("man -k hard disk", &books, "");
        assert!(found.contains("[man shell A hard disk]\nmkdisk makes one") && found.contains("Commands: ") && found.contains("hdimage"), "{found}");
        assert!(near("richte mir eine festplatte ein", &books).contains("mkdisk makes one"));
        for asked in ["start giana sisters", "starte mal was mit autorennen", "danke dir", ""] {
            assert_eq!(near(asked, &books), "", "{asked}");
        }
    }
}
