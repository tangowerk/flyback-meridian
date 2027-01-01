//! Lines and files as POSIX has them.
mod common;

use common::{Desk, Fake};
use flyback_home::Kind;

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

/// Nor at the prompt does it stand for the folder one is in.
#[test]
fn an_empty_name() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    for line in ["\"\"", "''", "\"$none\"", "! ''"] {
        assert_eq!(d.run(line), "\"\": not found", "{line}");
    }
    assert_eq!(d.run("''; echo $?"), "\"\": not found\n127");
    // It asks nothing, since there is nothing to be removed.
    assert_eq!(d.run("rm -r \"$none\""), "rm: \"\": not found");
    assert!(d.world.has("/home/notes.txt"));
}

/// The next line at the prompt still knows how the one before it went.
#[test]
fn the_code_of_the_line_before() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("(exit 3)");
    d.run("a=$?");
    assert_eq!(d.run("echo $a $?"), "3 0");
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
        ("cat nothing || echo none", "cat: ~/nothing: not found\nnone"),
        ("cat nothing 2>/dev/null || echo none", "none"),
        ("case a.d64 in *.crt) echo no;; *.t64|*.d64) echo yes;; *) echo other;; esac", "yes"),
        ("case x in a) echo a;; esac; echo $?", "0"),
        ("{ echo a; echo b; } | tail -n 1", "b"),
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
        ("while read a; do echo \"<$a>\"; done < notes.txt | head -n 2", "<one>\n<two words>"),
        ("while true; do echo y; done | head -n 3", "y\ny\ny"),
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
        // Scripts call too many things so: the setting has only its command.
        ("status=$(false); echo \"[$status]\"; false; status=$?; echo $((status + 1)); status() { echo mine; }; status", "[]\n2\nmine"),
        ("volume=400; echo $?", "volume: goes from 0 to 100\n2"),
        ("x=1 echo $x; echo \"[$x]\"", "\n[]"),
        ("hex notes.txt | from $0002 | head -n 1; echo $0400 $d020", "0000  6f 6e 65 0a 74 77 6f 20  77 6f 72 64 73 0a 74 68  one.two words.th\n$0400 $d020"),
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
        ("f() { echo a; echo b; }; f | tail -n 1; f > x; cat x | wc -l", "b\n2"),
        ("f() { for i in 1 2; do return; done; }; f; echo ok", "ok"),
        ("ls() { echo mine; }; ls", "mine"),
        ("local x", "local: only inside a function"),
    ]);
    // They stay for the next line; endless ones end.
    let mut d = desk();
    d.run("f() { echo here; }; x=1");
    assert_eq!(d.run("f; echo $x"), "here\n1");
    deep(|| {
        assert_eq!(desk().run("fac() { if [ $1 -le 1 ]; then echo 1; else echo $(($1 * $(fac $(($1 - 1))))); fi; }; fac 5"), "120");
        assert!(desk().run("g() { g; }; g").contains("too many things inside each other"));
        assert_eq!(desk().run("fac() { if [ $1 -le 1 ]; then echo 1; else echo $(($1 * $(fac $(($1 - 1))))); fi; }; fac 5"), "120");
        assert_eq!(desk().run("n=0; g() { n=$((n+1)); [ $n = 40 ] || g; }; g; echo $n"), "40");
    });
}

