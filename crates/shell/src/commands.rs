//! The commands.

use crate::{
    complete::Names,
    filters::{self, Cut, Find, Tee, Test, Tr, Uniq, Wanted},
    awk::Source,
    grep::{Grep, How, MOST_AROUND},
    history, marks, more,
    parse::{self, Word},
    script::QUICK,
    path,
    regex::Regex,
    safe::Writer,
    sed::Sed,
    share::NET,
    streams::{self, By, Bytes, Chain, Fields, LastBytes, Order, Files, Fixed, Follow, From, Head, Hex, Input, Sort, Tail},
    text, tools,
    hdimage::Wanted as HardDisk,
    unzip::Wanted as Unzip,
    walk::{Listed, MOST_FILES, TOO_MANY, Walk, Way, few},
    work::{Ctx, Found, Out, Res, Target, Thing, pause, says},
};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::{future::Future, iter::Peekable, pin::Pin};
use luneo_beam_home::{Choice, Disks, Entry, Fault, Ink, Kind, Line, Open, Setting, Unsaid, Use, Where, Wish, Zone};

/// Name, how it is typed, what it does in a few words.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("ls", "ls [-l] [-a] [-t] [-S] [-r] [-d] [folder ...]", "what is in a folder"),
    ("cd", "cd [folder]", "go to a folder"),
    ("pwd", "pwd", "where you are"),
    ("cat", "cat [-n] file ...", "show a text; -n with numbers"),
    ("edit", "edit file", "write a text"),
    ("vi", "vi file", "the same with the keys of vi, on the whole screen"),
    ("hex", "hex file", "show the bytes of a file"),
    ("head", "head [-n lines | -c bytes] [file]", "only the first lines"),
    ("tail", "tail [-f] [-n lines | -n +line] [file]", "only the last lines, or all from one on; -f: also what comes later, until Ctrl+C"),
    ("from", "from line|$address [file]", "from a line or address on"),
    ("grep", "grep [-i] [-v] [-n] [-c] [-l] [-r] [-E] [-o] text [file ...]", "only lines with this text or pattern"),
    ("sed", "sed [-n] [-E] [-i] 's/old/new/g' [file ...]", "change lines on their way, or a file with -i"),
    ("awk", "awk [-F:] [-v x=5] '{ print $1 }' [file ...]", "a small language for lines with fields"),
    ("sort", "sort [-r] [-n] [-f] [-u] [-t :] [-k 2,3] [-o file] [name|size|time] [file]", "in order"),
    ("uniq", "uniq [-c] [-d] [-u] [-i] [file]", "the same lines only once"),
    ("cut", "cut -f 1,3-5 [-d :] | -c 1-9 [file ...]", "only parts of lines"),
    ("tr", "tr [-c] [-d] [-s] letters [letters]", "other letters for these"),
    ("paste", "paste [-d ,] [-s] file ...", "lines of several files beside each other"),
    ("fold", "fold [-s] [-w letters] [file ...]", "long lines become several"),
    ("tac", "tac [file ...]", "the last line first"),
    ("rev", "rev [file ...]", "each line backwards"),
    ("nl", "nl [file ...]", "numbers in front of the lines"),
    ("comm", "comm [-123] file file", "what two sorted files have in common"),
    ("cmp", "cmp [-s] file file", "whether two files are the same"),
    ("diff", "diff [-u] [-q] file file", "the lines that differ"),
    ("tee", "tee [-a] file ...", "into files, and on through the pipe"),
    ("clip", "clip [file]", "into the clipboard, or out of it"),
    ("wc", "wc [-l] [-w] [-c] [file ...]", "count lines and words"),
    ("echo", "echo [-n] [-e] text", "say something"),
    ("cp", "cp from ... to", "copy files and folders"),
    ("mv", "mv from ... to", "move or rename"),
    ("rm", "rm [-r] [-f] name ...", "remove; folders with -r"),
    ("touch", "touch file ...", "make an empty file, if there is none"),
    ("mkdir", "mkdir [-p] folder ...", "make a folder"),
    ("mkdisk", "mkdisk [-f] file [name|size]", "an empty disk: d64, adf, hdf"),
    ("hdimage", "hdimage [-f] [-s size] [-d dos.img] [-r program] folder|file.zip [file.img]", "a hard disk for the PC, from the folder of a DOS game"),
    ("unzip", "unzip [-l] [-o] file.zip [name ...] [-d folder]", "take files out of a .zip; -l only lists them"),
    ("find", "find [folder ...] [-name *.txt] [-type f|d] [-size +100k] [-mtime -7] [! ...] [-o ...] [-exec command {} ;]", "look in all folders below"),
    ("du", "du [-s] [-k] [folder ...]", "how much is in folders"),
    ("df", "df [folder]", "how much room is left"),
    ("usb", "usb", "what is plugged in"),
    ("eject", "eject [name]", "store everything on a USB stick, so that it can be pulled out"),
    ("format", "format [disk [fat32|exfat] [name]]", "erase a USB disk and make it new"),
    ("mount", "mount [//server/share [name] [-u user]] [-k name]", "storage in the network as /net/name; -k keeps it for the next start"),
    ("umount", "umount [name]", "store everything there and end it"),
    ("home", "home [/usb/NAME|card|note]", "keep games and states on a USB disk"),
    ("bootdisk", "bootdisk [/usb/NAME]", "make a USB disk that Beam starts from without a card"),
    ("grow", "grow", "give the files the whole card"),
    ("reboot", "reboot", "restart the device, as Ctrl+Alt+Del does"),
    ("run", "run name", "start a game, an app, a song, a picture or a state"),
    ("freeze", "freeze", "stop the running game or app for a while"),
    ("disk", "disk [number|none [drive]]", "change the disk of a game that has several"),
    ("option", "option [name [value]]", "settings of the running game or app alone"),
    ("reset", "reset", "the running game or app from the beginning"),
    ("open", "open", "all games and apps that are open"),
    ("go", "go [name]", "go on with what is frozen, or with another open one"),
    ("save", "save [1-8] [name]", "keep a state of the game in a place, or show them"),
    ("load", "load [1-8|last|before] [name]", "go back to a state of the game"),
    ("stop", "stop [name]", "end a game or an app, keep its state"),
    ("intro", "intro", "the start screen, until a key is pressed"),
    ("receive", "receive", "show the picture of a PC in the network"),
    ("ping", "ping [-c n] [-i s] [-s n] [-t n] [-W s] name", "whether a computer answers"),
    ("traceroute", "traceroute [-n] [-m n] [-q n] [-w s] name", "the way to a computer"),
    ("nslookup", "nslookup name|address [server]", "the address of a name"),
    ("dig", "dig [@server] name [kind] [+short] | -x address", "all that is known of a name"),
    ("nc", "nc [-u] [-w s] name port | -l port | -z name 1-99", "talk to a port, or listen at one"),
    ("dial", "dial [name] | add [name telnet|ssh ...] | remove name", "a list of BBS systems to call"),
    ("telnet", "telnet [-t ansi|petscii|amiga|xterm] [-c columns] [-e] name [port]", "call a BBS or another computer"),
    ("ssh", "ssh [-p port] user@name [command] | pair|on|off|forget n|hosts|key", "go to a computer, or let PCs in"),
    ("allow", "allow [app [internet|files] yes|no|ask]", "what apps may do"),
    ("bluetooth", "bluetooth [on|off|pair|forget n]", "controllers without a cable"),
    ("pads", "pads", "what the controllers send, live: to try one"),
    ("set", "set [name [value]]", "volume and the like"),
    ("columns", "columns [40|80]", "large letters or small ones: so many in a line"),
    ("about", "about", "what this is, whose work is in it, and the licenses"),
    ("history", "history", "the lines from before"),
    ("date", "date [+%Y-%m-%d]", "what time it is"),
    ("zone", "zone [cet|uk|utc|+5:30]", "the time zone of the clock; cet and uk have summer time"),
    ("seq", "seq [first [step]] last", "numbers, one a line"),
    ("printf", "printf \"%s %5d %x\\n\" text number ...", "text in columns"),
    ("expr", "expr 1 + 2", "calculates, for old scripts; $(( )) is shorter"),
    ("basename", "basename path [ending]", "the last name of a path"),
    ("dirname", "dirname path", "a path without the last name"),
    ("clear", "clear", "empty the screen"),
    ("help", "help [command|all]", "what there is, and how it is used"),
];

/// What isn't a command: names, and what `help` says about them.
pub const GRAMMAR: &[(&str, &[&str])] = &[
    ("vi", &["i a o: write, Esc: commands again. h j k l w b e 0 $ gg G: go.", "d c y with a way (dw, c$, yy), x p J r ~ u . and Ctrl+R; v V: mark. 3 in front: three times.", "/word n N: find. :w :q :q! :x :w name :%s/old/new/g :12. Words as they are, no patterns."]),
    ("grep", &["Patterns: . any letter, [a-z], x* any number of x, ^ start, $ end; with -E also x+ x? a|b (ab). -F: only as it stands.", "-i: large and small letters are the same. -v without, -n with numbers, -c how many, -l only names, -r with all folders below, -w whole words, -o only what fits.", "-A 2, -B 2, -C 2: lines around it."]),
    ("awk", &["awk '{ print $1, $NF }': the first and the last field. /x/ { ... }: lines with x; $2 > 5 { ... }. -F: what is between them.", "awk '{ n += $2 } END { print n / NR }'; NR is the line, BEGIN comes before all. if, for, while, a[$1]++, for (k in a), functions.", "length substr index split sub gsub match sprintf toupper int sqrt ... No system(), and > only behind it."]),
    ("sed", &["sed 's/old/new/' the first in a line, .../g all, .../2 the second. & is what was found, \\1 what \\( \\) had; -E without \\.", "sed -n '2,5p' only these lines, sed '/x/d' without those with x, sed '$d' without the last one. i\\ a\\ c\\: a line before, behind, instead.", "Large and small letters differ, with s/x/y/i not. Also: y q = n N D P h H g G x r b t { }"]),
    ("hdimage", &["hdimage cave.zip makes /games/pc/cave.img, with DOS and the game, which starts by itself. A folder does as well.", "DOS doesn't come with Beam: put the image of a hard disk with it into /roms/pc once, or name one with -d. All on that comes along, so take one without games. Its partition has to have FAT16.", "-r name says which program starts the game, -s 100M how large the disk is (else as needed, with 8 MB to spare or more). Long names are shortened, and it tells which.", "What there is already is only replaced if you say so, or with -f."]),
    ("unzip", &["unzip a.zip takes all out of it, to where you are; -d games/pc somewhere else. What is there already is only replaced if you say so, or with -o.", "unzip a.zip disk.img \"*.txt\": only these. unzip -l a.zip lists what is in it."]),
    ("mkdisk", &["mkdisk save.adf Games: formatted, with that name. Without a name as out of the box: programs format it.", "mkdisk work.hdf 20M: a hard disk for the Amiga, 256k to 2000M. The Amiga formats it.", "On the hard disk, once: format drive dh0: name Work"]),
    ("dial", &["dial shows the list, OK calls. dial name calls at once, the beginning of a name is enough.", "dial add asks; or: dial add \"My BBS\" telnet -t petscii bbs.example 6400", "The list is the text /home/dial.txt, a line for each: My BBS: telnet bbs.example 6400"]),
    ("format", &["format alone shows the disks and sticks, each with a number. format 1, or by its name: format HOLIDAY.", "It shows what is on it and asks twice; the second time its name has to be typed. Then ALL of it is gone.", "fat32: read by everything, files up to 4 GB, and Beam can start from it. exfat: larger files, PCs and newer TV sets. The table is MBR.", "What has a game open can't be formatted, nor the card that Beam starts from."]),
    ("columns", &["columns alone says how many there are now. columns 40 is letters 2, columns 80 is letters 1.", "80 need a picture that is about 500 dots wide or more. Those with 256 or 320 always have 40.", "Very narrow ones have fewer. A terminal that came in over SSH has its own size."]),
    ("bootdisk", &["bootdisk /usb/NAME copies the system (firmware, kernel, settings, apps) from what Beam was started from to that disk or stick, and compares it. Nothing is erased or formatted.", "It has to be FAT32: from exFAT a Raspberry Pi can't start. A disk with FAT32 can be both, the home and what Beam starts from. One with exFAT stays the home, and a small stick beside it has the system.", "To start from it switch off, take the card out and switch on. Most Raspberry Pis look at the card first, some at USB: bootdisk says which one this is, and how to get back to the card.", "Both systems have their own settings and updates, so they may have different versions. While Beam runs from the disk it doesn't touch the card."]),
    ("home", &["home /usb/NAME copies games, roms, saves, music, pictures, home and programs from the card to that disk, compares every file, and restarts Beam. From then on these folders are those of the disk; what was on the card stays there, as /card.", "Kernel, settings and keys stay on the card, which Beam starts from.", "With its start Beam looks for that disk for 8 seconds, and what it takes then it keeps until the next start. Without the disk it is the card, and what you save then stays on the card: nothing is ever mixed.", "A disk that was the home before is taken as it is. home card goes back to the card, home alone tells how it is, also whether Beam could start from that disk.", "home note, before a PC copies everything of the home to another disk: which hard disk is which. home /usb/NAME reads that there, and they find their states."]),
    ("grow", &["A card from the image has one small partition. grow makes one of the whole card behind it and copies all files there.", "They are compared before the new one counts: if the power goes, all files are still there.", "It asks first, and restarts for it. A fresh card does it by itself."]),
    ("telnet", &["telnet bbs.example 6400: a terminal for BBS systems, 80x25 with the letters of a PC; -t petscii: a C64 with 40 columns.", "F9, Back on a remote: files (ZMODEM, YMODEM, XMODEM, Punter) and hang up. Enter ~ . hangs up at once.", "A file that is sent with ZMODEM comes by itself, into the folder one was in."]),
    ("ssh", &["ssh user@name: a terminal there; with a command only what it says, also through pipes. F9 and Enter ~ . as in telnet.", "ssh key shows the key of this device, for authorized_keys there. ssh hosts [forget name]: computers that are known.", "ssh pair lets a PC in here, ssh forget 1 never again, ssh off nobody."]),
    ("bluetooth", &["bluetooth pair looks for a controller: hold its pairing button until its light blinks fast, then say which one is yours. pads shows what it sends.", "From then on it comes back by itself when it is switched on, as long as bluetooth is on. bluetooth forget 1 ends that.", "The radio's chip wants its maker's file /firmware/BCM4345C0.hcd. The image for a card has it, updates don't bring it.", "While it is on, the log on the pins 8 and 10 goes on as before."]),
    ("clip", &["ls | clip keeps what comes, clip alone says it again, clip > notes.txt writes it down.", "With the mouse: hold the left button over text and let go; the middle button puts it into the line. Keys: Ctrl+Shift+C and Ctrl+Shift+V.", "Several lines stay several, and run with Enter."]),
    ("save load", &["save 2 keeps the game that was used last in place 2, whatever was there; save 2 gal means another open one.", "load 2 goes on from there. Undo in the menu under Load state takes it back.", "load last, load before: the states that Beam keeps by itself. save or load alone shows all."]),
    ("script", &["A script is a text whose name ends in .sh, with commands as they are typed here.", "Its name starts it, here or from /programs. $1 $2 are the words behind it.", "help if, for, while, case, fn, values; also: test read sleep set local export"]),
    ("apps", &["run song.xm: the music player, with all songs of the folder. XM, MOD and SID, best in /music", "run photo.jpg: the same with pictures, best in /pictures", "ls /apps: those that need no file, run starts them", "pc.app there is the PC: without its file it doesn't run. ringlet.app would be a newer Ringlet than the built-in one, until rm takes it away.", "Without typing: F2, Apps"]),
    ("if then elif else fi", &["if [ -e notes.txt ]; then cat notes.txt; else echo none; fi", "a && b: b only if a went well; a || b: only if not"]),
    ("for do done in", &["for f in *.d64; do echo \"$f\"; done", "for n in $(seq 10); do echo $n; done"]),
    ("while until", &["while [ $n -lt 10 ]; do n=$((n + 1)); done", "ls | while read name; do echo \"$name\"; done"]),
    ("case esac", &["case $x in *.d64|*.crt) run \"$x\" ;; *) echo no ;; esac"]),
    ("fn", &["fn hello(name) { echo \"Hello $name\"; }", "hello you", "As in POSIX, too: hello() { echo \"Hello $1\"; }"]),
    ("<<", &["cat <<END > notes.txt: the lines that follow, up to END. $x counts in them, not with <<'END'."]),
    ("values", &["x=5  $x  ${x:-3}  ${#x}  ${x%.d64}  ${x##*/}", "$((x * 2 + 1))  $(ls | wc -l)  $1 $# $@ $?", "\"$x\" stays one word"]),
];

