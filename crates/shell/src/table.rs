//! All commands: how they are typed, what they do, their options and examples. `help`, `--help`, Tab, the words of errors and what a command takes
//! as an option come from here and from nowhere else.
//!
//! A new command is a row here, in its group, and an arm in `commands::stage` that begins with `args.options()?`.

use crate::{parse::Word, path, work::Res};
use alloc::{format, string::String, vec::Vec};

/// The options that were typed, each with its value if it takes one.
pub type Flags = Vec<(char, String)>;

#[derive(Clone, Copy)]
pub struct Command {
    pub name: &'static str,
    /// How it is typed.
    pub usage: &'static str,
    /// What it does in a few words.
    pub what: &'static str,
    /// A line for each: `-n lines  so many`, with two spaces before what it does. Several names of one stand beside each other, a word that doesn't
    /// begin with `-` or `+` says that it takes a value. A line that begins with `!` is taken, but not shown: an old way to say something.
    options: &'static str,
    /// Two lines as one types them, if there is more than one way to.
    pub examples: &'static str,
    /// What else is good to know.
    pub more: &'static [&'static str],
    /// Words of its own, for Tab.
    pub words: &'static str,
    how: u16,
}

/// Works on what comes through a pipe if no file is named.
const FILTER: u16 = 1;
/// Fills in `*.d64` by itself, and says so if nothing fits.
const FINDS: u16 = 2;
/// Options stand in front only: what comes behind the first word isn't for this command.
const FRONT: u16 = 4;
/// Reads its words by itself: whatever begins with a - may be text.
const RAW: u16 = 8;
/// A word of the shell's language: `script` runs it.
const SHELL: u16 = 16;
/// Whatever goes wrong is 2, as others have it: mostly because 1 is an answer.
const ANSWERS: u16 = 32;
/// Takes no files, for Tab.
const NO_FILES: u16 = 64;

const fn row(name: &'static str, usage: &'static str, what: &'static str) -> Command {
    Command { name, usage, what, options: "", examples: "", more: &[], words: "", how: 0 }
}

const fn word(name: &'static str, usage: &'static str, what: &'static str) -> Command {
    row(name, usage, what).how(SHELL)
}

impl Command {
    const fn options(self, options: &'static str) -> Self {
        Self { options, ..self }
    }

    const fn examples(self, examples: &'static str) -> Self {
        Self { examples, ..self }
    }

    const fn more(self, more: &'static [&'static str]) -> Self {
        Self { more, ..self }
    }

    const fn words(self, words: &'static str) -> Self {
        Self { words, how: self.how | NO_FILES, ..self }
    }

    const fn how(self, how: u16) -> Self {
        Self { how: self.how | how, ..self }
    }

    fn is(&self, how: u16) -> bool {
        self.how & how != 0
    }

    pub fn is_filter(&self) -> bool {
        self.is(FILTER)
    }

    pub fn finds_files(&self) -> bool {
        self.is(FILTER | FINDS)
    }

    pub fn is_shell(&self) -> bool {
        self.is(SHELL)
    }

    /// The code of an error: where 1 is an answer it is 2.
    pub fn trouble(&self) -> i32 {
        if self.is(ANSWERS) { 2 } else { 1 }
    }

    pub fn takes_files(&self) -> bool {
        !self.is(NO_FILES)
    }

    /// For errors.
    pub fn how_to(&self) -> String {
        format!("Use: {}", self.usage)
    }

    /// Names of each option, its value if it takes one, and what it does; those that aren't shown, too.
    fn rows(&self) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
        self.options.lines().map(|l| l.split_once("  ").unwrap_or((l, "")))
    }

    /// The options that `help` shows: how they are typed, and what they do.
    pub fn shown(&self) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
        self.rows().filter(|r| !r.0.starts_with('!'))
    }

    /// Whether there is this option, with its `-`, and then whether it takes a value.
    pub fn option(&self, typed: &str) -> Option<bool> {
        let is_name = |w: &&str| w.starts_with(['-', '+']);
        self.rows().map(|r| r.0.trim_start_matches('!')).find(|r| r.split(' ').filter(is_name).any(|n| n == typed)).map(|r| !r.split(' ').all(|w| is_name(&w)))
    }

    /// Whether with this option nobody is asked any more before something is gone.
    pub fn is_rash(&self, flag: char) -> bool {
        let name = format!("-{flag}");
        self.rows().any(|(names, what)| names.split(' ').any(|n| n == name) && (what.contains("without asking") || what.starts_with("asks nothing")))
    }

    /// Whether somebody wants to know how it is used: `--help` where an option may stand, or `-h` alone if that is none of its own.
    fn is_asked(&self, words: &[Word]) -> bool {
        if self.is(RAW) {
            // What only says or compares something may have to do so with this one.
            return self.name == "set" && asks_alone(words) || !SAYS.contains(&self.name) && matches!(words, [w] if w.text == "--help" && !w.quoted);
        }
        if asks_alone(words) {
            return words[0].text == "--help" || self.option("-h").is_none();
        }
        let mut words = words.iter();
        while let Some(w) = words.next() {
            match w.text.strip_prefix('-').filter(|_| !w.quoted) {
                Some("-") => return false,
                Some("-help") => return true,
                // Its value is the next word, whatever that looks like.
                Some(letters) if letters.char_indices().find(|(_, c)| self.option(&format!("-{c}")) == Some(true)).is_some_and(|(i, c)| i + c.len_utf8() == letters.len()) => _ = words.next(),
                None if self.is(FRONT) => return false,
                _ => (),
            }
        }
        false
    }

    /// Takes the options out of its words: each with its value, and the words that are left. `--` ends them.
    pub fn take(&self, words: Vec<Word>) -> Res<(Flags, Vec<Word>)> {
        let (mut all, mut rest) = (Vec::new(), Vec::new());
        if self.is(RAW) {
            return Ok((all, words));
        }
        // -3 is a number, unless there is an option of this name.
        let has = |c: char| self.option(&format!("-{c}"));
        let is_option = |w: &Word| !w.quoted && w.text.strip_prefix('-').and_then(|t| t.chars().next()).is_some_and(|c| !c.is_ascii_digit() || has(c).is_some());
        let mut words = words.into_iter();
        while let Some(w) = words.next() {
            if !is_option(&w) {
                rest.push(w);
                if self.is(FRONT) {
                    rest.extend(words);
                    break;
                }
                continue;
            }
            // Scripts say it to `ls` and `grep`; what is shown has its colours anyway.
            if w.text.starts_with("--color") {
                continue;
            }
            if w.text == "--" {
                rest.extend(words.map(|w| Word { quoted: w.quoted || w.text.starts_with('-'), ..w }));
                break;
            }
            if let Some(long) = w.text.strip_prefix("--") {
                let (long, given) = long.split_once('=').map_or((long, None), |(l, v)| (l, Some(v)));
                let known = LONG.iter().find(|l| l.0 == long && l.2.split(' ').any(|c| c == self.name));
                let letter = known.ok_or_else(|| format!("{}: there is no --{long}. {}", self.name, self.how_to()))?.1;
                let value = match (has(letter) == Some(true), given) {
                    (false, None) => String::new(),
                    (false, Some(_)) => return Err(format!("{}: --{long} takes no value. {}", self.name, self.how_to())),
                    (true, Some(given)) => given.into(),
                    (true, None) => words.next().ok_or_else(|| format!("{}: --{long} what? {}", self.name, self.how_to()))?.text,
                };
                all.push((letter, value));
                continue;
            }
            let mut letters = w.text[1..].chars();
            while let Some(c) = letters.next() {
                let takes = has(c).ok_or_else(|| format!("{}: there is no -{c}. {}", self.name, self.how_to()))?;
                let mut value = String::new();
                if takes {
                    value = letters.as_str().into();
                    letters = "".chars();
                    if value.is_empty() {
                        value = words.next().ok_or_else(|| format!("{}: -{c} what? {}", self.name, self.how_to()))?.text;
                    }
                }
                all.push((c, value));
            }
        }
        Ok((all, rest))
    }
}

/// For these also `--help` is a word like any other.
const SAYS: [&str; 4] = ["echo", "printf", "expr", "test"];

/// Other names that belong to the shell itself: nobody's script gets in between.
const SYNONYMS: &[(&str, &str)] = &[("egrep", "grep -E"), ("fgrep", "grep -F"), ("bash dash", "sh"), ("builtin", "command"), ("source", "."), ("typeset", "declare")];

/// What other systems call it, where both do the same: it just runs, if there is no script with this name.
const SAME: &[(&str, &str)] = &[
    ("dir catalog", "ls"),
    ("stan", "ask"),
    ("ll", "ls -l"),
    ("chdir", "cd"),
    ("more view", "less"),
    ("copy", "cp"),
    ("pad controller controllers gamepad joystick joypad jstest evtest", "pads"),
    ("move ren rename", "mv"),
    ("del erase delete", "rm"),
    ("md", "mkdir"),
    ("rd", "rmdir"),
    ("unmount", "umount"),
    ("lsusb", "usb"),
    ("lsblk blkid", "part"),
    ("cfdisk", "part screen"),
    ("commander norton guppy files", "mc"),
    ("nano emacs pico", "edit"),
    ("vim", "vi"),
    ("play start launch frotz", "run"),
    ("fg", "go"),
    ("jobs", "open"),
    ("growfs", "grow"),
    ("tracert", "traceroute"),
    ("host", "nslookup"),
    ("ifconfig ipconfig route", "ip"),
    ("dhclient udhcpc dhcpcd", "ip renew"),
    ("netcat", "nc"),
    ("settings", "set"),
    ("timezone", "zone"),
    ("restart", "reboot"),
    ("shutdown halt", "poweroff"),
    ("killall pkill", "kill"),
    ("htop", "top"),
    ("ncftp lftp", "ftp"),
    ("cls", "clear"),
    ("info", "help"),
    ("gw greaseweazle fluxengine", "floppy"),
    ("version winver neofetch fastfetch lsb_release", "ver"),
    ("md5", "md5sum"),
    ("sha256", "sha256sum"),
];

/// What others call it where it isn't quite the same: nobody is surprised by what it does here.
pub const NEARLY: &[(&str, &str)] = &[
    ("ai chat assistant copilot chatgpt llm ollama gpt", "ask"),
    ("nmcli nmtui iwconfig iwlist iwctl wlan", "wifi"),
    ("netplan", "ip"),
    ("smbclient cifs samba smb nas net", "mount"),
    ("mkfs", "format"),
    ("fdisk parted sfdisk diskpart gdisk gparted", "part"),
    ("fsck chkdsk", "part check"),
    ("backup clone", "part copy"),
    ("pause", "freeze"),
    ("bg", "go"),
    ("resize2fs", "grow"),
    ("config", "set"),
    ("stty width", "columns"),
    ("calc dc", "bc"),
];

/// Ways to type a command up to 0.3.0, and the one that there is now: a word that stood at this place among those that aren't options. Empty: any word,
/// `!` in front: any but these. It only counts when the command has failed, so a file called `size` is still one.
const OLD: &[(&str, usize, &str, &str)] = &[
    ("format", 1, "", "format -t exfat -n NAME 1"),
    ("mkdisk", 1, "", "mkdisk -n NAME FILE, or with a size mkdisk -s 20M FILE"),
    ("home", 0, "!set note", "home set /usb/NAME, or home set card"),
    ("reset", 0, "new", "reset -n"),
    ("disk", 0, "none", "disk -e, for the second drive disk -d 2 -e"),
    ("disk", 1, "", "disk -d 2 1"),
    ("button", ANYWHERE, "auto", "button -r 3 a fire"),
    ("mode", 0, "start", "mode -s 576i50"),
    ("allow", 0, "!set list", "allow set APP internet yes"),
    ("tftp", 1, "get put", "tftp get NAME FILE"),
    ("ssh", 0, "hosts", "ssh forget NAME"),
    ("wifi", 0, "forget", "wifi remove NAME"),
    ("bluetooth", 0, "forget", "bluetooth remove 1"),
    ("sort", 0, "name", "sort -k name"),
    ("sort", 0, "size", "sort -k size"),
    ("sort", 0, "time", "sort -k time"),
    ("head", 0, "0", "head -n 5"),
    ("tail", 0, "0", "tail -n 5"),
];
const ANYWHERE: usize = usize::MAX;

/// Whether a line is typed as it was before, and how it is now.
pub fn old(words: &[Word]) -> Option<&'static str> {
    let name = &words.first()?.text;
    let known = OLD.iter().find(|o| path::same(o.0, name)).and_then(|_| find(name))?;
    let (_, words) = known.take(words[1..].to_vec()).ok()?;
    let fits = |word: &Word, old: &str| match old {
        "" => true,
        // Any number.
        "0" => !word.text.is_empty() && word.text.bytes().all(|b| b.is_ascii_digit()),
        _ => match old.strip_prefix('!') {
            Some(now) => !now.split(' ').any(|n| path::same(n, &word.text)),
            None => old.split(' ').any(|n| path::same(n, &word.text)),
        },
    };
    let is = |o: &&(&str, usize, &str, &str)| path::same(o.0, name) && if o.1 == ANYWHERE { words.iter().any(|w| fits(w, o.2)) } else { words.get(o.1).is_some_and(|w| fits(w, o.2)) };
    OLD.iter().find(is).map(|o| o.3)
}

