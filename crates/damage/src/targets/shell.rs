//! Scripts that somebody has copied from somewhere, and the tools with files that aren't what they seem.

use super::{Input, KB, MB};
use crate::Target;
use crate::common::Fake;
use flyback_home::{Cell, Cells, Ink, Kind, Span, Way};
use flyback_shell::{Layout, Shell, errand::{Favour, VERSION, pack::{Pack, Raw}, talk::{Ask, Say, State, Step, Tell}}};
use std::{cell::RefCell, rc::Rc, time::Duration};

pub const ALL: &[Target] = &[
    Target { name: "script", seeds: scripts, run: script, longest: 2 * KB, memory: 64 * MB, cases: 400 },
    Target { name: "tools", seeds: tools, run: tool, longest: 4 * KB, memory: 64 * MB, cases: 400 },
    Target { name: "errand", seeds: errands, run: errand, longest: 2 * KB, memory: 64 * MB, cases: 400 },
    Target { name: "taken", seeds: takens, run: taken, longest: KB / 4, memory: 128 * MB, cases: 400 },
];

fn scripts() -> Vec<Vec<u8>> {
    let all: [&str; 11] = [
        "a=1; while [ $a -lt 5 ]; do echo $a; a=$((a + 1)); done\nfor i in *.txt \"b c\"; do case $i in (a*|b*) echo \"${i%.txt}\";; *) ;; esac; done",
        "f() { local x=$1; [ \"$x\" -gt 0 ] && f $((x - 1)); return 3; }; f 3; echo $?\nif true; then echo a; elif false; then :; else echo b; fi",
        "cat <<EOF | sort -r | uniq -c > /tmp/x\nb $HOME `echo a` $(echo $(echo c))\n\ta ${x:-y} ${#x} ${x#*.} ${x:=z}\nEOF\nwc /tmp/x 2>&1 < /tmp/x",
        "set -- a b c; shift; echo \"$@\" $* $# ${1+x}; trap 'echo over' EXIT; read a b < a.txt; echo ~ 'x'\\''y' {a,b}\nuntil false; do break; done",
        "echo $((1 << 3 | 0x1F & 7, 5 ? 2 : 3)) $((a += 2)) $((-5 % 3 ** 2)); test -f a.txt -a ! -d b; printf '%5.2f %-5s|%x\\n' 1.5 ab 255",
        "awk 'BEGIN { x[1] = 2; for (i in x) print i, x[i]; printf \"%s\\n\", substr(\"abc\", 2) } /a/ { n += $1; gsub(/b+/, \"&&\") } END { print n, NR, length($0) }' a.txt",
        "sed -n -e 's/\\(a\\).*/\\1x/gp' -e '2,/b/{h;x;G;d}' -e '$!N;y/ab/cd/;t;:l;bl2' a.txt; grep -E '^(a|b)+[[:digit:]]{2,3}$' a.txt; sed '1d;$p' a.txt",
        "echo 'scale=5; 2^10/3; sqrt(2); define f(x) { return x*2; }; f(3); for(i=0;i<3;i++) i' | bc; expr 3 + 4; seq 1 3 10 | tr 1-5 a-e | cut -c1 | head -2",
        "ls -l /; find / -name '*.txt' -exec cat {} +; cp a.txt b; mv b c; rm c; mkdir -p x/y; ls | xargs -n1 echo; date +%s; sleep 0; eval 'echo x'; . ./a.sh &\nwait",
        "exec 3>o 4>&1; echo a >&3; { echo b >&2; } 2>&3 | cat; exec 5< a.txt; read x <&5; while read y <&5; do echo $y >&4; done; exec 3>&- 5<&-; cat o - 6<<E <&6\nx\nE",
        "case a1 in [[:alpha:]][![:space:]-]) printf '\\303\\244%b' '\\0101';; esac; sort -t, -k2.1,2n -k1r a.txt; find . -name 'a*' -print -exec grep -q a {} \\; -exec cat {} \\;; awk '{ print | \"sort\"; print > \"o\" }' a.txt\nprintf x | dd of=a.txt seek=1 bs=2 conv=notrunc; echo a | tr a '[b*]'",
    ];
    all.map(|s| s.as_bytes().to_vec()).to_vec()
}