/// What the GPL wants a program with a prompt to say (section 5d), and where the names of all are.
const ABOUT: &str = "Beam, the system of luneo-beam.\nCopyright (C) 2026 tangowerk\n\nFree software: you may use it, pass it on and change it under the GNU General Public License, version 3. There is no warranty, as far as the law allows.\n\nSource: github.com/tangowerk/luneo-beam\n\nIt has work of others in it, among them badline, font8x8 by Daniel Hepper, the drive sounds of VICE (Kajtar Zsolt) and WinUAE (James Bagg, Toni Wilen), smoltcp, sunset and many more crates of Rust. All of them with their licenses are in /licenses.txt, the GPL is in /gpl-3.0.txt. A card without these files: they are beside every release there.";

/// The commands by what they are for, and what `help` explains besides.
pub const GROUPS: &[(&str, &[&str])] = &[
    ("files", &["ls", "cd", "pwd", "cat", "edit", "vi", "cp", "mv", "rm", "mkdir", "touch", "mkdisk", "hdimage", "unzip", "find", "du", "df", "usb", "eject", "format", "home", "bootdisk", "mount", "umount", "grow"]),
    ("games", &["run", "freeze", "go", "stop", "save", "load", "open", "reset", "disk", "option", "apps"]),
    ("network", &["ssh", "telnet", "dial", "receive", "allow", "ping", "traceroute", "nslookup", "dig", "nc"]),
    ("device", &["set", "bluetooth", "pads", "columns", "date", "zone", "intro", "about", "history", "clear", "reboot", "help"]),
    ("texts", &["echo", "grep", "sed", "awk", "head", "tail", "from", "sort", "uniq", "cut", "paste", "fold", "tr", "tac", "rev", "nl", "wc", "tee", "clip", "comm", "cmp", "diff", "hex", "printf", "seq", "expr", "basename", "dirname"]),
    ("scripts", &["script", "values", "if", "for", "while", "case", "fn"]),
];

/// What others call it, and what it is called here.
const FOREIGN: &[(&str, &str)] = &[
    ("dir catalog", "ls"),
    ("less more view", "cat"),
    ("copy", "cp"),
    ("pad controller controllers gamepad joystick joypad jstest evtest", "pads"),
    ("restart shutdown poweroff halt", "reboot"),
    ("move ren rename", "mv"),
    ("del erase delete", "rm"),
    ("md", "mkdir"),
    ("unmount", "umount"),
    ("sync", "eject"),
    ("lsusb lsblk", "usb"),
    ("smbclient cifs samba smb nas net", "mount"),
    ("mkfs fdisk parted sfdisk diskpart", "format"),
    ("nano emacs pico", "edit"),
    ("vim", "vi"),
    ("play start launch", "run"),
    ("pause", "freeze"),
    ("fg", "go"),
    ("kill", "stop"),
    ("ps top jobs", "open"),
    ("tracert", "traceroute"),
    ("host", "nslookup"),
    ("netcat", "nc"),
    ("settings config", "set"),
    ("mode stty width", "columns"),
    ("timezone", "zone"),
    ("cls", "clear"),
    ("man info", "help"),
];

/// Why there is no such command, and what may have been meant.
fn unknown(name: &str) -> String {
    let missing = match name {
        "chmod" | "chown" | "chgrp" | "umask" | "su" | "sudo" | "whoami" | "id" => "there is only one user here, who may do everything",
        "bg" | "wait" | "nohup" | "nice" | "disown" => "one thing at a time, nothing goes on in the background",
        "ln" | "readlink" | "mkfifo" | "mknod" => "the card has only files and folders",
        _ => "",
    };
    if !missing.is_empty() {
        return format!("{name}: no such command, {missing}");
    }
    let known = FOREIGN.iter().find(|f| f.0.split(' ').any(|n| path::same(n, name))).and_then(|f| COMMANDS.iter().find(|c| c.0 == f.1));
    known.map_or_else(|| format!("{name}: no such command. help shows them all"), |(here, _, what)| format!("{name}: no such command. Here it is {here}: {what}"))
}

/// Where games and files for apps are looked for that are not in the folder one is in.
const GAMES: [&str; 3] = ["/games", "/music", "/pictures"];
const APPS: &str = "/apps";
/// Their entries are offered for `run`, too.
pub const OFFERED: [&str; 3] = [APPS, GAMES[1], GAMES[2]];
const GROW: &[&str] = &["Not now", "Restart and do it"];
const ERASE: &[&str] = &["Remove", "Keep"];

struct Args {
    command: &'static str,
    words: Vec<Word>,
}

impl Args {
    /// Takes the options out; only those in `known` are allowed.
    fn options(&mut self, known: &str) -> Res<String> {
        Ok(self.flags(known)?.into_iter().map(|f| f.0).collect())
    }

    /// The same for some that have a value, which `known` has a `:` behind: together with it or as the next word. `--` ends them.
    fn flags(&mut self, known: &str) -> Res<Vec<(char, String)>> {
        let is_option = |w: &Word| !w.quoted && w.text.len() > 1 && w.text.starts_with('-') && text::number(&w.text[1..]).is_none();
        let (mut all, mut rest) = (Vec::new(), Vec::new());
        let mut words = core::mem::take(&mut self.words).into_iter();
        while let Some(w) = words.next() {
            if !is_option(&w) {
                rest.push(w);
                continue;
            }
            // Scripts say it to `ls` and `grep`; what is shown has its colours anyway.
            if w.text.starts_with("--color") {
                continue;
            }
            if w.text == "--" {
                rest.extend(words.by_ref().map(|w| Word { quoted: w.quoted || w.text.starts_with('-'), ..w }));
                break;
            }
            let mut letters = w.text[1..].chars();
            while let Some(c) = letters.next() {
                let mut known = known.chars().skip_while(|k| *k != c || *k == ':');
                if known.next().is_none() {
                    return Err(match c {
                        '-' => format!("{}: there are only options with one letter. {}", self.command, self.usage()),
                        c => format!("{}: there is no -{c}. {}", self.command, self.usage()),
                    });
                }
                let mut value = String::new();
                if known.next() == Some(':') {
                    value = letters.as_str().into();
                    letters = "".chars();
                    if value.is_empty() {
                        value = words.next().ok_or_else(|| format!("{}: -{c} what? {}", self.command, self.usage()))?.text;
                    }
                }
                all.push((c, value));
            }
        }
        self.words = rest;
        Ok(all)
    }

    fn texts(&self) -> Vec<&str> {
        self.words.iter().map(|w| w.text.as_str()).collect()
    }

    fn usage(&self) -> String {
        usage(self.command)
    }

    /// All words as one name, also without quotes, for whoever takes only one.
    fn name(&self) -> Option<String> {
        (!self.words.is_empty()).then(|| self.texts().join(" "))
    }

    fn at_most(&self, n: usize) -> Res<()> {
        if self.words.len() > n { Err(format!("{}: too many words. {}", self.command, self.usage())) } else { Ok(()) }
    }

    /// A number in front (also as `-3`), as `head 3 file` has it.
    fn number(&mut self) -> Option<u64> {
        let word = self.words.first().filter(|w| !w.quoted)?;
        let n = text::number(word.text.strip_prefix('-').unwrap_or(&word.text))?;
        self.words.remove(0);
        Some(n)
    }
}

pub fn usage(command: &str) -> String {
    let known = COMMANDS.iter().find(|c| c.0 == command);
    known.map_or(String::new(), |c| format!("Use: {}", c.1))
}

/// These work on what comes in if no file is named.
pub const FILTERS: &[&str] = &["cat", "hex", "head", "tail", "from", "grep", "sed", "awk", "sort", "uniq", "cut", "tr", "tee", "clip", "wc", "nc", "tac", "rev", "nl", "fold", "paste", "comm", "diff"];

pub fn is_known(command: &str) -> bool {
    COMMANDS.iter().any(|c| path::same(c.0, command))
}

/// Whether the command fills in `*.d64` by itself.
pub fn finds_files(command: &str) -> bool {
    FILTERS.iter().chain(&["ls", "cp", "mv", "rm", "find", "du", "unzip"]).any(|c| path::same(c, command))
}

pub fn is_script(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ending)| !stem.is_empty() && path::same(ending, "sh"))
}

pub fn none() -> Input {
    Fixed::of([])
}

pub fn say(words: impl Into<String>) -> Input {
    Fixed::row(text::line(Ink::Normal, words))
}

pub fn say_all(lines: impl IntoIterator<Item = String>) -> Input {
    Fixed::of(lines.into_iter().map(|l| Thing::Row(text::line(Ink::Normal, l), None)))
}