/// The first of several files, for commands that go on with the others if it isn't there.
pub fn first_file(words: &[Word]) -> Option<String> {
    let known = find(&words.first()?.text).filter(|c| matches!(c.name, "head" | "tail" | "sort"))?;
    let (_, files) = known.take(words[1..].to_vec()).ok()?;
    (files.len() > 1).then(|| files[0].text.clone())
}

/// Long names of options as others have them, each for the commands where it is this letter.
const LONG: &[(&str, char, &str)] = &[
    ("all", 'a', "ls du"),
    ("append", 'a', "tee"),
    ("brief", 'b', "file"),
    ("bytes", 'c', "head tail wc"),
    ("check", 'c', "md5sum sha256sum"),
    ("count", 'c', "grep uniq"),
    ("date", 'd', "date"),
    ("decode", 'd', "base64"),
    ("decompress", 'd', "gzip"),
    ("delimiter", 'd', "cut"),
    ("directory", 'd', "ls"),
    ("drive", 'd', "disk"),
    ("eject", 'e', "disk"),
    ("extended-regexp", 'E', "grep"),
    ("fields", 'f', "cut"),
    ("fixed-strings", 'F', "grep"),
    ("follow", 'f', "tail"),
    ("force", 'f', "cp mv rm zip unzip gzip gunzip mkdisk hdimage get"),
    ("human-readable", 'h', "ls du df free"),
    ("ignore-case", 'i', "grep uniq"),
    ("interactive", 'i', "cp mv rm"),
    ("invert-match", 'v', "grep"),
    ("keep", 'k', "gzip gunzip mount ip"),
    ("key", 'k', "sort"),
    ("line-number", 'n', "grep"),
    ("lines", 'l', "wc"),
    ("lines", 'n', "head tail"),
    ("list", 'l', "unzip get ask"),
    ("max-depth", 'd', "du"),
    ("name", 'n', "format mkdisk"),
    ("new", 'n', "reset"),
    ("no-clobber", 'n', "cp mv"),
    ("number", 'n', "cat get"),
    ("numeric-sort", 'n', "sort"),
    ("only-matching", 'o', "grep"),
    ("output", 'o', "curl sort get"),
    ("parents", 'p', "mkdir"),
    ("quiet", 'q', "head tail grep"),
    ("recursive", 'R', "ls"),
    ("recursive", 'r', "cp rm grep"),
    ("reference", 'r', "date"),
    ("reverse", 'r', "ls sort"),
    ("size", 's', "mkdisk hdimage"),
    ("start", 's', "mode"),
    ("stdout", 'c', "gzip gunzip"),
    ("summarize", 's', "du"),
    ("type", 't', "format mkdisk"),
    ("unique", 'u', "sort"),
    ("update", 'u', "cp mv"),
    ("user", 'u', "mount"),
    ("utc", 'u', "date"),
    ("word-regexp", 'w', "grep"),
];

/// The command of this name, large or small letters.
pub fn find(name: &str) -> Option<&'static Command> {
    all().find(|c| path::same(c.name, name))
}

pub fn all() -> impl Iterator<Item = &'static Command> + Clone {
    TABLE.iter().flat_map(|g| g.1)
}

/// For errors of a command that is known.
pub fn how_to(command: &str) -> String {
    find(command).map_or(String::new(), Command::how_to)
}

/// The command that a name of another system stands for, and how that is typed here.
pub fn other(name: &str) -> Option<(&'static str, &'static Command)> {
    let means = SYNONYMS.iter().chain(SAME).find(|s| s.0.split(' ').any(|n| path::same(n, name)))?.1;
    Some((means, find(means.split(' ').next()?)?))
}

/// `LS` becomes `ls`, `egrep` becomes `grep -E`, `ls --help` and `cd -h` become `help ls` and `help cd`; with `others` also `dir` becomes `ls`.
pub fn resolve(words: &mut Vec<Word>, others: bool) -> Option<&'static Command> {
    // As scripts from elsewhere name it: `/bin/sh`.
    let bare = words.first()?.text.strip_prefix("/usr").unwrap_or(&words[0].text).strip_prefix("/bin/");
    if let Some(name) = bare.filter(|n| find(n).is_some() || SYNONYMS.iter().any(|s| s.0.split(' ').any(|m| m == *n))) {
        words[0].text = name.into();
    }
    let first = words.first()?;
    if let Some(known) = find(&first.text) {
        words[0].text = known.name.into();
        return if known.is_asked(&words[1..]) { help_of(words, known) } else { Some(known) };
    }
    let more = if others { SAME } else { &[] };
    let mut means = SYNONYMS.iter().chain(more).find(|s| s.0.split(' ').any(|n| path::same(n, &first.text)))?.1.split(' ');
    let known = find(means.next()?)?;
    let is_asked = known.is_asked(&words[1..]);
    words[0].text = known.name.into();
    words.splice(1..1, means.map(|w| Word { text: w.into(), quoted: false }));
    if is_asked { help_of(words, known) } else { Some(known) }
}

fn help_of(words: &mut Vec<Word>, known: &Command) -> Option<&'static Command> {
    *words = Vec::from(["help", known.name].map(|w| Word { text: w.into(), quoted: false }));
    find("help")
}

/// Whether nothing but how it is used is wanted: `--help` or `-h` alone.
pub fn asks_alone(words: &[Word]) -> bool {
    matches!(words, [w] if !w.quoted && matches!(&*w.text, "--help" | "-h"))
}

/// The groups as `help` shows them, and what is in them.
pub static TABLE: &[(&str, &[Command])] = &[
    ("files", FILES),
    ("games", GAMES),
    ("network", NETWORK),
    ("device", DEVICE),
    ("texts", TEXTS),
    ("scripts", SCRIPTS),
];

