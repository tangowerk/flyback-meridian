//! `help`: all commands on one page, a group with a line for each, or how one is used. Everything it knows is in `table`.

use crate::{
    commands::{say_all, setting_name, unknown},
    path,
    streams::{Fixed, Input},
    table::{self, Command, PAGES, TABLE},
    text,
    work::{Ctx, Res, Thing},
};
use alloc::{format, string::String, vec, vec::Vec};
use luneo_beam_home::{Ink, Line, Setting};

/// Letters of a name with some space behind it. What is longer has a line of its own.
const WIDEST: usize = 14;
const INDENT: usize = 2;

/// Words in lines of so many letters.
fn wrapped(text: &str, width: usize) -> Vec<String> {
    let (mut all, mut line, mut len) = (Vec::new(), String::new(), 0);
    for word in text.split(' ') {
        let n = word.chars().count();
        if len > 0 && len + 1 + n > width {
            all.push(core::mem::take(&mut line));
            len = 0;
        }
        if len > 0 {
            line.push(' ');
            len += 1;
        }
        line += word;
        len += n;
    }
    all.push(line);
    all
}

/// What goes on in a second line is a little to the right.
fn hanging(ink: Ink, text: &str, columns: usize) -> impl Iterator<Item = Line> {
    let lines = wrapped(text, columns.saturating_sub(INDENT).max(10)).into_iter().enumerate();
    lines.map(move |(i, l)| text::line(ink, if i == 0 { l } else { format!("{:INDENT$}{l}", "") }))
}

/// `[-c n]` stays together.
fn whole_brackets(usage: &str) -> String {
    let mut depth = 0;
    let inside = |c: char| {
        depth += (c == '[') as i32 - (c == ']') as i32;
        if c == ' ' && depth > 0 { '\u{A0}' } else { c }
    };
    usage.chars().map(inside).collect()
}

/// Names, and beside each what it is, which stays in its column.
fn beside(rows: &[(&str, &str)], columns: usize) -> Vec<Line> {
    let len = |name: &str| name.chars().count();
    let at = rows.iter().map(|r| len(r.0) + 2).filter(|n| *n <= WIDEST).max().unwrap_or(INDENT);
    let mut all = Vec::new();
    for (name, what) in rows {
        let has_room = len(name) + 2 <= at;
        let indent = if has_room { at } else { INDENT };
        let mut lines = wrapped(what, columns.saturating_sub(indent).max(10)).into_iter();
        if has_room {
            all.push(vec![text::span(Ink::Bright, format!("{name:at$}")), text::span(Ink::Normal, lines.next().unwrap_or_default())]);
        } else {
            all.push(text::line(Ink::Bright, *name));
        }
        all.extend(lines.map(|l| text::line(Ink::Normal, format!("{:indent$}{l}", ""))));
    }
    all
}

fn list<'a>(all: impl Iterator<Item = &'a Command>, columns: usize) -> Vec<Line> {
    beside(&all.map(|c| (c.name, c.what)).collect::<Vec<_>>(), columns)
}

/// How a command is used.
fn page(c: &Command, columns: usize) -> Vec<Line> {
    let mut all: Vec<Line> = hanging(Ink::Bright, &whole_brackets(c.usage), columns).collect();
    all.iter_mut().flatten().for_each(|s| s.text = s.text.replace('\u{A0}', " "));
    all.extend(hanging(Ink::Normal, c.what, columns));
    all.extend(beside(&c.shown().collect::<Vec<_>>(), columns));
    all.extend(c.more.iter().flat_map(|l| hanging(Ink::Normal, l, columns)));
    all.extend(c.examples.lines().map(|l| vec![text::span(Ink::Dim, "> "), text::span(Ink::Bright, l)]));
    all
}