/// `last`: how it went counts for the whole line.
pub async fn stage(ctx: &Ctx, mut words: Vec<Word>, input: Option<Input>, last: bool) -> Res<Input> {
    let first = words.remove(0);
    let known = COMMANDS.iter().map(|c| c.0).find(|c| path::same(c, &first.text));
    let command = match known {
        Some(c) => c,
        None => {
            let name = first.text.clone();
            if let Some(name) = ctx.now(move |w| setting_name(w.settings(), &name)).await {
                return setting(ctx, name, &words).await;
            }
            // A path alone does what choosing the thing would do.
            let found = ctx.look(&ctx.whole(&first.text)).await.ok().flatten().filter(|_| words.is_empty() && input.is_none());
            let command = match found.as_ref().map(|f| f.entry.kind) {
                None => {
                    ctx.port.borrow_mut().failure = Some(127);
                    return Err(unknown(&first.text));
                }
                Some(Kind::Folder) => "ls",
                Some(Kind::Game | Kind::State) => "run",
                Some(Kind::File | Kind::Value) => "cat",
            };
            words.push(Word { quoted: true, ..first });
            command
        }
    };
    if !matches!(command, "echo" | "printf" | "expr") && let [w] = &words[..] && !w.quoted && w.text == "--help" {
        return help(ctx, Some(command)).await;
    }
    if crate::net::COMMANDS.contains(&command) {
        return Ok(crate::net::start(ctx, command, words.into_iter().map(|w| w.text).collect(), input, last));
    }
    let mut args = Args { command, words };
    match command {
        "ls" => ls(ctx, args).await,
        "cd" => cd(ctx, args).await,
        "pwd" => Ok(say(ctx.folder.clone())),
        "cat" => {
            let numbered = args.options("n")?.contains('n');
            // `-` is what comes through the pipe.
            let pipe = args.words.iter().any(|w| !w.quoted && w.text == "-");
            let input = if pipe { Chain::on(each(ctx, &args, input, usize::MAX).await?) } else { read_from(ctx, &args, input).await? };
            Ok(if numbered { more::numbered(input, false) } else { input })
        }
        "edit" | "vi" => {
            args.options("")?;
            args.at_most(1)?;
            let name = args.words.first().ok_or_else(|| format!("{command}: which file? {}", args.usage()))?;
            if ctx.elsewhere {
                return Err(format!("{command}: only somebody in the shell can write there. scp or sftp bring a text here"));
            }
            crate::page::edit(ctx, &name.text, command == "vi").await.map(|()| none())
        }
        "hex" => {
            args.options("")?;
            let files = files(ctx, &args.words).await?;
            let guest = ctx.now(|w| w.guest()).await;
            let screen_codes = guest.is_some_and(|g| files.iter().any(|f| path::inside(&f.path, &g.folder).is_some()));
            let input = source(ctx, &args, files, input)?;
            Ok(Hex::on(input, ctx.columns, screen_codes))
        }
        "head" | "tail" => {
            // Both also as POSIX has them: -n 5, tail -n +5, -c 100.
            let old = args.number();
            let (mut count, mut bytes, mut follows) = (old.map(|n| format!("{n}")), false, false);
            for (c, n) in args.flags(if command == "tail" { "n:c:f" } else { "n:c:" })? {
                match c {
                    'f' => follows = true,
                    c => (count, bytes) = (Some(n), c == 'c'),
                }
            }
            let count = count.unwrap_or("10".into());
            let n = text::number(count.trim_start_matches(['+', '-'])).ok_or_else(|| format!("{command}: {count} isn't a number"))?;
            let files = files(ctx, &args.words).await?;
            // Up to where it goes on from then, whoever writes meanwhile.
            let follow = match &files[..] {
                [file] if follows => Some((Follow::on(ctx, file), file.entry.size)),
                // As others have it: what comes through the pipe is followed anyway.
                [] if follows && input.is_some() => None,
                _ if follows => return Err("tail: -f follows one file".into()),
                _ => None,
            };
            let mut input = source(ctx, &args, files, input)?;
            if let Some((_, size)) = follow {
                input = Bytes::on(input, 0, size);
            }
            let out = match (command, count.starts_with('+'), bytes) {
                ("head", _, false) if count.starts_with('-') && old.is_none() => more::without_last(input, n)?,
                ("head", _, true) if count.starts_with('-') => return Err("head: -c only as -c 100, from the start on".into()),
                ("head", _, true) => Bytes::on(input, 0, n),
                ("head", ..) => Head::on(input, n as usize),
                (_, true, true) => Bytes::on(input, n.saturating_sub(1), u64::MAX),
                (_, true, false) => From::on(input, n),
                (_, _, true) => LastBytes::on(input, n)?,
                _ => Tail::on(input, n as usize),
            };
            Ok(match follow {
                Some((follow, _)) => Chain::on(vec![out, follow]),
                None => out,
            })
        }
        "from" => {
            let n = args.number().ok_or_else(|| format!("from: from where? {}", args.usage()))?;
            Ok(From::on(read_from(ctx, &args, input).await?, n))
        }
        "grep" => {
            let how = |args: &mut Args| args.flags("vqinclLhHoEFGxwsrRe:m:A:B:C:");
            grep(ctx, how(&mut args)?, args, input, last).await
        }
        "sed" => sed(ctx, args, input).await,
        "awk" => awk(ctx, args, input).await,
        "sort" => {
            let flags = args.flags("rnufbsct:k:o:")?;
            let mut options: String = flags.iter().map(|f| f.0).collect();
            let mut fields = None;
            if let Some((_, key)) = flags.iter().find(|f| f.0 == 'k') {
                let wrong = || format!("sort: -k {key} isn't like 2 or 2,3");
                // 2,2nr: how this one is sorted.
                options.extend(key.chars().filter(|c| c.is_ascii_alphabetic()));
                let bare: String = key.chars().filter(|c| !c.is_ascii_alphabetic()).collect();
                let (from, to) = bare.split_once(',').unwrap_or((&bare, ""));
                let from = from.parse().ok().filter(|n| *n > 0).ok_or_else(wrong)?;
                let to = if to.is_empty() { usize::MAX } else { to.parse().ok().filter(|n| *n >= from).ok_or_else(wrong)? };
                fields = Some(Fields { by: flags.iter().find(|f| f.0 == 't').and_then(|f| f.1.chars().next()), from, to: to.min(from + 10_000) });
            }
            let reverse = options.contains('r');
            let by = match args.words.first().filter(|w| !w.quoted && input.is_some()).map(|w| w.text.as_str()) {
                Some("size") => Some(By::Size),
                Some("time") => Some(By::Time),
                Some("name") => Some(By::Name),
                _ => None,
            };
            if by.is_some() {
                args.words.remove(0);
            }
            let by = if options.contains('n') { By::Number } else { by.unwrap_or(By::Name) };
            let how = Order { by, reverse, only: options.contains('u'), fold: options.contains('f'), fields };
            let input = read_from(ctx, &args, input).await?;
            if options.contains('c') {
                let wrong = how.wrong(input).await?;
                ctx.code(wrong.is_some() as i32);
                return wrong.map_or(Ok(none()), |line| Err(format!("sort: not in order: {line}")));
            }
            let sorted = Sort::on(input, how);
            let Some((_, to)) = flags.iter().find(|f| f.0 == 'o') else { return Ok(sorted) };
            // All of it is read before the first line is written: it may be the same file.
            let reads = core::mem::take(&mut ctx.port.borrow_mut().reads);
            let done = streams::store(ctx, sorted, &ctx.whole(to), false).await;
            ctx.port.borrow_mut().reads = reads;
            done.map(|()| none())
        }
        "tac" | "rev" | "nl" => {
            // nl -ba: all lines.
            let all = args.flags(if command == "nl" { "b:" } else { "" })?.iter().any(|f| f.1 == "a");
            let input = read_from(ctx, &args, input).await?;
            Ok(match command {
                "tac" => more::tac(input),
                "rev" => more::rev(input),
                _ => more::numbered(input, !all),
            })
        }
        "fold" => {
            let flags = args.flags("sw:")?;
            let width = flags.iter().find(|f| f.0 == 'w').map_or(Some(80), |f| f.1.parse().ok()).filter(|n| *n > 0).ok_or("fold: how many letters?")?;
            Ok(more::fold(read_from(ctx, &args, input).await?, width, flags.iter().any(|f| f.0 == 's')))
        }
        "paste" => {
            let flags = args.flags("sd:")?;
            let by = flags.iter().find(|f| f.0 == 'd').map_or("\t".into(), |f| tools::unescape(&f.1));
            let inputs = each(ctx, &args, input, usize::MAX).await?;
            Ok(more::paste(inputs, by.chars().collect(), flags.iter().any(|f| f.0 == 's')))
        }
        "comm" => {
            // Numbers are no options elsewhere.
            let mut without = [false; 3];
            args.words.retain(|w| {
                let digits = w.text.strip_prefix('-').filter(|d| !d.is_empty() && d.chars().all(|c| "123".contains(c)));
                digits.iter().flat_map(|d| d.bytes()).for_each(|d| without[(d - b'1') as usize] = true);
                digits.is_none()
            });
            let mut both = each(ctx, &args, input, 2).await?.into_iter();
            let (Some(a), Some(b)) = (both.next(), both.next()) else { return Err(format!("comm: which two files? {}", args.usage())) };
            Ok(more::comm(a, b, without))
        }
        "cmp" | "diff" => {
            let options = args.options(if command == "cmp" { "s" } else { "uqs" })?;
            args.at_most(2)?;
            if command == "diff" && !options.contains('q') {
                let names = match &args.words[..] {
                    [a, b] if options.contains('u') => Some((a.text.clone(), b.text.clone())),
                    _ => None,
                };
                let mut both = each(ctx, &args, input, 2).await?.into_iter();
                let (Some(a), Some(b)) = (both.next(), both.next()) else { return Err(format!("diff: which two files? {}", args.usage())) };
                return Ok(more::diff(ctx, a, b, names));
            }
            let named = files(ctx, &args.words).await?;
            let [a, b] = &named[..] else { return Err(format!("{command}: which two files? {}", args.usage())) };
            if let Some(f) = [a, b].iter().find(|f| f.is_folder()) {
                return Err(says(&f.path, &Fault::IsAFolder));
            }
            let Some((byte, line, end)) = more::cmp(ctx, &a.path, &b.path).await? else { return Ok(none()) };
            ctx.code(1);
            let (a, b) = (&args.words[0].text, &args.words[1].text);
            Ok(match (command, end) {
                _ if options.contains('s') => none(),
                ("diff", _) => say(format!("Files {a} and {b} differ")),
                (_, true) => say(format!("{} ends after byte {byte}", if named[0].entry.size < named[1].entry.size { a } else { b })),
                _ => say(format!("{a} {b} differ: byte {byte}, line {line}")),
            })
        }
        "expr" => {
            let said = more::expr(&args.texts()).await.inspect_err(|_| ctx.port.borrow_mut().failure = Some(2))?;
            if matches!(said.as_str(), "" | "0") {
                ctx.code(1);
            }
            Ok(say(said))
        }
        "touch" => {
            // -c: none is made, and there is no other use of it here.
            let makes = args.options("c")?.is_empty();
            if args.words.is_empty() {
                return Err(format!("touch: which file? {}", args.usage()));
            }
            for w in &args.words {
                let whole = ctx.whole(&w.text);
                if makes && ctx.look(&whole).await?.is_none() {
                    ctx.write(&whole, 0, Vec::new()).await?;
                }
            }
            Ok(none())
        }
        "uniq" => {
            let options = args.options("cdui")?;
            Ok(Uniq::on(read_from(ctx, &args, input).await?, &options))
        }
        "cut" => {
            let usage = args.usage();
            let how = filters::cut_how(&mut args.words, &usage)?;
            Ok(Cut::on(read_from(ctx, &args, input).await?, how))
        }
        "tr" => {
            let options = args.options("cCds")?;
            let input = input.ok_or_else(|| format!("tr: works on what comes through a pipe. {}", args.usage()))?;
            Tr::on(input, &options, &args.texts(), &args.usage())
        }
        "tee" => {
            let append = args.options("a")?.contains('a');
            let input = input.ok_or_else(|| format!("tee: takes what comes through a pipe. {}", args.usage()))?;
            Tee::on(ctx, input, append, &args.texts()).await
        }
        "clip" => {
            args.options("")?;
            if input.is_none() && args.words.is_empty() {
                let text = ctx.port.borrow().clipboard.clone();
                return Ok(tools::raw(text));
            }
            let (mut from, mut all) = (read_from(ctx, &args, input).await?, Vec::new());
            while let Some(batch) = from.next().await? {
                all.extend(batch.bytes());
                if all.len() > marks::MOST {
                    return Err(format!("clip: takes up to {}", text::size(marks::MOST as u64)));
                }
                pause().await;
            }
            ctx.port.borrow_mut().clipboard = text::decode(&all);
            Ok(none())
        }
        "find" => find(ctx, args).await,
        "du" => {
            let options = args.options("skh")?;
            let starts = starts(ctx, &args.words).await?;
            Ok(Fixed::of(filters::du(ctx, starts, !options.contains('s'), options.contains('k')).await?))
        }
        "history" => {
            args.at_most(0)?;
            Ok(match ctx.look(history::FILE).await? {
                Some(f) => Files::of(ctx, vec![f])?,
                None => none(),
            })
        }
        "wc" => {
            let options = args.options("lwcm")?;
            Ok(Fixed::row(streams::count(read_from(ctx, &args, input).await?, &options).await?))
        }
        "columns" => {
            args.options("")?;
            args.at_most(1)?;
            columns(ctx, args).await
        }
        "echo" => {
            let options: Vec<&str> = args.words.iter().take_while(|w| !w.quoted && w.text.strip_prefix('-').is_some_and(|o| !o.is_empty() && o.chars().all(|c| "neE".contains(c)))).map(|w| w.text.as_str()).collect();
            let (n, options) = (options.len(), options.concat());
            let mut text = args.texts()[n..].join(" ");
            if options.contains('e') {
                text = tools::unescape(&text);
            }
            if options.contains('n') {
                return Ok(tools::raw(text));
            }
            Ok(if text.contains('\n') { tools::raw(text + "\n") } else { say(text) })
        }
        "cp" | "mv" => copy(ctx, args, input).await,
        "rm" => rm(ctx, args, input).await,
        "mkdisk" => return make_disk(ctx, args).await,
        "unzip" => return unzip(ctx, args).await,
        "hdimage" => return hard_disk(ctx, args).await,
        "mkdir" => {
            // Whose it is and who may do what: nothing to be told here.
            let whole = args.flags("pm:")?.iter().any(|f| f.0 == 'p');
            if args.words.is_empty() {
                return Err(format!("mkdir: which name? {}", args.usage()));
            }
            for w in &args.words {
                let path = ctx.whole(&w.text);
                if whole {
                    for (i, _) in path.match_indices('/').skip(1).chain([(path.len(), "")]) {
                        match ctx.look(&path[..i]).await? {
                            Some(f) if f.is_folder() => (),
                            _ => ctx.make_folder(&path[..i]).await.map_err(|f| says(&path[..i], &f))?,
                        }
                    }
                    continue;
                }
                ctx.make_folder(&path).await.map_err(|f| says(&path, &f))?;
            }
            Ok(none())
        }
        "df" => {
            // It is always like that.
            args.options("h")?;
            args.at_most(1)?;
            let others = if args.words.is_empty() { others(ctx).await } else { Vec::new() };
            if others.is_empty() {
                return Ok(say(room(ctx, ctx.whole(args.words.first().map_or("", |w| &w.text))).await?));
            }
            let mut all = vec![format!("{}  /", room(ctx, "/".into()).await?)];
            for path in others {
                // One that doesn't answer says nothing about the others.
                all.push(match room(ctx, path.clone()).await {
                    Ok(room) => format!("{room}  {}", path::shown(&path)),
                    Err(why) => why,
                });
            }
            Ok(say_all(all))
        }
        "usb" => {
            args.at_most(0)?;
            usb(ctx).await
        }
        "eject" => eject(ctx, args.name()).await,
        "format" => {
            args.at_most(3)?;
            let words = args.words.iter().map(|w| w.text.clone()).collect();
            crate::disks::format(ctx, words).await
        }
        "mount" => Ok(say_all(crate::share::mount(ctx, args.words).await?)),
        "umount" => {
            args.options("")?;
            Ok(say(crate::share::umount(ctx, args.name()).await?))
        }
        "home" => {
            args.at_most(1)?;
            crate::home::home(ctx, args.name()).await
        }
        "bootdisk" => {
            args.at_most(1)?;
            crate::bootdisk::bootdisk(ctx, args.name()).await
        }
        "grow" => {
            args.at_most(0)?;
            grow(ctx).await
        }
        "reboot" => {
            args.at_most(0)?;
            // Unless somebody asked for just that from elsewhere.
            if ctx.sure && !ctx.elsewhere {
                return Err("reboot: not in a script, it might never end".into());
            }
            ctx.world(|w| w.restart()).await.map_err(|f| format!("reboot: {f}"))?;
            Ok(say("It restarts"))
        }
        "run" => start(ctx, args, input).await,
        "freeze" => {
            args.at_most(0)?;
            let frozen = ctx.now(|w| w.freeze()).await;
            frozen.map(|()| none()).map_err(|_| "freeze: nothing is running".into())
        }
        "disk" => {
            args.at_most(2)?;
            let guest = ctx.now(|w| w.guest()).await.ok_or("disk: nothing is running")?;
            let Disks { count, drives } = ctx.now(|w| w.disks()).await.ok_or_else(|| format!("disk: {} has nothing to change", guest.title))?;
            let name = |i: usize| if drives.len() > 1 { format!("drive {}", i + 1) } else { "the drive".into() };
            let Some(number) = args.words.first().map(|w| w.text.clone()) else {
                let disk = |d: &Option<usize>| d.map_or("Empty".into(), |d| format!("Disk {} of {count}", d + 1));
                let line = |(i, d)| if drives.len() > 1 { format!("Drive {}: {}", i + 1, disk(d)) } else { disk(d) };
                return Ok(say_all(drives.iter().enumerate().map(line)));
            };
            let drive = args.words.get(1).map_or(Some(1), |w| w.text.parse().ok()).filter(|n| (1..=drives.len()).contains(n)).ok_or_else(|| format!("disk: a drive from 1 to {}", drives.len()))? - 1;
            if number == "none" {
                ctx.now(move |w| w.insert_disk(drive, None)).await.map_err(|_| format!("disk: {} can't be empty", name(drive)))?;
                return Ok(say(format!("Nothing is in {}", name(drive))));
            }
            let wanted = number.parse::<usize>().ok().filter(|n| (1..=count).contains(n)).ok_or_else(|| format!("disk: a number from 1 to {count}"))?;
            ctx.now(move |w| w.insert_disk(drive, Some(wanted - 1))).await.map_err(|f| format!("disk: {f}"))?;
            Ok(say(format!("Disk {wanted} of {count} is in {}", name(drive))))
        }
        "option" => {
            let guest = ctx.now(|w| w.guest()).await.ok_or("option: nothing is running")?;
            let options = ctx.now(|w| w.options()).await;
            if options.is_empty() {
                return Ok(say(format!("{} has nothing to set", guest.title)));
            }
            let line = |o: &Choice| {
                let others: Vec<_> = o.values.iter().enumerate().filter(|(i, _)| *i != o.now).map(|(_, v)| *v).collect();
                format!("{} {} ({})", o.name, o.said(o.now), others.join(", "))
            };
            let Some(name) = args.words.first().map(|w| w.text.clone()) else { return Ok(say_all(options.iter().map(line))) };
            let option = options.iter().find(|o| o.name.eq_ignore_ascii_case(&name)).ok_or_else(|| format!("option: there is no {name}"))?;
            // One of them has two words.
            let value = args.words[1..].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
            if value.is_empty() {
                return Ok(say(line(option)));
            }
            let at = option.values.iter().position(|v| v.eq_ignore_ascii_case(&value)).ok_or_else(|| format!("option: {} is {}", option.name, option.values.join(" or ")))?;
            let name = option.name;
            let when = if option.at_once { "from now on" } else { "from the next reset on" };
            ctx.now(move |w| w.set_option(name, at)).await.map_err(|f| format!("option: {f}"))?;
            Ok(say(format!("{name} {} {when}", option.said(at))))
        }
        "reset" => {
            args.at_most(0)?;
            ctx.now(|w| w.reset()).await.map_err(|_| "reset: nothing is running")?;
            Ok(none())
        }
        "dial" => crate::dial::dial(ctx, args.words.into_iter().map(|w| w.text).collect(), last).await,
        "telnet" => crate::call::telnet(ctx, args.words.into_iter().map(|w| w.text).collect(), false).await.map(|()| none()),
        "allow" => allow(ctx, &args.texts()).await,
        "bluetooth" => Ok(say_all(crate::bluetooth::bluetooth(ctx, &args.texts()).await?)),
        "ssh" => match crate::call::ssh(ctx, args.words.iter().map(|w| w.text.clone()).collect(), input, last, false).await? {
            Some(input) => Ok(input),
            None => crate::ssh::ssh(ctx, &args.texts()).await,
        },
        "open" => {
            args.at_most(0)?;
            let open = ctx.now(|w| w.opened()).await;
            if open.is_empty() {
                return Ok(say("Nothing is open. run starts a game or an app."));
            }
            Ok(Fixed::of(open.into_iter().map(|o| {
                let entry = Entry { name: path::name(&o.folder).into(), kind: Kind::Folder, size: 0, time: 0 };
                let note = format!("{}{}", o.what, if o.front { ", in front" } else if o.whole { "" } else { ", on the card" });
                Thing::Entry(Found { note: Some(note), ..Found::new(o.folder, entry) })
            })))
        }
        "go" => {
            go(ctx, args.name()).await
        }
        "save" | "load" => places(ctx, args).await,
        "stop" => {
            let title = match args.name() {
                None => {
                    let title = ctx.now(|w| w.guest()).await.ok_or("stop: nothing is running")?.title;
                    ctx.now(|w| w.end()).await.map_err(|f| format!("{title}: {f}"))?;
                    title
                }
                Some(name) => {
                    let Open { id, title, .. } = opened(ctx, "stop", &name).await?;
                    ctx.now(move |w| w.close(id)).await.map_err(|f| format!("{title}: {f}"))?;
                    title
                }
            };
            Ok(say(format!("{title} ended. Its state is kept.")))
        }
        "set" => set(ctx, args).await,
        "about" => {
            args.at_most(0)?;
            Ok(say_all(ABOUT.lines().map(String::from)))
        }
        "intro" => {
            args.at_most(0)?;
            if let Some(guest) = ctx.now(|w| w.guest()).await.filter(|g| !g.frozen) {
                return Err(format!("intro: {} has the screen. freeze stops it for a while", guest.title));
            }
            ctx.now(|w| w.intro()).await;
            Ok(none())
        }
        "pads" => {
            args.at_most(0)?;
            if let Some(guest) = ctx.now(|w| w.guest()).await.filter(|g| !g.frozen) {
                return Err(format!("pads: {} has the screen. freeze stops it for a while", guest.title));
            }
            ctx.now(|w| w.wish(Wish::Pads)).await;
            Ok(none())
        }
        "receive" => {
            args.at_most(0)?;
            ctx.port.borrow_mut().receiver = true;
            ctx.now(|w| w.receive(true)).await;
            let mut said = String::new();
            while let Some(words) = ctx.now(|w| w.receiving()).await {
                if words != said {
                    ctx.status(format!("{words} F10 or Escape ends it."));
                    said = words;
                }
                pause().await;
            }
            let mut port = ctx.port.borrow_mut();
            (port.receiving, port.receiver) = (None, false);
            Ok(say("No pictures from the network any more."))
        }
        "seq" => tools::seq(&args.texts()),
        "printf" => Ok(tools::raw(tools::printf(&args.texts())?)),
        "basename" | "dirname" => {
            args.at_most(1 + (command == "basename") as usize)?;
            let words = args.texts();
            let whole = words.first().ok_or_else(|| format!("{command}: which path? {}", args.usage()))?;
            let typed = if whole.len() > 1 { whole.trim_end_matches('/') } else { whole };
            Ok(say(match (command, typed.rfind('/')) {
                ("dirname", None) => ".",
                ("dirname", Some(0)) => "/",
                ("dirname", Some(i)) => &typed[..i],
                _ => {
                    let name = path::name(typed);
                    words.get(1).and_then(|end| name.strip_suffix(end)).filter(|n| !n.is_empty()).unwrap_or(name)
                }
            }))
        }
        "date" => {
            args.at_most(1)?;
            let pattern = args.texts().first().map(|p| p.strip_prefix('+').map(String::from).ok_or_else(|| format!("date: {}", args.usage()))).transpose()?;
            match ctx.now(|w| (w.now(), w.zone())).await {
                (0, _) => Err("date: the clock isn't set. The router tells the time, if it knows it".into()),
                (now, zone) => Ok(say(tools::date(pattern.as_deref().unwrap_or("%F %H:%M %Z"), now, zone)?)),
            }
        }
        "zone" => zone(ctx, &args).await,
        "clear" => {
            ctx.out(Out::Clear);
            Ok(none())
        }
        _ => {
            args.at_most(1)?;
            help(ctx, args.texts().first().copied()).await
        }
    }
}

