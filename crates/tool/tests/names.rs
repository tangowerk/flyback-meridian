//! How the program is called: by its words, and by the names that it had until 0.2.0.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

const PROGRAM: &str = env!("CARGO_BIN_EXE_flyback");
const WORDS: [&str; 4] = ["update", "app", "mcp", "record"];

/// One test after the other: a file that one of them has just written can't be started while another one starts something, which has it open for a moment.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Folder(PathBuf, #[allow(dead_code)] MutexGuard<'static, ()>);

impl Folder {
    fn new(name: &str) -> Self {
        let alone = alone();
        let folder = std::env::temp_dir().join(format!("tool-names-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder, alone)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let file = self.0.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        file
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What it ends with, says, and complains about.
fn run(command: &mut Command) -> (i32, String, String) {
    let done = command.output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (done.status.code().unwrap(), text(done.stdout), text(done.stderr))
}

fn call(program: impl AsRef<Path>, words: &str) -> (i32, String, String) {
    run(Command::new(program.as_ref()).args(words.split_whitespace()))
}

#[test]
fn help() {
    let _alone = alone();
    let (code, all, wrong) = call(PROGRAM, "");
    assert!(code == 0 && wrong.is_empty() && WORDS.iter().all(|w| all.contains(&format!("\n  {w} "))), "{all}{wrong}");
    for words in ["help", "-h", "--help"] {
        assert_eq!(call(PROGRAM, words), (0, all.clone(), String::new()));
    }
    assert_eq!(call(PROGRAM, "--version"), (0, format!("flyback {}\n", env!("CARGO_PKG_VERSION")), String::new()));
    for word in WORDS {
        let (code, help, wrong) = call(PROGRAM, &format!("help {word}"));
        assert!(code == 0 && wrong.is_empty() && help.starts_with(&format!("usage: flyback {word} ")) && !help.contains("{me}"), "{help}{wrong}");
        for words in ["--help", "-h", "help", "x --help"] {
            assert_eq!(call(PROGRAM, &format!("{word} {words}")), (0, help.clone(), String::new()), "{word} {words}");
        }
    }
    for words in ["foo", "help foo", "status 192.0.2.1", "--foo"] {
        let (code, said, wrong) = call(PROGRAM, words);
        assert!(code == 2 && said.is_empty() && wrong.starts_with("flyback: there is no word \"") && wrong.contains("update, app, mcp, record"), "{words}: {wrong}");
    }
}

/// What nobody can do anything with: what it ended with before 0.3.0, and the name that it was called by.
#[test]
fn old_names() {
    let folder = Folder::new("old");
    let copy = folder.0.join("other");
    fs::create_dir(&copy).unwrap();
    fs::copy(PROGRAM, copy.join("copy")).unwrap();
    for word in WORDS {
        let old = format!("beam-{word}");
        symlink(PROGRAM, folder.0.join(&old)).unwrap();
        symlink(PROGRAM, folder.0.join(format!("flyback-{word}"))).unwrap();
        fs::hard_link(copy.join("copy"), copy.join(&old)).unwrap();
        for words in ["", "--foo", "--help", "status 192.0.2.1 x y", "--from"] {
            let (code, said, wrong) = call(PROGRAM, &format!("{word} {words}"));
            if words != "--help" {
                assert_eq!((code, &said[..]), (if ["mcp", "record"].contains(&word) { 2 } else { 1 }, ""), "{word} {words}");
                assert!(wrong.contains(&format!("flyback {word}")) && !wrong.contains("{me}"), "{word} {words}: {wrong}");
                let new = format!("flyback-{word}");
                assert_eq!(call(folder.0.join(&new), words), (code, said, wrong.replace(&format!("flyback {word}"), &new)));
            }
            let (code, said, wrong) = call(folder.0.join(&old), words);
            assert_eq!((code, &said[..]), (if ["mcp", "record"].contains(&word) { 2 } else { 1 }, ""), "{old} {words}");
            assert!(wrong.contains(&old) && !wrong.contains(&format!("flyback {word}")), "{old} {words}: {wrong}");
            assert_eq!(call(copy.join(&old), words), (code, said, wrong));
        }
    }
    let old = |word: &str| folder.0.join(format!("beam-{word}"));
    assert_eq!(call(old("update"), "apps"), call(PROGRAM, "update apps"));
    assert_eq!(call(old("app"), "link"), call(PROGRAM, "app link"));
    // Some other name: then it is the whole program.
    let other = folder.0.join("beam");
    symlink(PROGRAM, &other).unwrap();
    let (code, said, _) = call(&other, "help update");
    assert!(code == 0 && said.starts_with("usage: beam update "), "{said}");
}

/// Whoever begins an app with the program of a release gets the kit of that release. Fails if the version goes up and the template's doesn't.
#[test]
fn a_new_app_takes_the_kit_of_this_release() {
    let folder = Folder::new("kit");
    let (code, said, wrong) = run(Command::new(PROGRAM).args(["app", "new", "ball"]).current_dir(&folder.0));
    assert!(code == 0 && said.contains("  flyback app build ball\n"), "{said}{wrong}");
    let text = fs::read_to_string(folder.0.join("ball/Cargo.toml")).unwrap();
    let kit = text.lines().find(|l| l.starts_with("flyback-app = ")).unwrap();
    let tag = format!("tag = \"v{}\"", env!("CARGO_PKG_VERSION"));
    assert!(kit.contains(&tag), "examples/hello-app/Cargo.toml has to name the release that is made next, {tag}: {kit}");
    // Before there is one.
    let local = Path::new(env!("CARGO_MANIFEST_DIR")).join("../flyback-app");
    let (code, _, wrong) = run(Command::new(PROGRAM).args(["app", "new", "bat", "--local"]).arg(&local).current_dir(&folder.0));
    let text = fs::read_to_string(folder.0.join("bat/Cargo.toml")).unwrap();
    assert!(code == 0 && text.contains(&format!("flyback-app = {{ path = {:?} }}", local.canonicalize().unwrap())) && !text.contains(&tag), "{text}{wrong}");
}

/// `FLYBACK_CC`, and what it was called before.
#[test]
fn the_compiler_that_is_named() {
    let folder = Folder::new("cc");
    let compiler = |name: &str| {
        let file = folder.write(name, &format!("#!/bin/sh\necho {name} \"$@\"\n"));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        file
    };
    let (new, old) = (compiler("new"), compiler("old"));
    let cc = |set: &[(&str, &str)], words: &[&str]| {
        run(Command::new(PROGRAM).args(["app", "cc"]).args(words).env_remove("FLYBACK_CC").env_remove("BEAM_CC").env("XDG_CACHE_HOME", folder.0.join("cache")).envs(set.iter().copied()))
    };
    let (new, old) = (new.to_str().unwrap(), old.to_str().unwrap());
    assert!(cc(&[("FLYBACK_CC", new), ("BEAM_CC", old)], &["-c", "x.c"]).1.starts_with("new "));
    let (code, said, wrong) = cc(&[("BEAM_CC", old)], &["-c", "x.c"]);
    assert!(code == 0 && said.starts_with("old ") && said.ends_with(" -c x.c\n"), "{said}{wrong}");
    // These words are the compiler's.
    for word in ["--help", "-h", "help", "--version"] {
        let (code, said, wrong) = cc(&[("FLYBACK_CC", new)], &[word]);
        assert!(code == 0 && said.starts_with("new ") && said.ends_with(&format!(" {word}\n")), "{said}{wrong}");
    }
    assert_eq!(cc(&[("FLYBACK_CC", ""), ("BEAM_CC", old)], &["x.c"]), (1, String::new(), "flyback app: FLYBACK_CC is empty\n".into()));
    assert_eq!(cc(&[("BEAM_CC", "")], &["x.c"]).2, "flyback app: BEAM_CC is empty\n");
}

/// scripts/update-key.sh, which scripts/ota.sh and scripts/publish.sh ask.
#[test]
fn where_the_key_is() {
    let folder = Folder::new("key");
    let key = |set: &[(&str, &Path)]| {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/update-key.sh");
        run(Command::new(script).env_remove("FLYBACK_UPDATE_KEY").env_remove("LUNEO_BEAM_UPDATE_KEY").env("HOME", &folder.0).envs(set.iter().copied()))
    };
    let (code, said, wrong) = key(&[]);
    assert!(code == 1 && said.is_empty() && wrong.contains("FLYBACK_UPDATE_KEY"), "{said}{wrong}");
    let is = |file: &Path| (0, format!("{}\n", file.display()), String::new());
    let old = folder.write(".config/luneo-beam/update.key", "old");
    assert_eq!(key(&[]), is(&old));
    let new = folder.write(".config/flyback/update.key", "new");
    assert_eq!(key(&[]), is(&new));
    let (first, second) = (folder.write("my first.key", "1"), folder.write("second.key", "2"));
    assert_eq!(key(&[("LUNEO_BEAM_UPDATE_KEY", &second)]), is(&second));
    assert_eq!(key(&[("FLYBACK_UPDATE_KEY", &first), ("LUNEO_BEAM_UPDATE_KEY", &second)]), is(&first));
    // Signed with another key than the one that is named: nobody wants that.
    let (code, said, wrong) = key(&[("FLYBACK_UPDATE_KEY", &folder.0.join("none"))]);
    assert!(code == 1 && said.is_empty() && wrong.contains("/none"), "{said}{wrong}");
}
