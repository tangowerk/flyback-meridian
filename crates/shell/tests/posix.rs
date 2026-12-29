//! The same scripts here and in a shell of the PC (`dash`, or `bash` as POSIX wants it): both say the same.
//! Files that they make are compared, too. Words of errors are each shell's own, so they aren't.
mod common;

use common::{Desk, Fake};
use luneo_beam_home::Kind;
use std::{fs, path::PathBuf, process::{Command, Stdio}};

/// In the folder that every script starts in.
const FILES: &[(&str, &str)] = &[
    ("fruit.txt", "apple 3 red\nbanana 12 yellow\ncherry 7 red\ndate 1 brown\nelder berry 5 black\n"),
    ("numbers.txt", "10\n9\n2\n33\n2\n1\n"),
    ("table.csv", "id,name,size\n1,one,100\n2,two,\n3,three,-5\n"),
    ("mixed.txt", "Hello World\n  indented line\n\nfoo.bar foo-bar foobar\na\\b [x] a*b\n\ttab\there\nlast line without end"),
    ("sub/inner.txt", "inside\n"),
];

fn shells() -> Vec<(&'static str, &'static [&'static str])> {
    let there = |name: &str| Command::new(name).args(["-c", ":"]).status().is_ok_and(|s| s.success());
    [("dash", &[][..]), ("bash", &["--posix"][..])].into_iter().filter(|(name, _)| there(name)).collect()
}

/// What it says and how it ends, on the PC.
fn there(shell: &str, options: &[&str], script: &str) -> (String, i32) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("posix-{}-{n}", std::process::id()));
    for (name, text) in FILES {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let out = Command::new(shell).args(options).args(["-c", script, "script", "one", "two words", "three"]).current_dir(&folder).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stderr(Stdio::null()).output().unwrap();
    fs::remove_dir_all(&folder).unwrap();
    (String::from_utf8_lossy(&out.stdout).into_owned(), out.status.code().unwrap_or(-1))
}

/// The same in Beam: a script with these three words behind it.
fn here(script: &str) -> (String, i32, String) {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.put("/home/w", Kind::Folder, b"");
    d.world.put("/home/w/sub", Kind::Folder, b"");
    for (name, text) in FILES {
        d.world.put(&format!("/home/w/{name}"), Kind::File, text.as_bytes());
    }
    d.world.put("/home/script.sh", Kind::File, script.as_bytes());
    assert!(d.shell.exec("cd w; ../script.sh one 'two words' three"));
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    for _ in 0..1_000_000 {
        d.turn();
        let heard = d.shell.hear();
        out.extend(heard.out);
        errors.extend(heard.errors);
        if let Some(code) = heard.done {
            return (String::from_utf8_lossy(&out).into_owned(), code, String::from_utf8_lossy(&errors).into_owned());
        }
    }
    panic!("never ends: {script}");
}

/// Each of them alone, all shells of the PC against ours. Without optimization every call takes much more of the stack.
fn same(scripts: &'static [&'static str]) {
    std::thread::Builder::new().stack_size(128 << 20).spawn(|| compare(scripts)).unwrap().join().unwrap();
}

fn compare(scripts: &[&str]) {
    let shells = shells();
    let mut wrong = 0;
    for script in scripts {
        let (out, code, errors) = here(script);
        for (shell, options) in &shells {
            let theirs = there(shell, options, script);
            if (&out, code) != (&theirs.0, theirs.1) {
                wrong += 1;
                eprintln!("--- {script}\n{shell} ({}): {:?}\nBeam ({code}): {out:?}\nand: {errors:?}", theirs.1, theirs.0);
            }
        }
    }
    assert!(wrong == 0, "{wrong} differ");
}