/// Shows the zone, or sets it.
async fn zone(ctx: &Ctx, args: &Args) -> Res<Input> {
    args.at_most(1)?;
    if let Some(w) = args.words.first() {
        let zone = Zone::parse(&w.text).ok_or_else(|| format!("zone: {} isn't known. {}", w.text, args.usage()))?;
        ctx.now(move |w| w.set_zone(zone)).await;
    }
    let (now, zone) = ctx.now(|w| (w.now(), w.zone())).await;
    let title = Zone::NAMED.iter().find(|n| n.1 == zone).map_or_else(|| format!("UTC{zone}"), |n| n.2.into());
    let time = if now == 0 { String::new() } else { format!(". It is {}", tools::date("%H:%M %Z", now, zone)?) };
    let words = format!("{title}{time}");
    if !args.words.is_empty() || !ctx.screen {
        return Ok(say(words));
    }
    ctx.out(Out::Lines(vec![text::line(Ink::Normal, words), text::line(Ink::Dim, "Another one: zone +5:30")]));
    ctx.out(Out::Buttons(Zone::NAMED.iter().map(|n| (n.2.into(), format!("zone {}", n.0))).collect()));
    Ok(none())
}

/// The files of the words, with patterns in the last part of a path filled in.
async fn files(ctx: &Ctx, words: &[Word]) -> Res<Vec<Found>> {
    let mut all = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let whole = ctx.whole(&w.text);
        let (folder, pattern) = (path::parent(&whole), path::name(&whole));
        if w.quoted || !path::is_pattern(pattern) {
            match ctx.find(&whole).await {
                Ok(found) => all.push(found),
                Err(why) => {
                    // Perhaps they are one name.
                    let name = words[i..].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                    let is_one = i + 1 < words.len() && ctx.look(&ctx.whole(&name)).await.is_ok_and(|f| f.is_some());
                    return Err(if is_one { format!("{why}. With spaces it needs quotes: \"{name}\"") } else { why });
                }
            }
            continue;
        }
        let before = all.len();
        let fitting = ctx.list(folder).await?.into_iter().filter(|e| path::fits(pattern, &e.name) && (pattern.starts_with('.') || !path::is_hidden(&e.name)));
        all.extend(fitting.take(MOST_FILES + 1).map(|e| Found::new(path::join(folder, &e.name), e)));
        few(&all)?;
        if all.len() == before {
            return Err(format!("{}: nothing fits", w.text));
        }
    }
    Ok(all)
}

/// What a command works on: files that were named, or else what comes through the pipe.
fn source(ctx: &Ctx, args: &Args, files: Vec<Found>, input: Option<Input>) -> Res<Input> {
    match input {
        _ if !files.is_empty() => Files::of(ctx, files),
        Some(input) => Ok(input),
        None => Err(format!("{}: which file? {}", args.command, args.usage())),
    }
}

/// Each file alone; `-` is what comes through the pipe.
async fn each(ctx: &Ctx, args: &Args, input: Option<Input>, most: usize) -> Res<Vec<Input>> {
    let mut input = input;
    let mut all = Vec::new();
    for w in &args.words {
        if w.text == "-" && !w.quoted {
            all.push(input.take().ok_or_else(|| format!("{}: - is the pipe, and there is none", args.command))?);
            continue;
        }
        for f in files(ctx, core::slice::from_ref(w)).await? {
            all.push(Files::of(ctx, vec![f])?);
        }
    }
    if all.is_empty() {
        all.extend(input);
    }
    match all.len() {
        0 => Err(format!("{}: which file? {}", args.command, args.usage())),
        n if n > most.min(100) => Err(format!("{}: too many files. {}", args.command, args.usage())),
        _ => Ok(all),
    }
}

async fn read_from(ctx: &Ctx, args: &Args, input: Option<Input>) -> Res<Input> {
    source(ctx, args, files(ctx, &args.words).await?, input)
}

/// Files that come through the pipe.
async fn piped(command: &str, input: Option<Input>) -> Res<Vec<Found>> {
    let mut all = Vec::new();
    let Some(mut input) = input else { return Ok(all) };
    while let Some(batch) = input.next().await? {
        let streams::Batch::Things(things) = batch else { return Err(format!("{command}: takes files out of a pipe, not text")) };
        for t in things {
            match t {
                Thing::Entry(f) => all.push(f),
                _ => return Err(format!("{command}: takes files out of a pipe, not text")),
            }
        }
        few(&all)?;
    }
    Ok(all)
}

async fn ls(ctx: &Ctx, mut args: Args) -> Res<Input> {
    // One a line is what a pipe gets anyway, and sizes are always for people.
    args.words.retain(|w| w.quoted || w.text != "-1");
    let options = args.options("lahAtSrdF1")?;
    let (long, hidden) = (options.contains('l'), options.contains(['a', 'A']));
    if args.words.is_empty() {
        args.words.push(Word { text: ".".into(), quoted: false });
    }
    let by = if options.contains('t') { By::Time } else { By::Size };
    let sorted = options.contains(['t', 'S', 'r']);
    // Rows have no size and no time any more: they are in order before.
    let in_order = |some: &mut Vec<Entry>| {
        if long && sorted {
            some.sort_by_key(|e| if options.contains('t') { u64::MAX - e.time } else if options.contains('S') { u64::MAX - e.size } else { 0 });
            if options.contains('r') {
                some.reverse();
            }
        }
    };
    let mut all = Listed::default();
    let named_ls = |why| format!("ls: {why}");
    for w in &args.words {
        // What fits a pattern is shown itself, a folder that was named is opened.
        let named = w.quoted || !path::is_pattern(path::name(&w.text));
        let mut some = Vec::new();
        for f in files(ctx, core::slice::from_ref(w)).await? {
            // A .zip is a game; with a stroke behind it what is in it is meant.
            let opens = f.is_folder() || f.entry.kind == Kind::Game && w.text.to_ascii_lowercase().ends_with(".zip/");
            if named && opens && !options.contains('d') {
                let mut inside = ctx.list(&f.path).await?;
                inside.retain(|e| hidden || !path::is_hidden(&e.name));
                in_order(&mut inside);
                all.add(&f.path, inside).map_err(named_ls)?;
                // For people, not for scripts.
                if ctx.screen {
                    let path = f.path.clone();
                    all.remarks.extend(ctx.world(move |w| w.remarks(&path)).await.unwrap_or_default());
                }
            } else {
                // The folder itself, as it was typed.
                some.push(if named && f.is_folder() { Entry { name: w.text.clone(), ..f.entry } } else { f.entry });
            }
        }
        // They are all in one folder.
        in_order(&mut some);
        all.add(path::parent(&ctx.whole(&w.text)), some).map_err(named_ls)?;
    }
    if long {
        all.long(ctx.columns.saturating_sub(26).max(12), ctx.now(|w| w.zone()).await);
    }
    if long || !sorted {
        return Ok(all.on());
    }
    let (named, reverse) = (!options.contains(['t', 'S']), options.contains('r'));
    Ok(Sort::on(all.on(), if named { Order { by: By::Name, reverse, ..Order::default() } } else { Order { by, reverse: reverse != (by == By::Size), ..Order::default() } }))
}

