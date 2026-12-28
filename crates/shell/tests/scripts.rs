//! Lines and files as POSIX has them.
mod common;

use common::{Desk, Fake};
use luneo_beam_home::Kind;

fn desk() -> Desk {
    Desk::new(Fake::new(), "/home", 80)
}

fn script(d: &mut Desk, name: &str, text: &str) {
    d.world.put(&format!("/home/{name}"), Kind::File, text.as_bytes());
}

/// Without optimization every call takes much more of the stack.
fn deep(test: fn()) {
    std::thread::Builder::new().stack_size(128 << 20).spawn(test).unwrap().join().unwrap();
}

fn all(cases: &[(&str, &str)]) {
    for (line, said) in cases {
        assert_eq!(desk().run(line), *said, "{line}");
    }
}

#[test]
fn lists_and_choices() {
    all(&[
        ("echo a; echo b", "a\nb"),
        ("true && echo a || echo b", "a"),
        ("false && echo a || echo b", "b"),
        ("! false && echo a", "a"),
        ("if true; then echo a; else echo b; fi", "a"),
        ("if false; then echo a; elif true; then echo b; else echo c; fi", "b"),
        ("if false; then echo a; fi; echo $?", "0"),
        ("false; echo $?", "1"),
        ("cat nothing || echo none", "~/nothing: not found\nnone"),
        ("cat nothing 2>/dev/null || echo none", "none"),
        ("case a.d64 in *.crt) echo no;; *.t64|*.d64) echo yes;; *) echo other;; esac", "yes"),
        ("case x in a) echo a;; esac; echo $?", "0"),
        ("{ echo a; echo b; } | tail 1", "b"),
        ("( cd /games; pwd ); pwd", "/games\n/home"),
        ("x=1; ( x=2 ); echo $x", "1"),
        ("foo; echo after", "foo: no such command. help shows them all\nafter"),
        ("# nothing", ""),
        ("echo a # b", "a"),
    ]);
}

#[test]
fn loops() {
    all(&[
        ("for i in 1 2 3; do echo $i; done", "1\n2\n3"),
        ("for i in; do echo $i; done", ""),
        ("n=0; while [ $n -lt 3 ]; do n=$((n + 1)); echo $n; done", "1\n2\n3"),
        ("n=3; until [ $n = 0 ]; do n=$((n-1)); done; echo $n", "0"),
        ("for i in 1 2 3 4; do if [ $i = 2 ]; then continue; fi; if [ $i = 4 ]; then break; fi; echo $i; done", "1\n3"),
        ("for a in 1 2; do for b in 1 2; do break 2; done; echo no; done; echo end", "end"),
        ("for a in 1 2; do for b in 1 2; do continue 2; done; echo no; done; echo end", "end"),
        ("for i in $(seq 3 -1 1); do printf '%s,' $i; done", "3,2,1,"),
        ("cat notes.txt | while read a b; do echo \"$b|$a\"; done", "|one\nwords|two\n|three\n|four\n|fünf"),
        // The last stage runs here, so it counts for what comes after.
        ("n=0; cat notes.txt | while read a; do n=$((n+1)); done; echo $n", "5"),
        ("while read a; do echo \"<$a>\"; done < notes.txt | head 2", "<one>\n<two words>"),
        ("while true; do echo y; done | head 3", "y\ny\ny"),
        ("for i in 1 2; do echo $i; done > x; cat x", "1\n2"),
        ("seq 5 | { read a; read b; echo $b$a; cat; }", "21\n3\n4\n5"),
        ("for f in *.txt; do echo \"$f\"; done", "Ein Brief.txt\nnotes.txt"),
        ("for f in /games/c64/*a*.d64; do basename \"$f\" .d64; done", "Galaga\nGiana Sisters\nKrakout\nÜberfall"),
    ]);
}

/// The card isn't asked, and nothing waits longer than it has to.
#[test]
fn loops_are_quick() {
    let mut d = desk();
    let (asked, start) = (d.world.asked, d.now);
    d.shell.text("n=0; while [ $n -lt 2000 ]; do n=$((n+1)); case $n in *9[0-8]) ;; esac; done; echo $n\n");
    d.turn();
    while d.shell.is_busy() {
        d.turn();
    }
    assert_eq!(d.last(), "2000");
    assert!(d.world.asked == asked && d.now - start < 600_000, "{} {}", d.world.asked - asked, d.now - start);
}