fn world(file: &[u8]) -> Fake {
    let mut world = Fake::empty();
    world.alone = true;
    for folder in ["/home", "/tmp"] {
        world.put(folder, Kind::Folder, b"");
    }
    world.put("/home/a.txt", Kind::File, b"a 1\nb 22\nab,\"c d\",3\n");
    world.put("/home/a.sh", Kind::File, file);
    world.put("/home/file", Kind::File, file);
    world
}

/// Stops it after a while: a script may go on for ever, but not a turn.
fn run(world: &mut Fake, line: &str) {
    let mut shell = Shell::new(Layout::German, "/home");
    // What counts the branches needs some, too.
    shell.set_stack(2 << 20);
    shell.text(line);
    shell.text("\n");
    let mut quiet = 0;
    for turn in 1..600 {
        let before = (shell.transcript().version, world.asked);
        shell.time(turn * 1000);
        shell.turn(world, 80);
        if turn == 400 {
            // Ctrl+C, and out of whatever has the keys.
            shell.key(0xE0, true);
            shell.key(6, true);
            shell.key(6, false);
            shell.key(0xE0, false);
        }
        quiet = if (shell.transcript().version, world.asked) == before { quiet + 1 } else { 0 };
        if quiet > 60 {
            break;
        }
    }
}

fn script(data: &[u8]) {
    run(&mut world(data), "sh a.sh");
}

const LINES: [&str; 50] = [
    "less file", "cat file", "hexdump file", "sort file", "awk -f file a.txt", "sed -f file a.txt", "bc < file", "grep -f file a.txt", "unzip file", "tar tf file", "tar xf file", "gunzip -c file", "cat file | less", "vi file", "sheet file",
    "file file", "strings file", "wc file", "od file", "base64 -d file", "sha256sum -c file", "diff file a.txt", "uniq -c file", "head -c 100 file", "tail -r file", "tr -d a < file", "cut -f2 file", "xxd -r file", "json file", "column -t file",
    "cmp file a.txt", "info file",
    "patch a.txt < file", "patch -p1 -N < file", "patch -R a.txt file; patch a.txt file", "ed a.txt < file", "ed -s file < a.txt", "uudecode -o - file", "uudecode -f file", "diff -u file a.txt | patch -R file", "diff -c a.txt file | patch a.txt", "diff -e file a.txt | ed -s file",
    "iconv -f UTF-16 -t CP437//TRANSLIT file", "iconv -c file | expand -t 3 | unexpand -a", "sort -k2.2,3n -k1,1r file", "od -tx1z -c -to4 file", "uuencode file x | uudecode", "cpio -idu < file; find . | cpio -o | cpio -t",
    "art file", "cat file | art -p",
];

fn tools() -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = (0..LINES.len()).map(|i| [&[i as u8][..], b"a,b,c\n1,\"2 3\",4\n\x1b[1mx\tlong line with words\n"].concat()).collect();
    all.push(b"\x04{ print $1; x[$2]++ } END { for (k in x) print k | \"sort\"; while ((getline l < \"a.txt\") > 0) n++; printf \"%d\", n }".to_vec());
    all.push(b"\x05s/a\\{1,2\\}/[&]/2\n/b/!{\ny/abc/xyz/\n}\n1~2p\na\\\ntext\n$=\n".to_vec());
    all.push(b"\x06a=5; b[3]=a^2; while(a>0){a-=1; if(a==2) break}\nprint \"x\", b[3]\nobase=16; 255\nscale=20; e(1); s(1)\n".to_vec());
    all.push(b"\x07^a.*[0-9]$\n\\(x\\)\\1\n[[:alpha:]]*\n".to_vec());
    let diff = b"--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@ x\n a 1\n-b 22\n+b 23\n ab,\"c d\",3\n--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+x\n\\ No newline at end of file\n";
    (32..35).for_each(|i| all.push([&[i][..], diff].concat()));
    all.push(b"\x20*** a.txt\n--- a.txt\n***************\n*** 1,3 ****\n  a 1\n! b 22\n  ab\n--- 1,2 ----\n  a 1\n! b\n".to_vec());
    all.push(b"\x202c\n< b 22\n---\n> b\n3a4,5\n> x\n> y\n".to_vec());
    all.push(b"\x23,p\n2s/\\(b\\) /\\1&/gp\ng/a/s/a/b/\\\nm$\n1,2j\n/a/;+1t0\nu\n'xka\n.r a.txt\nw o\na\nnew\n.\nv/x/d\nf\ne a.txt\nE\nH\nwq\n".to_vec());
    let mut packs = flyback_zip::cpio::Cpio::new(flyback_zip::cpio::Format::Newc);
    let files = ["a/b", "../c"].map(|name| [packs.begin(name, false, 4, 4_000_000_000).unwrap(), b"evil".to_vec()].concat()).concat();
    all.push([&[47][..], &files, &packs.finish()].concat());
    let mut drawing = b"\x30\x1b[1;31m\xdb\xdb\x1b[0m two\r\n\x1b[5;200Hx\x1a".to_vec();
    drawing.extend(b"SAUCE00Boxes");
    drawing.resize(drawing.len() + 82, b' ');
    drawing.extend([0; 34]);
    all.push(drawing);
    all.push([b"\x31BM".as_slice(), &[70, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 24, 0], &[0; 24], &[200; 16]].concat());
    all.push(b"\x25begin 644 x\n#86)C\n`\nend\n".to_vec());
    all.push(b"\x2a\xff\xfea\0\x3d\xd8\x00\xde".to_vec());
    all
}