/// Files and folders that `find` and `du` begin with, named as they were typed; nothing typed: the folder one is in.
async fn starts(ctx: &Ctx, words: &[Word]) -> Res<Vec<Found>> {
    let mut all = Vec::new();
    for w in words {
        let named = w.quoted || !path::is_pattern(path::name(&w.text));
        for mut f in files(ctx, core::slice::from_ref(w)).await? {
            let folder = w.text.rfind('/').map_or("", |i| &w.text[..=i]);
            f.entry.name = if named { w.text.clone() } else { format!("{folder}{}", f.entry.name) };
            all.push(f);
        }
        few(&all)?;
    }
    if words.is_empty() {
        let mut here = ctx.find(&ctx.folder).await?;
        here.entry.name = ".".into();
        all.push(here);
    }
    Ok(all)
}

/// `+5`: more, `-5`: less.
fn signed(value: &str) -> (core::cmp::Ordering, &str) {
    use core::cmp::Ordering::{Equal, Greater, Less};
    match value.split_at_checked(1) {
        Some(("+", n)) => (Greater, n),
        Some(("-", n)) => (Less, n),
        _ => (Equal, value),
    }
}

/// `( )` inside each other.
const DEEPEST: usize = 20;

/// The tests of `find`: `-o` is looser than what only stands beside each other.
fn tests<'a>(ctx: &'a Ctx, rest: &'a mut Peekable<vec::IntoIter<Word>>, wanted: &'a mut Wanted, depth: usize) -> Pin<Box<dyn Future<Output = Res<Test>> + 'a>> {
    Box::pin(async move {
        let mut any = vec![Vec::new()];
        let mut not = false;
        while let Some(w) = rest.next_if(|w| depth == 0 || w.text != ")") {
            let option = w.text.as_str();
            let mut test = match option {
                "-o" | "-or" if !not && any.last().is_some_and(|all| !all.is_empty()) => {
                    any.push(Vec::new());
                    continue;
                }
                "-a" | "-and" => continue,
                "!" | "-not" => {
                    not = !not;
                    continue;
                }
                "(" if depth < DEEPEST => {
                    let inner = tests(ctx, rest, wanted, depth + 1).await?;
                    rest.next().ok_or("find: ) is missing")?;
                    inner
                }
                // Names are taken as whole ones by xargs.
                "-print" | "-print0" => {
                    wanted.prints = true;
                    Test::Print
                }
                "-prune" => Test::Prune,
                "-empty" => Test::Size(core::cmp::Ordering::Equal, 0, 1),
                "-name" | "-iname" | "-path" | "-size" | "-mtime" | "-newer" | "-type" | "-maxdepth" | "-mindepth" => {
                    let value = rest.next().map(|w| w.text).ok_or_else(|| format!("find: {option} what? {}", usage("find")))?;
                    let wrong = |like: &str| format!("find: {option} {value} isn't like {like}");
                    let (order, n) = signed(&value);
                    match option {
                        "-name" | "-iname" => Test::Name(value),
                        "-path" => Test::Path(value),
                        "-size" => {
                            let (digits, unit) = [('c', 1), ('k', 1 << 10), ('M', 1 << 20), ('G', 1 << 30)].iter().find_map(|(c, unit)| n.strip_suffix(*c).map(|d| (d, *unit))).unwrap_or((n, 512));
                            Test::Size(order, digits.parse().map_err(|_| wrong("+100k"))?, unit)
                        }
                        "-mtime" => Test::Days(order, n.parse().map_err(|_| wrong("-7"))?, ctx.now(|w| w.now()).await),
                        "-newer" => Test::Newer(ctx.find(&ctx.whole(&value)).await?.entry.time),
                        "-type" if value == "f" || value == "d" => Test::Folder(value == "d"),
                        "-type" => return Err(wrong("f or d")),
                        _ => {
                            let n = value.parse().map_err(|_| wrong("2"))?;
                            if option == "-maxdepth" { wanted.deepest = Some(n) } else { wanted.least = n }
                            continue;
                        }
                    }
                }
                _ => return Err(format!("find: there is no {option}. {}", usage("find"))),
            };
            if core::mem::take(&mut not) {
                test = Test::Not(Box::new(test));
            }
            any.last_mut().ok_or("find")?.push(test);
        }
        // Options that go for all of it leave nothing behind.
        if not || any.len() > 1 && any.iter().any(Vec::is_empty) || depth > 0 && any[0].is_empty() {
            return Err("find: a test is missing beside !, -o or ( )".into());
        }
        Ok(Test::Any(any.into_iter().map(Test::All).collect()))
    })
}

async fn find(ctx: &Ctx, mut args: Args) -> Res<Input> {
    let mut wanted = Wanted::default();
    let is_test = |w: &Word| !w.quoted && w.text.len() > 1 && w.text.starts_with('-') || matches!(w.text.as_str(), "!" | "(");
    let first = args.words.iter().position(is_test).unwrap_or(args.words.len());
    let mut rest = args.words.split_off(first).into_iter().peekable();
    wanted.test = Some(tests(ctx, &mut rest, &mut wanted, 0).await?);
    let mut starts = starts(ctx, &args.words).await?;
    if args.words.is_empty() {
        // Its entries are named without it.
        starts.iter_mut().for_each(|f| f.entry.name.clear());
    }
    Ok(Find::on(ctx, starts, wanted))
}

async fn cd(ctx: &Ctx, mut args: Args) -> Res<Input> {
    args.options("")?;
    let target = ctx.whole(args.name().as_deref().unwrap_or("~"));
    // Every part, so that the prompt has the names as they are written on the card.
    let mut real = String::from("/");
    for part in target.split('/').filter(|p| !p.is_empty()) {
        let found = ctx.find(&path::join(&real, part)).await?;
        if !found.is_folder() {
            return Err(says(&found.path, &Fault::NotAFolder));
        }
        real = found.path;
    }
    *ctx.moved.borrow_mut() = Some(real);
    Ok(none())
}

/// The folder with the sticks.
const STICKS: &str = "/usb";

/// The folders of all storage besides the card: on sticks, and in the network.
async fn others(ctx: &Ctx) -> Vec<String> {
    let nets = crate::share::all(ctx).await.into_iter().map(|m| path::join(NET, &m.name));
    sticks(ctx).await.iter().map(|name| path::join(STICKS, name)).chain(nets).collect()
}

/// The names of volumes on sticks.
async fn sticks(ctx: &Ctx) -> Vec<String> {
    ctx.now(|w| w.volumes()).await.into_iter().map(|v| v.name).filter(|n| !n.is_empty()).collect()
}

async fn room(ctx: &Ctx, path: String) -> Res<String> {
    let p = path.clone();
    let room = ctx.world(move |w| w.room(&p)).await.map_err(|f| says(&path, &f))?;
    Ok(format!("{}{} free of {}", if room.about { "about " } else { "" }, text::size(room.free), text::size(room.all)))
}

async fn usb(ctx: &Ctx) -> Res<Input> {
    let ((devices, most), volumes) = ctx.now(|w| (w.devices(), w.volumes())).await;
    if devices.is_empty() && volumes.is_empty() {
        return Ok(say("Nothing is plugged in."));
    }
    let sum: u32 = devices.iter().map(|d| d.milliamperes).sum();
    let mut lines: Vec<String> = devices.into_iter().map(|d| {
        let takes = if d.milliamperes > 0 { format!(", up to {} mA", d.milliamperes) } else { String::new() };
        format!("{}: {}{takes}", if d.name.is_empty() { "(without a name)" } else { &d.name }, d.speed)
    }).collect();
    if sum > most {
        lines.push(format!("Together they may take {sum} mA, the sockets deliver {most} mA: use a hub with a power supply."));
    }
    lines.extend(volumes.into_iter().map(|v| {
        let place = if v.name.is_empty() { v.device } else { path::shown(&path::join(STICKS, &v.name)) };
        let why = if v.why.is_empty() { v.why } else { format!(": {}", v.why) };
        format!("{place}  {} {}{why}", text::size(v.bytes), v.kind)
    }));
    Ok(say_all(lines))
}

async fn eject(ctx: &Ctx, name: Option<String>) -> Res<Input> {
    let name = match name {
        // As it is, or as a path.
        Some(name) => path::name(name.trim_end_matches('/')).into(),
        None => match &sticks(ctx).await[..] {
            [] => return Err("eject: no stick is plugged in".into()),
            [one] => one.clone(),
            several => return Err(format!("eject: which one? {}", several.join(", "))),
        },
    };
    let n = name.clone();
    let names = ctx.world(move |w| w.eject(&n)).await.map_err(|f| format!("{name}: {f}"))?;
    if names.iter().any(|n| path::inside(&ctx.folder, &path::join(STICKS, n)).is_some()) {
        *ctx.moved.borrow_mut() = Some("/".into());
    }
    Ok(say(format!("{} can be pulled out", names.join(" and "))))
}

/// What apps may do. The first time each of them asks by itself.
async fn allow(ctx: &Ctx, words: &[&str]) -> Res<Input> {
    let usage = || Err(format!("allow: {}", usage("allow")));
    let (app, what, said) = match *words {
        [] => ("", None, ""),
        [app, said] => (app, None, said),
        [app, what, said] => match Use::ALL.into_iter().find(|u| u.word() == what) {
            Some(what) => (app, Some(what), said),
            None => return usage(),
        },
        _ => return usage(),
    };
    if !words.is_empty() {
        let may = match said {
            "yes" => Some(true),
            "no" => Some(false),
            "ask" => None,
            _ => return usage(),
        };
        let name = String::from(app);
        let done = ctx.now(move |w| {
            let passes = &mut w.door().passes;
            // Without a word all that it wants.
            let all: Vec<Use> = passes.rows().filter(|(a, u, _)| path::same(&a.app, &name) && what.is_none_or(|w| w == *u)).map(|r| r.1).collect();
            if all.is_empty() { Err(Unsaid::Nobody) } else { all.into_iter().try_for_each(|u| passes.say(&name, u, may)) }
        });
        match done.await {
            Ok(()) => {}
            Err(Unsaid::Nobody) => return Err(format!("allow: there is no app {app} that wants to do {}. allow shows them", what.map_or("anything", |_| "this"))),
            Err(Unsaid::Unseen) => return Err(format!("allow: {app} is by others and hasn't run yet: start it, then it asks")),
        }
    }
    let all = ctx.now(|w| w.door().passes.rows().map(|(a, what, may)| (a.app.clone(), what, may)).collect::<Vec<_>>()).await;
    if all.is_empty() {
        return Ok(say("No app wants the internet or your files."));
    }
    Ok(Fixed::of(all.into_iter().map(|(app, what, may)| {
        let may = match may {
            Some(true) => "yes",
            Some(false) => "no",
            None => "it asks the first time",
        };
        Thing::Row([text::span(Ink::Normal, format!("{app:<10}{:<10}", what.word())), text::span(Ink::Dim, may)].into(), None)
    })))
}

/// The stick, the share or machine that a path belongs to, `None`: the card. Nothing can be renamed from one to the other.
async fn place(ctx: &Ctx, path: &str) -> Option<String> {
    for all in [STICKS, NET] {
        if let Some(rest) = path::inside(path, all) {
            return Some(path::join(all, rest.split('/').next().unwrap_or("")).to_lowercase());
        }
    }
    machine(ctx, path).await
}

async fn machine(ctx: &Ctx, path: &str) -> Option<String> {
    let folder = ctx.now(|w| w.guest()).await?.folder;
    path::inside(path, &folder).is_some().then_some(folder)
}

/// Files and bytes that were copied.
#[derive(Default)]
pub(crate) struct Done {
    pub files: usize,
    pub bytes: u64,
    pub told: u64,
    /// Replaces whatever is there.
    pub all: bool,
    /// Reads what was written before the original goes.
    pub check: bool,
}

const PIECE: usize = 16 * 1024;
/// Of files that are copied: the longest that a card writes in one command. Each one costs it 2 ms beside its data.
const LARGE: usize = 256 * 1024;
/// To a share: each piece is a way there and back, however long. What comes from one is on its way before it is asked for.
const FAR: usize = 512 * 1024;

pub(crate) fn piece(to: &str) -> usize {
    if path::inside(to, NET).is_some() { FAR } else { LARGE }
}
/// So many bytes until it tells how far it is.
const TELL: u64 = 256 * 1024;

async fn copy(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    let moves = args.command == "mv";
    let sure = args.options(if moves { "fv" } else { "rRfpav" })?.contains('f') || ctx.sure;
    let Some(to) = args.words.pop() else { return Err(format!("{}: what and where to? {}", args.command, args.usage())) };
    let mut from = files(ctx, &args.words).await?;
    from.extend(piped(args.command, input).await?);
    if from.is_empty() {
        return Err(format!("{}: where to? {}", args.command, args.usage()));
    }
    let whole = ctx.whole(&to.text);
    let target = ctx.look(&whole).await?;
    let folder = target.as_ref().filter(|t| t.is_folder()).map(|t| t.path.clone());
    if folder.is_none() && (from.len() > 1 || to.text.ends_with('/')) {
        return Err(says(&whole, if target.is_some() { &Fault::NotAFolder } else { &Fault::NotFound }));
    }
    let mut done = Done { all: sure, ..Done::default() };
    let several = from.len() > 1;
    let place_of_it = folder.clone().unwrap_or(whole.clone());
    for f in from {
        let mut to = folder.as_ref().map_or(whole.clone(), |t| path::join(t, path::name(&f.path)));
        let same = path::same(&f.path, &to);
        // Another way to write its own name.
        if moves && !several && path::same(&f.path, &whole) && f.path != whole {
            to = whole.clone();
        } else if same {
            return Err(format!("{}: is the same file", path::shown(&f.path)));
        } else if f.is_folder() && path::inside(&to, &f.path).is_some() {
            return Err(format!("{}: can't go into itself", path::shown(&f.path)));
        }
        let result = if moves { move_one(ctx, &f, &to, same, several, &mut done).await } else { copy_tree(ctx, &f, &to, several, &mut done).await.map(|_| ()) };
        if let Err(why) = result {
            if done.files > 0 {
                ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("{} done, then:", text::count(done.files, "file")))]));
            }
            return Err(why);
        }
    }
    // Whoever reads that it is done may pull the stick out.
    ctx.settle(&place_of_it).await?;
    Ok(if moves || ctx.sure { none() } else { say(text::count(done.files, "file")) })
}