#[test]
fn the_language() {
    same(&[
        "echo \"$1|$2|$#\"; shift; echo \"$1\"; shift 2; echo $#",
        "for i; do echo \"<$i>\"; done; for i in \"$*\"; do echo \"<$i>\"; done",
        "x=5; y=$((x*2+1)); echo $y $((y%4)) $((y>5?1:0)) $((x+=2)) $x",
        "f() { local a=1; a=2; return 3; }; a=0; f; echo $? $a",
        "f() { echo \"$# $1\"; }; f a b; f 'a b'; f",
        "x='a b  c'; echo $x; echo \"$x\"; set -- $x; echo $#",
        "x=abc.tar.gz; echo ${x%.*} ${x%%.*} ${x#*.} ${x##*.} ${#x}",
        "unset x; echo ${x:-d} ${x-d} ${x:+s}. ${x:=n} $x ${x:+s}",
        "x=; echo ${x:-d} [${x-d}] [${x+s}]",
        "(exit 3); echo $?; ! true; echo $?; ! false; echo $?",
        "true && echo a || echo b; false && echo a || echo b",
        "if false; then echo a; elif true; then echo b; else echo c; fi",
        "i=0; while [ $i -lt 3 ]; do i=$((i+1)); [ $i = 2 ] && continue; echo $i; done",
        "i=0; until [ $i -ge 3 ]; do i=$((i+1)); done; echo $i",
        "for a in 1 2; do for b in 1 2; do [ $b = 2 ] && continue 2; echo $a$b; done; done",
        "for a in 1 2 3; do [ $a = 2 ] && break; echo $a; done; echo $?",
        "case hello in h*o) echo yes;; *) echo no;; esac; case a in b|a) echo ab;; esac",
        "case '*' in '*') echo star;; esac; case x in [!a-c]) echo not;; esac; case é in ?) echo one;; esac",
        "x='*'; echo \"$x\" '$x' \\$x \"\\$x\"",
        "echo *.txt; echo sub/*; echo *.none; echo '*'; echo [fn]*.txt",
        "cat <<END\n$1 $((1+1)) $(echo x) \\$1\nEND\ncat <<'END'\n$1\nEND\ncat <<-END\n\tshort\n\tEND",
        "x=1; (x=2; echo $x); echo $x; { x=3; }; echo $x",
        "echo a | { read x; echo \"[$x]\"; }; printf 'a b c\\nd\\n' | while read x y; do echo \"$y-$x\"; done",
        "set -e; false || true; echo on; false; echo never",
        "set -e; if false; then :; fi; ! true; echo on; (exit 4); echo never",
        "set -u; echo ${nothing-d}; (echo $nothing; echo never) || echo ended",
        "trap 'echo bye' EXIT; echo hello; exit 7",
        "x=$(printf 'a\\n\\n\\n'); echo \"[$x]\"; echo \"$(echo \"a  b\")\"; echo `echo old`",
        "eval 'x=1; echo $x'; y=x; eval \"echo \\$$y\"",
        "IFS=,; set -- $(tail -n 1 table.csv); echo \"$2\"; echo \"$*\"",
        "IFS=:; x=a:b::c; for i in $x; do echo \"<$i>\"; done",
        "echo one > a; echo two >> a; cat a; cat < a > b; cat b; echo x 2>/dev/null 1>&2; cat nothing 2>/dev/null; echo $?",
        "{ echo out; echo err >&2; } 2>/dev/null; { echo out; echo err >&2; } 2>&1 | sort",
        "a=1 b=2; echo $a$b; x=y env >/dev/null 2>&1; echo \"[$x]\"",
        "echo $((0x1F)) $((1<<4)) $((-7/2)) $((-7%3)) $((!0)) $((~5)) $((3&6)) $((3|4)) $((3^1)) $((1&&0)) $((1||0))",
        "echo $((2>1)) $(( (1+2)*3 ))",
        "while read -r a b; do echo \"$b/$a\"; done < fruit.txt",
        "n=0; while read x; do n=$((n+1)); done < numbers.txt; echo $n",
        "f() { if [ $1 -le 1 ]; then echo 1; else echo $(( $1 * $(f $(($1-1))) )); fi; }; f 10",
        "set -- a 'b c'; for i in \"$@\" d; do echo \"$i\"; done; echo \"x$@y\"; echo \"$*\"",
        "set --; echo $#; for i in \"$@\"; do echo never; done; echo \"[$*]\"",
        "x='a\\b'; printf '%s\\n' \"$x\" | cat",
        "[ -f fruit.txt ] && echo file; [ -d sub ] && echo folder; [ -e no ] || echo none; [ -s fruit.txt ] && echo full",
        "[ a = a ] && [ a != b ] && [ 1 -lt 2 ] && [ -z '' ] && [ -n x ] && [ ! -e no ] && echo all",
        "[ 1 -eq 1 -a 2 -eq 3 ] || echo no; [ 1 -eq 2 -o 2 -eq 2 ] && echo yes",
        "echo a\\\nb; echo 'a\nb'; echo a;echo b # no\n#no\necho c",
        "x=a; x=${x}b; x=\"$x\"c; echo $x; echo \"${x}\"\"$x\"'$x'",
        "echo ${1:-a b} \"${none:-a  b}\"; echo ${none:-$(echo in)}",
        "exit 300",
        "f() { return 5; }; f || echo $?; f; exit",
        "nosuchcommand 2>/dev/null; echo $?",
    ]);
}