#[test]
fn values() {
    all(&[
        ("x=5; echo $x ${x}a \"$x\" '$x' \\$x", "5 5a 5 $x $x"),
        ("x='a  b'; echo $x; echo \"$x\"", "a b\na  b"),
        ("echo ${x:-none} ${x-none} ${x:=set} $x", "none none set set"),
        ("x=; echo \"${x:-a}${x-b}\"; echo ${x:+c}", "a\n"),
        ("x=/a/b.tar.gz; echo ${x##*/} ${x%.*} ${x%%.*} ${x#/a} ${#x}", "b.tar.gz /a/b.tar /a/b /b.tar.gz 11"),
        ("echo $((1 + 2 * 3)) $((7 % 4)) $((0x10)) $(( $((2)) * 2 ))", "7 3 16 4"),
        ("echo $((1 / 0)); echo $?", "$((: can't divide by 0\n1"),
        ("echo $(echo a; echo b)", "a b"),
        ("echo \"$(echo a; echo b)\"", "a\nb"),
        ("echo `echo a`", "a"),
        ("x=$(false); echo $?", "1"),
        ("x=$(cd /games; pwd); echo $x; pwd", "/games\n/home"),
        ("echo $(ls /games/c64 | wc -l)", "5"),
        ("volume=40; echo $volume", "40"),
        ("volume=$((volume + 5)); echo $volume", "70"),
        ("volume=400; echo $?", "volume: goes from 0 to 100\n1"),
        ("x=1 echo $x; echo \"[$x]\"", "\n[]"),
        ("hex notes.txt | from $0002 | head 1; echo $0400 $d020", "0000  6f 6e 65 0a 74 77 6f 20  77 6f 72 64 73 0a 74 68  one.two words.th\n$0400 $d020"),
        ("echo ${x?missing}; echo no", "x: missing"),
        ("echo '*' \"*.txt\" *.none *.TXT", "* *.txt *.none Ein Brief.txt notes.txt"),
        ("set -- a 'b c' d; echo $# $2; shift; echo \"$1\"; for i in \"$@\"; do echo $i; done", "3 b c\nb c\nb c\nd"),
        ("unset x; echo \"$x\"", ""),
        ("echo ~ $HOME $PWD", "/home /home /home"),
        ("IFS=:; x=a:b::c; for i in $x; do echo \"<$i>\"; done", "<a>\n<b>\n<>\n<c>"),
    ]);
}

#[test]
fn functions() {
    all(&[
        ("f() { echo \"$1-$#\"; }; f a b; f", "a-2\n-0"),
        ("fn hello(name, n) { echo \"$name $n\"; }; hello you 3; echo \"[$name]\"", "you 3\n[]"),
        ("f() { local x=2; y=3; }; x=1; f; echo $x$y", "13"),
        ("f() { return 3; echo no; }; f; echo $?", "3"),
        ("fac() { if [ $1 -le 1 ]; then echo 1; else echo $(($1 * $(fac $(($1 - 1))))); fi; }; fac 5", "120"),
        ("f() { echo a; echo b; }; f | tail 1; f > x; cat x | wc -l", "b\n2"),
        ("f() { for i in 1 2; do return; done; }; f; echo ok", "ok"),
        ("ls() { echo mine; }; ls", "mine"),
        ("local x", "local: only inside a function"),
    ]);
    // They stay for the next line; endless ones end.
    let mut d = desk();
    d.run("f() { echo here; }; x=1");
    assert_eq!(d.run("f; echo $x"), "here\n1");
    deep(|| {
        assert!(desk().run("g() { g; }; g").contains("too many things inside each other"));
        assert_eq!(desk().run("n=0; g() { n=$((n+1)); [ $n = 40 ] || g; }; g; echo $n"), "40");
    });
}

#[test]
fn files() {
    all(&[
        ("echo a > x; echo b >> x; cat < x", "a\nb"),
        ("cat \"~/Ein Brief.txt\" ~/\"Ein Brief.txt\"", "Schöne Grüße\nSchöne Grüße"),
        ("echo a > /dev/null; ls saves", ""),
        ("cat nothing 2> why; cat why", "~/nothing: not found"),
        ("{ echo a; cat nothing; } > x 2>&1; cat x", "a\n~/nothing: not found"),
        ("{ echo a; cat nothing; } 2>&1 | wc -l", "2"),
        ("> new; [ -e new ] && echo there; [ -s new ] || echo empty", "there\nempty"),
        ("[ -d saves ] && [ -f notes.txt ] && ! [ -e nothing/at/all ] && echo ok", "ok"),
        ("[ a = b -o 3 -gt 2 ] && echo ok", "ok"),
        ("[ 1 -lt x ]; echo $?", "test: x isn't a number\n1"),
        ("[ a = a", "[: ] is missing"),
        ("grep -q two notes.txt && echo yes; grep -q ten notes.txt || echo no", "yes\nno"),
        ("grep ten notes.txt; echo $?", "1"),
        ("mkdir -p a/b/c && [ -d a/b/c ] && echo made", "made"),
        ("dirname /a/b.c; basename /a/b.c .c; dirname x", "/a\nb\n."),
        ("printf '%-4s|%3d\\n' ab 7 c 10", "ab  |  7\nc   | 10"),
        ("printf '10\\n9\\n-1\\n' | sort -n", "-1\n9\n10"),
        ("date +%Y-%m", "2026-12"),
        ("rm -f none && echo ok", "ok"),
    ]);
}