/// What may be done with a path that something is to go to.
pub(crate) enum May {
    Keep,
    Make,
    Replace(Found),
}

/// Files that are there are only replaced if a person says so.
pub(crate) async fn may_replace(ctx: &Ctx, to: &str, several: bool, done: &mut Done) -> Res<May> {
    let Some(old) = ctx.look(to).await? else { return Ok(May::Make) };
    if old.is_folder() {
        return Err(says(&old.path, &Fault::Exists));
    }
    if !done.all && old.entry.kind != Kind::Value {
        let buttons: &[&str] = if several { &["Replace", "Keep", "All"] } else { &["Replace", "Keep"] };
        match ctx.ask(format!("{} is there already. Replace it?", path::shown(&old.path)), buttons).await {
            0 => (),
            1 => return Ok(May::Keep),
            _ => done.all = true,
        }
    }
    Ok(May::Replace(old))
}

async fn move_one(ctx: &Ctx, from: &Found, to: &str, same: bool, several: bool, done: &mut Done) -> Res<()> {
    if place(ctx, &from.path).await != place(ctx, to).await {
        // What a machine makes of a file may be something else.
        done.check = machine(ctx, &from.path).await.is_none() && machine(ctx, to).await.is_none();
        let kept = copy_tree(ctx, from, to, several, done).await?;
        // Nothing goes away that wasn't copied, and is there to stay.
        if kept == 0 {
            ctx.settle(to).await?;
            remove_tree(ctx, from).await?;
        }
        return Ok(());
    }
    if !same {
        match may_replace(ctx, to, several, done).await? {
            May::Keep => return Ok(()),
            May::Make => (),
            May::Replace(old) if !from.is_folder() && machine(ctx, to).await.is_none() => {
                ctx.replace(&from.path, &old.path).await?;
                done.files += 1;
                return Ok(());
            }
            May::Replace(old) => ctx.remove(&old.path).await?,
        }
    }
    ctx.rename(&from.path, to).await?;
    done.files += 1;
    Ok(())
}

/// How many files a person wanted to keep as they were.
async fn copy_tree(ctx: &Ctx, from: &Found, to: &str, several: bool, done: &mut Done) -> Res<usize> {
    let several = several || from.is_folder();
    let mut kept = 0;
    let mut walk = Walk::<(String, String)>::new();
    let mut next = Some((from.clone(), String::from(to)));
    loop {
        let (f, to) = match next.take() {
            Some(first) => first,
            None => match walk.next() {
                Some(Way::To((from, to), e)) => {
                    let to = path::join(to, &e.name);
                    (Found::new(path::join(from, &e.name), e), to)
                }
                Some(Way::Out(_)) => continue,
                None => return Ok(kept),
            },
        };
        if f.is_folder() {
            match ctx.look(&to).await? {
                Some(t) if !t.is_folder() => return Err(says(&to, &Fault::NotAFolder)),
                Some(_) => (),
                None => ctx.make_folder(&to).await.map_err(|e| says(&to, &e))?,
            }
            let inside = ctx.list(&f.path).await?;
            walk.enter((f.path, to), inside).map_err(|why| format!("cp: {why}"))?;
            continue;
        }
        match may_replace(ctx, &to, several, done).await? {
            May::Keep => kept += 1,
            May::Make => copy_file(ctx, &f.path, &to, false, done).await?,
            May::Replace(old) if old.entry.kind == Kind::Value => copy_value(ctx, &f.path, &old.path, done).await?,
            May::Replace(old) => copy_file(ctx, &f.path, &old.path, true, done).await?,
        }
    }
}

async fn copy_value(ctx: &Ctx, from: &str, to: &str, done: &mut Done) -> Res<()> {
    let data = ctx.read(from, 0, PIECE).await?;
    ctx.write(to, 0, data).await?;
    done.files += 1;
    Ok(())
}

/// `over`: a file that is there makes way.
pub(crate) async fn copy_file(ctx: &Ctx, from: &str, to: &str, over: bool, done: &mut Done) -> Res<()> {
    let mut writer = Writer::on(ctx, to, over).await;
    let result = copy_pieces(ctx, from, to, &mut writer, done).await;
    if result.is_err() {
        writer.give_up().await;
    }
    result
}

/// From this size on a file is too long for FAT32.
const LONG_FILE: u64 = 1 << 32;
/// So much of a file is copied before anybody asks how long it is: most are shorter.
const SHORT_FILE: u64 = 64 << 20;

/// Where files of any size can be: a USB disk with exFAT, also as the home, and the network. Not the card.
async fn takes_long(ctx: &Ctx, to: &str) -> bool {
    let to = to.trim_start_matches('/');
    let mut parts = to.split('/');
    let name = match parts.next().unwrap_or("").to_ascii_lowercase().as_str() {
        "net" => return true,
        "usb" => parts.next().map(String::from),
        _ => match ctx.now(|w| w.home()).await {
            Where::Disk(name) if crate::home::moves(to) => Some(name),
            _ => None,
        },
    };
    let volumes = ctx.now(|w| w.volumes()).await;
    name.is_some_and(|n| volumes.iter().any(|v| v.name.eq_ignore_ascii_case(&n) && v.kind == "exFAT"))
}

async fn copy_pieces(ctx: &Ctx, from: &str, to: &str, writer: &mut Writer, done: &mut Done) -> Res<()> {
    let mut at = 0;
    let mut asked = false;
    loop {
        let data = ctx.read(from, at, piece(to)).await?;
        let len = data.len() as u64;
        if len == 0 {
            break;
        }
        writer.write(data).await.map_err(|f| says(to, &f))?;
        at += len;
        done.bytes += len;
        // Else it would be told after 4 GB.
        if at >= SHORT_FILE && !core::mem::replace(&mut asked, true) && ctx.look(from).await?.is_some_and(|f| f.entry.size >= LONG_FILE) && !takes_long(ctx, to).await {
            return Err(format!("{} has 4 GB or more, and FAT32 has no room for such a file: only a disk with exFAT takes it", path::shown(from)));
        }
        if done.bytes >= done.told + TELL {
            done.told = done.bytes;
            ctx.status(format!("{}  {}", text::count(done.files, "file"), text::size(done.bytes)));
        }
    }
    if done.check && at > 0 {
        check(ctx, from, writer.path(), to).await?;
    }
    writer.finish().await.map_err(|f| says(to, &f))?;
    done.files += 1;
    Ok(())
}

/// Whether both are the same. `to`: what it will be called.
pub(crate) async fn check(ctx: &Ctx, from: &str, copy: &str, to: &str) -> Res<()> {
    // Else it may come from memory.
    ctx.settle(copy).await?;
    let (mut at, len) = (0, LARGE);
    loop {
        let (a, b) = (ctx.read(from, at, len).await?, ctx.read(copy, at, len).await?);
        if a != b {
            return Err(format!("{}: the copy isn't the same, nothing was moved", path::shown(to)));
        }
        if a.is_empty() {
            return Ok(());
        }
        at += a.len() as u64;
        ctx.status(format!("checked  {}", text::size(at)));
    }
}

/// Of the image of a hard disk: what an old file system needs, and what can be counted with 32 bits.
const HARD: core::ops::RangeInclusive<u64> = 256 << 10..=2000 << 20;

/// `20M`, `512k`, or bytes: in whole sectors.
fn disk_size(text: &str) -> Option<u64> {
    let (digits, unit) = match text.char_indices().last()? {
        (i, 'k' | 'K') => (&text[..i], 1 << 10),
        (i, 'm' | 'M') => (&text[..i], 1 << 20),
        (i, 'g' | 'G') => (&text[..i], 1 << 30),
        _ => (text, 1),
    };
    text::number(digits)?.checked_mul(unit).map(|n| n / 512 * 512).filter(|n| HARD.contains(n))
}

async fn unzip(ctx: &Ctx, mut args: Args) -> Res<Input> {
    let flags = args.flags("lod:")?;
    if args.words.is_empty() {
        return Err(format!("unzip: which file? {}", args.usage()));
    }
    let names = args.words.split_off(1).into_iter().map(|w| w.text).collect();
    let files = files(ctx, &args.words).await?;
    let [file] = &files[..] else { return Err("unzip: one .zip at a time".into()) };
    if file.is_folder() {
        return Err(says(&file.path, &Fault::IsAFolder));
    }
    if flags.iter().any(|f| f.0 == 'l') {
        return crate::unzip::list(ctx, file, names).await;
    }
    let to = ctx.whole(flags.iter().rfind(|f| f.0 == 'd').map_or("", |f| &f.1));
    crate::unzip::unzip(ctx, file, Unzip { names, to, sure: flags.iter().any(|f| f.0 == 'o') }).await
}

async fn hard_disk(ctx: &Ctx, mut args: Args) -> Res<Input> {
    let flags = args.flags("fs:d:r:")?;
    args.at_most(2)?;
    let value = |c: char| flags.iter().rfind(|f| f.0 == c).map(|f| &f.1[..]);
    let size = match value('s') {
        Some(word) => Some(disk_size(word).ok_or_else(|| format!("hdimage: how large, as 100M? {}", args.usage()))?),
        None => None,
    };
    let Some(from) = args.words.first() else { return Err(format!("hdimage: which folder or .zip? {}", args.usage())) };
    let from = ctx.find(&ctx.whole(&from.text)).await?;
    let to = args.words.get(1).map(|w| ctx.whole(&w.text));
    if to.as_ref().is_some_and(|to| !path::fits("*.img", to)) {
        return Err("hdimage: the name of the disk has to end in .img".into());
    }
    let wanted = HardDisk { to, size, dos: value('d').map(|p| ctx.whole(p)), run: value('r').map(String::from), sure: value('f').is_some() };
    crate::hdimage::hdimage(ctx, &from, wanted).await
}

async fn make_disk(ctx: &Ctx, mut args: Args) -> Res<Input> {
    let sure = args.options("f")?.contains('f') || ctx.sure;
    args.at_most(2)?;
    let Some(file) = args.words.first() else { return Err(format!("mkdisk: which name? {}", args.usage())) };
    let (to, word) = (ctx.whole(&file.text), args.words.get(1).map(|w| w.text.clone()));
    // The whole of it, or only its size: then it is full of zeros.
    let (size, mut data) = if to.to_lowercase().ends_with(".hdf") {
        let size = word.as_deref().and_then(disk_size).ok_or_else(|| format!("mkdisk: how large, 256k to 2000M? {}", args.usage()))?;
        (size, Vec::new())
    } else {
        let (p, name) = (to.clone(), word);
        let data = ctx.now(move |w| w.blank_disk(&p, name.as_deref())).await.ok_or_else(|| format!("mkdisk: d64, adf or hdf? {}", args.usage()))?;
        (data.len() as u64, data)
    };
    let (to, over) = match may_replace(ctx, &to, false, &mut Done { all: sure, ..Done::default() }).await? {
        May::Keep => return Ok(none()),
        May::Make => (to, false),
        May::Replace(old) => (old.path, true),
    };
    let p = to.clone();
    let free = ctx.world(move |w| w.room(path::parent(&p))).await.map_err(|f| says(&to, &f))?.free;
    if free < size {
        return Err(format!("{}: needs {}, there is room for {}", path::shown(&to), text::size(size), text::size(free)));
    }
    let mut writer = Writer::on(ctx, &to, over).await;
    let result = async {
        let mut left = size;
        while left > 0 {
            let len = left.min(PIECE as u64) as usize;
            let piece = if data.is_empty() { vec![0; len] } else { data.drain(..len).collect() };
            writer.write(piece).await?;
            left -= len as u64;
            if left.is_multiple_of(TELL) {
                ctx.status(format!("{} of {}", text::size(size - left), text::size(size)));
            }
        }
        writer.finish().await
    }
    .await;
    if result.is_err() {
        writer.give_up().await;
    }
    result.map_err(|f| says(&to, &f))?;
    Ok(if ctx.sure { none() } else { say(format!("{}, {}", path::name(&to), text::size(size))) })
}

async fn rm(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    let options = args.options("rRfv")?.replace('R', "r");
    let mut all = Vec::new();
    for w in &args.words {
        match files(ctx, core::slice::from_ref(w)).await {
            Ok(some) => all.extend(some),
            // What isn't there needs no removing.
            Err(why) if options.contains('f') && why != TOO_MANY && (path::is_pattern(&w.text) || ctx.look(&ctx.whole(&w.text)).await?.is_none()) => (),
            Err(why) => return Err(why),
        }
        few(&all)?;
    }
    all.extend(piped("rm", input).await?);
    let Some(first) = all.first() else {
        return if options.contains('f') { Ok(none()) } else { Err(format!("rm: what? {}", args.usage())) };
    };
    if let Some(f) = all.iter().find(|f| f.path == "/") {
        return Err(says(&f.path, &Fault::ReadOnly));
    }
    if let Some(f) = all.iter().find(|f| f.is_folder() && !options.contains('r')) {
        return Err(format!("{}: is a folder. rm -r removes it and all in it", path::shown(&f.path)));
    }
    if !options.contains('f') && !ctx.sure {
        let question = match &all[..] {
            [f] if f.is_folder() => format!("Remove the folder {} and all in it?", first.entry.name),
            [f] => format!("Remove {}?", f.entry.name),
            _ if all.iter().any(Found::is_folder) => format!("Remove these {}, folders with all in them?", all.len()),
            _ => format!("Remove these {} files?", all.len()),
        };
        if ctx.ask(question, ERASE).await != 0 {
            return Ok(none());
        }
    }
    let mut n = 0;
    for f in &all {
        n += remove_tree(ctx, f).await?;
        if f.is_folder() && path::inside(&ctx.folder, &f.path).is_some() {
            *ctx.moved.borrow_mut() = Some(path::parent(&f.path).into());
        }
    }
    Ok(if ctx.sure { none() } else { say(format!("{n} removed")) })
}