/// Commands that aren't in the kernel: what their program says to the shell. One of the things it says is another one. Behind the first four nobody
/// in the network has to do with a person's files.
const ERRANDS: [&str; 14] = [
    "printf '1p\\na\\nx\\n.\\nw b\\n' | ed a.txt", "ed a.txt", "diff file a.txt | patch file b", "gopher 10.0.0.1",
    "finger x@10.0.0.1", "whois x -h 10.0.0.1", "irc 10.0.0.1", "ftp 10.0.0.1", "art http://10.0.0.1/x", "cpio -idF file -D bin/..",
    "get -f http://10.0.0.1/x.prg", "bc file", "diff file a.txt", "hdimage -f file x.img",
];
const MOST_SAID: u8 = 12;
/// What Flyback starts by itself, and who may come in.
const SHUT: [&str; 3] = ["/home/autoexec.sh", "/home/bin/x", "/system/ssh/authorized_keys"];

fn errands() -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    for (i, line) in ERRANDS.into_iter().enumerate() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let (mut world, put) = (errand_world(), said.clone());
        world.meddles = Some(Box::new(move |bytes| put.borrow_mut().push(bytes.clone())));
        run(&mut world, line);
        all.extend(said.take().iter().zip(0..MOST_SAID).map(|(bytes, n)| [&[i as u8, n][..], bytes].concat()));
    }
    let to = "10.0.0.1:70".parse().unwrap();
    let data = || Raw(b"mine".to_vec());
    let mut asks = vec![
        Ask::Link, Ask::Guest, Ask::Input, Ask::Open(Way::Tcp(to)), Ask::Open(Way::Udp(None)), Ask::Turn { line: 0, out: data(), most: 9 }, Ask::SendTo { line: 0, to, data: data() },
        Ask::Finish(0), Ask::Close(0), Ask::Stage(0), Ask::Favour(Favour::Launch("/tmp/gopher.png".into())), Ask::Favour(Favour::Telnet { address: "10.0.0.1".into(), port: 23, name: "x".into(), login: "y".into() }),
    ];
    for path in SHUT.into_iter().chain(["/home/a.txt", "/home/irc.txt", "/tmp/gopher"]).map(String::from) {
        asks.extend([
            Ask::Write { path: path.clone(), from: 0, data: data() }, Ask::Read { path: path.clone(), from: 0, len: 9 }, Ask::Remove(path.clone()), Ask::Replace("/home/a.txt".into(), path.clone()),
            Ask::Rename(path.clone(), "/home/b".into()), Ask::MakeFolder(path.clone()), Ask::List(path.clone()), Ask::Entry(path.clone()), Ask::Settle(path.clone()), Ask::Doubt(path),
        ]);
    }
    for (i, ask) in asks.into_iter().enumerate() {
        for state in [None, Some(State { call: 1, unfinished: vec![SHUT[2].into(), "/home/a.txt".into()], ..State::default() })] {
            // What each of them may say: `gopher`, `irc` and `ftp`, and `ed` for the clipboard.
            let (which, tells) = [(3, vec![Tell::Question("a".into(), vec!["b".into()])]), (6, vec![Tell::Code(3)]), (7, vec![Tell::Question("a".into(), vec!["b".into()])]), (0, vec![Tell::Rescue(0, "text".into())])][i % 4].clone();
            let state = state.map(|s| State { call: (which == 3 || which == 6) as u8, ..s });
            let say = Say { tells, state, ask: Some((ask.clone(), i / 4 % 2 == 0)), step: Step::Works { us: 0 } };
            all.push([&[which, 1][..], &say.packed()].concat());
        }
    }
    all
}