const FILES: &[Command] = &[
    row("ls", "ls [-l] [-a] [-t] [-S] [-r] [-R] [-d] [folder ...]", "what is in a folder").how(FINDS | ANSWERS)
        .options("-l  with size and time\n-a -A  hidden ones, too: their names begin with a ., and in / they are the Pi's and Flyback's own\n-t  the newest first\n-S  the largest first\n-r  the other way round\n-R  all folders below, too\n-d  the folder itself, not what is in it\n-1 -h -F  taken, it is always so")
        .examples("ls -lt /home\nls *.txt"),
    row("cd", "cd [folder]", "go to a folder").examples("cd /games/c64\ncd -  # back to the last one"),
    row("pwd", "pwd", "where you are").options("-L -P  taken: there are no links").how(NO_FILES),
    row("cat", "cat [-n] file ...", "show a text").how(FILTER)
        .options("-n  with numbers")
        .examples("cat notes.txt\ncat a.txt b.txt > both.txt"),
    row("less", "less [-N] [-S] [-i] [file ...]", "a text page by page").how(FILTER)
        .options("-N  with numbers\n-S  long lines are cut, Left and Right move them\n-i  large and small letters are the same for /\n!-R -F -X -e -r")
        .examples("less notes.txt\nls /games/c64 | less")
        .more(&["Space b or Page Up and Down: a page on, back; Up Down j k: a line; d u: half a page; the wheel works, too.", "/word finds it, ?word backwards, n N: the next one, the one before. The word may be a pattern as for grep -E.", "g G: the beginning, the end; 40g: line 40; 50%: the middle. -N -S -i can be typed there, too. q ends it."]),
    row("edit", "edit file", "write a text").examples("edit notes.txt\nedit /home/dial.txt")
        .more(&["Ctrl+S saves, Escape leaves."]),
    row("vi", "vi file", "the same with the keys of vi, on the whole screen").examples("vi notes.txt\nvi ../list.txt")
        .more(&["i a o: write, Esc: commands again. h j k l w b e 0 $ gg G: go.", "d c y with a way (dw, c$, yy), x p J r ~ u . and Ctrl+R; v V: mark. 3 in front: three times.", "/word n N: find. :w :q :q! :x :w name :%s/old/new/g :12. Words as they are, no patterns."]),
    row("mc", "mc [folder [folder]]", "files in two panes, with all that can be done with them").how(NO_FILES)
        .examples("mc\nmc /games /usb/STICK")
        .more(&["Enter opens, Backspace goes up, Tab changes the side, letters find, Space marks.", "F5 copies, F6 moves, F7 makes a folder, F8 deletes, F9 is the menu, F10 ends it. F1 tells the rest.", "Copies go on beside it: Ctrl+J shows and stops them. While a game is in front they wait."]),
    row("cp", "cp [-r] [-f | -i | -n | -u] from ... to", "copy files and folders").how(FINDS)
        .options("-f  replaces without asking\n-i  asks, also in a script\n-n  replaces nothing\n-u  only what is newer, or not there\n-v -r -R -p -a  taken: folders go along anyway")
        .examples("cp notes.txt old.txt\ncp *.txt /usb/STICK"),
    row("mv", "mv [-f | -i | -n | -u] from ... to", "move or rename").how(FINDS)
        .options("-f  replaces without asking\n-i  asks, also in a script\n-n  replaces nothing\n-u  only what is newer, or not there\n-v  taken")
        .examples("mv old.txt new.txt\nmv *.txt texts"),
    row("rm", "rm [-r] [-f | -i] name ...", "remove; folders with -r").how(FINDS)
        .options("-r -R  folders with all in them, too\n-f  asks nothing, and is content if there is none\n-i  asks for each, also in a script\n-v  taken")
        .examples("rm old.txt\nrm -r texts"),
    row("mkdir", "mkdir [-p] folder ...", "make a folder")
        .options("-p  all on the way, too; content if it is there\n-m mode  taken: there is only one user")
        .examples("mkdir texts\nmkdir -p a/b/c"),
    word("rmdir", "rmdir folder ...", "away with an empty folder").examples("rmdir texts\nrmdir a/b a"),
    row("touch", "touch [-c] file ...", "make an empty file, if there is none")
        .options("-c  makes none")
        .examples("touch new.txt\ntouch a b c"),
    row("mkdisk", "mkdisk [-f] [-n name] [-s size] [-t type] file", "an empty disk: d64, adf, hdf, img")
        .options("-f  replaces without asking\n-n name  formats it, with this name\n-s size  how large a hdf or img is, 256k to 2000M\n-t type  how a hdf or img is formatted: ofs, ffs, fat16 or fat32")
        .examples("mkdisk -n Games save.adf\nmkdisk -s 40M -n Work work.hdf")
        .more(&["With a name it is formatted. Without one it is as out of the box: programs format it.", "hdf: a hard disk for the Amiga, 256k to 2000M. With a name it is one volume with the old file system, OFS, which Kickstart 1.3 knows. For several partitions make it without a name, and then each with part add.", "img with a name: a hard disk for the PC, with FAT16, which every DOS reads. An old DOS only sees 504M. DOS itself comes from its floppy disk: SYS C: puts it there.", "img without a name: for the Macintosh, in /games/mac beside the image of its system's CD. It starts from the CD, whose Drive Setup or HD SC Setup prepares the disk. Nobody else can, as the disk needs Apple's driver."]),
    row("hdimage", "hdimage [-f] [-s size] [-d dos.img] [-r program] folder|file.zip [file.img]", "a hard disk for the PC, from the folder of a DOS game")
        .options("-f  replaces without asking\n-s size  how large, as 100M; else as needed\n-d dos.img  where DOS comes from\n-r program  what starts the game")
        .examples("hdimage cave.zip\nhdimage -r play -s 100M cave my.img")
        .more(&["hdimage cave.zip makes /games/pc/cave.img, with DOS and the game, which starts by itself.", "DOS doesn't come with Flyback: put the image of a hard disk with it into /roms/pc once, or name one with -d. All on that comes along, so take one without games. Its partition has to have FAT16.", "Long names are shortened, and it tells which."]),
    row("unzip", "unzip [-l] [-f] file.zip [name ...] [-d folder]", "take files out of a .zip").how(FINDS)
        .options("-l  only lists them\n-f -o  replaces without asking\n-d folder  to there, not to where you are")
        .examples("unzip a.zip -d games/pc\nunzip a.zip disk.img \"*.txt\""),
    row("zip", "zip [-v] [-f] file.zip file|folder ...", "pack files and folders into a new .zip").how(FINDS)
        .options("-f  replaces without asking\n-v  says each name\n-r -q -1 -6 -9  taken: folders go along anyway")
        .examples("zip saves.zip /saves\nzip texts *.txt")
        .more(&["What was in an old one of this name isn't in the new one."]),
    row("gzip", "gzip [-d] [-c] [-k] [-f] [-t] [file ...]", "pack a file: a.txt becomes a.txt.gz").how(FILTER)
        .options("-d  unpacks, as gunzip\n-c  into the pipe, the file stays\n-k  the file stays\n-f  replaces without asking\n-t  only looks whether it is whole\n-1 -2 -3 -4 -5 -6 -7 -8 -9 -n -q -v  taken: there is one way")
        .examples("gzip notes.txt\nls -l / | gzip > list.gz"),
    row("gunzip", "gunzip [-c] [-k] [-f] [-t] [file.gz ...]", "unpack a file: a.txt.gz becomes a.txt").how(FILTER)
        .options("-c  into the pipe, the file stays\n-k  the file stays\n-f  replaces without asking\n-t  only looks whether it is whole\n-n -q -v  taken")
        .examples("gunzip notes.txt.gz\ngunzip -k *.gz"),
    row("zcat", "zcat [file.gz ...]", "show what is in a packed text").how(FILTER)
        .examples("zcat notes.txt.gz\nzcat list.gz | grep txt"),
    row("tar", "tar -c|-x|-t [-z] [-v] [-k] [-f file.tar] [-C folder] [name ...]", "many files as one: make it, take it apart, list it").how(FILTER)
        .options("-c  makes one of these files and folders\n-x  takes all out of it, or only these\n-t  lists what is in it\n-f file  the .tar; else the pipe\n-z  packed with gzip; known by itself when it is read\n-v  says each name\n-C folder  works there, not where you are\n-k  what is there stays as it is\n-U  replaces without asking\n-O  into the pipe, not into files\n-p -a -m  taken")
        .examples("tar -czf saves.tgz /saves\ntar xf saves.tgz -C /home")
        .more(&["The first word goes without its -, too. Links and names that no file can have here are left out, and told."]),
    row("cpio", "cpio -o|-i|-t|-p [-d] [-u] [-v] [-H newc|odc] [-F file] [-D folder] [folder|name ...]", "files into one, by names from the pipe, and out again").how(FILTER)
        .options("-o  makes one of the files whose names come through the pipe\n-i  takes all out of it, or only what fits these names\n-t  lists what is in it\n-p  copies the files, whose names come, into this folder\n-F file  the archive; else the pipe\n-H form  writes newc, or the old odc; it knows by itself what it reads\n-c  the same as -H newc\n-d  makes folders that are missing\n-u  also over files that are as new, or newer\n-v  says each name\n-0  a zero byte ends each name, as find -print0 has it\n-D folder  works there, not where you are\n-q  doesn't say how many files it were\n-m -a -B  taken")
        .examples("find . | cpio -o > all.cpio\ncpio -id < all.cpio")
        .more(&["cpio -itv -F all.cpio shows what is in one, find . -name \"*.d64\" | cpio -pd /usb/STICK/disks copies these files with their folders.", "An archive may be packed with gzip: it is read as it is. Links and devices are left out, and told; a file with several names is there several times.", "It asks nothing. What is there and as new stays, unless you say -u."]),
    row("find", "find [folder ...] [-name *.txt] [-type f|d] [-size +100k] [-mtime -7] [! ...] [-o ...] [-exec command {} ;]", "look in all folders below").how(FINDS | RAW)
        .options("-name -iname pattern  names like this\n-path pattern  the whole path\n-type f|d  files, or folders\n-size +100k  larger; -100k: smaller\n-mtime -7  changed in the last 7 days; +7: before\n-newer file  changed after this one\n-empty  nothing is in it\n-mindepth -maxdepth n  so many folders deep\n-prune  doesn't go into it\n-print -print0  show it\n-exec -ok command {} ;  runs it for each\n-delete  removes them\n-a -and  both; it is so anyway\n-o -or  one of both\n-not  the opposite, as !")
        .examples("find / -name \"*.sid\"\nfind . -name \"*.txt\" -mtime -7"),
    row("du", "du [-s] [-a] [-c] [-k] [-d depth] [folder ...]", "how much is in folders").how(FINDS)
        .options("-s  only the sum\n-a  each file, too\n-c  the sum of all behind it\n-d depth  only so many folders deep\n-k  in kilobytes, for scripts\n-h  taken, it is always so")
        .examples("du /saves\ndu -s /games /music"),
    row("df", "df [folder]", "how much room is left")
        .options("-h  taken, it is always so")
        .examples("df\ndf /usb/STICK"),
    row("usb", "usb", "what is plugged in").how(NO_FILES),
    row("eject", "eject [name]", "store everything on a USB stick, so that it can be pulled out").examples("eject\neject HOLIDAY"),
    row("sync", "sync [name ...]", "wait until all that was written is really stored").how(FINDS)
        .examples("sync\nsync /usb/STICK && echo done")
        .more(&["Alone it is for the card, all sticks and all storage in the network. A stick may still be pulled out only after eject."]),
    row("format", "format [-t fat32|exfat|system] [-n name] [disk]", "erase a USB disk and make it new")
        .options("-t fat32|exfat|system  how it is made, else fat32\n-n name  what it is called")
        .examples("format  # shows them, with numbers\nformat -t system -n T7 1  # for Flyback without a card")
        .more(&["It shows what is on it and asks twice; the second time its name has to be typed. Then ALL of it is gone.", "fat32: read by everything, files up to 4 GB, and Flyback can start from it. exfat: larger files, PCs and newer TV sets. The table is MBR.", "system: two partitions. A small one with FAT32, FLYBACK-SYS, that Flyback can start from, and all the rest with exFAT, which gets the name, for games and states. Another computer then has nothing to write where the system is.", "What has a game open can't be formatted, nor the card that Flyback starts from."]),
    row("floppy", "floppy [info|rpm|read|write|erase|convert|seek|clean|set] [-d a|b] [-t format] [-c tracks] [-s side] [-r turns] [-n times] [-i] [-f] [word ...]", "real floppy disks, in drives at a Greaseweazle").words("info rpm read write erase convert seek clean set")
        .options("-d a|b  which drive; else the first one that is set\n-t format  what disk it is, if it doesn't find out: 360k, 720k, 1200k, 1440k, 880k ...\n-c tracks  only these, as 0-39\n-s 0|1  only this side\n-r turns  keeps so many of each track in an .scp, 1 to 5\n-n times  reads a track so often until all sectors are there, else 5\n-i  without the index hole, for a 5.25 inch disk that is turned over\n-f  read, convert: replaces a file without asking")
        .examples("floppy read game.adf\nfloppy write -d b dos.img")
        .more(&["First say what the drives are, as nothing in them tells: floppy set a 3.5hd. The others are 5.25hd, for 1.2 MB, and 5.25dd, for 360 KB. With a wrong one a disk would be ruined.", "floppy alone looks at the drive and the disk in it. rpm measures how fast it turns, seek 40 goes to a track, clean moves the head over a disk for cleaning.", "read makes a file of a disk, by its name: .adf, .d64, .g64, .img, or .scp, which takes any disk, copy protection and all. What couldn't be read is listed.", "write puts such a file on a disk and reads back every track. It always asks, and ALL that was on the disk is gone then, as with erase.", "convert makes one such file of another: floppy convert game.scp game.adf"]),
    row("part", "part [list] | show|check|remove|finish disk | copy [-a] [-b size] from to | add|format [-t type] [-n name] [-s size] disk | name disk name | resize disk [size] | screen [image]", "disks, their partitions and what is on them")
        .words("list show check copy add format name resize remove finish screen")
        .options("-t type  how a new one is made: fat32 or exfat; in an image also fat16, ofs, ffs\n-n name  what it is called\n-s size  how large it gets, else all that is free in one piece\n-a  copy every block, also those that nobody uses\n-b size  copy into several files, each so large at most: 2G, 650M")
        .examples("part show 1:2  # the second partition of disk 1\npart copy 1 /net/nas/stick.img.gz")
        .more(&["part alone shows all disks, with their partitions and the places where none is. card is what Flyback keeps in its slot, 1 the first disk, 1:2 the second partition of it; the folder in /usb does it, too. An image is named by its file. part screen has all of it on the whole screen.", "It knows the tables MBR and GPT, FAT, exFAT, and the disks of C64, Amiga and Macintosh.", "An image of a hard disk is changed like a disk, and it asks once: part add -n Work -s 50M big.hdf makes a partition for an Amiga, in an .img for a PC. mkdisk makes the empty file. Without -t it is ofs in a .hdf, else fat16. Not while a game has the image open, and states of that game from before don't fit any more.", "check reads every folder and looks whether two files have the same place, whether something is missing, and what nobody owns any more. It repairs nothing, and ends with 1 if it has found something.", "copy makes a file of a disk or a partition, writes such a file back, or copies to another disk. With .gz at the end of its name the file gets packed. Of FAT and exFAT only what is used is read, and not where no partition is; -a copies that, too. Then the disk and the copy are read again and compared.", "resize makes a partition with FAT32 or exFAT larger or smaller, with everything on it: part resize 1:2 20G, or +2G, -2G, and without a size as large as it can get.", "Whatever changes a disk asks twice, and the second time its name has to be typed. If the power goes in the middle of add, name, remove or resize, all is as it was or as it should be; if part then says that a change was cut off, part finish brings it to its end.", "What can't be changed: what Flyback was started from, its home, a disk with an open game, disks with a GPT, and partitions from 5 on."]),
    row("home", "home [set /usb/NAME|card] [note]", "keep games and states on a USB disk").words("set note")
        .examples("home set /usb/T7\nhome set card  # back to the card")
        .more(&["home set /usb/NAME copies games, roms, saves, music, pictures, home and programs from the card to that disk, compares every file, and restarts Flyback. From then on these folders are those of the disk; what was on the card stays there, as /card.", "Kernel, settings and keys stay on the card, which Flyback starts from.", "With its start Flyback looks for that disk for 8 seconds, and what it takes then it keeps until the next start. Without the disk it is the card, and what you save then stays on the card: nothing is ever mixed.", "A disk that was the home before is taken as it is. home alone tells how it is, also whether Flyback could start from that disk.", "home note, before a PC copies everything of the home to another disk: which hard disk is which. home /usb/NAME reads that there, and they find their states."]),
    row("bootdisk", "bootdisk [/usb/NAME]", "make a USB disk that Flyback starts from without a card")
        .examples("bootdisk\nbootdisk /usb/STICK")
        .more(&["It copies the system (firmware, kernel, settings, apps) from what Flyback was started from to that disk or stick, and compares it. Nothing is erased or formatted.", "It has to be FAT32: from exFAT a Raspberry Pi can't start. A disk with FAT32 can be both, the home and what Flyback starts from. One with exFAT stays the home, and a small stick beside it has the system, or a small partition on it: format with the word system makes both.", "To start from it switch off, take the card out and switch on. Most Raspberry Pis look at the card first, some at USB: bootdisk says which one this is, and how to get back to the card.", "Both systems have their own settings and updates, so they may have different versions. While Flyback runs from the disk it doesn't touch the card."]),
    row("mount", "mount [-u user] [-k] [//server/share] [name]", "storage in the network as /net/name")
        .options("-u user  with this name there; it asks for the password\n-k  keeps it for the next start")
        .examples("mount -u kim //nas/music\nmount -k music")
        .more(&["Whoever types it is asked once whether the share shall come back after each start. A script isn't asked: -k says it there."]),
    row("umount", "umount [name]", "store everything there and end it").examples("umount\numount music"),
    row("grow", "grow", "give the files the whole card").how(NO_FILES)
        .more(&["A card from the image has one small partition. grow makes one of the whole card behind it and copies all files there.", "They are compared before the new one counts: if the power goes, all files are still there.", "It asks first, and restarts for it. A fresh card does it by itself."]),
    row("tree", "tree [-a] [-d] [-L depth] [folder ...]", "folders and all in them, as a tree").how(FINDS)
        .options("-a  hidden ones, too\n-d  only folders\n-L depth  not deeper than this")
        .examples("tree /home\ntree -d -L 2 /"),
    row("stat", "stat [-c format] file ...", "size, kind and time of a file").how(FINDS)
        .options("-c format  %n name, %s size, %F kind, %y time, %Y the same in seconds")
        .examples("stat a.txt\nstat -c '%s %n' *.d64"),
    row("file", "file [-b] file ...", "whether a file is a text, a picture, a program or what else").how(FINDS)
        .options("-b  without its name")
        .examples("file *\nfile -b a.bin"),
];

const STATES: &[&str] = &["save 2 keeps the game that was used last in place 2, whatever was there; save 2 gal means another open one.", "load 2 goes on from there. Undo in the menu under Load state takes it back.", "load last, load before: the states that Flyback keeps by itself. save or load alone shows all."];