#[test]
fn files() {
    all(&[
        ("echo a > x; echo b >> x; cat < x", "a\nb"),
        ("cat \"~/Ein Brief.txt\" ~/\"Ein Brief.txt\"", "Schöne Grüße\nSchöne Grüße"),
        ("echo a > /dev/null; ls saves", ""),
        ("cat nothing 2> why; cat why", "cat: ~/nothing: not found"),
        ("{ echo a; cat nothing; } > x 2>&1; cat x", "a\ncat: ~/nothing: not found"),
        ("{ echo a; cat nothing; } 2>&1 | wc -l", "2"),
        ("> new; [ -e new ] && echo there; [ -s new ] || echo empty", "there\nempty"),
        ("[ -d saves ] && [ -f notes.txt ] && ! [ -e nothing/at/all ] && echo ok", "ok"),
        ("[ a = b -o 3 -gt 2 ] && echo ok", "ok"),
        ("[ 1 -lt x ]; echo $?", "test: x isn't a number\n2"),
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
fn texts_in_a_script() {
    let mut d = desk();
    script(&mut d, "here.sh", "x=5\ncat <<END | tr a-z A-Z\na $x $((x + 1)) $(echo b) \\$x \"q\" ~\n  END\nEND\necho next\nwhile read a b; do echo \"$b $a\"; done <<-'E O'\n\t1 $x\n\t\t2 y\n\tE O\ncat <<A; cat <<B\n1\nA\n2\nB\n");
    assert_eq!(d.run("here"), "A 5 6 B $X \"Q\" ~\n  END\nnext\n$x 1\ny 2\n1\n2");
    script(&mut d, "bad.sh", "echo a\ncat <<END\nb\n");
    assert_eq!(d.run("bad"), "bad.sh, line 2: <<: END is missing");
    // Typed: it asks for the lines.
    assert_eq!(d.run("cat <<END > text"), "The text, line by line. END ends it.");
    d.run("one $HOME");
    d.run("");
    d.run("END");
    assert_eq!(d.world.data("/home/text"), "one /home\n\n");
    assert!(!d.shell.is_busy());
}

#[test]
fn a_text_as_a_line() {
    all(&[
        ("x='echo a; echo $y'; y=3; eval \"$x\"", "a\n3"),
        ("n=v; eval \"$n=7\"; echo $v; eval \"echo \\$$n\"", "7\n7"),
        ("eval echo a b > f; cat f", "a b"),
        ("eval 'if'", "eval: if: a command is missing"),
        ("false; eval ''; echo $?", "0"),
        ("for i in 1 2 3; do eval 'if [ $i = 2 ]; then break; fi'; echo $i; done", "1"),
        ("echo x | eval 'read a; echo $a$a'", "xx"),
        ("echo 'echo in; return; echo no' > s.sh; . ./s.sh > f; echo out; cat f", "out\nin"),
    ]);
}

#[test]
fn what_is_done_at_the_end() {
    let mut d = desk();
    script(&mut d, "t.sh", "trap 'echo end $?; rm -f tmp' EXIT\necho x > tmp\necho a\n[ \"$1\" ] && exit 3\nfalse\n");
    assert_eq!(d.run("t; echo $?"), "a\nend 1\n1");
    assert_eq!(d.run("t x; echo $?"), "a\nend 3\n3");
    assert!(!d.world.has("/home/tmp"));
    all(&[
        ("( trap 'echo end' EXIT; echo a ); echo b", "a\nend\nb"),
        ("( trap 'echo end; exit 4' 0; exit 2 ); echo $?", "end\n4"),
        ("( trap 'echo end' EXIT; trap - EXIT; echo a )", "a"),
        ("( trap 'echo end' EXIT; ( echo in ) ) | cat", "in\nend"),
        ("( set -e; trap 'echo end' EXIT; false; echo no ); echo $?", "end\n1"),
        ("trap 'echo end' EXIT", "trap: only in a script or in ( )"),
        ("( trap 'x' NONE )", "trap: NONE isn't known, only EXIT, INT and ERR"),
    ]);
}

fn ctrl_c(d: &mut Desk) {
    for (key, down) in [(0xE0, true), (6, true), (6, false), (0xE0, false)] {
        d.shell.key(key, down);
    }
    d.settle();
}

#[test]
fn a_file_is_followed() {
    let mut d = desk();
    d.world.put("/home/log", Kind::File, b"one\ntwo\nthree\n");
    let grows = |d: &mut Desk, line: &str, steps: &[(&str, &str)]| {
        d.world.put("/home/log", Kind::File, b"one\ntwo\nthree\n");
        d.shell.text(&format!("{line}\n"));
        for (text, said) in steps {
            if !text.is_empty() {
                d.world.put("/home/log", Kind::File, text.as_bytes());
            }
            (0..2500).for_each(|_| d.turn());
            assert_eq!(d.last().trim_end(), *said, "{line}");
        }
    };
    let steps = [("", "two\nthree"), ("one\ntwo\nthree\nfour\nfi", "two\nthree\nfour\nfi"), ("one\ntwo\nthree\nfour\nfive\n", "two\nthree\nfour\nfive"), ("new\n", "two\nthree\nfour\nfive\nnew")];
    grows(&mut d, "tail -n 2 -f log", &steps);
    assert!(d.shell.is_busy());
    ctrl_c(&mut d);
    assert!(!d.shell.is_busy());
    // Whoever has enough ends it.
    grows(&mut d, "tail -fn1 log | grep -m 2 r", &[("", "three"), ("one\ntwo\nthree\nx\nfour\n", "three\nfour")]);
    assert!(!d.shell.is_busy());
    d.world.put("/home/b", Kind::File, b"");
    assert_eq!(d.run("tail -f log b"), "tail: -f follows one file");
    assert_eq!(d.run("echo a | tail -f"), "a");
}

#[test]
fn what_is_done_when_stopped() {
    let mut d = desk();
    script(&mut d, "inner.sh", "trap 'echo inner; rm tmp' EXIT\necho x > tmp\nwhile true; do sleep 1; done\n");
    script(&mut d, "outer.sh", "trap 'echo outer; while true; do sleep 1; done' INT\ntrap 'echo never' EXIT\ninner\necho no\n");
    for (line, said) in [("inner", "stopped\ninner"), ("inner | cat", "stopped\ninner"), ("( inner ) > x", "stopped\ninner")] {
        d.shell.text(&format!("{line}\n"));
        (0..500).for_each(|_| d.turn());
        assert!(d.world.has("/home/tmp") && d.shell.is_busy());
        ctrl_c(&mut d);
        assert_eq!(d.last(), said, "{line}");
        assert!(!d.world.has("/home/tmp") && !d.world.has("/home/x") && !d.shell.is_busy());
    }
    // One that never ends can be stopped, too.
    d.shell.text("outer\n");
    (0..500).for_each(|_| d.turn());
    ctrl_c(&mut d);
    assert_eq!(d.last(), "stopped\ninner\nouter");
    assert!(d.shell.is_busy());
    ctrl_c(&mut d);
    assert_eq!(d.last(), "stopped\ninner\nouter\nstopped");
    assert!(!d.shell.is_busy());
    assert_eq!(d.run("echo ok"), "ok");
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
    for size in (1024..=4096).step_by(128) {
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
    assert!(desk().run("echo 'sh ~/r | cat' > ~/r; sh ~/r").contains("too many"));
    assert!(desk().run("export g='sh -c \"$g\"'; sh -c \"$g\"").contains("too many"));
}

/// A function that calls itself in a pipe: each level has all stages of it, and the sum of them counts, not the levels alone.
#[test]
fn the_stack_is_enough() {
    let size = if cfg!(debug_assertions) { 24 << 20 } else { 3 << 20 };
    let run = move |line: &str| {
        let line = line.to_string();
        let test = move || {
            let mut d = desk();
            d.shell.set_stack(size);
            d.run(&line);
            // A level in each turn, without a word.
            while d.shell.is_busy() {
                d.settle();
            }
            let said = d.last();
            // Then it goes on as if nothing had been.
            assert_eq!(d.run("echo a $# | cat; f() { echo f $1; }; f 2"), "a 0\nf 2", "{line}");
            said
        };
        std::thread::Builder::new().stack_size(size * 4 / 3).spawn(test).unwrap().join().unwrap()
    };
    let (args, reads) = (" | xargs echo", " | while read x; do echo $x; done");
    for line in [
        "f() { f; }; f".to_string(),
        format!("f() {{ f{}; }}; f", args.repeat(5)),
        format!("f() {{ f{}; }}; f", args.repeat(49)),
        format!("f() {{ f{}; }}; f", reads.repeat(49)),
        format!("f() {{ f{} > x; }}; f", reads.repeat(5)),
        format!("f() {{ echo $(f{}); }}; f", args.repeat(4)),
        format!("f() {{ sh -c 'echo a'{} | f; }}; f", args.repeat(9)),
        format!("echo '. ~/r{}' > ~/r; . ~/r", args.repeat(9)),
        "f() { awk 'BEGIN { system(\"f\") }'; }; f".to_string(),
        format!("f() {{ awk 'BEGIN {{ \"f{}\" | getline x; print x }}'; }}; f", args.repeat(9)),
        // Whoever reads the pipe is further down than where it was begun.
        "g() { if [ $1 -gt 0 ]; then g $(($1 - 1)); else echo a; fi; }; r() { if [ $1 -gt 0 ]; then r $(($1 - 1)); else read x; g 90; echo $x; fi; }; g 90 | r 90".to_string(),
    ] {
        assert!(run(&line).contains("too many things inside each other"), "{line}: {}", run(&line));
    }
    assert_eq!(run(&format!("echo a{}", args.repeat(49))), "a");
}

/// How much stack a pipe of so many stages needs, for each kind of stage: `cargo test --release ... -- --ignored --exact widths --nocapture`.
#[test]
#[ignore]
fn widths() {
    for stage in ["cat", "xargs echo", "while read x; do echo $x; done", "sh -c cat", "( cat )", "f", "tee x"] {
        for count in [10, 30, 100] {
            let line = format!("f() {{ xargs echo; }}; echo a{}", format!(" | {stage}").repeat(count));
            for size in [64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768] {
                let me = std::env::current_exe().unwrap();
                let run = std::process::Command::new(me).args(["--ignored", "--exact", "width", "--test-threads", "1"]).env("RUST_MIN_STACK", (size * 1024).to_string()).env("LINE", &line).output().unwrap();
                if run.status.success() {
                    println!("{count} times {stage}: {size} KB");
                    break;
                }
            }
        }
    }
}

#[test]
#[ignore]
fn width() {
    // Only `widths` calls it with one.
    let Ok(line) = std::env::var("LINE") else { return };
    let mut d = desk();
    if let Ok(file) = std::env::var("FILE") {
        d.world.put("/home/a.sh", Kind::File, &std::fs::read(file).unwrap());
    }
    println!("{}", d.run(&line));
}

/// Names of scripts and apps are looked for in the folders of `$PATH`, behind the commands.
#[test]
fn the_path() {
    let make = || {
        let mut d = Desk::new(Fake::new(), "/games", 80);
        for folder in ["/home/bin", "/home/tools", "/programs"] {
            d.world.put(folder, Kind::Folder, b"");
        }
        for (name, text) in [
            ("/home/bin/hello.sh", "echo \"hello $1\""), ("/home/bin/plain", "echo plain $#"), ("/home/bin/ls.sh", "echo mine"), ("/home/bin/dir.sh", "echo my dir"), ("/home/bin/snake", "#!/usr/bin/env python3\nprint(1)"),
            ("/home/bin/wrapped", "#! /usr/bin/env bash\necho bash"), ("/home/bin/notes.txt", "a text"), ("/home/bin/some.data", "echo no"), ("/home/bin/both.sh", "echo first"), ("/home/tools/both.sh", "echo second"), ("/home/tools/tool", "echo tool"),
            ("/programs/old.sh", "echo old"), ("/games/here.sh", "echo here"), ("/games/marked", "#!/bin/sh\necho marked"), ("/games/README", "read me"), ("/home/values.conf", "x=7"),
        ] {
            d.world.put(name, Kind::File, text.as_bytes());
        }
        d
    };
    for (line, said) in [
        ("echo $PATH; sh -c 'echo $PATH'", "/home/bin:/apps\n/home/bin:/apps"),
        ("hello you; plain a b; HELLO", "hello you\nplain 2\nhello"),
        // Built-in commands go first, names of other systems last.
        ("ls -d /home; dir", "/home\nmy dir"),
        ("wrapped", "bash"),
        ("snake; echo $?", "snake: is for python3, which isn't here\n126"),
        ("notes.txt", "notes.txt: no such command. help shows them all"),
        ("old; here; ./here.sh; ./here; ./marked; marked", "old\nhere\nhere\nhere\nmarked\nmarked"),
        ("./README; README", "read me\nread me"),
        ("tool; echo $?", "tool: no such command. help shows them all\n127"),
        ("PATH=$PATH:/home/tools; tool; both; PATH=/home/tools:$PATH; both", "tool\nfirst\nsecond"),
        ("PATH=/home/tools tool; tool", "tool\ntool: no such command. help shows them all"),
        ("PATH=; hello; ls -d /home", "hello: no such command. help shows them all\n/home"),
        ("PATH=/home/tools; sh -c 'tool; hello; echo $PATH'", "tool\nhello: no such command. help shows them all\n/home/tools"),
        ("hello() { echo function; }; hello; command hello", "function\nhello"),
        (". /home/values.conf; echo $x; cd /home; . values.conf; . nothing; echo $?", "7\n.: ~/nothing: not found\n1"),
        ("hello a | cat; hello b | wc -l; echo $(plain)", "hello a\n1\nplain 0"),
        ("type hello ls if old here volume dir nosuch", "nosuch: not found\nhello is a script: /home/bin/hello.sh\nls is built in\nif is a word of the shell\nold is a script: /programs/old.sh\nhere is a script: /games/here.sh\nvolume is a setting\ndir is a script: /home/bin/dir.sh"),
        ("which hello ls; which hello ls | cat; command -v ls plain; type del", "hello is a script: /home/bin/hello.sh\nls is built in\n/home/bin/hello.sh\nls\nls\n/home/bin/plain\ndel is known here: rm"),
        ("for i in 1 2; do hello $i; done", "hello 1\nhello 2"),
    ] {
        assert_eq!(make().run(line), said, "{line}");
    }
    let mut d = make();
    d.world.put("/apps", Kind::Folder, b"");
    d.world.put("/apps/ringlet", Kind::Game, b"");
    d.run("ringlet");
    assert_eq!(d.world.guest.take().unwrap().title, "ringlet");
    d.settle();
    assert_eq!(d.run("ringlet --help; echo $?"), "ringlet: is an app and takes no words. Use: ringlet\n2");
    assert_eq!(d.run("which ringlet"), "ringlet is an app: /apps/ringlet");
    d.run("export PATH=$PATH:/home/tools");
    assert_eq!(d.run("tool"), "tool", "it stays for the next line");
}

/// `read` in front of somebody: with one key, unseen, and not for ever.
#[test]
fn it_asks_somebody() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("read -n 1 -p 'Go on? ' x; echo \"<$x>\"");
    d.shell.text("y");
    d.settle();
    assert!(d.last().ends_with("<y>"), "{}", d.last());
    d.run("read -s -p 'Word? ' x; echo \"${#x}\"");
    d.shell.text("abc");
    d.settle();
    assert_eq!(d.shell.transcript().typing, "***");
    d.run("");
    assert!(d.last().ends_with('3') && !d.last().contains("abc"), "{}", d.last());
    d.run("read -t 2 x; echo \"$? <$x>\"");
    (0..2100).for_each(|_| d.turn());
    assert!(d.last().ends_with("142 <>"), "{}", d.last());
    assert_eq!(d.run("echo free"), "free");
    d.run("ls | while read -r f; do read -r x < /dev/tty; echo \"$f: $x\"; break; done");
    d.run("mine");
    assert!(d.last().ends_with(": mine"), "{}", d.last());
}

#[test]
fn a_text_inside_of_something() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    for line in ["x=$(cat <<E", "hi", "E"] {
        d.run(line);
    }
    d.run("); echo \"<$x>\"");
    assert!(d.last().ends_with("<hi>"), "{}", d.last());
}

/// At the prompt it is only for its line.
#[test]
fn where_exec_leads() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("exec > log; echo a; echo b > /dev/tty; echo c >&2; exec > /dev/tty; echo d"), "b\nc\nd");
    assert_eq!(d.world.data("/home/log"), "a\n");
    d.run("exec > log; echo b");
    assert_eq!(d.run("cat log; exec 2>/dev/null; cat none"), "b");
    assert_eq!(d.run("cat none"), "cat: ~/none: not found");
    assert!(d.shell.exec("exec > log 2>&1; echo c; cat none"));
    d.settle();
    let heard = d.shell.hear();
    assert!(heard.out.is_empty() && heard.errors.is_empty());
    assert_eq!(d.world.data("/home/log"), "c\ncat: ~/none: not found\n");
    // Whoever stops it is out of it, too.
    d.world.put("/home/s.sh", Kind::File, b"trap 'echo bye' INT\nexec > log\nsleep 100\n");
    d.run("./s.sh");
    d.shell.key(0xE0, true);
    d.press(0x06);
    d.shell.key(0xE0, false);
    assert!(d.last().ends_with("bye"), "{}", d.last());
}