#[test]
fn more_of_the_language() {
    same(&[
        "cd sub; cd ..; ls fruit.txt; cd sub && cd - >/dev/null; ls table.csv",
        "readonly r=5; echo $r; (r=6; echo never) 2>/dev/null; echo $r; (unset r) 2>/dev/null || echo stays",
        "while getopts ab:c x -a -bfoo -c -b bar rest; do echo \"$x ${OPTARG:-none} $OPTIND\"; done; echo $OPTIND",
        "set -- -xy -z val -- more; while getopts xyz: o; do case $o in z) echo \"z=$OPTARG\";; *) echo $o;; esac; done; shift $((OPTIND-1)); echo \"$*\"",
        "while getopts :ab: x -c -b; do echo \"$x $OPTARG\"; done",
        "while getopts a x -a -q 2>/dev/null; do echo \"$x\"; done",
        "f() { OPTIND=1; while getopts n: o; do echo $OPTARG; done; }; f -n 1; f -n 2",
        "command -v echo >/dev/null && echo there; command -v nosuch || echo missing; f() { :; }; command -v f",
        "echo() { printf 'mine\\n'; }; echo a; command echo a; unset -f echo; echo b",
        "(exec echo last; echo never); x=1; f() { x=2; }; unset -v x; f; echo $x",
        "printf 'a\\\\ b c\\n' | { read x y; echo \"$x|$y\"; }; printf 'a\\\\ b\\n' | { read -r x y; echo \"$x|$y\"; }",
        "printf 'one\\\\\\ntwo\\n' | { read x; echo \"$x\"; }",
        "printf 'a:b:c\\n:x:\\n' | while IFS=: read a b c; do echo \"[$a][$b][$c]\"; done",
        "printf 'a,b,\\n' | { IFS=, read x y; echo \"$x|$y\"; }",
        "echo a >| x; echo b >| x; cat x; echo gone 2>&- >/dev/null; ls nosuch 2>/dev/null || echo not; wc -c < x | tr -d ' '",
        "[ \\( a = b -o c = c \\) -a d = d ] && echo yes; [ ! \\( a = a \\) ] || echo no; [ '(' = '(' ] && echo same",
        "[ -L fruit.txt ] || echo no link; [ ! ]; echo $?; [ ! a ]; echo $?; [ '' ]; echo $?",
        "set -f; echo *.txt; set +f; echo f*.txt",
        "set -x; x=1; echo $x 2>/dev/null; set +x",
        "case $- in *e*) echo e;; *) echo none;; esac; set -e; case $- in *e*) echo e;; esac",
        "set -o errexit; false; echo never",
        "printf '%s %5d|%-5s|%05d|%x|%o|%c\\n' a 42 b 7 255 8 word; printf '\\101\\n%b' 'x\\0102\\n'",
        "printf '%5.3d|%+d|% d|%.0s|%s\\n' 7 3 4 gone there; printf '%*d\\n' 6 42",
        "printf '%.2f %e %g %G\\n' 3.14159 12345.678 0.0001 1e10; printf '%6.1f|%-8.2f|%08.3f\\n' 2.25 1.5 -3.14159",
        "printf '%d %d\\n' \"'A\" 0x1f; printf '%s\\n' a b c; printf 'no line'",
        "nosuchcommand 2>/dev/null; echo $?; f() { nosuch2 2>/dev/null; }; f; echo $?",
        "x=a-b-c; IFS=-; echo $x \"$x\"; set -- $x; echo \"$*\"",
        "export x=5; readonly y=6; export y; export -p >/dev/null; echo $x$y",
        "trap 'echo x; exit 3' EXIT; trap - EXIT; trap 'echo y' EXIT TERM; exit 4",
        "trap 'echo $?' EXIT; (exit 9)",
        "until false; do break; done; while :; do echo once; break; done; if :; then echo colon; fi",
        "f() { for i in 1 2 3; do [ $i = 2 ] && return $i; done; }; f; echo $?",
        "x=5; { x=6; echo $x; } > y; cat y; echo $x; (x=7) ; echo $x",
        "{ echo late > x; } | true; cat x; while :; do echo y; done | true; echo on",
        "x=; for i in 3 1 2; do x=\"$x$i\\n\"; done; printf \"$x\" | sort | while read l; do printf '%s ' $l; done; echo",
        "cat <<A; cat <<B\nin a\nA\nin b\nB",
        "x=$(cat <<E\ntext $((1+1))\nE\n); echo \"$x\"",
        "echo ${x:=$(echo deep)} ${#x} \"${y:-\"in ner\"}\" ${z:-'a  b'}",
        "p='a*'; x=abcabc; echo ${x#$p} ${x##$p} \"${x#\"$p\"}\"; x=a.b.c; echo \"${x%\"${x#*.}\"}\"",
        "wait; :; true; echo $?",
    ]);
}