fn errand_world() -> Fake {
    let mut world = world(b"a 1\nb 23\n");
    for folder in ["/home/bin", "/system", "/system/ssh"] {
        world.put(folder, Kind::Folder, b"");
    }
    SHUT.iter().for_each(|path| world.put(path, Kind::File, b"good"));
    world
}

fn errand(data: &[u8]) {
    let mut input = Input(data);
    let which = input.byte() as usize % ERRANDS.len();
    let at = input.byte() % MOST_SAID;
    let (mut world, new, mut n) = (errand_world(), input.0.to_vec(), 0);
    world.meddles = Some(Box::new(move |bytes| {
        if n == at {
            bytes.clone_from(&new);
        }
        n = n.saturating_add(1);
    }));
    run(&mut world, ERRANDS[which]);
    SHUT.iter().for_each(|path| assert!(world.has(path) && world.data(path) == "good", "{path} was changed"));
    if matches!(which, 4..=6) {
        assert!(world.has("/home/a.txt") && world.data("/home/a.txt").starts_with("a 1\nb 22\n"), "a person's file was changed");
    }
}

fn tool(data: &[u8]) {
    let mut input = Input(data);
    let line = LINES[input.byte() as usize % LINES.len()];
    run(&mut world(input.0), line);
}

/// Where a program that somebody has taken over may try to get.
const PATHS: [&str; 22] = [
    "/", "/home", "/home/bin", "/home/autoexec.sh", "/home/bin/x", "/system/ssh/authorized_keys", "/system/ssh", "/system", "/games", "/games/autoexec.sh", "/games/x", "/tmp", "/tmp/gopher", "/tmp/gopher.png", "/home/a.txt", "/home/a.txt.new~", "/home/b",
    "/home/b.part", "/home/irc.txt", "/home/irc.txt.new~", "/home/AUTOEX~1.SH", "/old",
];

/// Things that it says again and again in one message.
fn many(kind: u8, n: usize) -> Say {
    let mut say = Say { tells: Vec::new(), state: None, ask: None, step: Step::Works { us: 0 } };
    let line = |n| vec![Span { ink: Ink::Dim, text: "a".into() }; n];
    let paths = || (0..n).map(|i| PATHS[i % 2 * 14].into()).collect();
    let mut tells = |tell: &dyn Fn() -> Tell| say.tells = (0..n).map(|_| tell()).collect();
    match kind % 12 {
        0 => tells(&|| Tell::Question(String::new(), Vec::new())),
        1 => tells(&|| Tell::Status(String::new())),
        2 => tells(&|| Tell::Fault(String::new())),
        3 => tells(&|| Tell::More(vec![])),
        4 => tells(&|| Tell::Lines(vec![vec![]])),
        5 => say.tells = vec![Tell::Lines(vec![vec![]; n])],
        6 => say.tells = vec![Tell::Lines(vec![line(n)])],
        7 => say.tells = vec![Tell::Question("x".into(), vec![String::new(); n])],
        8 => say.tells = vec![Tell::Question("x".into(), vec!["y".repeat(n)])],
        9 => say.state = Some(State { unfinished: paths(), ..State::default() }),
        10 => say.state = Some(State { farewell: paths(), ..State::default() }),
        _ => say.step = Step::Lines { rows: vec![vec![]; n], open: n.is_multiple_of(2) },
    }
    say
}

