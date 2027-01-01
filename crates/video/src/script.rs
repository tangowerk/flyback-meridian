//! What a script lets the device do while it is recorded: one thing in a line, one after the other.

use crate::{Result, is_stopped};
use flyback_control::Scene;
use flyback_mcp::{link::Flyback, tools};
use flyback_term::font::{COUNT, DOTS, Font, SPACE, index};
use flyback_term::GROUND;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// For something to happen, if a line doesn't say another time.
const PATIENCE: f64 = 30.0;
/// After a start it takes a while until somebody may come in.
const ARRIVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
enum Until {
    Start,
    Shell,
    Game(Option<String>),
    Text(String),
    Still,
    Change,
}

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Sleep(f64),
    /// Ends the start screen.
    Wake,
    /// As a person types.
    Type(String),
    /// A tool of `flyback mcp`.
    Tool(&'static str, Value),
    /// Over SSH, seen by nobody.
    Run(String),
    Until(Until, f64),
}

pub struct Line {
    number: usize,
    action: Action,
}

pub fn read(text: &str) -> Result<Vec<Line>> {
    let mut lines = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let action = action(word, rest.trim()).map_err(|why| format!("line {}: {why}", i + 1))?;
        lines.push(Line { number: i + 1, action });
    }
    Ok(lines)
}

fn seconds(text: &str) -> Result<f64> {
    text.parse().ok().filter(|s| (0.0..=3600.0).contains(s)).ok_or(format!("{text:?} is no number of seconds"))
}

fn whole(text: &str) -> Result<i64> {
    text.parse().map_err(|_| format!("{text:?} is no whole number"))
}

/// `up fire 0.5`: names, then perhaps seconds, as milliseconds.
fn held(rest: &str) -> Result<(Vec<&str>, Option<u64>)> {
    let mut words: Vec<&str> = rest.split_whitespace().collect();
    let time = words.last().filter(|w| w.contains('.')).map(|w| seconds(w)).transpose()?;
    if time.is_some() {
        words.pop();
    }
    Ok((words, time.map(|s| (s * 1000.0) as u64)))
}

fn action(word: &str, rest: &str) -> Result<Action> {
    let need = || if rest.is_empty() { Err(format!("{word} needs something behind it")) } else { Ok(rest) };
    Ok(match word {
        "sleep" => Action::Sleep(seconds(need()?)?),
        "wake" => Action::Wake,
        "type" => Action::Type(need()?.replace("\\n", "\n")),
        "enter" => Action::Type(format!("{rest}\n")),
        "press" => {
            let (keys, ms) = held(need()?)?;
            Action::Tool("press", json!({ "keys": keys, "hold_ms": ms.unwrap_or(80) }))
        }
        "down" | "up" => Action::Tool("press", json!({ "keys": need()?.split_whitespace().collect::<Vec<_>>(), "action": word })),
        "pad" => {
            let (buttons, ms) = held(rest)?;
            Action::Tool("pad", json!({ "buttons": buttons, "ms": ms.unwrap_or(200) }))
        }
        "mouse" => {
            let words: Vec<&str> = need()?.split_whitespace().collect();
            let [x, y, then @ ..] = &words[..] else { return Err("mouse needs two numbers".to_string()) };
            let (action, button) = match then {
                [] => ("move", "left"),
                [action] => (*action, "left"),
                [action, button] => (*action, *button),
                _ => return Err("too much behind mouse".to_string()),
            };
            Action::Tool("mouse", json!({ "dx": whole(x)?, "dy": whole(y)?, "action": action, "button": button }))
        }
        "open" => Action::Tool("open", json!({ "name": need()? })),
        "disk" => Action::Tool("insert_disk", json!({ "disk": whole(need()?)? })),
        "run" => Action::Run(need()?.to_string()),
        "until" => {
            let (what, within) = match need()?.rsplit_once(" within ") {
                Some((what, time)) => (what.trim(), seconds(time.trim())?),
                None => (rest, PATIENCE),
            };
            let (kind, name) = what.split_once(char::is_whitespace).unwrap_or((what, ""));
            let name = name.trim();
            Action::Until(match (kind, name) {
                ("start", "") => Until::Start,
                ("shell", "") => Until::Shell,
                ("still", "") => Until::Still,
                ("change", "") => Until::Change,
                ("game", "") => Until::Game(None),
                ("game", name) => Until::Game(Some(name.to_lowercase())),
                ("text", text) if !text.is_empty() => Until::Text(text.to_string()),
                _ => return Err(format!("until what? Not {what:?}")),
            }, within)
        }
        _ => return Err(format!("there is no {word:?}")),
    })
}