/// Those in docs/shell.md do what it says.
#[test]
fn scripts_of_the_docs() {
    let docs = include_str!("../../../docs/shell.md");
    let mut d = Desk::new(Fake::new(), "/", 80);
    d.world.put("/home/bin", Kind::Folder, b"");
    let scripts = docs.split("```sh\n# ").skip(1).map(|s| s.split("```").next().unwrap().split_once('\n').unwrap());
    // What the menu writes is in tests/filing.rs.
    let scripts = scripts.filter(|(name, _)| !name.starts_with("---"));
    let mut names = Vec::new();
    for (name, text) in scripts {
        d.world.put(&format!("/home/bin/{name}"), Kind::File, text.as_bytes());
        names.push(name);
    }
    assert_eq!(names, ["evening.sh", "backup.sh", "any.sh", "autoexec.sh"]);
    d.world.put("/saves", Kind::Folder, b"");
    d.world.put("/saves/c64", Kind::Folder, b"");
    d.world.put("/saves/c64/one.sta", Kind::File, b"1");
    d.world.put("/saves/c64/two.sta", Kind::File, b"2");
    assert!(d.run("backup").contains("2 files are in /home/backup/20"), "{}", d.last());
    assert!(d.run("backup || echo no").contains("There is one of today already\nno"), "{}", d.last());
    assert!(d.run("find /home/backup -name one.sta").ends_with("/saves/c64/one.sta (1)"), "{}", d.last());
    assert!(d.run("any amiga").contains("not found"), "{}", d.last());
    assert!(d.run("any").contains("Today it is "), "{}", d.last());
    let title = d.last().split("Today it is ").nth(1).unwrap().lines().next().unwrap().to_string();
    assert!(d.world.guest.as_ref().is_some_and(|g| g.title == title), "{title}");
    let mut d2 = Desk::new(Fake::new(), "/", 80);
    d2.world.nodes = d.world.nodes.clone();
    d2.run("evening krakout");
    assert_eq!(d2.world.guest.as_ref().unwrap().title, "Krakout");
    d2.world.freeze();
    d2.settle();
    assert_eq!(d2.run("echo $volume"), "15");
    d2.world.put("/apps", Kind::Folder, b"");
    d2.world.put("/apps/ringlet", Kind::Game, b"");
    d2.shell.startup("/home/bin/autoexec.sh");
    d2.settle();
    assert_eq!(d2.world.guest.as_ref().unwrap().title, "ringlet", "{}", d2.last());
    d2.world.freeze();
    d2.settle();
    assert_eq!(d2.run("echo $volume; alias ll"), "60\nalias ll=\"ls -l\"");
}