/// Commands that have to do with something: `man -k copy`.
pub fn about(word: &str, columns: usize) -> Res<Input> {
    let word = word.to_lowercase();
    let lines = list(table::all().filter(|c| c.name.contains(&word) || c.what.to_lowercase().contains(&word)), columns);
    if lines.is_empty() { Err(format!("man: no command has to do with {word}")) } else { Ok(Fixed::of(lines.into_iter().map(|l| Thing::Row(l, None)))) }
}

/// `name`: a command, a group of them, a setting or something about the language.
pub async fn help(ctx: &Ctx, name: Option<&str>) -> Res<Input> {
    let rows = |all: Vec<Line>| Ok(Fixed::of(all.into_iter().map(|l| Thing::Row(l, None)).collect::<Vec<_>>()));
    let Some(name) = name else { return rows(overview(ctx.columns)) };
    if path::same(name, "all") {
        return rows(list(table::all(), ctx.columns));
    }
    if let Some(known) = table::find(name) {
        return rows(page(known, ctx.columns));
    }
    if let Some((_, lines)) = PAGES.iter().find(|g| g.0.split(' ').any(|n| path::same(n, name))) {
        return rows(lines.iter().flat_map(|l| hanging(Ink::Normal, l, ctx.columns)).collect());
    }
    if let Some((_, commands)) = TABLE.iter().find(|g| path::same(g.0, name)) {
        return rows(list(commands.iter(), ctx.columns));
    }
    if let Some((means, known)) = table::other(name) {
        let mut all = vec![text::line(Ink::Normal, format!("{name} is {means} here:"))];
        all.extend(page(known, ctx.columns));
        return rows(all);
    }
    let typed = String::from(name);
    let setting = ctx.now(move |w| setting_name(w.settings(), &typed).and_then(|n| Some((n, w.setting(n)?)))).await;
    let Some((name, now @ Setting { min, max, words, .. })) = setting else { return Err(unknown(name)) };
    if let ([first, ..], true) = (words, now.has_numbers()) {
        return Ok(say_all([format!("{name} [{first}, or up to {max}]"), format!("a setting. {name} alone says what it is; {name} {first} and {name} {max} set it")]));
    }
    if let [first, ..] = words {
        return Ok(say_all([format!("{name} [{}]", words.join(", ")), format!("a setting. {name} alone says what it is; {name} {first} and {name} = {first} are the same")]));
    }
    Ok(say_all([format!("{name} [{min} to {max}]"), format!("a setting. {name} alone shows a slider; {name} {max} and {name} = {max} are the same")]))
}

/// All names on one page, and what else is good to know.
fn overview(columns: usize) -> Vec<Line> {
    const WIDTH: usize = 9;
    let mut all = Vec::new();
    let mut group = |title: &str, names: &mut dyn Iterator<Item = &str>| {
        let mut line = vec![text::span(Ink::Dim, format!("{title:WIDTH$}"))];
        let mut at = WIDTH;
        for name in names {
            if at + name.len() > columns && at > WIDTH {
                all.push(core::mem::replace(&mut line, vec![text::span(Ink::Dim, " ".repeat(WIDTH))]));
                at = WIDTH;
            }
            line.push(text::span(Ink::Bright, format!("{name} ")));
            at += name.len() + 1;
        }
        all.push(line);
    };
    for (title, commands) in TABLE {
        group(title, &mut commands.iter().map(|c| c.name));
    }
    group("more", &mut PAGES.iter().filter_map(|p| p.0.split(' ').next()));
    all.push(vec![]);
    let more = [
        ("help ls", "how ls is used; help files: a line for each; help all"),
        ("a | b", "b works on what a says"),
        ("a > file", "into a file, >> behind it"),
        ("a = 40", "changes a setting; /c64/video/border = 2 a value"),
        ("x=5", "remembers it, $x is its value"),
        ("Tab", "finishes a word; on an empty line it goes up to the answers"),
        ("Up", "lines from before; Shift+Up: answers"),
        ("F2", "the menu bar; right button, or OK held: for one thing"),
        ("Ctrl+C", "stops a command"),
    ];
    all.extend(beside(&more, columns));
    all
}