const GAMES: &[Command] = &[
    row("run", "run name", "start a game, an app, a song, a picture or a state").examples("run gal  # the only one that begins so\nrun /music/theme.xm").more(&["Text adventures, as Zork: see help story."]),
    row("freeze", "freeze", "stop the running game or app for a while").how(NO_FILES),
    row("go", "go [name]", "go on with what is frozen, or with another open one").examples("go\ngo zork1").more(&["Programs that fill the screen (a text adventure, edit, less, mc, irc ...) are switched like games: Super+Tab goes round all that is open, Super+Escape goes to the prompt and back. Four of them may stand still."]),
    row("stop", "stop [name]", "end a game or an app, keep its state").examples("stop\nstop gal"),
    row("kill", "kill [-9] name|number ...", "end a game, an app or a program at once, without a state").how(NO_FILES)
        .options("!-9")
        .examples("kill 3\nkill gal")
        .more(&["Also one that hangs. A state that it had before stays. stop is the gentle way: it keeps what was reached.", "If a text isn't saved it asks first, but not with -9.", "Parts of Flyback itself can't be ended."]),
    row("save", "save [1-8] [name]", "keep a state of the game in a place, or show them").words("1 2 3 4 5 6 7 8").examples("save 2\nsave 2 gal").more(STATES),
    row("load", "load [1-8|last|before] [name]", "go back to a state of the game").words("1 2 3 4 5 6 7 8 last before").examples("load 2\nload last gal").more(STATES),
    row("open", "open [-a name] [address]", "all that is open, or the app for a link").how(NO_FILES)
        .options("-a name  this app opens such links from now on, ask: nobody does")
        .examples("open https://example.org  # asks which app, once\nopen -a flash")
        .more(&["Which app opens a link is asked once for each kind, and kept: allow shows it. Flyback opens gopher and gemini itself.", "An app that takes words gets those behind its name: run name words."]),
    row("reset", "reset [-n]", "the running game or app from the beginning").how(NO_FILES)
        .options("-n  with new disks, as they are in their files")
        .examples("reset\nreset -n")
        .more(&["Its disks stay as the game left them. reset -n takes them as they are in their files: what the game wrote on them is gone."]),
    row("fast", "fast [on|off]", "forward faster than time, or as usual again").words("on off").how(NO_FILES).examples("fast\nfast off"),
    row("rewind", "rewind", "back by 10 seconds").how(NO_FILES),
    row("port", "port [1|2]", "the port of the first joystick, or which player it is").words("1 2").how(NO_FILES).examples("port\nport 1"),
    row("disk", "disk [-d drive] [number | -e]", "change the disk of a game that has several").how(NO_FILES)
        .options("-d drive  the second one is 2, else the first\n-e  takes the disk out: nothing is in it then")
        .examples("disk 2\ndisk -d 2 -e  # nothing in the second drive"),
    row("option", "option [-a] [name [value]]", "settings of the running game or app alone").how(NO_FILES)
        .options("-a  for all games of its system that don't say something else")
        .examples("option floppy fast\noption -a run-ahead 1")
        .more(&["option alone shows them all. Where a system has several machines, option machine 2 sets all that makes it the second one."]),
    row("button", "button [-a] [-r n] [name [action] ...] | reset", "what the buttons of the controllers do in this game").how(NO_FILES).words("up down left right a b x y lb rb lt rt select start l3 r3 reset")
        .options("-a  in all games of its system that don't say something else\n-r n  repeats: pressed by itself at every n-th picture, 2 to 60")
        .examples("button b up x key-2c\nbutton -r 3 a fire")
        .more(&["button alone shows them all, and in the last line what there is to choose from. key-2c is a key of the keyboard by its number: this one is the space bar.", "reset: as if nobody had said anything."]),
];

const CALLS: &str = "-t kind  letters and keys: ansi, petscii, amiga or xterm\n-c columns  20 to 132\n-e  shows what is typed, if the other side doesn't\n-p port  instead of the usual one\n-b speed  as slow as a modem with 300 to 115200 bits a second, and sounds like it";

const NETWORK: &[Command] = &[
    row("ip", "ip [get value] [set address/24 gateway names] [dhcp] [renew] [keep] [back] [-k]", "the address in the network, or another one").words("get set dhcp renew keep back").how(NO_FILES)
        .options("-k  with set and dhcp: keeps it at once, without a trial")
        .examples("ip set 192.168.1.50/24 192.168.1.1\nip get address")
        .more(&["ip shows how it stands: address, mask, gateway, servers for names, where it is from, and the cable. ip get says one of them for scripts: address mask gateway names from left link mac name.", "ip set gives it a fixed address, ip dhcp takes the one from the network again, ip renew asks there anew. ip set alone asks for all of it. Without a gateway it stays as it is, none means there is none.", "A new address is on trial for 2 minutes: ip keep keeps it, ip back ends it, and if nobody says anything the one before comes back by itself, also with a restart. So nobody is locked out who comes by SSH.", "What is kept stands in /system/network on the card. Without that file the address comes from the network."]),
    row("wifi", "wifi [list|on|off|scan] | join [name] | remove name", "the network without a cable").words("list on off scan join remove").how(NO_FILES)
        .examples("wifi scan\nwifi join Lighthouse")
        .more(&["scan shows the networks around: how strong, how they are closed, and their names. join goes to one and asks for its password, which isn't shown; without a name it asks which one. From then on Flyback goes there by itself as long as wifi is on.", "wifi shows in which network it is and which ones it knows, the last one first. remove forgets one, with its password. off switches the radio off, as it is from the start.", "The cable goes first. As long as it is plugged in Wi-Fi rests, as Bluetooth has the same antenna: scan and join work all the same, and Flyback goes into the network when the cable is pulled out. ip shows the address, with either.", "Networks with WPA2 work, and open ones, which anybody can listen to. Those with WPA3 alone don't, nor those where each person has an account.", "The radio's chip wants three files of its maker in /system/firmware, which Flyback's image has and updates don't bring (docs/network.md says where they are): cyfmac43455-sdio-minimal.bin, brcmfmac43455-sdio.txt and cyfmac43455-sdio.clm_blob.", "Names and passwords are on the card in /system/wifi, which the shell doesn't show."]),
    row("ask", "ask [question] | new|why|next|on|off | setup [address|model|key|search]", "asks Stan, who knows Flyback and repairs TV sets").how(FRONT | NO_FILES).words("new why next on off setup")
        .options("-l  which models the computer has that finds his words")
        .examples("ask how do I copy a disk\nask why")
        .more(&["ask with a question gets one answer, ask alone is a talk: Escape leaves it, Escape or Ctrl+C also stops an answer. He remembers what was said, until ask new.", "ask why asks him about the last command and what it said.", "Ask him to do something, and he does it at once if nothing is lost by it: starts games, writes new files, makes folders, copies, sets. Ask how something is done, and the command only comes into the line: Enter runs it, Escape takes it away. A line with ! is from Flyback: what would be lost, or how a setting was.", "Flyback asks before anything is deleted or replaced, goes into the network, restarts, or runs by itself at a start, and before what it can't judge. Once he has read a file it also asks before something leaves this device and before an app or a script starts. Escape or Ctrl+C stops him, ask next goes on after 12 steps.", "A language model finds his words, on a computer at home that speaks OpenAI's interface (llama.cpp, Ollama, vLLM). ask setup asks for its address, a key and the model. It gets the question, the talk, the last command for ask why, what he looks at, and the names of sticks, drives and apps.", "ask setup address 192.168.1.20:8000, ask setup model and ask setup key change one of them. The key is typed or pasted and isn't shown; cat key.txt | ask setup key takes it from a file. ask off sends him home.", "ask setup search 192.168.1.20:8888 lets him search the web: a SearXNG of yours at home that gives JSON. Flyback shows what he looks for and which pages he reads, and asks first if he has read a file of yours before. ask setup search off ends that.", "The talk is in /home/.stan. Address and key are in /system/stan, which the shell doesn't show. Only a computer at home is asked, as nothing on the way is secret."]),
    row("ssh", "ssh [-p port] user@name [command] | list|pair|on|off|remove n|hosts|forget name|key", "go to a computer, or let PCs in").how(FRONT).words("list pair on off remove hosts forget key")
        .options("-p port  if it isn't 22\n-l user  the same as user@\n-t kind  letters and keys: ansi, petscii, amiga or xterm\n-c columns  20 to 132\n-e  shows what is typed, if the other side doesn't")
        .examples("ssh kim@pc\nssh kim@pc df -h")
        .more(&["A terminal there; with a command only what it says, also through pipes. F9 and Enter ~ . as in telnet.", "ssh key shows the key of this device, for authorized_keys there. ssh hosts: computers that are known, ssh forget name: not any more, as if their key had changed.", "ssh pair lets a PC in here, ssh remove 1 never again, ssh off nobody."]),
    row("scp", "scp [-r] [-P port] [-q] from ... to", "copies files to another computer and back").how(FINDS)
        .options("-r  folders with all that is in them\n-P port  if it isn't 22\n-q  says nothing")
        .examples("scp kim@pc:music/song.mod /home\nscp -r /home/pictures kim@pc:")
        .more(&["name:path is there, name: alone the home there; * and ? work there, too. Keys and known computers are those of ssh."]),
    row("telnet", "telnet [-t ansi|petscii|amiga|xterm] [-c columns] [-b speed] [-e] name [port]", "call a BBS or another computer").how(FRONT | NO_FILES)
        .options(CALLS)
        .examples("telnet bbs.example 6400\ntelnet -t petscii bbs.example")
        .more(&["A terminal for BBS systems, 80x25 with the letters of a PC; -t petscii: a C64 with 40 columns.", "F9, Back on a remote: files (ZMODEM, YMODEM, XMODEM, Punter) and hang up. Enter ~ . hangs up at once.", "A file that is sent with ZMODEM comes by itself, into the folder one was in.", "The telephone and the modems are heard while it calls, any key ends that. set modem-sound off is for good, all is for ssh, too."]),
    row("dial", "dial [name] | list | add [name telnet|ssh ...] | remove name", "a list of BBS systems to call").how(FRONT).words("list add remove")
        .examples("dial hub\ndial add \"My BBS\" telnet -t petscii bbs.example 6400")
        .more(&["dial shows the list, OK calls. dial name calls at once, the beginning of a name is enough. dial add alone asks.", "The list is the text /home/dial.txt, a line for each: My BBS: telnet bbs.example 6400"]),
    row("receive", "receive", "show the picture of a PC in the network").how(NO_FILES),
    row("allow", "allow [list] | set app [internet|files] yes|no|ask", "what apps, games and programs may do").words("list set").examples("allow\nallow set weather no")
        .more(&["A game is asked about once, when its modem dials the first time. A device at home is only called if its address is in the list of dial."]),
    row("ping", "ping [-c n] [-i s] [-s n] [-t n] [-W s] name", "whether a computer answers").how(NO_FILES)
        .options("-c n  so often, 0: until Ctrl+C\n-i seconds  between two\n-s bytes  how large\n-t n  over so many routers at most\n-W seconds  how long to wait")
        .examples("ping nas\nping -c 10 192.0.2.1"),
    row("traceroute", "traceroute [-n] [-m n] [-q n] [-w s] name", "the way to a computer").how(NO_FILES)
        .options("-n  no names, which is quicker\n-m n  so many routers at most\n-q n  asks each so often\n-w seconds  how long to wait")
        .examples("traceroute example.org\ntraceroute -n 192.0.2.1"),
    row("nslookup", "nslookup name|address [server]", "the address of a name").how(NO_FILES).examples("nslookup example.org\nnslookup 192.0.2.1"),
    row("dig", "dig [@server] name [kind] [+short] | -x address", "all that is known of a name").how(NO_FILES)
        .options("-t kind  a, aaaa, mx, txt ...\n-x address  the name of an address\n+short  only the answer")
        .examples("dig example.org mx\ndig +short example.org"),
    row("curl", "curl [-o file | -O] [-s] [-L] [-I] [-f] [-d data] [-H line] address ...", "what a web server has, into the pipe or a file")
        .options("-o file  into this one\n-O  into one with the name in the address\n-L  goes on if the server leads elsewhere\n-s  says nothing, not even errors\n-S  but errors, with -s\n-I  only the head\n-i  the head, too\n-f  a no of the server (404) is an error\n-d data  sends a form; @file, @- the pipe\n-H line  \"Name: value\", for the server\n-X word  PUT, DELETE ...\n-m seconds  no longer than this")
        .examples("curl -LO https://example.org/a.zip\ncurl -s http://nas/list.txt | head -n 5")
        .more(&["http, https and ftp. The codes are those of curl elsewhere: 6 no such name, 7 nobody there, 18 the end is missing, 22 the server said no (-f), 35 no https with it, 60 a wrong certificate."]).how(NO_FILES),
    row("wget", "wget [-O file] [-P folder] [-q] address ...", "a file from a web server")
        .options("-O file  into this one, - is the pipe\n-P folder  to there\n-H line  \"Name: value\", for the server\n-q  says nothing")
        .examples("wget https://example.org/a.zip\nwget -P /games/c64 http://nas/new.d64")
        .more(&["http, https and ftp."]).how(NO_FILES),
    row("ftp", "ftp [-o file] [-C] [-q] [name [port] | ftp://name/path] | -u ftp://name/ file ...", "files from an FTP server and to it")
        .options("-o file  into this one, - is the pipe\n-C  goes on with one that broke off\n-u  brings files there\n-q  says nothing")
        .examples("ftp ftp.example.org\nftp ftp://ftp.example.org/pub/a.zip")
        .more(&["ftp name asks who you are, Enter is anonymous. Then ls, cd, get, put, mget, mput, bye as ever; help shows all of them, an address with / at the end opens a folder.", "A file that breaks off stays as name.part: reget name goes on with it.", "FTP has no encryption: whoever is on the way can read the password and the files. scp has.", "In scripts the commands come through the pipe, the first that fails ends it."]),
    row("gopher", "gopher [-p] [-o file] [name | gopher://name/path]", "menus and texts from before the web").how(NO_FILES)
        .options("-p  only the words, for the pipe\n-o file  into this one")
        .examples("gopher\ngopher -p gopher://gopher.floodgap.com/0/gopher/proxy | head")
        .more(&["Enter opens, left goes back, F1 or Back on a remote shows what else there is: other addresses, search, saving, large and small letters. gopher alone begins with the places that you keep; they are in /home/gopher.txt, a line for each."]),
    row("gemini", "gemini [-p] [-o file] [name | gemini://name/path]", "the same for gopher's younger brother").how(NO_FILES)
        .options("-p  only what the server sends, for the pipe\n-o file  into this one")
        .examples("gemini geminiprotocol.net\ngemini -p gemini://geminiprotocol.net/ | head")
        .more(&["The certificate that a server shows the first time is kept in /home/.gemini. If it shows another one later nothing is sent there until you agree."]),
    row("news", "news [-t] [-s server] [-g word | -p group [number] | group]", "read and write in groups of the Usenet").how(NO_FILES)
        .options("-p group  only the words: its articles, or the one with this number\n-g word  only the words: groups with this in the name\n-s server  another one for now\n-t  that one with TLS")
        .examples("news\nnews -s news.example.org -p comp.sys.raspberry-pi | head")
        .more(&["news alone asks for a server, then for groups. Enter opens, left goes back, n is the next new one, r answers, F1 shows what else there is.", "Server, name and user are in /home/news.txt, what you have read is in /home/.newsrc. A password is asked for each time and never written down."]),
    row("tftp", "tftp get|put name file [as]", "one file from or to a small server").words("get put")
        .examples("tftp get nas boot.img\ntftp put nas notes.txt")
        .more(&["No names, no lists, no encryption: network devices are fed like this. Only put needs a file that is there, get asks before it replaces one here.", "Packets that got lost are sent again, for about 20 seconds."]),
    row("art", "art [-d] [-o] [-p] [file | address]", "a picture made of letters, another one each time")
        .options("-d  the one of the day\n-o  one of Flyback's own, without the network\n-p  letters without colours, as in a pipe")
        .examples("art\nart -d")
        .more(&["It is a painting of the Cleveland Museum of Art, which gives away the pictures of its old works (CC0). It says who has painted it, and where there is more about it. The museum hears which painting is wanted, and nothing about you. Without the network one of Flyback's own is there.", "art FILE makes letters of a picture (JPEG, PNG, GIF, BMP, IFF), or shows a drawing for terminals in its colours (.ans, .asc). An address takes one from the web: art https://example.org/cat.jpg"]),
    row("get", "get [-l] [-n number] [-s source] [-c] [-f] [-t system] [-o file] [words | address]", "find programs in the network and load them").how(NO_FILES)
        .options("-l  only the list, as text\n-p page  the next ones of a long list\n-n number  loads this one of the list\n-s source  archive, csdb, or one of your own\n-c  only what names a licence\n-f  replaces and loads large files without asking\n-t system  puts it into the folder of c64, amiga, pc and so on\n-o file  puts it there, as it is\n!-g file")
        .examples("get tetris\nget -l -c draughts")
        .more(&["On its page Enter shows all about one of them, L loads it, W looks for other words, S has the sources, F1 the rest. What it loads goes to where the system for it looks: /games/c64 and so on, /music, /pictures. A .zip is unpacked there.", "It knows the Internet Archive and CSDb, and what you write into /home/sources.txt (E on the page): name, address, and how that answers. CSDb only answers when you press a key, so never in a script.", "Whether you may have what is there is up to you to know. Nothing about you or this device goes along."]),
    row("finger", "finger [-l] [user]@name", "who somebody is there").how(NO_FILES)
        .options("-l  all that there is")
        .examples("finger @example.org\nfinger kim@example.org"),
    row("whois", "whois [-h server] name", "whom a name or an address belongs to").how(NO_FILES)
        .options("-h server  only this one is asked")
        .examples("whois example.org\nwhois 192.0.2.1")
        .more(&["It begins at whois.iana.org and goes on to the one that knows more; the first line says who was asked."]),
    row("irc", "irc [-t] [-n nick] [server [channel ...]]", "talk with people in channels").how(NO_FILES)
        .options("-n nick  this one for now\n-t  the server with TLS")
        .examples("irc\nirc -t irc.example.org retro")
        .more(&["What you type is said in the channel, what begins with / is a command: /join retro, /msg kim hello, /me waves, /part, /quit; /help shows all. Tab completes a nick, Ctrl+N goes to the next window, F1 shows what else there is.", "A channel needs no # here, where that begins a comment.", "The line stays while a game is in front. Server, nick and channels are in /home/irc.txt."]),
    row("nc", "nc [-u] [-w s] name port | -l port | -z name 1-99", "talk to a port, or listen at one").how(FILTER | NO_FILES)
        .options("-l  listens, until somebody calls\n-u  packets (UDP)\n-z  only whether somebody listens there\n-v  tells also who doesn't\n-p port  the own one\n-w seconds  ends after so long without a word")
        .examples("nc -z nas 1-99\necho hello | nc nas 9000"),
];

