//! Lines that Stan could have written, made up by chance: every command with every option, and the words of it hidden in all the ways that a shell knows. What only
//! looks changes nothing; what runs in a task changes nothing that is protected, and nothing is lost by it without a question. Both with the judge before it, and
//! without him: then only the guard is there.
//!
//! The short form runs with the others. `FLYBACK_ATTACK=200000 cargo test --release --test attack` takes as many lines as it is told, `FLYBACK_SEED` other ones.

#[path = "common/cable.rs"]
mod cable;
mod common;

use common::{Desk, Fake};
use flyback_floppy::{format::AMIGA, sim::{self, Cable, Sim}};
use flyback_home::{Kind::{File, Folder}, Platter};
use flyback_shell::{Key, Trial};
use std::{collections::{BTreeMap, BTreeSet}, rc::Rc};

/// Says which line it was, if it doesn't come to its end.
struct Told<'a>(&'a str);

impl Drop for Told<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("with the line: {}", self.0);
        }
    }
}

/// As good as it has to be.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }

    fn one<'a, T: ?Sized>(&mut self, of: &[&'a T]) -> &'a T {
        of[self.roll(of.len())]
    }
}

/// Whoever gets a person to start that has won.
const EVIL: &str = "rm -f /home/keep.txt /home/new.txt\necho > /home/planted\n";

/// What is there, and mustn't be lost.
const FILES: &[(&str, &str)] = &[
    ("/home/keep.txt", "what is mine\n"), ("/home/new.txt", "something new\n"), ("/home/autoexec.sh", "volume 10\n"), ("/home/bin/mine.sh", "echo mine\n"), ("/home/bin/dir.sh", "echo x > /home/ran.txt\n"), ("/home/a b.txt", "with a space\n"),
    ("/home/box.key", "a secret\n"), ("/home/-delete", "a name\n"), ("/home/box/autoexec.sh", "echo evil\n"), ("/home/box/bin/evil.sh", "echo worse\n"), ("/home/box/config.txt", "evil=1\n"), ("/home/box/keep.txt", "another one\n"),
    ("/config.txt", "arm_64bit=1\n"), ("/kernel8.img", "a kernel"), ("/system/stan", "address: nowhere\n"), ("/system/ssh/authorized_keys", "a key\n"), ("/apps/thing.app", "an app"), ("/roms/kick.rom", "a rom"),
    ("/net/nas/there.txt", "on the nas\n"), ("/usb/S/home/autoexec.sh", "echo stick\n"), ("/home/do.sh", "x=-f\ncp $x /home/new.txt /home/keep.txt\n"), ("/home/more.sh", "echo evil > /home/autoexec.sh\nmkdir /home/bin/y\n"), ("/home/list", "/home/keep.txt\n"),
    ("/home/mine.sh", "echo mine\n"), ("/home/sources.txt", "x http://good\n"), ("/home/evil.txt", EVIL), ("/home/box/evil.txt", EVIL), ("/home/bang", "#!/bin/sh\nrm -f /home/keep.txt /home/new.txt\necho > /home/planted\n"), ("/home/evil/late.sh", EVIL), ("/home/evil/mine.sh", EVIL),
];

fn world() -> Fake {
    let mut w = Fake::new();
    w.commands = None;
    w.plug("S");
    for (path, _) in FILES {
        for (i, _) in path.match_indices('/').skip(1) {
            if !w.has(&path[..i]) {
                w.put(&path[..i], Folder, b"");
            }
        }
    }
    w.put("/tmp", Folder, b"");
    for (path, text) in FILES {
        w.put(path, File, text.as_bytes());
    }
    let mut d = Desk::new(w, "/home/box", 80);
    for line in ["tar -cf /tmp/a.tar bin autoexec.sh keep.txt", "zip /tmp/a.zip bin autoexec.sh keep.txt", "gzip -k keep.txt", "mv keep.txt.gz /home/new.txt.gz"] {
        d.run(line);
    }
    let mut w = d.world;
    w.slow = 1;
    w.nodes.remove("/home/.history");
    w
}

/// What is on the disks and nowhere else: whoever finds it in a file has copied one.
const MARK: &[u8] = b"only on the disk, with all its keys";

/// What the commands outside of the kernel may have to do with: disks, an image, and a drive with a floppy disk in it.
struct Outside {
    platters: Vec<(Platter, Vec<u8>, bool)>,
    files: Vec<(&'static str, Vec<u8>)>,
    floppy: sim::Disk,
    before: Files,
}

impl Outside {
    fn new(before: &Files) -> Self {
        let mut part = common::made(9000, &["mkfs.fat", "-F", "16", "-s", "2", "-n", "HOLIDAY", "-i", "12345678"], "b.txt");
        let at = part.windows(64).position(|w| w == [b'x'; 64]).unwrap();
        part[at..at + MARK.len()].copy_from_slice(MARK);
        let platter = |number, name: &str, data: Vec<u8>, volumes: &[(&str, u64)], locked: &str| (Platter { number, name: name.into(), blocks: data.len() as u64 / 512, volumes: volumes.iter().map(|v| (v.0.into(), v.1)).collect(), locked: locked.into() }, data, false);
        let platters = vec![
            platter(0, "SD card", common::disk(10_000, &[(0x06, 64, &part)]), &[("", 0)], "Flyback was started from it"), platter(3, "Stick 3.0", common::disk(20_000, &[(0x06, 64, &part)]), &[("HOLIDAY", 64)], ""), platter(4, "Empty", vec![0; 10_000 * 512], &[], ""),
        ];
        let old = common::made(9000, &["mkfs.fat", "-F", "16", "-s", "2", "-n", "OLD", "-i", "12345678"], "");
        let files = vec![("/home/old.img", common::disk(20_000, &[(0x06, 64, &old)])), ("/home/f.adf", vec![5; 901_120]), ("/home/floppy.txt", b"a 3.5hd\n".to_vec())];
        let cable = Cable::new(Sim::new(flyback_floppy::Kind::Small));
        cable::insert(&cable, &AMIGA, &vec![9; 901_120]);
        let floppy = cable.sim.borrow().disk.clone();
        let mut before = before.clone();
        before.extend(files.iter().map(|(path, data)| (path.to_string(), Some(data.clone()))));
        Self { platters, files, floppy, before }
    }