/// What only bash has, but nearly everybody types.
#[test]
fn some_of_bash() {
    if !shells().iter().any(|s| s.0 == "bash") {
        return;
    }
    let scripts = [
        "x=banana; echo ${x/a/o} ${x//a/o} ${x/#b/B} ${x/%a/A} ${x//n} ${x/z/y} \"${x//a*n/-}\"",
        "x='a b/c'; echo \"${x// /_}\" \"${x//\\//-}\" \"${x/[ab]/X}\"; y=b; echo ${x//$y/$y$y}",
        "x=abcdef; echo ${x:2} ${x:1:3} ${x: -2} ${x:0:-1} ${x:$((1+1)):1} [${x:9}]; n=2; echo ${x:n:n}",
        "x=hello; echo ${x^} ${x^^}; x=ABC; echo ${x,} ${x,,}",
        "echo $'a\\tb\\n\\x41\\'q'; x=$'1\\n2'; echo \"$x\" | wc -l | tr -d ' '",
        "echo out &> x; cat x; { echo a; echo b >&2; } &> x; cat x; { echo c; } &>> x; cat x",
        "cat <<< 'one  line'; x=5; read y <<< \"$x 6\"; echo \"$y\"",
        "set -o pipefail; false | true; echo $?; true | true; echo $?; (exit 3) | cat; echo $?",
        "echo -e 'a\\tb\\0101'; echo -n x; echo -en 'y\\n'; echo -E 'a\\b'",
        "source ./nosuch 2>/dev/null; echo 'echo $1' > s.sh; . ./s.sh; source ./s.sh",
    ];
    for script in scripts {
        let theirs = there("bash", &[], script);
        let (out, code, errors) = std::thread::Builder::new().stack_size(128 << 20).spawn(move || here(script)).unwrap().join().unwrap();
        assert_eq!((out, code), theirs, "{script}\n{errors}");
    }
}