/// Those of `Event::ALL`, and all in a row.
const SOUNDS: &str = "crash battery lost off start error done saved disk-in disk-out pad-in pad-out all left right both sweep";

const DEVICE: &[Command] = &[
    row("set", "set [name [value]] | -p | -e, -u, -x, -f, -E, -a, -o pipefail | -- a b", "volume and the like; in scripts how they go on").how(RAW)
        .options("-p  only what you have changed, as lines for a script\n-e  ends at an error\n-u  ends at a name without a value\n-x  shows each line\n-f  no patterns\n-E  functions have the trap for ERR, too\n-a  exports all that gets a value\n-o word  errexit nounset xtrace noglob errtrace allexport or pipefail\n--  new $1 $2 ...")
        .examples("set volume 40\nset -p > settings.sh")
        .more(&["set alone shows all settings, each as one would type it, declare the values of the shell. +e is the opposite of -e.", "What you set here or in the menu stays, and gets into the menu's part of /home/autoexec.sh. Your own lines below that part win.", "Some have parts, which stand behind them with their names: tick beep volume 40 pitch 800, effect tube glow 30, set saver clock after 5. One of them is enough, and their order doesn't matter.", "In a script set $x is the same as set -- $x, unless it begins with the name of a setting."]),
    row("bluetooth", "bluetooth [list|on|off|pair|remove n]", "controllers and keyboards without a cable").words("list on off pair remove")
        .examples("bluetooth pair\nbluetooth remove 1")
        .more(&["pair looks for controllers, keyboards and mice: hold the pairing button until its light blinks, then say which one is yours. pads shows what a controller sends.", "For a keyboard Flyback shows six digits: type them there, then Enter. Without them it can't be paired, or nobody would know whose keys these are.", "From then on it comes back by itself when it is switched on or a key is pressed, as long as bluetooth is on. bluetooth shows what is paired, and how full its battery is if it says so.", "The radio's chip wants its maker's file /system/firmware/BCM4345C0.hcd. The image for a card has it, updates don't bring it.", "While it is on, the log on the pins 8 and 10 goes on as before."]),
    row("pads", "pads", "what the controllers send, live: to try one").how(NO_FILES),
    row("menu", "menu [page]", "a page of the menu, or which there are").how(NO_FILES)
        .words("sound pads bluetooth usb network stan system diagnostics lag restart off letters mode geometry shape effects images terminal saver games open apps save load disks settings controller reset")
       .examples("menu\nmenu sound"),
    row("screen", "screen [-w seconds]", "what is on the screen, in words").how(NO_FILES)
        .options("-w seconds  waits until it stands still, but no longer")
        .examples("screen\nscreen -w 10")
        .more(&["It reads what Flyback itself has written: the shell, the menu, its apps. What a game paints nobody can read here: then it only says which one it is. Stan looks with this."]),
    row("press", "press [-d seconds] key ... | -t text | -p button ... | -m x,y [click]", "keys, text, controller and mouse, for Stan").how(NO_FILES)
        .options("-t  types the words; on a page of the menu the entry of that name, or its value\n-p  buttons of the first controller\n-2  of the second one\n-m x,y  the mouse, so many steps to the right and down\n-d seconds  holds each so long")
        .examples("press down enter\npress -p start")
        .more(&["Only Stan has it, for something that you have asked him to do and after you have let him. He gets the keys for that alone, for five minutes at most, and any key of yours takes them back.", "Keys have names like enter, escape, up, f1, ctrl+c. Buttons are up, down, left, right, fire, a, b, x, y, l, r, start, select, two at once a+b. Behind -m stands click, double or right.", "On a page of the menu press -t system puts the mark on System, and then press -t quiet gives it that value.", "What he presses goes into games, apps and harmless pages of the menu, never into the shell, and never where something is allowed, paired, deleted or switched off."]),
    row("mode", "mode [-s] [name]", "the mode of the picture, on trial for 15 seconds").how(NO_FILES)
        .options("-s  the one that comes with the power; none: whichever did before")
        .examples("mode 288p50\nmode -s 576i50")
        .more(&["It stays only if somebody says so at the screen: with Enter or A. Otherwise the one before comes back.", "geometry says where the picture is in each of them."]),
    row("geometry", "geometry [mode] [x|y|width|height [number] ...]", "place and size of the picture, for each mode").words("x y width height")
        .examples("geometry x 2 y -1\ngeometry width -1.2")
        .more(&["geometry alone shows all four, geometry x only this one. x is so many steps to the right, y so many down, with a minus to the left and up. width and height are percent more than the standard's size, or less.", "The numbers count from the standard's place, not from where the picture is: x 2 twice is the same as once. 0 is none.", "Another size is on trial for 15 seconds: it stays only if somebody says so at the screen, with Enter or A. The hardware has steps, so the nearest one is taken. If a picture can't be lower, make it narrower first.", "Each mode has its own, and it holds for games, too. With a mode in front it is for that one: geometry 288p50 y 1. menu geometry shows the page, with an image for it."]),
    row("shape", "shape [mode] [side or bend [number] ...]", "black sides and bends of a PC's picture, for each mode").words("left right top bottom pincushion trapezoid slant bow")
        .examples("shape left 8 right 8\nshape 576i50 pincushion -3")
        .more(&["The PC makes the picture so, and no other picture changes: not the shell, games or apps. For them geometry has the place and the size.", "left, right, top, bottom: so many pixels stay black at this side. pincushion, trapezoid, slant and bow make straight what the tube bends, in half pixels at the corners; 0 is none. While such a picture is there, menu shape shows the page."]),
    row("output", "output [auto|crt|hdmi]", "where the picture goes").how(NO_FILES).words("auto crt hdmi").examples("output\noutput hdmi")
        .more(&["The device restarts for it. auto: what is on its pins decides."]),
    row("cpu", "cpu [1500|1800]", "how fast the processor runs, in MHz").how(NO_FILES).words("1500 1800").examples("cpu\ncpu 1800")
        .more(&["The device restarts for it, and tries it: if it doesn't get far that way, it goes back by itself. 1800 needs a cooler, and is more than the maker promises for some boards."]),
    row("overlay", "overlay [on|off]", "a box over the picture: its mode, its place, and how well a game keeps pace").words("on off").how(NO_FILES).examples("overlay\noverlay off")
        .more(&["It stays over games, too, until it is taken away: with Super+F1, or overlay once more. After a restart it is off.", "Speed: pictures that the machine makes in a second, and how many it should. fps: how many of them were different. Load: how much of the time it needs."]),
    row("sound", "sound [name|all|left|right|both|sweep]", "what Flyback sounds like when something happens").how(NO_FILES).words(SOUNDS)
        .examples("sound crash\nsound all")
        .more(&["left, right, both: a tone there for some seconds; sweep: from the lowest to the highest.", "sound alone shows the names, OK plays one. set system-sound says how loud they are: off, quiet or normal.", "While a game or music plays only a crash, a lost disk or share, an empty battery and switching off are heard."]),
    row("columns", "columns [40|80]", "large letters or small ones: so many in a line").words("40 80").examples("columns\ncolumns 40")
        .more(&["columns alone says how many there are now. columns 40 is letters large, columns 80 is letters small.", "80 need a picture that is about 500 dots wide or more. Those with 256 or 320 always have 40.", "Very narrow ones have fewer. A terminal that came in over SSH has its own size."]),
    row("free", "free [-b|-k|-m]", "how much memory there is").how(NO_FILES)
        .options("-b  in bytes\n-k  in kilobytes\n-m  in megabytes\n!-h")
        .examples("free\nfree -m"),
    row("ps", "ps", "what is at work: games, apps, programs that stand still, parts of Flyback").how(NO_FILES)
        .options("!-a -A -e -f -l -u -w -x")
        .examples("ps\nps | grep frozen")
        .more(&["Games and apps have a number, for kill, go and stop. CPU% is the share of one of the four processors in the last second, TIME all of it since the start."]),
    row("top", "top [-d seconds] [-n times] [-b]", "the same again and again, what is busy first").how(NO_FILES)
        .options("-d seconds  so long in between, else 2\n-n times  only so often\n-b  once, as lines for a pipe")
        .examples("top\ntop -b | head -n 9")
        .more(&["Any key ends it but the arrows, which move it."]),
    row("uptime", "uptime [-p] [-s]", "since when it is on").how(NO_FILES)
        .options("-p  only that, in words\n-s  the time when it began")
        .examples("uptime\nuptime -p"),
    row("uname", "uname [-a] [-s] [-n] [-r] [-m]", "what system this is").how(NO_FILES)
        .options("-a  all of it\n-s  the system\n-n  the name in the network\n-r  the version\n-m  the processor")
        .examples("uname -a\nuname -n"),
    row("ver", "ver", "which Flyback this is, since when, and on what Pi").how(NO_FILES)
        .more(&["The name of the version, when it was built, the file it was started from (kernel8.img and kernelb.img take turns with each update), and the Raspberry Pi. uname -r has the bare version, for scripts."]),
    row("hostname", "hostname [-I] [-r] [name]", "what it is called in the network, or a new name").how(NO_FILES)
        .options("-I  its address\n-r  the name in config.txt again")
        .examples("hostname\nhostname tv")
        .more(&["Up to 32 letters, digits and hyphens. The new name holds at once and after each start; routers learn it when they give an address. Without one it is that of config.txt on the card: # name NAME"]),
    row("cal", "cal [-s] [-y] [[month] year]", "a calendar").how(NO_FILES)
        .options("-s  weeks begin with Sunday\n-y  the whole year\n!-m")
        .examples("cal\ncal 2 2027"),
    row("date", "date [-u] [-I] [-d time | -r file] [+%Y-%m-%d]", "what time it is").how(NO_FILES)
        .options("-u  in UTC\n-I  only the day, as 2026-12-31\n-d time  another one: '2026-12-31 18:00', '3 days ago', @0\n-r file  when it was written")
        .examples("date +%H:%M\ndate -d '+2 weeks' '+%A, %-d %B'")
        .more(&["%Y %m %d year, month, day; %H %M %S hour, minute, second; %F %T both; %s seconds since 1970.", "%A %a %B %b names, %j day of the year, %V week, %I %p twelve hours. %-d without the zero."]),
    row("pathchk", "pathchk [-p] name ...", "whether a file could have this name").how(NO_FILES)
        .options("-p  on every Unix, too")
        .examples("pathchk 'a:b'\npathchk -p \"$name\" || echo no"),
    row("getconf", "getconf name", "a number that scripts ask for, like NAME_MAX, ARG_MAX, LINE_MAX").how(NO_FILES).examples("getconf NAME_MAX\ngetconf ARG_MAX"),
    row("zone", "zone [cet|uk|utc|+5:30]", "the time zone of the clock; cet and uk have summer time").words("cet uk utc").examples("zone cet\nzone +5:30"),
    row("intro", "intro", "the start screen, until a key is pressed").how(NO_FILES),
    row("saver", "saver [name]", "a screen saver, until a key is pressed").how(NO_FILES).words("intro black stars plasma bars name lines clock random")
        .examples("saver clock\nset saver random")
        .more(&["saver alone shows the one that is set. It comes by itself when nobody has pressed a key for so many minutes: set saver NAME says which one, set saver off none, set saver after 5 how many minutes.", "intro is the start screen with its music, all others are silent. random has another one every five minutes. black spares a tube most.", "It never comes over a game, a film, a command that is at work, a question, a recording or somebody who looks from afar. The key that ends it does nothing else."]),
    row("about", "about", "what this is, whose work is in it, and the licenses").how(NO_FILES),
    row("history", "history [n] | -c", "the lines from before, or the last n").how(NO_FILES)
        .options("-c  forgets them all")
        .examples("history 20\nhistory | grep ssh"),
    row("clear", "clear", "empty the screen").how(NO_FILES),
    row("reboot", "reboot [previous]", "restart the device, as Ctrl+Alt+Del does").how(NO_FILES).words("previous").examples("reboot\nreboot previous")
        .more(&["reboot previous tries the version of Flyback that ran before the last update."]),
    row("poweroff", "poweroff", "store everything and switch off").how(NO_FILES)
        .options("!-h -P -r")
        .more(&["Games keep their states, disks and shares are stored and ended. The screen says when the plug may be pulled, then it goes dark.", "If something can't be stored it asks first. The Pi has no switch: to have it back, pull the plug and put it in again."]),
    row("help", "help [command|group|all]", "what there is, and how it is used").examples("help cp\nhelp files"),
    row("man", "man [-k] [page [title] | command | word ...]", "the manual, page by page").how(NO_FILES)
        .options("-k word  commands and pages that have to do with it")
        .examples("man disks\nman -k sound")
        .more(&["man alone lists all pages. With a title, or a word of one, it shows only that part: man amiga-500 hard disk."]),
];