/// How many files and folders it were.
async fn remove_tree(ctx: &Ctx, f: &Found) -> Res<usize> {
    let mut walk = Walk::<String>::new();
    let mut next = Some((f.path.clone(), f.is_folder()));
    let mut n = 0usize;
    loop {
        let (path, full) = match next.take() {
            Some(first) => first,
            None => match walk.next() {
                Some(Way::To(folder, e)) => (path::join(folder, &e.name), e.kind == Kind::Folder),
                // It is empty now.
                Some(Way::Out(folder)) => (folder, false),
                None => return Ok(n),
            },
        };
        if full {
            let inside = ctx.list(&path).await?;
            walk.enter(path, inside).map_err(|why| format!("rm: {why}"))?;
            continue;
        }
        ctx.remove(&path).await?;
        n += 1;
        if n.is_multiple_of(20) {
            ctx.status(format!("{n} removed"));
        }
    }
}

/// Games and states in these folders whose names begin like this; with `deep` in their folders, too, whether they are there or not.
/// A whole name counts alone.
async fn beginning(ctx: &Ctx, mut folders: Vec<String>, start: &str, deep: bool) -> Res<Vec<Found>> {
    let mut games = Vec::new();
    let mut looked = 0;
    while let Some(folder) = folders.pop().filter(|_| looked < 1000) {
        looked += 1;
        let entries = match ctx.list(&folder).await {
            Err(_) if deep => continue,
            entries => entries?,
        };
        for e in entries {
            match e.kind {
                Kind::Folder if deep && folders.len() < 1000 => folders.push(path::join(&folder, &e.name)),
                Kind::Game | Kind::State if games.len() < MOST_FILES && path::behind(&e.name, start).is_some() => games.push(Found::new(path::join(&folder, &e.name), e)),
                _ => {}
            }
        }
    }
    let stem = |f: &Found| f.entry.name.rsplit_once('.').map_or(f.entry.name.as_str(), |(stem, _)| stem).chars().count() == start.chars().count();
    if games.len() > 1 && let Some(i) = games.iter().position(stem) {
        games = Vec::from([games.swap_remove(i)]);
    }
    Ok(games)
}

async fn start(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    args.options("")?;
    let is_game = |k: Kind| matches!(k, Kind::Game | Kind::State);
    let found = match args.name() {
        None => piped("run", input).await?.into_iter().find(|f| is_game(f.entry.kind)).ok_or_else(|| format!("run: what? {}", args.usage()))?,
        Some(name) => {
            let whole = ctx.whole(&name);
            match ctx.look(&whole).await? {
                // The folder of a machine may have the name of its app.
                Some(f) if is_game(f.entry.kind) || name.contains('/') => f,
                other => {
                    // The start of a name is enough if only one has it: here, or else an app or anywhere below the games, songs and pictures, on the card before the sticks and shares.
                    let start = path::name(&whole);
                    let mut games = beginning(ctx, vec![path::parent(&whole).into()], start, false).await?;
                    if games.is_empty() && !name.contains('/') {
                        games = beginning(ctx, vec![APPS.into()], start, false).await.unwrap_or_default();
                        if !games.iter().any(|g| path::same(&g.entry.name, start)) {
                            games.extend(beginning(ctx, GAMES.map(String::from).into(), start, true).await?);
                            if games.is_empty() {
                                let on = |other: &String| GAMES.map(|folder| format!("{other}{folder}"));
                                games = beginning(ctx, others(ctx).await.iter().flat_map(on).collect(), start, true).await?;
                            }
                        } else {
                            games.retain(|g| path::same(&g.entry.name, start));
                        }
                    }
                    match games.len() {
                        0 if other.is_none() && !name.contains('/') => return Err(format!("run: no game, app, song or picture begins with {name}")),
                        0 => other.ok_or_else(|| says(&whole, &Fault::NotFound))?,
                        1 => games.remove(0),
                        n => return Err(format!("{name}: {n} names start like this")),
                    }
                }
            }
        }
    };
    // The file of an app: the system knows whether it is one that it can start.
    let is_app = found.entry.kind == Kind::File && found.path.to_ascii_lowercase().ends_with(".app");
    if !is_game(found.entry.kind) && !is_app {
        return Err(format!("{}: isn't a game, a song, a picture or a state", path::shown(&found.path)));
    }
    launch(ctx, found).await
}

/// A game or a state, in front of everything.
async fn launch(ctx: &Ctx, found: Found) -> Res<Input> {
    let old = ctx.now(|w| w.guest_picture()).await;
    let p = found.path.clone();
    ctx.port.borrow_mut().leaving = true;
    let started = ctx.world(move |w| w.start(&p)).await;
    if started.is_err() {
        ctx.port.borrow_mut().leaving = false;
    }
    started.map_err(|f| says(&found.path, &f))?;
    let (id, title) = ctx.now(|w| w.guest()).await.map_or((None, found.entry.name), |g| (Some(g.id), g.title));
    ctx.out(Out::Started { id, title, path: Some(found.path), old });
    Ok(none())
}

/// The open game that is meant: by its folder, its number, its whole name, or the start of it if that is enough.
async fn opened(ctx: &Ctx, command: &str, typed: &str) -> Res<Open> {
    let mut open = ctx.now(|w| w.opened()).await;
    let whole = ctx.whole(typed);
    // The folder first: two may have the same title.
    let folder = |o: &Open| path::same(&o.folder, &whole) || path::same(path::name(&o.folder), typed);
    let title = |o: &Open| path::same(&o.title, typed);
    let number = |o: &Open| typed.parse() == Ok(o.id);
    if let Some(i) = open.iter().position(folder).or_else(|| open.iter().position(title)).or_else(|| open.iter().position(number)) {
        return Ok(open.swap_remove(i));
    }
    open.retain(|o| path::behind(path::name(&o.folder), typed).is_some());
    match open.len() {
        0 => Err(format!("{command}: {typed} isn't open")),
        1 => Ok(open.remove(0)),
        n => Err(format!("{typed}: {n} open ones start like this")),
    }
}

/// `save` and `load`: the places for states of an open game.
async fn places(ctx: &Ctx, mut args: Args) -> Res<Input> {
    const PLACES: u8 = 8;
    args.options("")?;
    let command = args.command;
    let loads = command == "load";
    let place = match args.words.first().map(|w| w.text.to_lowercase()) {
        Some(p) if loads && (p == "last" || p == "before") => Some(p),
        Some(p) => match p.parse::<u8>() {
            Ok(n) if (1..=PLACES).contains(&n) => Some(format!("{n}")),
            Ok(_) => return Err(format!("{command}: a place from 1 to {PLACES}")),
            // Only the name of a game: what there is of it.
            Err(_) => None,
        },
        None => None,
    };
    if place.is_some() {
        args.words.remove(0);
    }
    let game = match args.name() {
        Some(name) => opened(ctx, command, &name).await?,
        None => ctx.now(|w| w.opened()).await.into_iter().next().ok_or_else(|| format!("{command}: nothing is open. run starts a game"))?,
    };
    let (title, folder) = (game.title, path::join(&game.folder, "states"));
    let Some(place) = place else {
        let all = ctx.list(&folder).await?;
        if all.is_empty() {
            return Ok(say(format!("{title} has no states yet. save 1 keeps one")));
        }
        let mut listed = Listed::default();
        listed.add(&folder, all).map_err(|why| format!("{command}: {why}"))?;
        return Ok(listed.on());
    };
    if loads {
        let state = ctx.look(&path::join(&folder, &place)).await?;
        let state = state.ok_or_else(|| if place.len() == 1 { format!("load: place {place} of {title} is empty") } else { format!("load: {title} has no such state yet") })?;
        return launch(ctx, state).await;
    }
    let (id, n) = (game.id, place.parse().unwrap_or(1));
    if let Err(why) = ctx.world(move |w| w.save(id, n)).await {
        let why = match (why, ctx.now(|w| w.home()).await) {
            (_, Where::Gone(disk)) => format!("Beam's home, the disk {disk}, was pulled out"),
            (Fault::Full, Where::Disk(disk)) => format!("the disk {disk} is full"),
            (why, _) => format!("{why}"),
        };
        return Err(format!("save: {title} isn't saved: {why}"));
    }
    Ok(say(format!("{title} is saved in place {place}. load {place} goes back to it")))
}

async fn go(ctx: &Ctx, name: Option<String>) -> Res<Input> {
    let wanted = match name {
        Some(name) => Some(opened(ctx, "go", &name).await?),
        // Without one in front the one used last is meant.
        None => ctx.now(|w| w.opened()).await.into_iter().next().filter(|o| !o.front),
    };
    let old = ctx.now(|w| w.guest_picture()).await;
    ctx.port.borrow_mut().leaving = true;
    let gone = match wanted.filter(|o| !o.front) {
        None => ctx.now(|w| w.go_on()).await.map_err(|_| String::from("go: nothing is frozen")),
        Some(open) => {
            let id = open.id;
            let gone = ctx.world(move |w| w.bring(id)).await.map_err(|f| format!("{}: {f}", open.title));
            if gone.is_ok() {
                ctx.out(Out::Started { id: Some(id), title: open.title, path: None, old });
            }
            gone
        }
    };
    ctx.port.borrow_mut().leaving = gone.is_ok();
    gone.map(|()| none())
}

/// All files in these, folders with those in them.
async fn below(ctx: &Ctx, starts: Vec<Found>) -> Res<Vec<Found>> {
    let mut all = Vec::new();
    let mut find = Find::on(ctx, starts, Wanted { test: Some(Test::Folder(false)), ..Wanted::default() });
    while let Some(streams::Batch::Things(things)) = find.next().await? {
        all.extend(things.into_iter().filter_map(|t| if let Thing::Entry(f) = t { Some(f) } else { None }));
        few(&all)?;
    }
    Ok(all)
}

async fn grep(ctx: &Ctx, flags: Vec<(char, String)>, mut args: Args, input: Option<Input>, last: bool) -> Res<Input> {
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let number = |c: char| match flags.iter().rev().find(|f| f.0 == c) {
        None => Ok(None),
        Some((_, n)) => n.parse::<usize>().map(Some).map_err(|_| format!("grep: -{c} {n} isn't a number")),
    };
    let mut patterns: Vec<String> = flags.iter().filter(|f| f.0 == 'e').map(|f| f.1.clone()).collect();
    if patterns.is_empty() {
        if args.words.is_empty() {
            return Err(format!("grep: which text? {}", args.usage()));
        }
        patterns.push(args.words.remove(0).text);
    }
    let mut finds = Vec::new();
    for p in patterns.iter().flat_map(|p| p.split('\n')) {
        finds.push(if has('F') { Regex::text(p, has('i')) } else { Regex::new(p, has('E'), has('i')).map_err(|why| format!("grep: {why}"))? });
    }
    let whole = has('r') || has('R');
    if whole && args.words.is_empty() {
        args.words.push(Word { text: ".".into(), quoted: true });
    }
    // What a pattern has found may be a folder: there is no text in it.
    let pattern = args.words.len() > 1 || args.words.iter().any(|w| !w.quoted && path::is_pattern(&w.text));
    let mut named = if args.words.is_empty() { Vec::new() } else { starts(ctx, &args.words).await? };
    let several = named.len() > 1;
    if whole {
        named = below(ctx, named).await?;
    } else if pattern {
        named.retain(|f| !f.is_folder());
    } else if let Some(f) = named.iter().find(|f| f.is_folder()) {
        return Err(says(&f.path, &Fault::IsAFolder));
    }
    let input = match input {
        _ if !named.is_empty() || !args.words.is_empty() => None,
        Some(input) => Some(input),
        None => return Err(format!("grep: which file? {}", args.usage())),
    };
    let around = number('C')?.unwrap_or(0);
    let how = How {
        finds, without: has('v'), word: has('w'), line: has('x'), numbers: has('n'), count: has('c'), only: has('o'), most: number('m')?,
        names: if has('l') || has('q') { Some(true) } else { has('L').then_some(false) },
        named: has('H') || (several || whole) && !has('h'),
        before: number('B')?.unwrap_or(around).min(MOST_AROUND), behind: number('A')?.unwrap_or(around).min(MOST_AROUND),
    };
    let mut hits = Grep::on(ctx, input, named, how, last);
    if has('q') {
        if hits.next().await?.is_some() {
            ctx.code(0);
        }
        return Ok(none());
    }
    Ok(hits)
}

async fn sed(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    // -i in place; an ending behind it would be the copy of the old one.
    let flags = args.flags("nErsie:f:")?;
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let mut script = String::new();
    for (c, value) in flags.iter().filter(|f| matches!(f.0, 'e' | 'f')) {
        let more = if *c == 'e' { value.clone() } else { small_text(ctx, "sed", value).await? };
        script += &(more + "\n");
    }
    if script.is_empty() {
        if args.words.is_empty() {
            return Err(format!("sed: what is to be done? {}", args.usage()));
        }
        script = args.words.remove(0).text;
    }
    let extended = has('E') || has('r');
    if !has('i') {
        return Sed::on(ctx, read_from(ctx, &args, input).await?, &script, has('n'), extended);
    }
    let files = files(ctx, &args.words).await?;
    if files.is_empty() {
        return Err(format!("sed: -i which file? {}", args.usage()));
    }
    for f in files {
        // It is read to its end before the new one takes its place.
        let reads = core::mem::take(&mut ctx.port.borrow_mut().reads);
        let new = async {
            let new = Sed::on(ctx, Files::of(ctx, vec![f.clone()])?, &script, has('n'), extended)?;
            ctx.port.borrow_mut().reads.clear();
            streams::store(ctx, new, &f.path, false).await
        };
        let done = new.await;
        ctx.port.borrow_mut().reads = reads;
        done?;
    }
    Ok(none())
}

