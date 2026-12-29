//! What can be done with a thing besides choosing it: a row of buttons below it. All of them are lines somebody could have typed.

use crate::{
    answers::{Card, Means},
    commands::{is_script, line_for},
    parse::quote,
    path,
    work::Target,
};
use alloc::{format, string::String, vec, vec::Vec};
use luneo_beam_home::{Guest, Kind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// What Enter does with the thing.
    Choose,
    /// Runs this line.
    Line(String),
    /// Puts its name into the line.
    Take,
    /// Asks before it runs this line, with this as its button.
    Sure(&'static str, String),
    /// Nothing after all.
    No,
}

type Row = Vec<(&'static str, Act)>;

/// Files that `edit` is good for, by their ending.
const TEXTS: &[&str] = &["txt", "md", "sh", "bas", "asm", "s", "c", "h", "ini", "cfg", "conf", "log", "csv", "json", "xml", "html"];

fn is_text(name: &str) -> bool {
    name.rsplit_once('.').is_none_or(|(_, ending)| TEXTS.iter().any(|t| path::same(t, ending)))
}

/// One that is open, by its name in `/open`.
fn open(name: &str) -> Row {
    let states = Act::Line(format!("ls {}", quote(&format!("/open/{name}/states"), false)));
    vec![("Go there", Act::Choose), ("States", states), ("End", Act::Line(format!("stop {}", quote(name, false))))]
}

/// Empty: only what Enter does, or nothing. `guest`: the one that is there now; `folder`: where the lines are run.
pub fn of(means: &Means, choice: usize, guest: Option<&Guest>, folder: &str) -> Row {
    let line = |command: &str, path: &str| Act::Line(format!("{command} {}", quote(&path::typed(folder, path), false)));
    let take = ("Take name", Act::Take);
    match means {
        Means::Nothing | Means::Answer | Means::Setting(_) => vec![],
        Means::Guest(Card { live: true, .. }) => {
            let states = guest.map(|g| ("States", Act::Line(format!("ls /{}/states", g.folder.trim_start_matches('/')))));
            let ends = [("Reset", Act::Sure("Yes, reset", "reset".into())), ("End", Act::Line("stop".into()))];
            [("Go on", Act::Choose)].into_iter().chain(states).chain(ends).collect()
        }
        Means::Guest(Card { open: Some(name), .. }) => open(name),
        Means::Guest(Card { path: Some(path), .. }) => vec![("Start", Act::Choose), ("Its folder", line("ls", path::parent(path))), take],
        Means::Guest(_) => vec![],
        Means::Page(..) => vec![("Edit", Act::Choose), take],
        Means::Targets(all) => match all.get(choice) {
            None => vec![],
            Some(Target::Line(_)) => vec![("Run", Act::Choose), ("Into the line", Act::Take)],
            Some(Target::Path(path, kind)) => {
                let delete = ("Delete", line("rm", path));
                let edit = ("Edit", line("edit", path));
                match kind {
                    Kind::Folder if path::same(path::parent(path), "/open") => open(path::name(path)),
                    Kind::Folder => vec![("Open", Act::Choose), ("Go there", line("cd", path)), take],
                    Kind::Game | Kind::State => vec![("Run", Act::Choose), take, delete],
                    Kind::File if is_script(path::name(path)) => vec![("Run", Act::Choose), edit, take, delete],
                    Kind::File if is_text(path::name(path)) => vec![("Open", Act::Choose), edit, take, delete],
                    Kind::File => vec![("Open", Act::Choose), take, delete],
                    Kind::Value => vec![("Change", Act::Choose), take],
                }
            }
        },
    }
}

/// How the thing is called in a line, in quotes if it has to be.
pub fn name(means: &Means, choice: usize, title: Option<&str>, folder: &str) -> Option<String> {
    let typed = |path: &str| quote(&path::typed(folder, path), false);
    match means {
        Means::Nothing | Means::Answer => None,
        Means::Setting(name) => Some(name.clone()),
        // `go` and `stop` want this one.
        Means::Guest(Card { open: Some(name), .. }) => Some(quote(name, false)),
        Means::Guest(Card { path: Some(path), .. }) | Means::Page(path, _) => Some(typed(path)),
        Means::Guest(_) => title.map(|t| quote(t, false)),
        Means::Targets(all) => match all.get(choice)? {
            Target::Path(path, _) => Some(typed(path)),
            Target::Line(_) => line_for(folder, all.get(choice)?),
        },
    }
}