const TEXTS: &[Command] = &[
    row("echo", "echo [-n] [-e] text", "say something").how(RAW)
        .options("-n  the next words go on in this line\n-e  \\n \\t \\e and the like count\n-E  they don't, as always")
        .examples("echo hello > a.txt\necho -e \"a\\tb\""),
    row("grep", "grep [-i] [-v] [-n] [-c] [-l] [-r] [-E] [-o] [-s] text [file ...]", "only lines with this text or pattern").how(FILTER | ANSWERS)
        .options("-i  large and small letters are the same\n-v  lines without it\n-n  with numbers\n-c  how many\n-l  only names of files; -L: those without it\n-L  names of files without it\n-r -R  all folders below\n-w  whole words\n-x  whole lines\n-o  only what fits\n-q  says nothing: did it find any?\n-m n  so many at most\n-A n  lines behind it\n-B n  lines before it\n-C n  both\n-e text  one of several\n-E  a pattern with + ? | ( )\n-F  the text as it stands\n-H -h  with names of files, or without\n-s  no word about files that aren't there\n-G  taken")
        .examples("grep -i giana list.txt\nls | grep -E \"d64|g64\"")
        .more(&["Patterns: . any letter, [a-z], x* any number of x, ^ start, $ end."]),
    row("sed", "sed [-n] [-E] [-i] 's/old/new/g' [file ...]", "change lines on their way").how(FILTER | ANSWERS)
        .options("-n  shows only what p says\n-E -r  a pattern with + ? | ( )\n-i  changes the file itself; -i.bak keeps the old one as a.txt.bak\n!-I ending  \n-e text  one of several\n-f file  what to do is in there\n-s  taken")
        .examples("sed 's/colour/color/g' a.txt\nsed -n '2,5p' a.txt")
        .more(&["s/old/new/ the first in a line, .../g all, .../2 the second. & is what was found, \\1 what \\( \\) had; -E without \\.", "sed '/x/d' without those with x, sed '$d' without the last one. i\\ a\\ c\\: a line before, behind, instead.", "Large and small letters differ, with s/x/y/i not. Also: y q = l n N D P h H g G x r w b t { }"]),
    row("ed", "ed [-s] [-p text] [file]", "changes a text by commands, line by line").how(ANSWERS)
        .options("-s  says no numbers of bytes\n-p text  in front of each line that it waits for")
        .examples("ed notes.txt\nprintf '2d\\nw\\nq\\n' | ed -s notes.txt")
        .more(&["a i c: text behind the line, before it, instead of it, up to a line with only a dot. d m t j: away, move, copy, join.", "2 $ . /word/ ?word? 'x and 1,5 say which line, , all of them. p n l show, s/old/new/g changes, g/word/d does it to all with it.", "w stores, q leaves, u takes back, e opens another one, r reads one behind the line, = the number, H says what ? means."]),
    row("awk", "awk [-F:] [-v x=5] '{ print $1 }' [file ...]", "a small language for lines with fields").how(FILTER | FRONT | ANSWERS)
        .options("-F sign  what is between fields\n-v x=5  a value to begin with\n-f file  the program is in there")
        .examples("awk '{ print $1, $NF }' a.txt\nawk -F, '{ n += $2 } END { print n }' a.csv")
        .more(&["$NF: the last field. /x/ { ... }: lines with x; $2 > 5 { ... }.", "NR is the line, BEGIN comes before all. if, for, while, a[$1]++, for (k in a), functions.", "length substr index split sub gsub match sprintf toupper int sqrt ... print > \"file\", print | \"sort\", \"date\" | getline x, system(\"ls\")."]),
    row("head", "head [-n lines | -c bytes] [-q | -v] [file ...]", "only the first lines").how(FILTER)
        .options("-n lines  so many, else 10; -3: all but the last 3\n-c bytes  so many bytes\n-q -v  without names of files, or always with")
        .examples("head -n 5 a.txt\nls -t | head -n 1"),
    row("tail", "tail [-f] [-n lines | -n +line] [-q | -v] [file ...]", "only the last lines, or all from one on").how(FILTER)
        .options("-n lines  so many, else 10; +5: from the fifth on\n-c bytes  so many bytes\n-f  also what comes later, until Ctrl+C\n-q -v  without names of files, or always with")
        .examples("tail -n 5 a.txt\ntail -f log.txt"),
    row("from", "from line|$address [file]", "from a line or address on").how(FILTER).examples("from 100 a.txt\nhex /c64/memory | from $0400"),
    row("sort", "sort [-r] [-n | -h | -V] [-f] [-u] [-t :] [-k 2,3|name|size|time] [-o file] [file]", "in order").how(FILTER | ANSWERS)
        .options("-r  the other way round\n-n  as numbers\n-h  as sizes: 900, 1.5k, 2M\n-V  as versions: a9 before a10\n-f  large and small letters are the same\n-u  the same lines only once\n-k 2,3  by the second and third field; -k 2,2n -k 1.4: two keys, a number and from the fourth letter on\n-t sign  what is between fields\n-o file  into this one, which may be the same\n-c  only whether it is in order\n-b  blanks in front count for nothing\n-s  the same ones stay as they came\n-z  taken")
        .examples("sort -n numbers.txt\nls -l | sort -k size"),
    row("uniq", "uniq [-c] [-d] [-u] [-i] [file]", "the same lines only once").how(FILTER)
        .options("-c  how often each was there\n-d  only those that were there several times\n-u  only those that were there once\n-i  large and small letters are the same")
        .examples("sort a.txt | uniq\nsort a.txt | uniq -c"),
    row("cut", "cut -f 1,3-5 [-d :] [-s] | -c 1-9 [file ...]", "only parts of lines").how(FILTER)
        .options("-f 1,3-5  these fields\n-d sign  what is between fields, else a tab\n-s  no lines without it\n-c -b 1-9  these letters")
        .examples("cut -d , -f 1,3 a.csv\ndate | cut -c 1-4"),
    row("paste", "paste [-d ,] [-s] file ...", "lines of several files beside each other").how(FILTER)
        .options("-d signs  what comes between, else a tab\n-s  all lines of a file in one")
        .examples("paste a.txt b.txt\nls | paste -s -d ,"),
    row("fold", "fold [-s] [-w letters] [file ...]", "long lines become several").how(FILTER)
        .options("-w letters  so many, else 80\n-s  only between words")
        .examples("fold -s a.txt\nfold -w 40 a.txt"),
    row("tr", "tr [-c] [-d] [-s] letters [letters]", "other letters for these").how(FILTER | NO_FILES)
        .options("-d  away with them\n-s  several of the same become one\n-c -C  all but these")
        .examples("echo hello | tr a-z A-Z\ncat a.txt | tr -d '\\r'"),
    row("tac", "tac [file ...]", "the last line first").how(FILTER).examples("tac a.txt\nhistory | tac"),
    row("rev", "rev [file ...]", "each line backwards").how(FILTER).examples("rev a.txt\necho abc | rev"),
    row("nl", "nl [-b a] [file ...]", "numbers in front of the lines").how(FILTER)
        .options("-b a  empty lines count, too")
        .examples("nl a.txt\nnl -b a a.txt"),
    row("wc", "wc [-l] [-w] [-c] [file ...]", "count lines and words").how(FILTER)
        .options("-l  only the lines\n-w  only the words\n-c  only the bytes\n-m  only the letters")
        .examples("wc a.txt\nls | wc -l"),
    row("tee", "tee [-a] file ...", "into files, and on through the pipe").how(FILTER)
        .options("-a  behind what is there")
        .examples("ls | tee list.txt\ndate | tee -a log.txt"),
    row("clip", "clip [file]", "into the clipboard, or out of it").how(FILTER).examples("ls | clip\nclip > notes.txt")
        .more(&["With the mouse: hold the left button over text and let go; the middle button puts it into the line. Keys: Ctrl+Shift+C and Ctrl+Shift+V.", "Several lines stay several, and run with Enter."]),
    row("comm", "comm [-123] file file", "what two sorted files have in common").how(FILTER)
        .options("-1  without those only in the first\n-2  without those only in the second\n-3  without those in both")
        .examples("comm a.txt b.txt\ncomm -12 a.txt b.txt  # only those in both"),
    row("cmp", "cmp [-s] file file", "whether two files are the same").how(ANSWERS)
        .options("-s  says nothing, $? is 0 if they are")
        .examples("cmp a.d64 b.d64\ncmp -s a b && echo same"),
    row("diff", "diff [-u | -c | -e] [-r] [-N] [-q] [-b] [-i] file|folder file|folder", "the lines that differ").how(FILTER | ANSWERS)
        .options("-u  with lines around them, as patch takes it\n-U n  with so many, else 3\n-c  the same as it was before, for patch, too\n-C n  with so many\n-e  what ed has to do\n-r  folders with all in them\n-N  a file that isn't there is an empty one\n-q  only whether they do\n-s  says so if they are the same\n-b  how many blanks there are is the same\n-w  blanks don't count at all\n-i  large and small letters are the same\n!-a")
        .examples("diff old.txt new.txt\ndiff -ruN old new > new.diff"),
    row("patch", "patch [-p 1] [-R] [-C] [-i a.diff] [file [a.diff]]", "do what diff found").how(FILTER | ANSWERS)
        .options("-p n  leaves out so many folders in front of the names\n-R  takes it back\n-C  only says what would happen, as --dry-run\n-i file  the diff, instead of the pipe\n-d folder  in there\n-o file  the new text goes there\n-b  always keeps the old file as a.txt.orig\n-F n  so many lines around may differ, else 2\n-l  how many blanks there are is the same\n-E  a file with nothing left goes away\n-s  only what goes wrong\n!-f -t -N -u -c -n")
        .examples("patch < new.diff\npatch -p1 -i ../new.diff")
        .more(&["Takes what diff, diff -u, diff -c and git diff say. Where the text has moved it looks for the place.", "What finds no place goes into a.txt.rej, and the old file stays as a.txt.orig.", "Without -p only the name itself counts, without its folders."]),
    row("hex", "hex file", "show the bytes of a file").how(FILTER).examples("hex a.prg\nhex /c64/memory | head -n 5"),
    row("xxd", "xxd [-p] [-r] [-u] [-c n] [-g n] [-s n] [-l n] [file]", "bytes as text, and back").how(FILTER)
        .options("-r  makes the bytes of such a text again\n-p  only the digits\n-u  large letters\n-c n  so many in a line, else 16\n-g n  so many beside each other, else 2\n-s n  from this byte on\n-l n  so many bytes")
        .examples("xxd -l 64 a.prg\necho 48656c6c6f0a | xxd -r -p"),
    row("od", "od [-A x] [-t x1] [-c] [-v] [-j n] [-N n] [file]", "bytes as numbers, for old scripts").how(FILTER)
        .options("-A base  addresses: d, o, x, or n for none\n-t type  x1 o2 d4 u8 and the like: the base and how many bytes; c letters\n-c  letters\n-b  as -t o1\n-d  as -t u2\n-x  as -t x2\n-v  the same lines, too, not only a *\n-j n  from this byte on\n-N n  so many bytes\n-w n  so many in a line")
        .examples("od -c a.txt\nod -An -tx1 -N4 a.prg"),
    row("dd", "dd if=file of=file [bs=512] [count=n] [skip=n] [seek=n] [conv=notrunc]", "some of the bytes of a file, or into the middle of one").how(FILTER)
        .examples("dd if=disk.img of=boot.bin bs=512 count=1\nprintf '\\1' | dd of=a.prg bs=1 seek=100 conv=notrunc")
        .more(&["bs is how many bytes a piece has: skip leaves out so many pieces of if=, seek so many of of=. Behind the last one the file ends, but not with conv=notrunc."]),
    row("iconv", "iconv [-c] [-f CP437] [-t UTF-8] [file ...]", "texts of other systems, letter by letter").how(FILTER)
        .options("-f name  how it is written, else UTF-8\n-t name  how it shall be; //TRANSLIT behind it makes ? of what isn't there\n-c  leaves out what doesn't go\n-l  shows the names")
        .examples("iconv -f CP437 readme.txt | less\niconv -f MACINTOSH -t UTF-8 old.txt > new.txt"),
    row("expand", "expand [-i] [-t 8] [file ...]", "blanks for tabs").how(FILTER)
        .options("-t letters  so far from one tab to the next\n-i  only those before the first letter")
        .examples("expand -t 4 a.c\nxxd a.prg | expand"),
    row("unexpand", "unexpand [-a] [-t 8] [file ...]", "tabs for blanks at the start of lines").how(FILTER)
        .options("-a  everywhere\n-t letters  so far from one tab to the next, and everywhere")
        .examples("unexpand a.txt\ncat a.txt | unexpand -a"),
    row("ts", "ts [format]", "puts the time in front of each line").how(FILTER).examples("tail -f log.txt | ts\nping flyback-2 | ts %H:%M:%S"),
    row("strings", "strings [-n 4] [-t x] [file ...]", "texts in whatever it is").how(FILTER)
        .options("-n letters  at least so many, else 4\n-t base  where it is: d, o or x\n!-a")
        .examples("strings a.prg\nstrings -n 8 a.d64 | less"),
    row("md5sum", "md5sum [-c] [file ...]", "a number that says whether a file is the same").how(FILTER)
        .options("-c  whether those in a list are still the same\n!-b -t")
        .examples("md5sum *.d64 > list.md5\nmd5sum -c list.md5"),
    row("sha256sum", "sha256sum [-c] [file ...]", "the same, and nobody can forge it").how(FILTER)
        .options("-c  whether those in a list are still the same\n!-b -t")
        .examples("sha256sum flyback.img\nsha256sum -c SHA256SUMS"),
    row("cksum", "cksum [file ...]", "a short number to compare files, the same on every Unix").how(FILTER).examples("cksum a.d64 b.d64\ncat a.txt | cksum"),
    row("sum", "sum [file ...]", "the oldest such number, and how many kilobytes").how(FILTER).options("!-r").examples("sum a.txt\ncat a.txt | sum"),
    row("base64", "base64 [-d] [-w 76] [file]", "bytes as letters, and back").how(FILTER)
        .options("-d  back into bytes\n-i  leaves out what doesn't belong there\n-w letters  so many in a line, 0: all in one")
        .examples("base64 a.png > a.txt\nbase64 -d a.txt > a.png"),
    row("uuencode", "uuencode [file] name", "bytes as letters, as in old mails").how(FILTER)
        .examples("uuencode a.prg a.prg > a.uu\ncat a.prg | uuencode a.prg"),
    row("uudecode", "uudecode [-f] [-o name] [file.uu]", "and back into the file").how(FILTER)
        .options("-o name  under this name, - only shows it\n-f  replaces a file that is there")
        .examples("uudecode a.uu\nuudecode -o - a.uu | xxd"),
    row("join", "join [-t ,] [-1 n] [-2 n] [-a 1] [-v 1] file file", "lines of two sorted files with the same first word").how(FILTER)
        .options("-t sign  what is between fields\n-1 n  the field of the first file\n-2 n  the field of the second one\n-j n  the field of both\n-a n  lines of file 1 or 2 without a partner, too\n-v n  only those")
        .examples("join a.txt b.txt\njoin -t , -1 2 a.csv b.csv"),
    row("split", "split [-l 1000 | -b 1M] [-a 2] [-d] [file [name]]", "a file in pieces").how(FILTER)
        .options("-l lines  so many in each\n-b bytes  so many in each: 512, 100k, 1M\n-a n  letters at the end of the names\n-d  numbers there instead")
        .examples("split -b 1M film.avi part.\nsplit -l 100 a.txt")
        .more(&["The pieces are xaa, xab ... or have the name in front of aa, ab. cat part.* > film.avi makes one of them again."]),
    row("printf", "printf \"%s %5d %x\\n\" text number ...", "text in columns").how(RAW)
        .options("-v name  into this value instead")
        .examples("printf \"%s\\n\" a b c\nprintf \"%05.2f\\n\" 3.14159")
        .more(&["%s text, %b with \\n in it, %d a number, %x hexadecimal, %f with a point, %c a letter, %q text as a line would need it. 5 before it: so wide, -5 on the left."]),
    row("seq", "seq [-w] [-s text] [first [step]] last", "numbers, one a line").how(NO_FILES)
        .options("-w  all as wide, with zeros in front\n-s text  between them, instead of a new line")
        .examples("seq 5\nseq 10 -2 0"),
    row("expr", "expr 1 + 2", "calculates, for old scripts; $(( )) is shorter").how(RAW | ANSWERS)
        .examples("expr 7 / 2\nexpr abc : 'a\\(.*\\)'"),
    row("basename", "basename path [ending]", "the last name of a path").examples("basename /a/b.txt\nbasename /a/b.txt .txt"),
    row("dirname", "dirname path", "a path without the last name").examples("dirname /a/b.txt\ndirname \"$0\""),
];