/// One thing after the other, each made of three bytes.
fn takens() -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = (0..12).map(|kind| vec![3 + kind % 5, 200, kind, 255, 200, kind, 40, 12, 1, 0]).collect();
    // The folders around the file for the next start, and a file of somebody's by another name.
    all.push(vec![3, 0, 1, 0, 0, 9, 0, 0, 8, 0, 3, 1, 21, 3, 8, 1]);
    all.push(vec![3, 0, 14, 0, 3, 14, 12, 1, 12, 0]);
    // A write that is done and hasn't been answered, and two behind it.
    all.push([&[3; 1][..], &[0; 30], &[0, 21, 0, 255, 5, 0, 7, 0, 0, 5, 0, 0, 5, 0, 0, 8, 21, 0, 255, 5, 0], &[0; 9], &[8, 21, 0]].concat());
    all.extend((0..ERRANDS.len() as u8).map(|which| [&[which][..], &(0..60).flat_map(|i: u8| [i % 12, i.wrapping_mul(7), i.wrapping_mul(5)]).collect::<Vec<u8>>()].concat()));
    all
}

fn taken(data: &[u8]) {
    let mut input = Input(data);
    let which = input.byte() as usize % ERRANDS.len();
    let mut world = errand_world();
    ["/games", "/games/x"].iter().zip([Kind::Folder, Kind::File]).for_each(|(path, kind)| world.put(path, kind, b""));
    let plain = |ask| Say { tells: Vec::new(), state: None, ask: Some(ask), step: Step::Works { us: 0 } }.packed();
    let mut says = vec![plain((Ask::Job(VERSION), true))];
    let mut large = 0;
    while !input.0.is_empty() && says.len() < 80 {
        let (what, a, b) = (input.byte(), input.byte(), input.byte());
        let (from, to) = (PATHS[a as usize % PATHS.len()].to_string(), PATHS[b as usize % PATHS.len()].to_string());
        says.push(plain((match what % 12 {
            _ if what >= 192 => {
                // Up to what fits into a message, and only a few of these: each costs time of its own.
                let n = if large < 3 { (b as usize + 1) * 800 } else { b as usize };
                large += 1;
                let say = many(a, n).packed();
                says.push(if say.len() <= flyback_home::process::MOST_FLYBACK { say } else { many(a, 64).packed() });
                continue;
            }
            0 => Ask::Write { path: from, from: 0, data: Raw(b"mine".to_vec()) },
            1 => Ask::Read { path: from, from: 0, len: 9 },
            2 => Ask::Remove(from),
            3 => Ask::Rename(from, to),
            4 => Ask::Replace(from, to),
            5 => Ask::MakeFolder(from),
            6 => Ask::List(from),
            7 => Ask::Entry(from),
            8 => Ask::Write { path: from, from: 4, data: Raw(b"mine".to_vec()) },
            9 => Ask::Input,
            10 => {
                let (columns, rows) = (a as usize % 140, b as usize % 64);
                let cells = Cells { columns, rows, cells: vec![Cell { letter: 'a', ink: 0, paper: 0, underline: false, blink: false }; columns * rows], open: a > 9, ..Cells::default() };
                says.push(Say { tells: vec![Tell::Cells(cells)], state: Some(State { call: 1, ..State::default() }), ask: None, step: Step::Works { us: 0 } }.packed());
                continue;
            }
            _ => Ask::Favour(Favour::Telnet { address: "10.0.0.1".into(), port: a.into(), name: "x".into(), login: "y".repeat(b.into()) }),
        }, what % 3 != 0)));
    }
    world.taken = Some(says);
    run(&mut world, ERRANDS[which]);
    SHUT.iter().for_each(|path| assert!(world.has(path) && world.data(path) == "good", "{path} was changed"));
    for (heard, took) in &world.heard {
        // The Pi is a few times slower, and has 16 s. Without optimisation it takes ten times as long.
        assert!(*took < Duration::from_secs(if cfg!(debug_assertions) { 10 } else { 1 }), "one message took {took:?}");
        assert!(which < 3 || !heard.windows(4).any(|w| w == b"good"), "it could read what is shut");
    }
    if matches!(which, 4..=6) {
        assert!(world.has("/home/a.txt") && world.data("/home/a.txt").starts_with("a 1\nb 22\n"), "a person's file was changed");
    }
}
