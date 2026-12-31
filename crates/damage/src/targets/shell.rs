//! Scripts that somebody has copied from somewhere, and the tools with files that aren't what they seem.

use super::{Input, KB, MB};
use crate::Target;
use crate::common::Fake;
use luneo_beam_home::Kind;
use luneo_beam_shell::{Layout, Shell};

pub const ALL: &[Target] = &[
    Target { name: "script", seeds: scripts, run: script, longest: 2 * KB, memory: 64 * MB, cases: 400 },
    Target { name: "tools", seeds: tools, run: tool, longest: 4 * KB, memory: 64 * MB, cases: 400 },
];

fn scripts() -> Vec<Vec<u8>> {
    let all: [&str; 9] = [
        "a=1; while [ $a -lt 5 ]; do echo $a; a=$((a + 1)); done\nfor i in *.txt \"b c\"; do case $i in (a*|b*) echo \"${i%.txt}\";; *) ;; esac; done",
        "f() { local x=$1; [ \"$x\" -gt 0 ] && f $((x - 1)); return 3; }; f 3; echo $?\nif true; then echo a; elif false; then :; else echo b; fi",
        "cat <<EOF | sort -r | uniq -c > /tmp/x\nb $HOME `echo a` $(echo $(echo c))\n\ta ${x:-y} ${#x} ${x#*.} ${x:=z}\nEOF\nwc /tmp/x 2>&1 < /tmp/x",
        "set -- a b c; shift; echo \"$@\" $* $# ${1+x}; trap 'echo over' EXIT; read a b < a.txt; echo ~ 'x'\\''y' {a,b}\nuntil false; do break; done",
        "echo $((1 << 3 | 0x1F & 7, 5 ? 2 : 3)) $((a += 2)) $((-5 % 3 ** 2)); test -f a.txt -a ! -d b; printf '%5.2f %-5s|%x\\n' 1.5 ab 255",
        "awk 'BEGIN { x[1] = 2; for (i in x) print i, x[i]; printf \"%s\\n\", substr(\"abc\", 2) } /a/ { n += $1; gsub(/b+/, \"&&\") } END { print n, NR, length($0) }' a.txt",
        "sed -n -e 's/\\(a\\).*/\\1x/gp' -e '2,/b/{h;x;G;d}' -e '$!N;y/ab/cd/;t;:l;bl2' a.txt; grep -E '^(a|b)+[[:digit:]]{2,3}$' a.txt; sed '1d;$p' a.txt",
        "echo 'scale=5; 2^10/3; sqrt(2); define f(x) { return x*2; }; f(3); for(i=0;i<3;i++) i' | bc; expr 3 + 4; seq 1 3 10 | tr 1-5 a-e | cut -c1 | head -2",
        "ls -l /; find / -name '*.txt' -exec cat {} +; cp a.txt b; mv b c; rm c; mkdir -p x/y; ls | xargs -n1 echo; date +%s; sleep 0; eval 'echo x'; . ./a.sh &\nwait",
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

const LINES: [&str; 32] = [
    "less file", "cat file", "hexdump file", "sort file", "awk -f file a.txt", "sed -f file a.txt", "bc < file", "grep -f file a.txt", "unzip file", "tar tf file", "tar xf file", "gunzip -c file", "cat file | less", "vi file", "sheet file",
    "file file", "strings file", "wc file", "od file", "base64 -d file", "sha256sum -c file", "diff file a.txt", "uniq -c file", "head -c 100 file", "tail -r file", "tr -d a < file", "cut -f2 file", "xxd -r file", "json file", "column -t file",
    "cmp file a.txt", "info file",
];

fn tools() -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = (0..LINES.len()).map(|i| [&[i as u8][..], b"a,b,c\n1,\"2 3\",4\n\x1b[1mx\tlong line with words\n"].concat()).collect();
    all.push(b"\x04{ print $1; x[$2]++ } END { for (k in x) print k | \"sort\"; while ((getline l < \"a.txt\") > 0) n++; printf \"%d\", n }".to_vec());
    all.push(b"\x05s/a\\{1,2\\}/[&]/2\n/b/!{\ny/abc/xyz/\n}\n1~2p\na\\\ntext\n$=\n".to_vec());
    all.push(b"\x06a=5; b[3]=a^2; while(a>0){a-=1; if(a==2) break}\nprint \"x\", b[3]\nobase=16; 255\nscale=20; e(1); s(1)\n".to_vec());
    all.push(b"\x07^a.*[0-9]$\n\\(x\\)\\1\n[[:alpha:]]*\n".to_vec());
    all
}

fn tool(data: &[u8]) {
    let mut input = Input(data);
    let line = LINES[input.byte() as usize % LINES.len()];
    run(&mut world(input.0), line);
}