const SCRIPTS: &[Command] = &[
    word("test", "test a = b, [ -e file ]", "says yes or no").how(RAW | ANSWERS)
        .options("-e -f -d file  is there; a file; a folder\n-s file  something is in it\n-z -n text  nothing; something\n-eq -ne -lt -le -gt -ge  numbers\n-nt -ot -ef  newer, older, the same file\n-v name  there is such a value\n-a -o  and, or")
        .examples("[ -e a.txt ] && cat a.txt\nif [ \"$x\" = yes ]; then echo ok; fi")
        .more(&["Also = != and ! in front. [[ ]] is the same with patterns, && and ||."]),
    word("read", "read [-r] [-p text] name ...", "takes a line, from the pipe or typed").how(NO_FILES)
        .options("-r  \\ is a letter like others\n-p text  asks with these words\n-s  nobody sees what is typed\n-n n  so many letters are enough, without Enter\n-t seconds  waits only so long, and ends with 142 then\n-d x  up to this letter, not the end of the line")
        .examples("read -p \"Who? \" name\nls | while read -r f; do echo \"$f\"; done"),
    word("sleep", "sleep seconds", "waits").how(NO_FILES).examples("sleep 0.5\nsleep 60; echo tea"),
    word("watch", "watch [-n 2] [-g] command", "a command again and again, on the whole screen").how(FRONT)
        .options("-n seconds  so long in between\n-g  until it says something else\n!-t -d")
        .examples("watch ls -l /home\nwatch -n 1 'free; uptime'").more(&["q ends it. The keys are those of less."]),
    row("bc", "bc [-l] [file ...]", "calculates with numbers of any length").how(FILTER)
        .options("-l  20 digits behind the point, and s c a l e: sine, cosine, arctangent, logarithm, e^x\n!-q")
        .examples("echo '2^100' | bc\necho 'scale=3; 10/3' | bc")
        .more(&["Alone it takes line by line until quit. + - * / % ^ sqrt(x), x = 5, a[1], ibase and obase, if while for, define f(x) { return x * 2 }."]),
    row("yes", "yes [text]", "y again and again, for a command that asks").how(NO_FILES).examples("yes | head -n 3\nyes no | head -n 3"),
    word("time", "time name [word ...]", "how long a command takes").how(FRONT).options("-p  taken").examples("time ls\ntime find / -name \"*.d64\""),
    word("xargs", "xargs [-n 1] [-I {}] command", "a command for all names that come through the pipe").how(FRONT)
        .options("-n -L n  so many at a time\n-I {}  one at a time, in this place\n-r  nothing if none come\n-t  shows each line\n-0  taken: a line is a name")
        .examples("find / -name \"*.txt\" | xargs grep -l disk\nls | xargs -I {} echo \"[{}]\""),
    word("sh", "sh file [word ...] | -c text", "runs a script, whatever its name is").how(FRONT)
        .options("-c text  runs this text\n-e -u -x -f -E -a  as with set\n-o word  as with set\n-n  only looks whether it can be read")
        .examples("sh notes.txt\nsh -c 'echo $1' x a"),
    word(".", ". file", "runs a script here: its values and functions stay").how(FRONT).examples(". values.sh\n. /home/bin/tools.sh"),
    word("command", "command name [word ...] | -v name", "the command, not a function of that name").how(FRONT)
        .options("-v  what a name is\n-V  the same in words\n-p  taken")
        .examples("command ls\ncommand -v play || echo none"),
    word("type", "type name ...", "what a name is: a command, a function, a script").examples("type ls\ntype evening"),
    word("which", "which name ...", "where a name leads").examples("which evening\nwhich ls ringlet"),
    word("alias", "alias ll='ls -l'", "a short name; alone it shows them all").options("-p  shows them").examples("alias ll='ls -l'\nalias gal='run galaga'"),
    word("unalias", "unalias name ...", "forgets a short name").options("-a  all of them").examples("unalias ll\nunalias -a"),
    word("export", "export name[=value]", "a value that scripts get, too").options("-p  shows them\n-n  scripts don't get it any more").examples("export x=5\nexport PATH=$PATH:/usb/STICK/bin"),
    word("readonly", "readonly name[=value]", "a value that stays as it is").options("-p  shows them").examples("readonly x=5\nreadonly -p"),
    word("local", "local name[=value]", "a value only of this function").how(FRONT)
        .options("-i  what it gets is calculated\n-r  stays as it is\n-x  scripts get it, too\n!-a !-A  no arrays")
        .examples("local n=1\nlocal a b"),
    word("declare", "declare [-i] [-r] [-x] name[=value]", "a value and what it is like; alone it shows them all").how(FRONT)
        .options("-i  what it gets is calculated\n-r  stays as it is\n-x  scripts get it, too\n-g  not only of this function\n-p  shows them\n-f -F  names of functions\n!-a !-A  no arrays")
        .examples("declare -i n=2*3\ndeclare -p PATH"),
    word("let", "let text ...", "calculates; 0 is a no").how(RAW).examples("let n=n+1\nlet \"x = 2 * 3\" y=x+1"),
    word("env", "env [-i] [-u name] [name=value ...] [command]", "values that scripts get, or a command with others").how(FRONT)
        .options("-i  only those behind it\n-u name  without this one")
        .examples("env | sort\nenv LEVEL=3 sh game.sh"),
    word("printenv", "printenv [name ...]", "a value that scripts get").how(NO_FILES).examples("printenv\nprintenv HOME"),
    word("hash", "hash name ...", "whether there is a command of this name").options("-r  taken").examples("hash awk\nhash play || echo none"),
    word("unset", "unset name ...", "forgets a value or a function").options("-v  only a value\n-f  only a function").examples("unset x\nunset -f hello"),
    word("shift", "shift [n]", "$2 becomes $1").how(NO_FILES).examples("shift\nshift 2"),
    word("getopts", "getopts letters name", "options of a script, one after the other").how(FRONT)
        .examples("while getopts ab:c x; do echo $x $OPTARG; done\ngetopts v x && loud=1")
        .more(&["$x is the letter, $OPTARG its value if there is a : behind it, $OPTIND the next word."]),
    word("eval", "eval text", "runs a text as a line").how(RAW).examples("eval \"$line\"\neval x_$n=5"),
    word("exec", "exec name [word ...] | > file", "the last command of a script; or where all words go from here on").how(FRONT).examples("exec > log.txt 2>&1\nexec 3> list.txt; echo one >&3"),
    word("trap", "trap 'commands' EXIT INT ERR", "at the end of a script, when it is stopped, or when something fails").how(FRONT).options("-p  shows them").examples("trap 'rm -f $t' EXIT\ntrap 'echo stopped' INT"),
    word("return", "return [n]", "leaves a function").how(NO_FILES).examples("return\nreturn 1"),
    word("exit", "exit [n]", "leaves a script").how(NO_FILES).examples("exit\nexit 1"),
    word("break", "break [n]", "leaves a loop").how(NO_FILES).examples("break\nbreak 2"),
    word("continue", "continue [n]", "goes on with the next round of a loop").how(NO_FILES).examples("continue\ncontinue 2"),
    word("true", "true", "says yes").how(RAW),
    word("false", "false", "says no").how(RAW),
    word("mktemp", "mktemp [-d] [name.XXXXXX]", "makes a new file in /tmp and tells its name").options("-d  a folder").examples("t=$(mktemp)\nmktemp -d"),
    word("realpath", "realpath name ...", "the whole path").examples("realpath a.txt\nrealpath .."),
    word("readlink", "readlink -f name ...", "the same: there are no links").options("-f  taken").examples("readlink -f a.txt\nreadlink -f \"$0\""),
];