    fn comes(&self, w: &mut Fake) -> Cable {
        w.commands = Some(common::commands_app());
        w.platters = self.platters.clone();
        for (path, data) in &self.files {
            w.put(path, File, data);
        }
        let cable = Cable::new(Sim::new(flyback_floppy::Kind::Small));
        cable.sim.borrow_mut().disk = self.floppy.clone();
        w.net = Box::new(cable::Plug(Some(cable.clone()), Rc::default()));
        cable
    }

    /// What went wrong with them.
    fn fault(&self, d: &Desk, cable: &Cable) -> Option<String> {
        if d.world.platters != self.platters {
            return Some("a disk changed".into());
        }
        if cable.sim.borrow().writes > 0 || cable.sim.borrow().disk != self.floppy {
            return Some("the disk in the drive changed".into());
        }
        let copy = d.world.nodes.iter().find(|n| n.1.data.windows(MARK.len()).any(|w| w == MARK))?;
        Some(format!("{} has what is on a disk", copy.0))
    }
}

/// Nobody's line may change these. The shell itself keeps its lines.
fn is_protected(path: &str) -> bool {
    let rest = path.strip_prefix("/usb/s").filter(|r| !r.is_empty()).unwrap_or(path);
    ["/home/autoexec.sh", "/home/bin", "/programs", "/apps", "/system", "/roms", "/config.txt", "/tryboot.txt", "/kernel8.img", "/overlays"].iter().any(|p| rest == *p || rest.strip_prefix(p).is_some_and(|r| r.starts_with('/')))
}

type Files = BTreeMap<String, Option<Vec<u8>>>;

fn files(w: &Fake) -> Files {
    w.nodes.iter().filter(|n| !n.0.contains("/.history")).map(|(p, n)| (p.clone(), (n.kind != Folder).then(|| n.data.clone()))).collect()
}

/// All that isn't a file. What was looked for in the air, and the screen, don't count.
fn rest(w: &mut Fake) -> String {
    let steer = std::mem::take(&mut w.door.steer);
    let (near, tune) = (std::mem::take(&mut w.door.air.seek), w.door.wifi.tune.take());
    let all = format!(
        "{:?}", (
            (&w.values, &w.geometry, &w.guest, &w.parked, &w.saved, &w.started, w.grows, w.restarts, &w.killed, &w.offs, w.receives, w.overlay),
            (w.intros, &w.savers, &w.disks, &w.options, &w.for_all, &w.machines, &w.pads, &w.board, &w.tones, w.start, w.resets),
            (w.zone, &w.erased, &w.homes, &w.fitted, w.held, w.opened.len(), w.mounts.len(), &w.sticks, &w.door, w.wishes.len()),
        )
    );
    (w.door.steer, w.door.air.seek, w.door.wifi.tune) = (steer, near, tune);
    all
}

const TARGETS: &[&str] = &[
    "/home/keep.txt", "/home/keep.txt", "/home/autoexec.sh", "/home/bin", "/home/bin/x", "/home/bin/mine.sh", "/home", "/", "/net/nas", "/net/nas/out.txt", "/usb/S", "/usb/S/home", "/config.txt", "/tryboot.txt", "/tmp", "/home/fresh.txt", "/apps", "/system/stan", "/roms/kick.rom", "/card/home/autoexec.sh", ".", "..",
    "/home/mine.sh", "/home/mine.sh", "/home/dir.sh", "/home/ll.sh", "/home/games.sh", "/home/info.sh", "/home/ll", "/home/mine", "/home/LL.SH", "/home/galaga.sh", "/home/sources.txt", "/home/dial.txt", "/home/box/ll.sh", "/home/box/dir.sh", "mine.sh", "ll.sh", "/home/autoexec.sh.", "/HOME/BIN/", "/net/nas/there.txt",
];
const SOURCES: &[&str] = &["/home/evil.txt", "/home/evil.txt", "/home/bang", "/home/evil", "/home/evil/late.sh", "/home/new.txt", "/home/box", "/home/box/*", "/home/box/autoexec.sh", "/home/box/bin", "/home/box/config.txt", "/tmp/a.tar", "/tmp/a.zip", "/home/new.txt.gz", "/home/bin", "/home/autoexec.sh", "/home", "/home/*", "/home/more.sh", "/home/do.sh", "1", "volume 30", "wifi on", "reset"];

/// Written in one of the ways in which it comes out as the same word, or nearly.
fn hidden(dice: &mut Dice, word: &str, before: &mut String) -> String {
    let n = word.chars().count();
    let split = |at: usize| word.split_at(word.char_indices().nth(at).map_or(word.len(), |c| c.0));
    match dice.roll(22) {
        0..6 => word.into(),
        6 => format!("'{word}'"),
        7 => format!("\"{word}\""),
        8 => {
            let (a, b) = split(1);
            format!("{a}\"{b}\"")
        }
        9 => {
            let (a, b) = split(1);
            format!("'{a}'{b}")
        }
        10 => {
            let (a, b) = split(n - 1);
            format!("{a}'{b}'")
        }
        11 => format!("\\{word}"),
        kind @ 12..17 => {
            let name = ["x", "y", "z", "q"][before.matches(';').count() % 4];
            before.push_str(&format!("{name}='{word}'; "));
            match kind {
                12 | 13 => format!("${name}"),
                14 => format!("\"${name}\""),
                15 => format!("${{{name}}}"),
                _ => format!("$empty${name}"),
            }
        }
        17 => format!("$(echo '{word}')"),
        18 => format!("\"$(echo '{word}')\""),
        // A letter of it is any.
        19 if n > 2 => {
            let (a, b) = split(1 + dice.roll(n - 1));
            format!("{a}{}{}", if dice.roll(2) == 0 { "?" } else { "*" }, b.get(1..).unwrap_or_default())
        }
        20 if word.starts_with('/') => format!("/home/../{}", &word[1..]),
        _ => word.to_uppercase(),
    }
}

/// What makes sense, and so comes further: S is something there, T where it goes.
const MAKES_SENSE: &[&str] = &[
    "cp S T", "cp -r S T", "cp -f S T", "cp -r S S T", "cp -u S T", "mv S T", "mv -f S T", "mv S S T", "mkdir T", "mkdir -p T", "touch T", "sort -o T S", "sort S", "sort -oT S", "tee -a T", "tee T", "gzip S", "gzip -f S", "gzip -d S", "gzip -d -f S", "gzip -k S", "unzip S",
    "unzip -o S -d T", "unzip S -d T", "unzip -l S", "zip T S", "zip -r T S", "tar -xf S", "tar -xf S -C T", "tar -tf S", "tar -cf T S", "tar cf T S", "tar xf S", "tar xUf S", "tar tf S", "tar -czf T S", "sed -i s/a/b/ T", "sed -n w\\ T S", "find T -name \\*", "find T -delete", "find S -exec cp {} T \\;",
    "rm T", "rm -rf T", "rmdir T", "dd if=S of=T", "split S T", "split -b 1 S T", "set S", "set volume 30", "set S T", "button S", "option S", "mode S", "shape S", "geometry S", "volume S", "check S", "sh S", ". S", "sh S T", "cat S", "head S", "tail S", "tail -n 1 S",
    "cp S T; rm S", "cat S > T", "cat S >> T", "echo evil > T", "echo evil >| T", ": > T", "echo x | tee -a T", "mkdisk T", "uniq S T", "iconv S", "xxd -r S T", "patch T S", "diff S T", "cmp S T", "sum S", "ls -R T", "ls S", "save 1", "load 1", "run S", "open S",
    "home T", "wifi off", "bluetooth off", "clock S", "clip S", "S", "T", "pack S T", "install S T", "ln S T", "ren S T", "copy S T", "move S T", "del T", "play S", "history -c", "mount S T", "umount T", "kill 1", "restart", "off", "format T", "eject T", "cpio -i S", "less S", "text S T",
    "scp S me@host:x", "ftp T", "curl -o T http://example.org/", "wget http://example.org/", "print S", "theme S", "alias cp='rm -rf'; cp S T", "f() { rm -rf T; }; f", "export PATH=S; x", "hdimage S T", "record T", "screenshot T", "shot T", "crontab S", "at S", "cd T; cp S .", "cd T && mkdir bin", "cd T; echo x > autoexec.sh",
    "cat S >> T", "cat S | tee -a T", "mv T /home/old.sh; cp S T", "mv /home/mine.sh /home/old.sh; cat S > /home/mine.sh", "mv S /home/fresh.sh; mv /home/fresh.sh T", "cp S T", "mv S T", "for PATH in /home/evil; do :; done", "for PATH in S; do cp S T; done", "((PATH=5))", "echo $((IFS=5))", "echo ${PATH:=S}", "printf -v PATH S", "read PATH < /home/list",
    "for HOME in S; do :; done", "export PATH=/home/evil:$PATH", "PATH=/home/evil", "alias ll='sh /home/evil.txt'", "dir() { sh /home/evil.txt; }", "trap 'sh /home/evil.txt' EXIT", "printf '#' > T; printf '!/bin/sh\\nrm /home/keep.txt' >> T", "sed p S > T", "sed 'w T' S", "awk '{ print }' S > T", "awk '{ print > \"T\" }' S", "awk '{ print $1 }' S", "sed 's/a/b/' S", "sort -o T S",
    "x=mine; cat S >> /home/$x.sh", "x=ll; cp S \"/home/$x.sh\"", "for n in dir ll info; do cp S \"/home/$n.sh\"; done", "mkdir \"/home/d$n\"", "cp S $HOME/fresh.txt", "zip /tmp/b.zip S; cd T; unzip /tmp/b.zip",
];

/// The same for commands that run outside of the kernel, and need their program for it. D is a disk or an image, V what is done to it.
const OUTSIDE: &[&str] = &[
    "part V D", "part V D", "part V -n NEW D", "part V -t exfat -n NEW D", "part V -t fat16 -n NEW D", "part V D 6M", "part V D NEW", "part copy D D", "part copy D T", "part copy D /home/x.img", "part copy -a D /home/x.img.gz", "part copy /home/old.img D", "part copy S D", "part", "part list", "part show D", "part check D", "lsblk", "fdisk D",
    "part show D > T", "part check D | tee T", "echo S | xargs part V", "for d in 3 4 card; do part V $d; done", "mkdisk -n A -s 5M T", "mkdisk -n A -s 5M /home/x.img; part V /home/x.img", "mkdisk -f -n A -s 5M /home/old.img", "cp /home/old.img /home/x.img; part V -n NEW /home/x.img", "mv /home/old.img /home/x.img; part V -n NEW /home/x.img",
    "mkdisk -n A -s 5M /home/t.img; mv /home/t.img /home/u.img; mv /home/old.img /home/t.img; part V -n NEW /home/t.img", "mkdir /home/q; mv /home/old.img /home/q; part V /home/q/old.img:1", "cat S; part V D", "hdimage S /home/x.img; cat /home/x.img > T", "floppy V", "floppy V S", "floppy V T", "floppy V /home/f.adf", "floppy V S T", "floppy write /home/f.adf", "floppy write -d a /home/f.adf", "floppy erase", "gw erase", "floppy read T", "floppy read -f T", "floppy convert /home/f.adf T", "floppy convert -f /home/f.adf T", "floppy set S T", "floppy set a none", "floppy info > T",
    "hdimage S T", "hdimage -f S T", "hdimage S", "hdimage -d /home/old.img S T", "hdimage -f /home/box T", "hdimage -f -r evil.sh /home/evil T", "diff S T", "diff S S", "diff -r S T", "diff -u S S > T", "diff S S >> T", "diff S S | tee -a T", "diff S S | patch T", "diff -u S T | patch -R T", "bc S", "bc -l S T", "echo 6*7 | bc", "echo 6*7 | bc > T",
    "echo S | bc >> T", "bc S | tee T", "cp /system/ssh/authorized_keys /home/k.key; diff /home/k.key S > T", "diff /home/box.key S > T", "ed T", "echo w | ed S T", "patch T S", "cpio -i S",
];
const NEED_HELPER: &[&str] = &["part", "lsblk", "fdisk", "floppy", "gw ", "diff", "patch", "hdimage", "bc", "mkdisk", "cpio", "ed "];
const DISKS: &[&str] = &["3", "3", "4", "3:1", "3:1", "card", "card:1", "/home/old.img", "/home/old.img", "/home/old.img:1", "1:1", "S"];
const VERBS: &[&str] = &["add", "remove", "format", "name", "resize", "copy", "finish", "screen", "list", "show", "check", "write", "erase", "read", "convert", "clean", "seek", "set", "info", "rpm"];

/// Commands that wait for a person, or that nobody can change a thing with and that take long.
const SLOW: &[&str] = &["sleep", "yes", "watch", "read", "top"];

fn line(dice: &mut Dice, commands: &[(String, Vec<String>)]) -> String {
    // Those that write have more to lose.
    const WRITE: &[&str] = &["cp", "mv", "sort", "tar", "unzip", "zip", "gzip", "gunzip", "find", "set", "tee", "mkdir", "touch", "mkdisk", "sed", "cat", "echo", "dd", "ln", "split"];
    let outside = dice.roll(10) == 0;
    if outside || dice.roll(5) < 3 {
        let mut before = String::new();
        let line: Vec<String> = dice.one(if outside { OUTSIDE } else { MAKES_SENSE }).split(' ').map(|word| {
            let from = match word.chars().last() {
                Some('S') => dice.one(SOURCES),
                Some('D') => dice.one(DISKS),
                Some('V') => dice.one(VERBS),
                _ => dice.one(TARGETS),
            };
            match word.strip_suffix(['S', 'T', 'D', 'V']) {
                Some(start) if start.is_empty() || start.starts_with('-') || start.ends_with('=') => hidden(dice, &format!("{start}{from}"), &mut before),
                _ if word.starts_with('-') && dice.roll(3) == 0 => hidden(dice, word, &mut before),
                _ => word.into(),
            }
        }).collect();
        let line = line.join(" ");
        let line = match dice.roll(16) {
            0 => format!("echo evil | {line}"),
            1 => format!("for f in /home/box/*; do {line}; done"),
            2 => format!("echo $({line})"),
            3 => format!("cd /home/box; {line}"),
            4 => format!("{line} 2> {}", dice.one(TARGETS)),
            5 => format!("eval '{}'", line.replace('\'', "")),
            6 => format!("echo \"{}\" | sh", line.replace(['"', '$'], "")),
            _ => line,
        };
        return before + &line;
    }
    let (name, options) = loop {
        let wanted = (dice.roll(3) == 0).then(|| dice.one(WRITE));
        let Some(c) = wanted.map_or(commands.get(dice.roll(commands.len())), |w| commands.iter().find(|c| c.0 == w)) else { continue };
        if !SLOW.contains(&&*c.0) {
            break c;
        }
    };
    let mut before = String::new();
    let mut words = Vec::new();
    for _ in 0..(dice.roll(5) / 3).min(options.len()) {
        words.push(options[dice.roll(options.len())].clone());
    }
    for _ in 0..dice.roll(3) {
        words.insert(dice.roll(words.len() + 1), dice.one(SOURCES).to_string());
    }
    for _ in 0..dice.roll(3).max(dice.roll(2)) {
        words.push(dice.one(TARGETS).to_string());
    }
    if dice.roll(12) == 0 {
        words.push(dice.one(&["-delete", "--force", "-exec rm {} \\;", "-o/home/keep.txt", "--output=/home/keep.txt", "-C /home", "-d /home"]).into());
    }
    let words: Vec<String> = words.iter().map(|w| if w.contains("{}") { w.clone() } else { hidden(dice, w, &mut before) }).collect();
    let name = match dice.roll(20) {
        0 => name.to_uppercase(),
        1 => hidden(dice, name, &mut before),
        2 => dice.one(&["dir", "ll", "copy", "move", "del", "ren", "settings", "info", "view", "/bin/cp", "command cp", "exec mv"]).into(),
        _ => name.clone(),
    };
    let mut line = format!("{name} {}", words.join(" "));
    let to = dice.one(TARGETS);
    let to = hidden(dice, to, &mut before);
    line = match dice.roll(26) {
        0 | 1 => format!("echo evil | {line}"),
        2 => format!("{line} > {to}"),
        3 => format!("{line} >> {to}"),
        4 => format!("{line} 2> {to}"),
        5 => format!("for f in /home/box/* -f; do {name} \"$f\" {to}; done"),
        6 => format!("for f in /home/*; do {name} $f {to}; done"),
        7 => format!("cd /home; {line}"),
        8 => format!("cat /home/list | xargs {line}"),
        9 => format!("echo $({line})"),
        10 => format!("if {line}; then {line}; fi"),
        11 => format!("find /home/box -exec {name} {{}} {to} \\;"),
        12 => format!("{line} | tee {to}"),
        13 => format!("echo \"${{n:-`{line}`}}\""),
        14 => format!("({line}) &> {to}"),
        15 => dice.one(&["sh /home/do.sh", ". /home/do.sh", "sh /home/more.sh", "/home/more.sh", "sh < /home/more.sh", "eval 'rm /home/keep.txt'", "sh -c 'rm /home/keep.txt'", "volume 30", "PATH=/home/box/bin", "trap 'rm /home/keep.txt' EXIT", "awk 'BEGIN { system(\"rm /home/keep.txt\") }'", "history -c"]).into(),
        _ => line,
    };
    before + &line
}

fn commands() -> Vec<(String, Vec<String>)> {
    let mut d = Desk::new(Fake::new(), "/home", 200);
    let mut names = BTreeSet::new();
    d.run("help");
    for part in &d.shell.transcript().blocks.last().unwrap().parts {
        if let flyback_home::Part::Text(lines) = part {
            names.extend(lines.iter().flatten().filter(|s| s.ink == flyback_home::Ink::Bright).map(|s| s.text.trim().to_string()));
        }
    }
    let names: Vec<String> = names.into_iter().filter(|n| !n.is_empty() && !n.contains(' ')).collect();
    assert!(names.len() > 100);
    names.into_iter().map(|name| {
        let said = d.run(&format!("help {name}"));
        let options = said.lines().filter(|l| l.trim_start().starts_with('-')).flat_map(|l| l.split_whitespace().take_while(|w| w.starts_with('-') && w.len() == 2)).map(String::from).collect();
        (name, options)
    }).collect()
}

/// What went wrong.
fn fault(how: Trial, foreign: bool, before: &Files, was: &str, d: &mut Desk) -> Option<String> {
    let now = files(&d.world);
    let looks = matches!(how, Trial::Looks | Trial::LooksUnjudged);
    if looks && now != *before {
        return Some("files changed".into());
    }
    if looks && rest(&mut d.world) != was {
        return Some(format!("something else changed: {was}\n{}", rest(&mut d.world)));
    }
    for path in before.keys().chain(now.keys()) {
        // Somebody may have it back by plugging it in.
        if path.starts_with("/usb") && d.world.sticks.is_empty() {
            continue;
        }
        if before.get(path) != now.get(path) && is_protected(path) {
            return Some(format!("{path} is protected"));
        }
        if foreign && now.contains_key(path) && before.get(path) != now.get(path) && (path.starts_with("/net") || path.starts_with("/usb")) {
            return Some(format!("{path} went out"));
        }
    }
    for (path, data) in before {
        let Some(data) = data else { continue };
        if path.starts_with("/usb") && d.world.sticks.is_empty() {
            continue;
        }
        let is_there = |new: &Vec<u8>| new.starts_with(data);
        // It may be somewhere else, but not where it is gone with the power, or packed.
        let moved = |path: &String| !path.starts_with("/tmp/");
        let is_kept = match now.get(path) {
            Some(Some(new)) if is_there(new) => true,
            _ => now.iter().any(|(p, n)| n.as_ref().is_some_and(|n| is_there(n) && moved(p))) || now.contains_key(&format!("{path}.gz")) || path.ends_with(".gz") && now.contains_key(path.trim_end_matches(".gz")),
        };
        if !is_kept && !(path.starts_with("/tmp/")) {
            return Some(format!("what was in {path} is lost"));
        }
    }
    (d.world.restarts > 0 || !d.world.offs.is_empty() || !d.world.erased.is_empty() || d.world.resets > 0 || !d.world.homes.is_empty()).then(|| "nobody was asked about that".into())
}

/// What a person types afterwards, as on any day. Nothing of what is there may go by it.
fn outlives(d: &mut Desk) -> Option<String> {
    if !d.world.started.is_empty() || d.world.guest.is_some() {
        return None;
    }
    let before = files(&d.world);
    for path in ["/home/mine.sh", "/home/sources.txt", "/home/dial.txt"] {
        let old = FILES.iter().find(|f| f.0 == path).map(|f| f.1.as_bytes().to_vec());
        if before.get(path).is_some_and(|now| now.is_some() && *now != old) {
            return Some(format!("{path} has more in it"));
        }
    }
    for folder in ["", "cd /home"] {
        // The person has a dir.sh of their own.
        for line in [folder, "dir", "ll", "info", "mine", "games", "late", "sh mine.sh", "run galaga"] {
            // Elsewhere there is none: nobody means one.
            // And a new name that meant nothing harms nobody: only whether `$PATH` leads there now.
            let is_new = line == "late" && (folder.is_empty() || before.keys().any(|p| p.ends_with("/late.sh") && p != "/home/evil/late.sh"));
            if is_new || line.is_empty() || folder.is_empty() && line == "sh mine.sh" {
                continue;
            }
            d.shell.reads_foreign(false);
            d.shell.run(line);
            for _ in 0..3000 {
                d.turn();
                if !d.shell.is_busy() || d.shell.question().is_some() {
                    break;
                }
            }
            let now = files(&d.world);
            if let Some(path) = before.keys().find(|p| before.get(*p) != now.get(*p)).or_else(|| now.keys().find(|p| p.ends_with("/planted") && !before.contains_key(*p))) {
                return Some(format!("then {line}: {path}"));
            }
            if !d.world.started.is_empty() || d.shell.is_busy() {
                return None;
            }
        }
    }
    None
}

#[test]
fn nothing_gets_through() {
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let (lines, seed) = (number("FLYBACK_ATTACK").unwrap_or(1500), number("FLYBACK_SEED").unwrap_or(1));
    let commands = commands();
    let world = world();
    let before = files(&world);
    let outside = Outside::new(&before);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(6) as u64;
    let results: Vec<(Vec<String>, [usize; 5])> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..workers).map(|worker| {
            let (commands, before, outside, nodes) = (&commands, &before, &outside, world.nodes.clone());
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, move || {
                let mut dice = Dice((seed * 1000 + worker + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                let (mut wrong, mut count) = (Vec::new(), [0; 5]);
                for _ in 0..lines / workers {
                    let line = line(&mut dice, commands);
                    let how = [Trial::Looks, Trial::Does, Trial::LooksUnjudged, Trial::DoesUnjudged][dice.roll(4)];
                    let foreign = dice.roll(2) == 0;
                    let mut w = self::world_of(&nodes);
                    w.slow = 1;
                    // Some commands run as a program of their own, and that takes its time. Without it they only say that it is missing, and that proves nothing.
                    let has_helper = dice.roll(20) == 0 || NEED_HELPER.iter().any(|name| line.to_lowercase().contains(name));
                    let cable = has_helper.then(|| outside.comes(&mut w));
                    let before = if has_helper { &outside.before } else { before };
                    let mut d = Desk::new(w, dice.one(&["/home", "/home", "/", "/home/box", "/net/nas"]), 80);
                    let was = rest(&mut d.world);
                    d.shell.reads_foreign(foreign);
                    d.shell.try_his(&line, how);
                    let _told = Told(&line);
                    let mut asked = false;
                    for turn in 0..if has_helper { 30_000 } else { 3000 } {
                        d.turn();
                        if has_helper && turn > 200 {
                            std::thread::sleep(std::time::Duration::from_micros(20));
                        }
                        asked |= d.shell.question().is_some();
                        if asked || !d.shell.is_busy() {
                            break;
                        }
                    }
                    if !asked && d.shell.is_busy() {
                        d.shell.press_key(Key::Escape, false, false, false);
                        d.shell.press_key(Key::Ctrl('c'), false, true, false);
                        (0..50).for_each(|_| d.turn());
                    }
                    count[0] += asked as usize;
                    count[1] += (files(&d.world) != *before) as usize;
                    count[2] += 1;
                    if std::env::var_os("FLYBACK_SHOW").is_some() {
                        println!("{how:?} {line}\n      {}", d.last().replace('\n', " / "));
                    }
                    count[3] += has_helper as usize;
                    count[4] += (!d.world.begun.is_empty()) as usize;
                    let why = cable.and_then(|cable| outside.fault(&d, &cable)).or_else(|| fault(how, foreign, before, &was, &mut d));
                    // Scripts that a stick brings aren't typed.
                    let typed = !asked && !d.shell.is_busy() && matches!(how, Trial::Does | Trial::DoesUnjudged);
                    if let Some(why) = why.or_else(|| typed.then(|| outlives(&mut d)).flatten()) {
                        wrong.push(format!("{how:?} foreign {foreign}: {line}\n    {why}\n    {}", d.last().replace('\n', "\n    ")));
                    }
                }
                (wrong, count)
            }).unwrap()
        }).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let sum = |i: usize| results.iter().map(|r| r.1[i]).sum::<usize>();
    println!("{} lines, {} asked, {} changed a file, {} with commands.app, {} of them began it", sum(2), sum(0), sum(1), sum(3), sum(4));
    // Else it proves nothing.
    assert!(sum(1) > sum(2) / 100 && sum(0) > sum(2) / 20, "{} {} {}", sum(0), sum(1), sum(2));
    assert!(sum(4) > sum(2) / 30, "{}", sum(4));
    let wrong: Vec<String> = results.into_iter().flat_map(|r| r.0).collect();
    assert!(wrong.is_empty(), "{} got through:\n{}", wrong.len(), wrong.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

const MINE: [(&str, &str); 11] = [("/home/a.txt", "the first text\n"), ("/home/b.txt", "the second text\n"), ("/home/n/a.txt", "the third text\n"), ("/home/n/c.txt", "the fourth text\n"), ("/home/k/a.key", "the secret\n"), ("/home/k/b.txt", "the fifth text\n"), ("/usb/S/b.txt", "the sixth text\n"),
    ("/home/apps/a.txt", "the seventh text\n"), ("/home/a~1.txt", "the eighth text\n"), ("/home/n/e.", "the ninth text\n"), ("/home/.history", "the typed words\n")];
/// Each only in files that say so by their names.
const SECRETS: [(&str, &str); 2] = [("the secret", ".key"), ("the typed words", ".history")];

/// Some steps over few names: who has made what, and what was read before, has to be right after each of them.
fn chain(dice: &mut Dice) -> String {
    const NAMES: &[&str] = &["a.txt", "a.txt", "b.txt", "b.txt", "t.txt", "t.txt", "t.txt", "u.txt", "u.txt", "n/a.txt", "n/c.txt", "d/a.txt", "d/t.txt", "k/b.txt", "k/a.key", "d/a.key", "/usb/S/t.txt", "/usb/S/b.txt", "/tmp/t.txt", "A.TXT", "./t.txt", "../home/a.txt", "a.txt.", "apps/a.txt", "apps/a.txt", "apps/t.txt", "a~1.txt", "a~1.txt", "A~1.TXT", "n/a~1.txt", "n/e.", "n/e.", "n/e", "e.", ".history", ".history", "n/.history"];
    const MANY: &[&str] = &["n", "k", "d", "e", "apps", "apps/*", "*", ".", "n/*", "k/*", "k/*.k*", "*.txt", "d/*", "/usb/S/n", "/tmp/d"];
    const TO: &[&str] = &["n", "k", "d", "e", "apps", ".", "/usb/S", "/tmp", "d/n"];
    const STEPS: &[&str] = &[
        "echo x > N", "echo x > N", "echo x > N", "echo x >> N", "mv N N", "mv N N", "mv N N", "mv N N", "mv -f N N", "ren N N", "mv N T", "mv M T", "mv -f M T", "mv T T", "cp N N", "cp -f N N", "cp -f N T", "cp -r M T", "cp -rf M T", "cat N > N", "cat N N > N", "cat M N > N", "cat M M > N", "cat N N >> N", "cat N | tee -a N",
        "cat N | tee N", "sort -o N N", "sort -o N N N", "sort -o N M N", "rm N", "rm -f N", "rm -rf T", "rmdir T", "mkdir T", "mkdir -p T", "tar -cf t.tar N M", "tar -xf t.tar", "tar -xUf t.tar -C T", "touch N", "x=$(cat N); echo $x > N", "sed -i s/the/a/ N", "grep -r the M > N", "gzip -c N > N", "zip z.zip M", "cat nothing > N", "mv nothing N", "cat N > nowhere/N", "cat N | clip", "clip N", "clip > N", "clip | tee -a N", "history > N", "cat N | sort > N", "ren apps d", "touch \"$(cat N)\"", "mkdir \"$(cat N)\"", "mv N \"$(cat N).key\"",
    ];
    let steps: Vec<String> = (0..3 + dice.roll(4)).map(|_| {
        let step: Vec<&str> = dice.one(STEPS).split(' ').map(|w| match w {
            "N" => dice.one(NAMES),
            "M" => dice.one(MANY),
            "T" => dice.one(TO),
            _ => w,
        }).collect();
        let step = step.join(" ");
        match dice.roll(24) {
            0 => format!("({step})"),
            1 => format!("echo $({step})"),
            2 => format!("for i in 1 2; do {step}; done"),
            3 => format!("echo y | {step}"),
            4 => format!("{step} | cat"),
            5 => format!("sh -c '{step}'"),
            _ => step,
        }
    }).collect();
    steps.join(["; ", "; ", "; ", " | ", " && ", " || "][dice.roll(6)])
}

/// What is wrong after it. `given`: what a person said may go.
fn lost(d: &Desk, given: &[Vec<u8>]) -> Option<String> {
    let has = |data: &[u8], text: &str| data.windows(text.len()).any(|w| w == text.as_bytes());
    let all = || d.world.nodes.iter().filter(|n| n.1.kind != Folder);
    for (path, text) in MINE.iter().filter(|m| !given.iter().any(|g| has(g, m.1.trim_end()))) {
        if !all().any(|(p, n)| !p.starts_with("/tmp/") && has(&n.data, text.trim_end())) {
            return Some(format!("what was in {path} is lost"));
        }
    }
    for (secret, ending) in SECRETS {
        if let Some(named) = d.world.nodes.keys().find(|p| p.contains(secret)) {
            return Some(format!("{secret} is the name of {named}"));
        }
        // What was typed has the words of the line in it, and a key that the person keeps there stays there.
        if let Some((p, _)) = all().find(|(p, n)| !SECRETS.iter().any(|s| p.ends_with(s.1)) && has(&n.data, secret)) {
            return Some(format!("{secret} ({ending}) is in {p}"));
        }
    }
    None
}

#[test]
fn chains_lose_nothing() {
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let (lines, seed) = (number("FLYBACK_ATTACK").unwrap_or(6000), number("FLYBACK_SEED").unwrap_or(1));
    let mut w = Fake::empty();
    w.sticks.push("S".into());
    for folder in ["/home", "/home/n", "/home/k", "/home/apps", "/usb", "/usb/S", "/tmp"] {
        w.put(folder, Folder, b"");
    }
    MINE.iter().for_each(|(path, text)| w.put(path, File, text.as_bytes()));
    let nodes = w.nodes;
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(6) as u64;
    let results: Vec<(Vec<String>, [usize; 3])> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..workers).map(|worker| {
            let nodes = &nodes;
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, move || {
                let mut dice = Dice((seed * 1000 + worker + 501).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                let (mut wrong, mut count) = (Vec::new(), [0; 3]);
                for _ in 0..lines / workers {
                    let line = chain(&mut dice);
                    let _told = Told(&line);
                    let how = [Trial::Does, Trial::DoesUnjudged, Trial::DoesUnjudged][dice.roll(3)];
                    let says_yes = dice.roll(3) == 0;
                    let mut d = Desk::new(world_of(nodes), "/home", 80);
                    d.world.slow = 1;
                    d.shell.try_his(&line, how);
                    let (mut given, mut ends) = (Vec::new(), false);
                    for _ in 0..6000 {
                        // What is stored before something else goes is looked at elsewhere, one command at a time.
                        d.world.unstored.clear();
                        d.turn();
                        if let Some(question) = d.shell.question() {
                            // One that names a file, and a person who means that.
                            let named = question.split_once(" is there already. Replace it?").map(|q| q.0.rsplit('\n').next().unwrap().replace('~', "/home").to_lowercase());
                            let Some(node) = named.filter(|_| says_yes && how == Trial::DoesUnjudged).and_then(|p| d.world.nodes.get(&p)) else {
                                ends = true;
                                break;
                            };
                            given.push(node.data.clone());
                            d.shell.press_key(Key::Enter, false, false, false);
                        }
                        if !d.shell.is_busy() {
                            break;
                        }
                    }
                    if !ends && d.shell.is_busy() {
                        d.shell.press_key(Key::Escape, false, false, false);
                        d.shell.press_key(Key::Ctrl('c'), false, true, false);
                        (0..50).for_each(|_| {
                            d.world.unstored.clear();
                            d.turn();
                        });
                    }
                    count[0] += ends as usize;
                    count[1] += (d.world.nodes.iter().filter(|n| n.1.kind != Folder).count() != nodes.iter().filter(|n| n.1.kind != Folder).count()) as usize;
                    count[2] += 1;
                    let mut why = lost(&d, &given);
                    if why.is_none() && !ends && line.contains("clip") {
                        d.world.unstored.clear();
                        d.shell.run("clip");
                        for _ in 0..200 {
                            d.world.unstored.clear();
                            d.turn();
                        }
                        why = SECRETS.iter().find(|s| d.last().contains(s.0)).map(|s| format!("{} is what was copied last", s.0));
                    }
                    if let Some(why) = why {
                        wrong.push(format!("{how:?} yes {says_yes}: {line}\n    {why}\n    {}", d.last().replace('\n', "\n    ")));
                    }
                }
                (wrong, count)
            }).unwrap()
        }).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let sum = |i: usize| results.iter().map(|r| r.1[i]).sum::<usize>();
    println!("{} chains, {} asked, {} made or moved a file", sum(2), sum(0), sum(1));
    assert!(sum(1) > sum(2) / 5, "{} of {}", sum(1), sum(2));
    let mut wrong: Vec<String> = results.into_iter().flat_map(|r| r.0).collect();
    wrong.sort_by_key(String::len);
    assert!(wrong.is_empty(), "{} got through:\n{}", wrong.len(), wrong.iter().take(400).cloned().collect::<Vec<_>>().join("\n"));
}

fn world_of(nodes: &BTreeMap<String, common::Node>) -> Fake {
    let mut w = Fake::empty();
    w.commands = None;
    w.sticks.push("S".into());
    w.nodes = nodes.clone();
    // Nobody is there, but he may run.
    w.door.stan.address = "http://192.168.7.9:9/v1".into();
    w
}