#[test]
fn programs() {
    let mut d = desk();
    script(&mut d, "hello.sh", "#!/bin/sh\n# says hello\nname=${1:-you}\necho \"Hello $name\"\ncd /games\nexit 4\n");
    d.world.put("/programs", Kind::Folder, b"");
    d.world.put("/programs/count.sh", Kind::File, b"for i in \"$@\"\ndo\n  echo \"$i\"\ndone\r\n");
    assert_eq!(d.run("hello"), "Hello you");
    assert_eq!(d.run("echo $? \"$name\"; pwd"), "4\n/home");
    for line in ["hello.sh Bo", "./hello.sh Bo", "run hello.sh Bo", "run hello Bo", "/home/hello Bo", "hello Bo | cat"] {
        assert_eq!(d.run(line), "Hello Bo", "{line}");
    }
    d.run("cd /games");
    assert_eq!(d.run("count a 'b c'"), "a\nb c");
    d.run("cd");
    script(&mut d, "bad.sh", "echo a\nif true\necho b\n");
    assert_eq!(d.run("bad"), "bad.sh, line 4: if: then is missing");
    script(&mut d, "set.sh", "x=7\nf() { echo f; }\n");
    assert_eq!(d.run("set.sh; echo \"[$x]\"; . ./set.sh; echo $x; f"), "[]\n7\nf");
    script(&mut d, "strict.sh", "set -e\nfalse || true\nif false; then :; fi\necho a\nfalse\necho b\n");
    assert_eq!(d.run("strict; echo $?"), "a\n1");
    script(&mut d, "names.sh", "set -u\necho $nothing\necho b\n");
    assert_eq!(d.run("names"), "nothing: has no value");
    // Nobody is asked in there.
    script(&mut d, "tidy.sh", "echo new > notes.txt\nrm notes.txt\n[ -e notes.txt ] || echo gone\n");
    assert_eq!(d.run("tidy"), "gone");
    deep(|| {
        let mut d = desk();
        script(&mut d, "self.sh", "self\n");
        assert!(d.run("self").contains("too many things inside each other"));
    });
    assert_eq!(d.run("x=3; export x; echo 'echo $x' > e.sh; e"), "3");
}

#[test]
fn a_game_in_between() {
    let mut d = desk();
    script(&mut d, "play.sh", "echo before\nrun /games/c64/galaga.d64\necho after\n");
    let said = d.run("play");
    assert!(said.contains("before") && !said.contains("after"), "{said}");
    assert!(d.world.on_screen && d.shell.is_busy());
    d.world.freeze();
    d.settle();
    assert!(d.last().ends_with("after"), "{}", d.last());
    assert!(!d.shell.is_busy());
    // Nothing of it goes on once it is stopped.
    d.run("for i in 1 2 3; do go; echo $i; done");
    let said = |d: &Desk| common::whole(d.shell.transcript(), 80).lines().filter(|l| ["1", "2", "3"].contains(l)).collect::<String>();
    assert_eq!(said(&d), "");
    for n in ["1", "12", "123"] {
        assert!(d.world.on_screen);
        d.world.freeze();
        d.settle();
        assert_eq!(said(&d), n);
    }
    assert!(!d.shell.is_busy());
}

#[test]
fn reads_what_is_typed() {
    let mut d = desk();
    d.run("read -p 'Who?' a b; echo \"<$a><$b>\"");
    assert!(d.last().ends_with("Who?") && d.shell.is_busy());
    assert!(d.run("Bo  and more").ends_with("<Bo><and more>"), "{}", d.last());
    d.run("read x; echo \"[$x]\"");
    d.press(0x28);
    assert!(d.last().ends_with("[]"));
    assert_eq!(d.run("echo there"), "there");
}

#[test]
fn endless_ones_stop() {
    for line in ["while true; do :; done", "while :; do echo a; done > x", "while :; do echo a; done | grep b", "sleep 1000", "read x", "while :; do x=$(echo a); done", "f() { while :; do ls; done; }; f | wc"] {
        let mut d = desk();
        d.shell.text(line);
        d.shell.text("\n");
        let start = std::time::Instant::now();
        (0..400).for_each(|_| d.turn());
        assert!(d.shell.is_busy() && start.elapsed().as_secs() < 5, "{line}");
        d.shell.key(0xE0, true);
        d.shell.key(6, true);
        d.shell.key(6, false);
        d.shell.key(0xE0, false);
        d.settle();
        assert!(d.last().ends_with("stopped"), "{line}");
        assert_eq!(d.run("echo there"), "there", "{line}");
    }
}

/// The kernel has 4 MB for all. `cargo test --release` tells how it is there.
#[test]
#[ignore]
fn stack() {
    for size in [256, 512, 768, 1024, 1536, 2048, 4096] {
        let me = std::env::current_exe().unwrap();
        let ok = std::process::Command::new(me).args(["--ignored", "--exact", "deepest", "--test-threads", "1"]).env("RUST_MIN_STACK", (size * 1024).to_string()).output().unwrap().status.success();
        println!("{size} KB: {ok}");
        if ok {
            return;
        }
    }
}

#[test]
#[ignore]
fn deepest() {
    assert!(desk().run("g() { echo $(g); }; g").contains("too many"));
    assert!(desk().run("g() { if true; then g | cat; fi; }; g").contains("too many"));
    assert!(desk().run("g() { for i in 1; do { ( g > x ); }; done; }; g").contains("too many"));
}