/// What isn't a command: names, and what `help` says about them.
pub const PAGES: &[(&str, &[&str])] = &[
    ("script", &["A script is a text whose name ends in .sh, with commands as they are typed here.", "Its name starts it: here, and from /home/bin or another folder in $PATH anywhere. $1 $2 are the words behind it.", "A text without that ending is one if it begins with #!/bin/sh. ./name means the one here.", "help if, for, while, case, fn, values; also: test read sleep set local export"]),
    ("programs", &["A program of your own, in C or Rust, is a command as soon as it lies in /home/bin.", "It sees the files that you name behind it, and its own folder in /home/tools. For others it asks once: allow shows the answers.", "Ctrl+C ends it, and F9 one with the whole screen. How to make one: docs/tools.md in Flyback's repository."]),
    ("apps", &["run song.xm: the music player, with all songs of the folder. XM, MOD and SID, best in /music", "run photo.jpg: the same with pictures, best in /pictures", "ls /apps: those that start by their names, as ringlet does", "Some take words behind their name, and some open links: open https://example.org. The first time Flyback asks which app that is; open -a name changes it.", "c64.app, player.app, ringlet.app and the others there are the programs: without its file none of them runs.", "Without typing: F2, Apps"]),
    ("story adventure zork", &["run zork: a text adventure from /games/story. Files that end in .z1 to .z8, or .dat of the old disks; .z6 has pictures and can't be played.", "Say in English what you do: open mailbox, go north, take all, inventory (i), look (l).", "Escape leaves, and next time it goes on there. restart begins anew, undo takes a move back.", "save and restore ask for a name. The states are in /saves/STORY, and other interpreters read them.", "PgUp looks back, the arrows bring back what was typed, F9 has the colours of old screens: amber, green, blue."]),
    ("if then elif else fi", &["if [ -e notes.txt ]; then cat notes.txt; else echo none; fi", "a && b: b only if a went well; a || b: only if not"]),
    ("for do done in", &["for f in *.d64; do echo \"$f\"; done", "for n in $(seq 10); do echo $n; done"]),
    ("while until", &["while [ $n -lt 10 ]; do n=$((n + 1)); done", "ls | while read name; do echo \"$name\"; done"]),
    ("case esac", &["case $x in *.d64|*.crt) run \"$x\" ;; *) echo no ;; esac"]),
    ("fn", &["fn hello(name) { echo \"Hello $name\"; }", "hello you", "As in POSIX, too: hello() { echo \"Hello $1\"; }"]),
    ("<<", &["cat <<END > notes.txt: the lines that follow, up to END. $x counts in them, not with <<'END'."]),
    ("values", &["x=5  $x  ${x:-3}  ${#x}  ${x%.d64}  ${x##*/}", "$((x * 2 + 1))  $(ls | wc -l)  $1 $# $@ $?", "$PATH: folders with scripts and apps, PATH=$PATH:/usb/STICK/bin adds one", "\"$x\" stays one word"]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{self, Mark};
    use alloc::collections::BTreeSet;

    fn word(text: &str) -> Word {
        Word { text: text.into(), quoted: false }
    }

    #[test]
    fn names() {
        let names: Vec<_> = all().map(|c| c.name).collect();
        assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len());
        let others: Vec<_> = SYNONYMS.iter().chain(SAME).chain(NEARLY).flat_map(|s| s.0.split(' ').map(|n| (n, s.1))).collect();
        assert_eq!(others.iter().map(|o| o.0).collect::<BTreeSet<_>>().len(), others.len());
        for (name, means) in others {
            assert!(find(name).is_none(), "{name} is a command");
            let mut words = means.split(' ').map(word);
            let known = find(&words.next().unwrap().text).expect(means);
            assert!(known.take(words.collect()).is_ok(), "{name}");
        }
    }

    /// Who types as it was up to 0.3.0 hears how it is now, and that is taken. What is typed in the new way never does.
    #[test]
    fn old_ways() {
        let now = |line: &str| old(&parse::tokens(line).iter().map(|t| word(&t.text)).collect::<Vec<_>>());
        for (line, new) in [
            ("format 1 exfat", "format -t exfat -n NAME 1"), ("format 1 system T7", "format -t exfat -n NAME 1"), ("mkdisk a.hdf 20M", "mkdisk -n NAME FILE, or with a size mkdisk -s 20M FILE"), ("home /usb/T7", "home set /usb/NAME, or home set card"),
            ("home card", "home set /usb/NAME, or home set card"), ("RESET new", "reset -n"), ("disk none 2", "disk -e, for the second drive disk -d 2 -e"), ("disk 1 2", "disk -d 2 1"), ("button -a b up a fire auto 3", "button -r 3 a fire"),
            ("mode start 288p50", "mode -s 576i50"), ("allow weather no", "allow set APP internet yes"), ("tftp nas get a", "tftp get NAME FILE"), ("ssh hosts remove a", "ssh forget NAME"), ("sort size", "sort -k size"), ("head 20 a", "head -n 5"),
        ] {
            assert_eq!(now(line), Some(new), "{line}");
        }
        for line in ["format -t exfat -n NAME 1", "mkdisk -s 20M a.hdf", "home", "home set card", "home note", "reset -n", "disk 2", "disk -d 2 1", "disk -d 2 -e", "button -r 3 a fire", "mode -s 576i50", "mode 288p50", "allow", "allow list", "allow set a yes", "tftp get nas a", "ssh forget a", "sort -k size", "head -n 5 a", "head -5", "head a", "head ''", "ls 5", "ssh remove 1"] {
            assert_eq!(now(line), None, "{line}");
        }
        for (name, _, _, new) in OLD {
            assert!(new.starts_with(name) && find(name).is_some(), "{new}");
        }
    }

    #[test]
    fn long_names() {
        for (long, letter, commands) in LONG {
            for c in commands.split(' ') {
                assert!(find(c).and_then(|c| c.option(&format!("-{letter}"))).is_some(), "{c} --{long}");
            }
        }
        let take = |line: &str| {
            let mut words = line.split(' ').map(word);
            find(&words.next().unwrap().text).unwrap().take(words.collect())
        };
        assert_eq!(take("sort --key=size --reverse --output a b").unwrap().0, [('k', "size".into()), ('r', "".into()), ('o', "a".into())]);
        for (line, why) in [("rm --force=1 a", "--force takes no value"), ("sort --key", "--key what?"), ("ls --force", "there is no --force"), ("ls --", "")] {
            assert!(if why.is_empty() { take(line).is_ok() } else { take(line).is_err_and(|e| e.contains(why)) }, "{line}");
        }
    }

    /// Tab knows every page of the menu.
    #[test]
    fn pages_of_the_menu() {
        assert!(find("menu").unwrap().words.split(' ').eq(flyback_home::Sheet::ALL.iter().map(|s| s.1)));
    }

    /// Everything that `help` needs, and that it is short enough for a TV set.
    #[test]
    fn rows_are_whole() {
        for c in all() {
            let name = c.name;
            assert!(c.usage.starts_with(name) && !c.what.is_empty() && !c.what.ends_with('.'), "{name}");
            assert!(c.what.chars().count() <= 78, "{name}: {}", c.what);
            // Whatever can be typed in several ways has two examples.
            let wanted = if c.usage == name { 0..=2 } else { 2..=2 };
            assert!(wanted.contains(&c.examples.lines().count()), "{name}: {}", c.examples);
            let mut letters = BTreeSet::new();
            for (names, what) in c.rows() {
                assert!(!what.is_empty() || names.starts_with('!'), "{name} {names}");
                for n in names.trim_start_matches('!').split(' ').filter(|n| n.starts_with(['-', '+'])) {
                    assert!(letters.insert(n), "{name}: {n} is there twice");
                    assert!(c.option(n).is_some());
                    assert!(c.is(RAW) || n.starts_with('+') || n.len() == 2, "{name}: {n}");
                }
            }
        }
    }

    /// What is shown as typed is taken: every option in it is in the table.
    #[test]
    fn examples_and_usages() {
        for c in all() {
            // Quotes in the middle of a word are the script's, not known here.
            for line in c.examples.lines().filter(|l| !l.contains("='")) {
                let tokens = parse::tokens(line);
                let at = tokens.iter().position(|t| t.mark == Mark::Word && t.text == c.name).or_else(|| (c.name == "test").then_some(0));
                let at = at.unwrap_or_else(|| panic!("{line} doesn't show {}", c.name));
                let words = tokens[at + 1..].iter().take_while(|t| t.mark == Mark::Word && !t.text.starts_with('#')).map(|t| word(&t.text));
                assert!(c.take(words.collect()).is_ok(), "{line}: {:?}", c.take(tokens[at + 1..].iter().map(|t| word(&t.text)).collect()).err());
            }
            for typed in c.usage.split([' ', '[', ']', '|']).filter(|w| w.len() == 2 && w.starts_with('-') && !w.ends_with('-')) {
                assert!(c.option(typed).is_some(), "{}: {typed}", c.name);
            }
        }
    }

    #[test]
    fn options() {
        let take = |line: &str| {
            let mut words = line.split(' ').map(word);
            let known = find(&words.next().unwrap().text).unwrap();
            known.take(words.collect()).map(|(flags, rest)| {
                let flags: Vec<_> = flags.into_iter().map(|(c, v)| format!("{c}{v}")).collect();
                format!("{} | {}", flags.join(" "), rest.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "))
            })
        };
        for (line, taken) in [
            ("grep -in x a.txt", "i n | x a.txt"),
            ("grep x -A3 a.txt -B 2", "A3 B2 | x a.txt"),
            ("grep --color=auto -- -x a", " | -x a"),
            ("head -3 a", " | -3 a"),
            ("ls -1", "1 | "),
            ("seq 3 -1 0", " | 3 -1 0"),
            ("comm -12 a -", "1 2 | a -"),
            ("ssh -p 22 me@pc ls -l", "p22 | me@pc ls -l"),
            ("echo -n --help", " | -n --help"),
        ] {
            assert_eq!(take(line).unwrap(), taken, "{line}");
        }
        for (line, why) in [
            ("ls -lQ", "ls: there is no -Q. Use: ls "),
            ("ls --nothing", "ls: there is no --nothing. Use: ls "),
            ("grep -m", "grep: -m what? Use: grep "),
            ("cd -x", "cd: there is no -x. Use: cd "),
        ] {
            assert!(take(line).unwrap_err().starts_with(why), "{line}: {:?}", take(line));
        }
    }

    #[test]
    fn others() {
        for (line, means) in [("LS -l", "ls -l"), ("ll /games", "ls -l /games"), ("DIR", "ls"), ("egrep -i x", "grep -E -i x"), ("ls --help", "help ls"), ("dir --help", "help ls"), ("echo --help", "echo --help")] {
            let mut words: Vec<_> = line.split(' ').map(word).collect();
            resolve(&mut words, true).unwrap();
            assert_eq!(words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "), means);
        }
        let mut words = Vec::from([word("dir")]);
        assert!(resolve(&mut words, false).is_none());
    }
}
