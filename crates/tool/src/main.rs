//! `flyback`, the program for a PC beside Beam: the first word says what it does, and what follows belongs to that word.
//!
//! Until 0.2.0 each of these words was a program of its own, called `beam-` and the word. Scripts and settings of people name those: through a link, or
//! as a copy that is called so, this one is still what they were, to the letter.

mod app;
mod update;

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::exit;
use std::sync::OnceLock;

const HELP: &str = "usage: {me} WORD ...

The program for a PC beside Beam. The word says what it does:

  update   brings new versions and apps, and tells what the device has to say
  app      makes apps, and programs for the shell: from an empty folder to the
           file
  mcp      lets an AI see and control the device
  record   makes videos of what the device shows and plays

`{me} help WORD` tells more, `{me} --version` which release it is of.";

struct Word {
    name: &'static str,
    help: &'static str,
    /// Returns what the program ends with.
    run: fn(Vec<OsString>) -> i32,
}

const WORDS: [Word; 4] = [
    Word { name: "update", help: update::HELP, run: update::main },
    Word { name: "app", help: app::HELP, run: app::main },
    Word { name: "mcp", help: luneo_beam_mcp::server::USAGE, run: |args| luneo_beam_mcp::server::main(me(), texts(args)) },
    Word { name: "record", help: luneo_beam_video::USAGE, run: |args| luneo_beam_video::main(me(), texts(args)) },
];

static ME: OnceLock<String> = OnceLock::new();

/// How it was called: `flyback update`, or the name of a link. Whoever reads that can type it again.
fn me() -> &'static str {
    ME.get().map_or("flyback", String::as_str)
}

fn word(name: &OsStr) -> Option<&'static Word> {
    WORDS.iter().find(|w| name == w.name)
}

fn tell(help: &str, me: &str) -> ! {
    println!("{}", help.replace("{me}", me));
    exit(0)
}

fn main() {
    let mut args = std::env::args_os();
    let program = args.next().unwrap_or_default();
    let program = Path::new(&program).file_name().map_or("flyback".into(), OsStr::to_string_lossy).into_owned();
    let mut args: Vec<OsString> = args.collect();
    let is_help = |a: &OsString| ["help", "-h", "--help"].iter().any(|h| a == h);

    let old = program.strip_prefix("beam-").and_then(|w| word(w.as_ref()));
    if let Some(word) = old {
        let _ = ME.set(program);
        exit((word.run)(args));
    }
    if let Some(word) = program.strip_prefix("flyback-").and_then(|w| word(w.as_ref())) {
        let _ = ME.set(program);
        go(word, args);
    }
    if args.first().is_none_or(is_help) {
        match args.get(1).and_then(|w| word(w)) {
            Some(word) => tell(word.help, &format!("{program} {}", word.name)),
            None if args.len() < 2 => tell(HELP, &program),
            None => args.remove(0),
        };
    }
    if ["--version", "-V"].iter().any(|v| args[0] == *v) {
        println!("flyback {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let first = args.remove(0);
    let Some(word) = word(&first) else {
        eprintln!("{program}: there is no word {first:?}: it is one of {}. {program} help tells more", WORDS.map(|w| w.name).join(", "));
        exit(2);
    };
    let _ = ME.set(format!("{program} {}", word.name));
    go(word, args)
}

/// What the old names don't have: help for whoever asks for it. The compiler gets all of its words, as a `configure` asks it for `--help`, too.
fn go(word: &Word, args: Vec<OsString>) -> ! {
    let is_compiler = word.name == "app" && args.first().is_some_and(|a| a == "cc");
    if !is_compiler && (args.first().is_some_and(|a| a == "-h") || args == ["help"] || args.iter().any(|a| a == "--help")) {
        tell(word.help, me());
    }
    exit((word.run)(args))
}

/// For all but the compiler, whose files may be called as they like.
fn texts(args: Vec<OsString>) -> Vec<String> {
    let text = |a: OsString| {
        a.into_string().unwrap_or_else(|a| {
            eprintln!("{}: {a:?} isn't UTF-8", me());
            exit(2)
        })
    };
    args.into_iter().map(text).collect()
}

/// A variable of the environment and its name: `FLYBACK_` and this, or `BEAM_` and this as before 0.3.0.
fn variable(name: &str) -> Option<(String, String)> {
    ["FLYBACK_", "BEAM_"].iter().map(|of| format!("{of}{name}")).find_map(|n| std::env::var(&n).ok().map(|value| (n, value)))
}