async fn awk(ctx: &Ctx, mut args: Args, input: Option<Input>) -> Res<Input> {
    // Options only stand in front: behind the program everything is its own.
    let mut words = core::mem::take(&mut args.words);
    let n = words.iter().scan(false, |value, w| {
        let is = *value || !w.quoted && w.text.len() > 1 && w.text.starts_with('-');
        *value = !*value && matches!(w.text.as_str(), "-F" | "-v" | "-f");
        Some(is)
    }).take_while(|is| *is).count();
    let mut rest = words.split_off(n);
    args.words = words;
    let (mut values, mut program) = (Vec::new(), String::new());
    for (c, value) in args.flags("F:v:f:")? {
        match c {
            'F' => values.push(("FS".into(), if value == "t" { "\t".into() } else { value })),
            'v' => {
                let (name, value) = value.split_once('=').ok_or("awk: -v is like -v x=5")?;
                values.push((name.into(), value.into()));
            }
            _ => program += &(small_text(ctx, "awk", &value).await? + "\n"),
        }
    }
    if program.is_empty() {
        if rest.is_empty() {
            return Err(format!("awk: what is to be done? {}", args.usage()));
        }
        program = rest.remove(0).text;
    }
    let program = crate::awk::parse(&program)?;
    let mut sources = Vec::new();
    let mut input = input;
    for w in &rest {
        if let Some((name, value)) = w.text.split_once('=').filter(|(name, _)| crate::syntax::is_name(name)) {
            sources.push(Source::Set(name.into(), value.into()));
        } else if w.text == "-" && let Some(input) = input.take() {
            sources.push(Source::File("-".into(), input));
        } else {
            for f in starts(ctx, core::slice::from_ref(w)).await? {
                sources.push(Source::File(f.entry.name.clone(), Files::of(ctx, vec![f])?));
            }
        }
    }
    if !sources.iter().any(|s| matches!(s, Source::File(..))) && let Some(input) = input {
        sources.push(Source::File(String::new(), input));
    }
    let ctx = ctx.clone();
    Ok(more::made(|mouth| crate::awk::run(ctx, program, sources, values, mouth)))
}

/// A script for `sed` or `awk` out of a file.
async fn small_text(ctx: &Ctx, command: &str, name: &str) -> Res<String> {
    let found = ctx.find(&ctx.whole(name)).await?;
    let (mut bytes, mut input) = (Vec::new(), Files::of(ctx, vec![found])?);
    while let Some(batch) = input.next().await? {
        bytes.extend(batch.bytes());
        if bytes.len() > crate::syntax::LARGEST {
            return Err(format!("{command}: {name} is too large for a script"));
        }
    }
    Ok(text::decode(&bytes))
}

/// A setting as it is: with a slider, or its word and the others.
fn shown(name: &str, now: Setting) -> Thing {
    let Some(word) = now.words.get((now.value - now.min) as usize) else { return Thing::Setting(name.into(), now.value) };
    let others: Vec<_> = now.words.iter().filter(|w| *w != word).copied().collect();
    Thing::Row(text::line(Ink::Normal, format!("{name} {word} ({})", others.join(", "))), None)
}

fn setting_name(all: &'static [&'static str], typed: &str) -> Option<&'static str> {
    all.iter().copied().find(|s| path::same(s, typed))
}

/// With the first letter of a button or the arrows and Enter: they are where they are on both.
async fn ask_keyboard(ctx: &Ctx) -> Res<Input> {
    ctx.port.borrow_mut().optional = true;
    let which = ctx.ask("Which keyboard do you have?".into(), &["German", "US"]).await;
    ctx.port.borrow_mut().optional = false;
    ctx.now(move |w| w.set("keyboard", 1 + which as i32)).await.map_err(|f| format!("keyboard: {f}"))?;
    Ok(say(if which == 0 { "A German one. keyboard 2 makes it a US one." } else { "A US one. keyboard 1 makes it a German one." }))
}

async fn setting(ctx: &Ctx, name: &'static str, words: &[Word]) -> Res<Input> {
    if name == "keyboard" && matches!(words, [one] if one.text == "ask") {
        return ask_keyboard(ctx).await;
    }
    let (now, outputs) = ctx.now(move |w| (w.setting(name), w.outputs())).await;
    let now: Setting = now.ok_or_else(|| match outputs {
        (true, false) => format!("{name}: only for a display over HDMI, and this picture is for a CRT"),
        _ => format!("{name}: can't be set now"),
    })?;
    let words: Vec<&str> = words.iter().map(|w| w.text.as_str()).skip_while(|w| *w == "=").collect();
    let value = match words[..] {
        [] => return Ok(Fixed::of([shown(name, now)])),
        [one] => one,
        _ => return Err(format!("{name}: one value is enough")),
    };
    let word = now.words.iter().position(|w| w.eq_ignore_ascii_case(value)).map(|i| now.min + i as i32);
    let value = match value {
        _ if !now.words.is_empty() => word,
        "on" if (now.min, now.max) == (0, 1) => Some(1),
        "off" if (now.min, now.max) == (0, 1) => Some(0),
        v => match v.strip_prefix('-') {
            Some(v) => text::number(v).and_then(|n| i32::try_from(n).ok()).map(|n| -n),
            None => text::number(v).and_then(|n| i32::try_from(n).ok()),
        },
    };
    let value = value.filter(|v| (now.min..=now.max).contains(v)).ok_or_else(|| match now.words {
        [] => format!("{name}: goes from {} to {}", now.min, now.max),
        words => format!("{name} is {}", words.join(" or ")),
    })?;
    ctx.now(move |w| w.set(name, value)).await.map_err(|f| format!("{name}: {f}"))?;
    Ok(none())
}

/// The size of the letters by what comes of it. Whether 80 fit is up to the picture, so it tells how many there are.
async fn columns(ctx: &Ctx, args: Args) -> Res<Input> {
    const LETTERS: &str = "letters";
    let now = ctx.now(|w| w.setting(LETTERS)).await.ok_or("columns: can't be set now")?;
    let large = match args.words.first().map(|w| w.text.as_str()) {
        None => now.value == 2,
        Some(n @ ("40" | "80")) => {
            let value = if n == "40" { 2 } else { 1 };
            ctx.now(move |w| w.set(LETTERS, value)).await.map_err(|f| format!("columns: {f}"))?;
            // The screen takes them in the next turn.
            for _ in 0..3 {
                pause().await;
            }
            value == 2
        }
        Some(_) => return Err(format!("columns: 40 or 80. {}", args.usage())),
    };
    let there = ctx.port.borrow().screen;
    Ok(match (large, there) {
        (false, ..80) => say(format!("{there}: this picture has no room for 80")),
        (true, ..40) => say(format!("{there}: this picture has no room for 40")),
        _ if args.words.is_empty() => say(format!("{there}")),
        _ => none(),
    })
}

async fn set(ctx: &Ctx, mut args: Args) -> Res<Input> {
    if args.words.is_empty() {
        let all = ctx.now(|w| w.settings().iter().filter_map(|s| w.setting(s).map(|v| shown(s, v))).collect::<Vec<_>>()).await;
        return Ok(Fixed::of(all));
    }
    let first = args.words.remove(0).text;
    let typed = first.clone();
    let name = ctx.now(move |w| setting_name(w.settings(), &typed)).await;
    setting(ctx, name.ok_or_else(|| format!("{first}: no such setting. set shows them all"))?, &args.words).await
}

/// A new value for a setting.
pub async fn change(ctx: &Ctx, name: &'static str, value: &str) -> Res<()> {
    setting(ctx, name, &[Word { text: value.into(), quoted: true }]).await.map(|_| ())
}

pub async fn assign(ctx: &Ctx, name: &str, value: &str) -> Res<()> {
    let typed = String::from(name);
    if let Some(name) = ctx.now(move |w| setting_name(w.settings(), &typed)).await {
        return change(ctx, name, value).await;
    }
    let found = ctx.find(&ctx.whole(name)).await?;
    if found.entry.kind != Kind::Value {
        return Err(format!("{}: isn't a value. echo text > file writes a file", path::shown(&found.path)));
    }
    ctx.write(&found.path, 0, value.into()).await
}

/// `name`: a command, a group of them, a setting or something about the language.
async fn help(ctx: &Ctx, name: Option<&str>) -> Res<Input> {
    let row = |line: Line| Thing::Row(line, None);
    let list = |all: Vec<&(&'static str, &'static str, &'static str)>| {
        let width = all.iter().map(|c| c.0.len()).max().unwrap_or(0) + 1;
        Fixed::of(all.into_iter().map(|(name, _, what)| row(vec![text::span(Ink::Bright, format!("{name:width$}")), text::span(Ink::Normal, *what)])).collect::<Vec<_>>())
    };
    let Some(name) = name else { return Ok(Fixed::of(overview(ctx.columns).into_iter().map(row))) };
    if path::same(name, "all") {
        return Ok(list(COMMANDS.iter().collect()));
    }
    let known = COMMANDS.iter().chain(QUICK).find(|c| path::same(c.0, name));
    let grammar = GRAMMAR.iter().find(|g| g.0.split(' ').any(|n| path::same(n, name)));
    if known.is_some() || grammar.is_some() {
        let usage = known.map(|(_, usage, what)| [text::line(Ink::Bright, *usage), text::line(Ink::Normal, *what)]);
        let more = grammar.map_or(&[][..], |g| g.1).iter().map(|l| text::line(Ink::Normal, *l));
        return Ok(Fixed::of(usage.into_iter().flatten().chain(more).map(row)));
    }
    if let Some((_, names)) = GROUPS.iter().find(|g| path::same(g.0, name)) {
        let commands = names.iter().filter_map(|n| COMMANDS.iter().find(|c| c.0 == *n)).collect::<Vec<_>>();
        // The language has only pages.
        return Ok(if commands.is_empty() { say(format!("help and one of these: {}", names.join(", "))) } else { list(commands) });
    }
    let typed = String::from(name);
    let setting = ctx.now(move |w| setting_name(w.settings(), &typed).and_then(|n| Some((n, w.setting(n)?)))).await;
    let Some((name, Setting { min, max, words, .. })) = setting else { return Err(unknown(name)) };
    if let [first, ..] = words {
        return Ok(say_all([format!("{name} [{}]", words.join(", ")), format!("a setting. {name} alone says what it is; {name} {first} and {name} = {first} are the same")]));
    }
    Ok(say_all([format!("{name} [{min} to {max}]"), format!("a setting. {name} alone shows a slider; {name} {max} and {name} = {max} are the same")]))
}

/// All names on one page, and what else is good to know.
fn overview(columns: usize) -> Vec<Line> {
    const WIDTH: usize = 9;
    let mut all = Vec::new();
    for (group, names) in GROUPS {
        let mut line = vec![text::span(Ink::Dim, format!("{group:WIDTH$}"))];
        let mut at = WIDTH;
        for name in *names {
            if at + name.len() > columns && at > WIDTH {
                all.push(core::mem::replace(&mut line, vec![text::span(Ink::Dim, " ".repeat(WIDTH))]));
                at = WIDTH;
            }
            line.push(text::span(Ink::Bright, format!("{name} ")));
            at += name.len() + 1;
        }
        all.push(line);
    }
    all.push(vec![]);
    let more = [
        ("help ls", "tells more about ls; help files: a line for each; help all"),
        ("a | b", "b works on what a says"),
        ("a > file", "into a file, >> behind it"),
        ("a = 40", "changes a setting; /c64/video/border = 2 a value"),
        ("x=5", "remembers it, $x is its value"),
        ("Tab", "finishes a word; on an empty line it goes up to the answers"),
        ("Up", "lines from before; Shift+Up: answers"),
        ("F2", "the menu bar; right button, or OK held: for one thing"),
        ("Ctrl+C", "stops a command"),
    ];
    all.extend(more.iter().map(|(key, what)| vec![text::span(Ink::Bright, format!("{key:WIDTH$}")), text::span(Ink::Normal, *what)]));
    all
}

/// The line that does what choosing a thing means.
pub fn line_for(folder: &str, target: &Target) -> Option<String> {
    let (path, command) = match target {
        Target::Line(line) => return Some(line.clone()),
        Target::Path(path, kind) => match kind {
            // One that is open: `/open/Galaga`
            Kind::Folder if path::same(path::parent(path), "/open") => return Some(format!("go {}", parse::quote(path::name(path), false))),
            Kind::Folder => (path, "ls"),
            Kind::Game | Kind::State => (path, "run"),
            Kind::File => (path, if is_script(path::name(path)) { "run" } else { "cat" }),
            Kind::Value => return None,
        },
    };
    Some(format!("{command} {}", parse::quote(&path::typed(folder, path), false)))
}

/// As a listing for the line.
pub async fn named(ctx: &Ctx, names: &Names) -> Vec<Entry> {
    let all: Vec<String> = match names {
        Names::Dial => crate::dial::names(ctx).await,
        Names::Options => ctx.now(|w| w.options()).await.iter().map(|o| o.name.into()).collect(),
        Names::Values(of) => {
            let options = ctx.now(|w| w.options()).await;
            options.iter().find(|o| o.name.eq_ignore_ascii_case(of)).map_or(Vec::new(), |o| o.values.iter().map(|v| (*v).into()).collect())
        }
        Names::Words(of) => {
            let of = of.clone();
            ctx.now(move |w| setting_name(w.settings(), &of).and_then(|n| w.setting(n))).await.map_or(Vec::new(), |s| s.words.iter().map(|w| (*w).into()).collect())
        }
    };
    all.into_iter().map(|name| Entry { name, kind: Kind::Value, size: 0, time: 0 }).collect()
}

/// The card's own speed is 12 MB/s.
const BYTES_A_SECOND: u64 = 8_000_000;

async fn grow(ctx: &Ctx) -> Res<Input> {
    let plan = ctx.world(|w| w.growth()).await.map_err(|f| format!("grow: {f}"))?;
    let room = ctx.world(|w| w.room("/")).await.map_err(|f| format!("grow: {f}"))?;
    // Read, written, and both read again to compare them.
    let seconds = 20 + (4 * room.all.saturating_sub(room.free) + plan.fixed) / BYTES_A_SECOND;
    let time = if seconds < 100 { format!("{} seconds", seconds.next_multiple_of(10)) } else { format!("{} minutes", seconds.div_ceil(60)) };
    let before = plan.last.map_or(String::new(), |why| format!("Last time it came to nothing: {why}. "));
    let question = format!(
        "{before}The files have {} now, and would have {}. They are copied to a new partition and compared, about {time}. The device restarts for it, and once more. Nothing is lost if the power goes, but a copy of what matters to you, on a PC, is wise.",
        text::size(plan.now), text::size(plan.then),
    );
    if ctx.ask(question, GROW).await != 1 {
        return Ok(none());
    }
    ctx.world(|w| w.grow()).await.map_err(|f| format!("grow: {f}"))?;
    Ok(say("It restarts"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command is in one group, and nothing else but what `help` explains.
    #[test]
    fn groups() {
        let named = |n: &str| GROUPS.iter().flat_map(|g| g.1).filter(|m| **m == n).count();
        for (name, ..) in COMMANDS {
            assert_eq!(named(name), 1, "{name}");
        }
        for name in GROUPS.iter().flat_map(|g| g.1) {
            assert!(COMMANDS.iter().any(|c| c.0 == *name) || GRAMMAR.iter().any(|g| g.0.split(' ').any(|n| n == *name)), "{name}");
        }
    }
}