/// Everything, or up to the first line that doesn't work.
pub fn play(mut flyback: Flyback, lines: &[Line]) -> Result<()> {
    // The device may just have started.
    let arrived = Instant::now();
    while let Err(why) = tools::state(&mut flyback) {
        if arrived.elapsed() > ARRIVAL || is_stopped() {
            return Err(why);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let mut hand = Hand(0x2545_F491);
    for line in lines {
        if is_stopped() {
            break;
        }
        act(&mut flyback, &line.action, &mut hand).map_err(|why| format!("line {}: {why}", line.number))?;
    }
    Ok(())
}

fn act(flyback: &mut Flyback, action: &Action, hand: &mut Hand) -> Result<()> {
    match action {
        Action::Sleep(s) => {
            let end = Instant::now() + Duration::from_secs_f64(*s);
            while !is_stopped() && Instant::now() < end {
                std::thread::sleep((end - Instant::now()).min(Duration::from_millis(50)));
            }
        }
        Action::Wake => tools::wake(flyback)?,
        Action::Type(text) => tools::type_at(flyback, text, &mut |c| hand.rest(c))?,
        Action::Tool(name, args) => _ = tools::call(flyback, name, args)?,
        Action::Run(line) => {
            let output = flyback.run(line, Duration::from_secs(60))?;
            if output.code != Some(0) {
                return Err(format!("{line}: {}", output.errors.trim()));
            }
        }
        Action::Until(until, within) => wait(flyback, until, *within)?,
    }
    Ok(())
}

fn wait(flyback: &mut Flyback, until: &Until, within: f64) -> Result<()> {
    if matches!(until, Until::Still | Until::Change) {
        let kind = if *until == Until::Still { "still" } else { "change" };
        return tools::call(flyback, "wait", &json!({ "for": kind, "timeout_ms": (within * 1000.0) as u64 })).map(|_| ());
    }
    let end = Instant::now() + Duration::from_secs_f64(within);
    loop {
        let is_there = match until {
            Until::Text(text) => {
                let (width, _, pixels) = tools::pixels(flyback)?;
                shows(&pixels, width, text)
            }
            _ => {
                let state = tools::state(flyback)?;
                let is_front = |name: &String| state.games.iter().any(|g| g.front && g.title.to_lowercase().starts_with(name));
                !state.menu && match until {
                    Until::Start => state.scene == Scene::Start,
                    Until::Shell => state.scene == Scene::Shell,
                    Until::Game(name) => state.scene == Scene::Game && name.as_ref().is_none_or(is_front),
                    _ => true,
                }
            }
        };
        if is_there || is_stopped() {
            return Ok(());
        }
        if Instant::now() > end {
            return Err(format!("it didn't come within {within} seconds"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// How long a person needs for the next key: never the same, but the same again in every recording.
struct Hand(u32);

impl Hand {
    fn rest(&mut self, c: char) -> u16 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        let more = match c {
            // Before it one looks at what is there.
            '\n' => 250,
            ' ' => 60,
            'a'..='z' => 0,
            _ => 70,
        };
        (60 + self.0 % 90 + more) as u16
    }
}

/// Whether the shell's picture has these words in one line, in any size of its letters.
fn shows(pixels: &[u32], width: usize, text: &str) -> bool {
    let letters: Vec<u8> = text.chars().map(index).collect();
    if width == 0 || letters.iter().any(|l| *l as usize >= COUNT) {
        return false;
    }
    let height = pixels.len() / width;
    let is_ink = |x: usize, y: usize| pixels[y * width + x] & 0xFF_FFFF != GROUND;
    // No letter to begin with would be everywhere.
    let Some(first) = letters.iter().position(|l| *l != SPACE) else { return false };
    [6, 7, 8, 12, 16, 24, 32].into_iter().any(|cell| {
        let wide = letters.len() * cell;
        wide <= width && (1..=4).any(|dot| {
            let font = Font::new(cell, dot);
            let lines = DOTS * dot;
            // The first line of the first letter that has any ink decides nearly always.
            let probe = (0..lines).find(|y| font.mask(letters[first], *y) != 0).unwrap_or(0);
            let is_letter = |x: usize, y: usize, n: usize| (0..lines).all(|row| is_row(&is_ink, x + n * cell, y + row, cell, font.mask(letters[n], row)));
            lines <= height && (0..=height - lines).any(|y| (0..=width - wide).any(|x| {
                is_row(&is_ink, x + first * cell, y + probe, cell, font.mask(letters[first], probe)) && (0..letters.len()).all(|n| is_letter(x, y, n))
            }))
        })
    })
}

fn is_row(is_ink: &impl Fn(usize, usize) -> bool, x: usize, y: usize, cell: usize, mask: u32) -> bool {
    (0..cell).all(|i| is_ink(x + i, y) == (mask >> i & 1 != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_docs_say() {
        let lines = read(include_str!("../../../docs/demo.script")).unwrap();
        assert!(lines.len() > 10);
        let one = |line: &str| read(line).map(|l| l[0].action.clone());
        assert_eq!(one("until game pac man within 12"), Ok(Action::Until(Until::Game(Some("pac man".into())), 12.0)));
        assert_eq!(one("until text Ready, go within 5"), Ok(Action::Until(Until::Text("Ready, go".into()), 5.0)));
        assert_eq!(one("press alt+tab"), Ok(Action::Tool("press", json!({ "keys": ["alt+tab"], "hold_ms": 80 }))));
        assert_eq!(one("pad left fire 1.5"), Ok(Action::Tool("pad", json!({ "buttons": ["left", "fire"], "ms": 1500 }))));
        assert_eq!(one("enter"), Ok(Action::Type("\n".into())));
        for bad in ["dance", "sleep", "sleep -1", "sleep x", "until", "until text", "until rain", "mouse 1", "mouse a b", "disk"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn finds_words_in_a_picture() {
        for (cell, dot) in [(6, 1), (8, 1), (8, 2), (12, 2), (16, 3)] {
            let (width, height) = (cell * 20 + 5, 12 * dot + 9);
            let (mut pixels, font) = (vec![GROUND; width * height], Font::new(cell, dot));
            for (n, c) in "say: Games 3".chars().enumerate() {
                for (row, i) in (0..DOTS * dot).flat_map(|r| (0..cell).map(move |i| (r, i))) {
                    if font.mask(index(c), row) >> i & 1 != 0 {
                        pixels[(row + 4) * width + 3 + n * cell + i] = 0xFF_A820;
                    }
                }
            }
            for text in ["Games", "say: Games 3", "3"] {
                assert!(shows(&pixels, width, text), "{text} in {cell}x{dot}");
            }
            for text in ["Game ", "games", "Games 8", " "] {
                assert!(!shows(&pixels, width, text), "{text} in {cell}x{dot}");
            }
        }
    }
}
