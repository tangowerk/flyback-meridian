//! The same scripts here and in a shell of the PC (`dash`, or `bash` as POSIX wants it): both say the same.
//! Files that they make are compared, too. Words of errors are each shell's own, so they aren't.
mod common;

use common::{Desk, Fake};
use flyback_home::Kind;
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

/// The same in Flyback: a script with these three words behind it.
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
                eprintln!("--- {script}\n{shell} ({}): {:?}\nFlyback ({code}): {out:?}\nand: {errors:?}", theirs.1, theirs.0);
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

/// What scripts from elsewhere need now and then.
#[test]
fn rarer_things() {
    same(&[
        "exec > log; echo a; cat fruit.txt | head -n 1; { echo b; echo c >&2; } 2>/dev/null; exec >> log2; echo d; cat log log2 >&2; exec > /dev/null; echo never",
        "x=$(exec 2>&1; ls none); [ -n \"$x\" ] && echo told; x=$(exec 2>&1; ls none 2>/dev/null); echo \"[$x]\"; exec 2> err; cat none; wc -l < err | tr -d ' '",
        "exec > log 2>&1; echo a; cat none; echo b; exec > /dev/null; test $(grep -c . log) = 3 || exit 3",
        "exec < numbers.txt; read a; read b; echo $a $b; cat | wc -l | tr -d ' '; read c; echo $?",
        "(exec > x; echo inside); echo outside; cat x; { exec > y; echo in; } > z; echo back; cat y z; f() { exec > w; echo f; }; f > v; echo again; cat v w",
        "e=$(cat none 2>&1 >/dev/null); [ -n \"$e\" ] && echo told; e=$(cat fruit.txt 2>&1 >/dev/null); echo \"[$e]\"; { cat none > f; } 2>&1 | wc -l | tr -d ' '",
        "{ echo a; echo b >&2; } 2>&1 >c | cat; cat c; { echo a >&2; } 2>&1 | wc -l | tr -d ' '; echo x 1>&1 | cat; echo y 2>&2 z",
        "echo a > /dev/stdout; echo b > /dev/null; echo hidden > /dev/stderr; echo c | cat /dev/stdin; cat < /dev/null; echo d | cat - fruit.txt | head -n 2; [ -e /dev/null ] && echo e",
        "head -c 5 /dev/zero | wc -c | tr -d ' '; printf '3\\n1\\n' | sort -; printf 'a\\nb\\n' | wc -l /dev/stdin | tr -dc 0-9; echo; printf 'x\\n' | grep x -; printf 'x\\n' | sed s/x/y/ -",
        "x=$(cat <<E\nin $1\nE\n); echo \"$x\"; y=$(cat <<'E'\n$x (a) `b\nE\necho behind); echo \"$y\"; echo \"$(cat <<E | tr a-z A-Z\nup)\nE\n)\"",
        "A=1 sh -c 'echo \"[$A]\"'; echo \"[$A]\"; B=2; sh -c 'echo \"[$B]\"'; export B; sh -c 'echo $B; B=3'; echo $B; A=5 env | grep '^A='; env C=4 sh -c 'echo $C $B'; echo \"[$C]\"",
        "export D=1; env -u D sh -c 'echo \"[$D]\"'; echo $D; env E=1 F=2 | grep '^[EF]='; env true; echo $?; env false; echo $?; env cat fruit.txt | head -n 1",
        "printf 'a b\\nc d\\n' | { read x y; echo $y; read -r x; echo $x; read z; echo $?; }; command -p echo p; eval -- echo e 2>/dev/null || echo e",
        "set a b c; echo $# $2; x='d e'; set $x; echo $1; set -- ; echo $#; set -a; G=7; set +a; H=8; sh -c 'echo $G [$H]'",
        "sh -e -c 'false; echo never'; echo $?; sh -ec 'false; echo never'; echo $?; sh -u -c 'echo $none; echo never' 2>/dev/null; [ $? -ne 0 ] && echo ended; printf 'if\\n' > bad; sh -n bad 2>/dev/null; echo $?; printf 'echo never\\n' > good; sh -n good; echo $?; sh -f -c 'echo *.txt'",
        "printf '#!/bin/sh -e\\nfalse\\necho never\\n' > s.sh; chmod +x s.sh; ./s.sh; echo $?",
        "trap 'echo \"end\"' EXIT; trap; trap - EXIT; trap",
        "alias ll='ls -l' x='echo hi'; alias | wc -l | tr -d ' '; unalias -a; alias | wc -l | tr -d ' '; unalias none 2>/dev/null; echo $?; alias none 2>/dev/null; echo $?",
        "hash cat; echo $?; hash nosuchcommand 2>/dev/null; echo $?; [ fruit.txt -ef ./fruit.txt ] && echo same; [ fruit.txt -ef numbers.txt ] || echo other",
        "for i in 1 2; do echo $i; done > o; cat o; case ab in a*) echo 1;; *) echo 2;; esac; ulimit -c 0; echo $?; echo x <&-; true | false | true; echo $?",
        "while read -r a; do case $a in 2) read -r b; echo \"2 then $b\";; esac; done < numbers.txt; IFS=: read -r p q <<E\na:b:c\nE\necho $p $q",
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
        "false; echo $? | cat; (exit 3); { echo $?; } | cat; false; true | echo $?; set -o pipefail; false; x=1 | cat; echo $?",
        "set -o pipefail; false | true; echo $?; true | true; echo $?; (exit 3) | cat; echo $?",
        "echo -e 'a\\tb\\0101'; echo -n x; echo -en 'y\\n'; echo -E 'a\\b'",
        "source ./nosuch 2>/dev/null; echo 'echo $1' > s.sh; . ./s.sh; source ./s.sh",
        "function f { echo f $1; }; f a; function g() { echo g; }; g; x=3; (( x > 2 )) && echo more; ((x++)); echo $x; (( x == 0 )) || echo no; echo $((2 ** 10)) $((2 ** 3 ** 2)) $((-2 ** 2)); ((echo a); echo b) | cat; if ((x)); then echo yes; fi",
        "a='x y'; [[ $a == x* ]] && echo 1; [[ $a == 'x*' ]] || echo 2; [[ -n $a && ! -z $a ]] && echo 3; [[ $a != *z* ]] && echo 4; [[ a < b ]] && echo 5; [[ b > a ]] && echo 6; [[ 3 -gt 2 && ( 1 -eq 2 || 2 -eq 2 ) ]] && echo 7; [[ $a =~ ^x.(y|z)$ ]] && echo 8; [[ $none ]] || echo 9; [[ $a ]] && echo 10; [[ -f fruit.txt && -d sub ]] && echo 11",
        "[[ -e nosuch ]]; echo $?; [[ a == b || c == c ]]; echo $?; x='[ab]*'; [[ bcd == $x ]] && echo 1; [[ bcd == \"$x\" ]] || echo 2; [[ ! ( a == a ) ]] || echo 3; [[ abc =~ [0-9] ]] || echo 4; [[ a1 =~ [0-9] ]] && echo 5; [[ a == a ]] && [ b = b ] && echo 6; while [[ ${#a} -lt 3 ]]; do a+=x 2>/dev/null || a=${a}x; done; echo $a; [[ '' == '' &&\n x == x ]] && echo 7",
    ];
    let gaps = [
        "false; [[ $? -eq 1 ]] && echo 1; false; (( $? == 1 )) && echo 2; (exit 3); [[ $? == 3 ]]; echo $?; (exit 3); let a=$?; echo $a; (exit 3); declare b=$?; echo $b; (exit 3); ((c = $?)); echo $c; (exit 3); a+=$?; echo $a; (exit 3); for ((i = $?; i < 5; i++)); do echo $i $?; done",
        "(exit 2); case x in x) ;& y) echo $?;; esac; case x in x) (exit 3) ;& y) ;; esac; echo $?; (exit 2); case x in x) ;;& y) ;; esac; echo $?; false; for ((; 0; )); do :; done; echo $?; for ((i = 0; i < 2; i++)); do (exit 4); done; echo $?",
        "false; echo $? | { read a; echo $a; }; (exit 3); read a <<< $?; echo $a; set -o pipefail; false | true; a=$?; echo $a; (exit 3) | cat; a=$? b=$?; echo $a $b; case x in x) (exit 4) ;& y) echo $?;; esac; trap 'a=$?; echo err $a' ERR; (exit 6); echo $?; a=$(exit 5); echo $?",
        // Not every dash is built with it.
        "echo $LINENO; echo a\necho $LINENO\n\nif true; then\necho $LINENO; fi",
        "for ((i = 0; i < 3; i++)); do echo $i; done; for ((;;)); do break; done; n=3; for ((i=n, j=0; i>0; i--, j++)) do [ $i = 2 ] && continue; echo $i $j; done; echo $i; for ((i=0;i<2;i++)); do for ((k=0;k<9;k++)); do break 2; done; done; echo $i $k",
        "x=a; x+=b; x+='c d'; echo \"$x\"; y+=1; echo $y; declare -i n=2*3; echo $n; n+=4; echo $n; n=n*2; echo $n; export z=1; z+=2; echo $z; f() { local l=a; l+=b; echo $l; }; f",
        "let a=1+2 b=a*2; echo $a $b; let 'c = 0'; echo $?; let c++; echo $? $c; let 'a > 2' && echo more",
        "f() { declare v=1; declare -g w=2; typeset u=3; echo $v $w $u; }; f; echo \"[$v][$w][$u]\"; declare -r c=5; echo $c; (c=6) 2>/dev/null; echo $?; declare -x q=9; sh -c 'echo $q'; declare -p none 2>/dev/null; echo $?; declare -F f; declare -f nosuch; echo $?",
        "printf -v x '%03d' 7; echo $x; printf -v y 'a\\n'; echo \"$y\"; printf '%q\\n' plain; eval \"set -- $(printf '%q ' 'a b' 'c\\'\"'\"'d' '$x')\"; echo $#; echo \"$1|$2|$3\"",
        "case a in a) echo 1 ;& b) echo 2 ;; c) echo 3 ;; esac; case ab in a*) echo 1 ;;& *b) echo 2 ;;& c) echo 3 ;;& *) echo 4 ;; esac; case x in x) ;& *) echo 5; esac",
        "trap 'echo err $?' ERR; false; true; false || true; if false; then :; fi; ! true; (exit 3); f() { false; echo in; }; f; f2() { return 4; }; f2; echo end",
        "set -E; trap 'echo err' ERR; f() { false; echo in; }; f; trap - ERR; false; set -e; trap 'echo last $?' ERR; false; echo never",
        "set -Eeuo pipefail; trap 'echo bye' EXIT; x=1; echo ${x}; false | true; echo never",
        "x=y; y=5; echo ${!x} ${!x:-none}; [[ -v x ]] && echo 1; [[ -v none ]] || echo 2; if [ -v y ]; then echo 3; fi",
        "echo abcdef | { read -n 2 a; read -n 3 b; read c; echo \"$a|$b|$c\"; }; echo a,b,c | { read -d , x; read -d , y; read z; echo $x $y $z; }; read -r -d '' t <<E\none\ntwo\nE\necho $?; echo \"$t\"; read -t 1 a <<< hi; echo $? $a; read -s b <<< there; echo $b",
        "find . -name '*.txt' -print0 | sort -z 2>/dev/null | while IFS= read -r -d '' f; do echo \"<$f>\"; done | sort",
        "SECONDS=0; echo $SECONDS; echo a b > c; echo $_; cat none |& wc -l; ls none >& e; wc -l < e; [ \"$PPID\" -gt 0 ] && echo parent",
        "mkdir -p q/r && cd $_ && pwd | sed 's/.*q/q/'; unalias x 2>/dev/null; alias e='echo $1'; alias e; hash -r; echo $?",
        "f() { echo $LINENO; }\n\nf; echo $LINENO; x=$(\necho $LINENO); echo $x",
    ];
    let braces = [
        "echo {a,b} x{1,2}y {a,b}{c,d} {a,b{c,d},e}f {1..5} {5..1} {01..10..3} {a..e} {-2..2} {0..10..5}x {e..a..2}",
        "echo {a} {} {a, b} x{,.bak} {a..} {1..b} {1..99999999999999999999999} {1..2..x} '{a,b}' \\{a,b} \"{a,b}\" {a\\,b} {a,'b c'} {'a,b',c} {x{a,b} {x{a,b}} {a,b}} {,} \"\"{,a}",
        "x=5; echo {$x,${x}0,$((x+1))}- {1..$x} {$x,\"$x y\"}z -{a,b}$x \"$x\"{a,b}; y={a,b}; echo $y z={1,2}",
        "for i in {1..3} {x,y}; do echo $i; done; echo {fruit,num*}.txt {no,fruit}.txt; touch f{1..3}; ls f{1,3}; { echo a,b; }; {echo,hi,you}",
        "cp fruit.txt{,.bak}; cat fruit.txt.bak | wc -l | tr -d ' '; mkdir -p d/{a,b}/{1,2}; find d | sort; echo {A..C}{1..2} {{a,b},c} {a,b,} {,a}b",
    ];
    let mut wrong = 0;
    for script in scripts.into_iter().chain(gaps).chain(braces) {
        let theirs = there("bash", &[], script);
        let (out, code, errors) = std::thread::Builder::new().stack_size(128 << 20).spawn(move || here(script)).unwrap().join().unwrap();
        if (&out, code) != (&theirs.0, theirs.1) {
            wrong += 1;
            eprintln!("--- {script}\nbash ({}): {:?}\nFlyback ({code}): {out:?}\nand: {errors:?}", theirs.1, theirs.0);
        }
    }
    assert!(wrong == 0, "{wrong} differ");
}

#[test]
fn grep_and_sed() {
    same(&[
        "grep red fruit.txt; grep -v red fruit.txt; grep -c red fruit.txt; grep -n an fruit.txt; grep -q red fruit.txt; echo $?; grep nothing fruit.txt; echo $?",
        "grep '^[a-c]' fruit.txt; grep 'n$' fruit.txt; grep '[0-9][0-9]' fruit.txt; grep 'e.*r' fruit.txt; grep -E '^(apple|date) [0-9]+ ' fruit.txt",
        "grep -E 'an{1}a|rr' fruit.txt; grep 'a\\(n\\)' fruit.txt; grep -F 'o.b' mixed.txt; grep 'o.b' mixed.txt; grep -F '[x]' mixed.txt; grep '\\[x\\]' mixed.txt",
        "grep -l red *.txt; grep -L red *.txt; grep -c red *.txt; grep -h red *.txt; grep inside sub/*.txt; grep inside sub/*.txt fruit.txt; grep -H inside sub/inner.txt",
        "grep -r inside . ; grep -rl inside sub; grep -rn in sub",
        "grep -w foo mixed.txt; grep -x inside sub/inner.txt; grep -x insid sub/inner.txt; echo $?; grep -o 'a[np]' fruit.txt; grep -on '[0-9]*' numbers.txt",
        "grep -e red -e brown fruit.txt; grep -E 'red|brown' fruit.txt; grep 'red\\|brown' fruit.txt; grep -m1 red fruit.txt; printf 'a\\nb\\n' | grep -v a",
        "grep hello mixed.txt; echo $?; grep Hello mixed.txt; grep -i hello mixed.txt; grep -iE 'WORLD|TAB' mixed.txt; grep -iF 'FOO.' mixed.txt; grep -i '[F]oo' mixed.txt; grep '[A-Z]' mixed.txt; grep -vi E fruit.txt; grep -ow FOO mixed.txt; grep -iow FOO mixed.txt",
        "printf 'Hello\\nhello\\n' > h; grep -c hello h; grep -ci hello h; grep -x HELLO h; grep -ix HELLO h; sed 's/hello/x/' h; sed 's/hello/x/i' h 2>/dev/null; sed '/Hello/d' h; awk '/hello/' h; case Hello in hello) echo same ;; *) echo other ;; esac; ls | grep FRUIT; ls | grep -i FRUIT",
        "grep -A1 banana fruit.txt; echo; grep -B1 date fruit.txt; echo; grep -C1 cherry fruit.txt; echo; grep -n -A1 -e apple -e date fruit.txt",
        "grep '' fruit.txt | wc -l | tr -d ' '; grep -c '' mixed.txt; grep '[[:digit:]]\\{2\\}' numbers.txt; grep '[^0-9]' numbers.txt; echo $?",
        "sed s/a/A/ fruit.txt; sed s/a/A/g fruit.txt; sed s/a/A/2 fruit.txt; sed 's/a/A/2g' fruit.txt; sed 's/[0-9]*$//' numbers.txt",
        "sed 's/\\([a-z]*\\) \\([0-9]*\\)/\\2 \\1/' fruit.txt; sed -E 's/([a-z]+) ([0-9]+)/\\2 \\1/' fruit.txt; sed 's/an/[&]/g' fruit.txt; sed 's/an/\\&/g' fruit.txt",
        "sed -n 2p fruit.txt; sed -n '2,3p' fruit.txt; sed -n '$p' fruit.txt; sed -n '/cherry/,$p' fruit.txt; sed -n '/banana/,/date/p' fruit.txt; sed 2,4d fruit.txt; sed '$d' fruit.txt; sed '/^b/d' fruit.txt; sed '/^b/!d' fruit.txt",
        "sed -n '2,/date/p;$=' fruit.txt; sed 3q fruit.txt; sed -n '/an/{s/an/AN/;p;}' fruit.txt; sed '4,2d' fruit.txt; sed -n '1~2p' fruit.txt; sed -n '2,+1p' fruit.txt",
        "sed 's|/|-|g' <<E\na/b/c\nE\necho a.b | sed 's/\\./\\n/'; echo 'a b' | sed 's/ /\\\n/'; echo abc | sed 'y/abc/xyz/'; echo aXb | sed 's/x/-/I'",
        "sed '2i\\\nbefore' fruit.txt; sed '2a behind' fruit.txt; sed '2c\\\ninstead' fruit.txt; sed '2,3c instead' fruit.txt; sed '$a end' fruit.txt",
        "sed -n '1!G;h;$p' numbers.txt; sed '$!N;s/\\n/ /' numbers.txt; sed ':a;N;$!ba;s/\\n/,/g' numbers.txt; sed 'n;d' numbers.txt; sed '$!N;P;D' numbers.txt",
        "echo aaa | sed 's/a*/x/g'; echo baac | sed 's/a*/x/g'; echo baac | sed 's/a*/x/2'; echo abc | sed 's/x*/-/g'; echo hello | sed 's/l\\+/L/'; echo hello | sed -E 's/(l)(l)/\\2-\\1/'",
        "echo aaa | sed ':x;s/a/b/;tx'; echo 'a,b,c' | sed 's/,/\\t/g'; echo hello world | sed 's/\\bw/W/;s/o\\>/0/'; echo hello | sed 's/.*/\\U&/;s/L/\\l&/'; echo 'one two' | sed -E 's/(\\w+) (\\w+)/\\u\\1 \\U\\2\\E!/'",
        "sed -i 's/red/RED/' fruit.txt; cat fruit.txt; cp mixed.txt m; sed -i 's/without/WITHOUT/' m; cat m; sed -i '/a/d' fruit.txt numbers.txt; cat fruit.txt numbers.txt",
        "sed 's/x/y/' mixed.txt; echo; printf 'a\\nb' | sed 's/b/c/'; echo; printf 'a\\nb' | sed '$a c'; sed -n '/foo/=' mixed.txt; sed -e 1d -e 2d numbers.txt",
        "printf '1d\\ns/9/nine/\\n' > s.sed; sed -f s.sed numbers.txt; sed '2r sub/inner.txt' numbers.txt; sed '2q;s/1/x/' numbers.txt; sed '/2/{/33/!d}' numbers.txt; sed '/9/s//N/' numbers.txt",
        "echo 'path=/a/b' | sed 's/.*=//;s,/,_,g'; echo 'a]b' | sed 's/[]]/-/'; echo 'a/b' | sed 's/[/]/-/'; echo '  trim  ' | sed 's/^ *//;s/ *$//;s/$/|/'; echo x | sed '\\,x,s//y/'",
        "sed 5q numbers.txt | sed -n 'x;p;x' ; sed '1q3' numbers.txt; echo $?; sed '/33/Q' numbers.txt; sed '2{h;d};$G' numbers.txt; echo ab | sed 's/\\(a\\)\\|b/[\\1]/g'",
        "sed -n -e '/red/w r' -e '/yellow/w y' fruit.txt; cat r y; sed 's/apple/pear/w p' fruit.txt | head -n 1; cat p; sed -n '/none/w e' fruit.txt; wc -c < e",
        "sed -n '1{p\nw o\n}\n$w o' fruit.txt; cat o; sed -n 's/red/blue/gpw /dev/stdout' fruit.txt; sed 2w/dev/stdout numbers.txt",
        "sed -n l mixed.txt; printf 'a\\001b\\033\\tc\\\\ %070d\\n' 5 | sed -n l; sed -i '1w one' fruit.txt; cat one; cat fruit.txt",
    ]);
}

/// A file that isn't there among others, and with what a command ends.
#[test]
fn what_is_missing() {
    same(&[
        "cat fruit.txt none numbers.txt; echo $?; cat none sub; echo $?; cat sub numbers.txt; echo $?",
        "ls none fruit.txt; echo $?; ls none; echo $?; ls none 2>/dev/null | wc -l; echo $?",
        "grep apple none fruit.txt; echo $?; grep nothing none fruit.txt; echo $?; grep nothing fruit.txt; echo $?; grep -q apple none fruit.txt; echo $?; grep x none; echo $?; grep '[' fruit.txt; echo $?",
        "rm none table.csv; echo $?; ls | sort; rm -f none; echo $?; rm sub numbers.txt; echo $?; ls | sort",
        "cp none fruit.txt sub; echo $?; ls sub; cp fruit.txt none new; echo $?; ls | sort; mv none table.csv sub; echo $?; ls | sort; ls sub",
        "mkdir sub a; echo $?; rmdir sub a none; echo $?; ls -d * | sort; touch none/x y; echo $?; ls y; mkdir -p a/b sub; echo $?",
        "sort none; echo $?; sort none 2>/dev/null | cat; echo $?; cmp fruit.txt none; echo $?; diff fruit.txt none >/dev/null; echo $?; cmp fruit.txt numbers.txt >/dev/null; echo $?",
        "find none sub -type f; echo $?; du none >/dev/null; echo $?; wc -l none >/dev/null; echo $?",
        "sed -n 1p none fruit.txt; echo $?",
        "head -n 1 none; echo $?; tail -n 1 none; echo $?; cut -c1 none; echo $?",
        "nosuchcommand; echo $?; nosuchcommand | cat; echo $?; [ 1 -eq x ]; echo $?; expr a +; echo $?; expr 0; echo $?",
        "echo none fruit.txt | xargs cat; echo $?; echo a | xargs nosuchcommand; echo $?; echo a | xargs false; echo $?",
        "(eval 'if'); echo $?; if cat none; then echo a; else echo b; fi; cat none || echo c; ! cat none; echo $?",
        "cat none fruit.txt | head -n 1; echo $?; set -e; cat fruit.txt none >/dev/null; echo never",
    ]);
}

/// `$?` is what came before, until the command that reads it has ended.
#[test]
fn the_code_before() {
    same(&[
        "false; a=$?; echo $a $?; (exit 7); a=$?; echo $a; true; a=$?; echo $a; (exit 3); a=x$?y; echo $a; (exit 3); a=\"<$?>\"; echo \"$a\"; (exit 3); a=${none:-$?}; echo $a",
        "a=$(false); echo $? \"[$a]\"; a=$(exit 5); echo $?; a=$(echo x; exit 4); echo $? $a; a=$(true); echo $?; false; a=1; echo $?; false; a=; echo $?; a=`exit 6`; echo $?; a=$(exit 5)$(exit 2); echo $?; a=$(exit 5)b; echo $?",
        "(exit 3); a=$? b=$?; echo $a $b; (exit 3); a=$(exit 4) b=$?; echo $? $a $b; (exit 3); a=$? b=$(exit 5); echo $? $a $b; (exit 3); a=$(echo $?); echo $a $?; (exit 3); a=$(echo $?; exit 2)$?; echo $a $?; a=$(exit 5) b=1; echo $?",
        "(exit 3); a=$? sh -c 'echo $a $?'; (exit 3); a=$? env | grep '^a='; (exit 3); a=$? true; echo $? \"[$a]\"; (exit 3); a=$? false; echo $?; (exit 3); a=$? eval 'echo $a $?'; f() { echo \"$a $? $1\"; }; (exit 3); a=$? f $?",
        "f() { local a=$?; echo $a $?; }; false; f; g() { false; local a=$?; echo $a; }; g; h() { local a=$(false); echo $?; local b; b=$(false); echo $?; }; h; i() { local a=1; local b=$? c=$?; echo $b $c; false; local d=$? e; echo $d; }; i",
        "false; export a=$?; echo $a $?; sh -c 'echo $a'; export b=$(false); echo $?; (exit 4); readonly c=$?; echo $c $?; false; export d; echo $?",
        "(exit 2); for i in $? b$?; do echo $i; done; (exit 2); for i in a b; do echo $?; done; (exit 2); for i in; do :; done; echo $?; (exit 2); for i in $none; do :; done; echo $?; for i in a b; do false; done; echo $?; for i in $(exit 3); do :; done; echo $?",
        "(exit 2); case $? in 2) echo two $?;; *) echo other;; esac; (exit 2); case x in x) echo $?;; esac; (exit 2); case x in y) ;; esac; echo $?; (exit 2); case x in x) ;; esac; echo $?; (exit 2); case 2 in $?) echo pattern;; esac; case $(exit 4) in '') echo $?;; esac; false; case a in a) a=$?; echo $a;; esac",
        "false; [ $? -eq 1 ] && echo 1; false; test $? = 1 && echo 2; false; if [ $? -ne 0 ]; then echo 3; fi; (exit 5); [ $? -eq 5 ]; echo $?; false; echo $(($? + 1)) $?; false; a=$(($? * 5)); echo $a; (exit 3); : $((b = $?)); echo $b",
        "if false; then :; else echo $?; fi; if false; then :; elif echo $?; then echo in $?; fi; if (exit 4); then :; elif (exit $?); then :; else echo $?; fi; if false; then :; fi; echo $?; if true; then echo $?; false; fi; echo $?; if (exit 3); then :; else a=$?; echo $a; fi",
        "(exit 3); while a=$?; echo $a; [ $a -eq 3 ]; do echo in $?; (exit 4); done; echo $?; i=0; until [ $? -eq 7 ]; do i=$((i+1)); (exit $((i+5))); done; echo $i $?; while false; do :; done; echo $?; false; while [ $? = 1 ]; do echo once; done; while true; do false; break; done; echo $?",
        "true | false; echo $?; true | false; a=$?; echo $a; false | true; a=$?; echo $a; (exit 3) | (exit 4); a=$?; echo $a; false; echo $? | cat; (exit 3); { a=$?; echo $a; } | cat; (exit 3); echo x | { cat; echo $?; }; echo 1 | grep -q 2; a=$?; echo $a; echo 1 | (read x; exit 5); a=$? b=$?; echo $a $b",
        "f() { return $?; }; (exit 3); f; echo $?; f() { return; }; (exit 3); f; echo $?; f() { false; return; }; f; a=$?; echo $a; f() { a=$?; return $((a + 1)); }; (exit 3); f; echo $?; f() { echo $? $1; }; (exit 3); f $?; f() { :; }; (exit 3); f; echo $?; f() { x=$?; }; (exit 3); f; echo $? $x",
        "(exit 3); (exit); echo $?; (exit 3); (exit $?); echo $?; (false; a=$?; exit $a); echo $?; (exit 3); (echo $?); (exit 3); { echo $?; }; (exit 3); ! a=$?; echo $a $?; ! false; a=$?; echo $a; ! true; a=$?; echo $a",
        "(exit 3); eval 'echo $?; false'; echo $?; (exit 3); eval ''; echo $?; (exit 3); eval 'a=$?'; echo $a $?; echo 'echo in $?; a=$?; (exit 6)' > s.sh; (exit 3); . ./s.sh; echo $? $a; (exit 3); sh -c 'echo $?'; (exit 3); sh s.sh; a=$?; echo $a",
        "trap 'echo end $?' EXIT; false; a=$?; (exit 4)",
        "(exit 2); for i in a$(exit 3); do echo $?; done; (exit 2); for i in a b; do echo $?; (exit 5); done; echo $?; (exit 2); case a$(exit 3) in a) echo $?;; esac; (exit 2); case a in b$(exit 3)) ;; a) echo $?;; esac; (exit 2); case $(exit 3) in x) ;; esac; echo $?",
        "(exit 3); echo $(exit 4) $?; (exit 3); echo $(exit 4)$(echo $?); (exit 3); [ x$(exit 4) = x ] && echo $?; (exit 3); f() { echo $? $1; }; f $(exit 4)$?; (exit 3); : $(exit 4); echo $?; (exit 3); : ${n:=$(exit 4)$?}; echo $n; (exit 3); $none a$(exit 4)b 2>/dev/null; echo $?; $none$(exit 4); echo $?; a=$(b=$(exit 6)); echo $?; a=$(b=$(exit 6); echo $?); echo $? $a",
        "trap 'a=$?; echo end $a' EXIT; exit 5",
        "false || a=$?; echo $a $?; (exit 4) || { a=$?; echo $a; }; true && a=$?; echo $a; (exit 4) && echo no || a=$?; echo $a; a=$(false) || echo failed; a=$(true) && echo well; if a=$(exit 3); then echo no; else echo $?; fi; if ! a=$(exit 3); then echo $?; fi",
        "set -e; a=$(true); echo 1; false || a=$?; echo $a; a=$(exit 3) || echo $?; b=$(echo x; false); echo never",
        "false; $none; echo $?; false; $(true); echo $?; $(exit 3); echo $?; false; > x; echo $?; false; a=$? > y; echo $a; ls y; $none a=$?; echo $?; false; $none echo $?",
        "(exit 3); cat <<E\n$? $((1 + $?)) $(echo $?)\nE\necho $?; (exit 3); echo x > f$?; ls f3; (exit 3); cat < f3 | cat; (exit 3); shift $? && echo $#; set -- a b; (exit 1); shift $?; echo $1; (exit 3); set -- $?; echo $1 $?; (exit 3); printf '%s\\n' $? \"$?\"; (exit 3); unset a; echo $?; false; :; echo $?",
        "(exit 3); read a <<E\n$?\nE\necho $a $?; false; f() { echo hi; }; echo $?; false; alias q=ls; echo $?; false; cd .; echo $?; false; x=$PWD; echo $?; nosuch 2>/dev/null; a=$?; echo $a; cat none 2>/dev/null; a=$?; echo $a; grep x none 2>/dev/null; a=$? b=$?; echo $a $b",
    ]);
}

/// A command whose name is empty isn't there. It never stands for the folder one is in.
#[test]
fn no_name() {
    same(&[
        "\"\"; echo $?; ''; echo $?; x=; \"$x\"; echo $?; \"$none\"; echo $?; \"$x$none\"; echo $?; '' arg; echo $?; \"$x\" -l sub; echo $?; \"$(true)\"; echo $?; $none; echo $?; $none ''; echo $?; $none \"$x\" fruit.txt; echo $?; ''\"\"; echo $?",
        "! \"\"; echo $?; ! \"$none\" arg; echo $?; if \"\"; then echo yes; else echo no $?; fi; if ! ''; then echo no; fi; while \"\"; do echo turn; done; echo $?; \"\" && echo yes; \"\" || echo no $?; \"\"; a=$?; echo $a",
        "echo x | \"\"; echo $?; \"\" | cat; echo $?; \"\" | wc -l | tr -d ' '; echo x | '' arg | cat; echo $?; x=$(\"\"); echo \"$? [$x]\"; x=$(\"\" sub); echo \"$? [$x]\"; (\"\"); echo $?; { \"\"; }; echo $?; echo a | { ''; cat; }",
        "a=1 \"\"; echo $? \"[$a]\"; \"\" 2>/dev/null; echo $?; \"\" < fruit.txt; echo $?; f() { \"$1\"; }; f; echo $?; f ''; echo $?; eval \"''\"; echo $?; eval ''; echo $?; set -- ''; \"$1\"; echo $?; \"$@\"; echo $?; sh -c '\"\"'; echo $?; command ''; echo $?; env ''; echo $?",
        "e=$(\"\" 2>&1); [ -n \"$e\" ] && echo told; echo '\"\"; echo behind' > s.sh; sh s.sh; echo '\"$none\"' > s.sh; ./s.sh 2>/dev/null; sh s.sh; echo $?; for i in '' true; do \"$i\"; echo $?; done; case x in x) \"\";; esac; echo $?; trap '\"\"; echo end $?' EXIT",
        "set -e; ! \"\"; if \"\"; then :; fi; \"\" || echo on; \"\"; echo never",
        "set -e; x=; \"$x\" arg; echo never",
        "set -e; $none; echo on; f() { \"\"; echo never; }; f; echo never",
    ]);
}

/// The same as an argument: `rm -rf "$x"` with nothing in it must not empty the folder one is in.
#[test]
fn no_name_for_a_file() {
    same(&[
        "mkdir t; cd t; echo k > keep; rm -rf \"$none\"; echo $?; rm -r ''; echo $?; rm ''; echo $?; rm -f '' keep2; echo $?; rm -rf \"$none\" keep; echo $?; ls; mkdir sub; echo k > sub/keep; find '' -type f -delete; echo $?; ls sub; cd ..; ls t",
        "mkdir t; cd t; rmdir ''; echo $?; cd ..; ls -d t; cp -r '' new; echo $?; mv '' new; echo $?; ls new; echo $?; cp fruit.txt ''; echo $?; mv t/../fruit.txt ''; echo $?; mv t ''; echo $?; ls *.txt; ls -d t; cd t; cp ../fruit.txt \"$none\"; echo $?; ls",
        "ls ''; echo $?; ls -d ''; echo $?; cat ''; echo $?; cat '' sub/inner.txt; echo $?; find ''; echo $?; du '' >/dev/null; echo $?; grep -r apple ''; echo $?; wc -l ''; echo $?; head ''; echo $?; sort ''; echo $?; sed p ''; echo $?; touch ''; echo $?; mkdir ''; echo $?; mkdir -p ''; echo $?; ls *.*",
        "[ -e '' ]; echo $?; [ -d \"$none\" ]; echo $?; [ -f '' ]; echo $?; [ -s '' ]; echo $?; echo hi > '' || echo no; cat < '' || echo no; ls *.txt",
    ]);
}

/// What the tools can do that is rarer.
#[test]
fn rarer_options() {
    same(&[
        "wc fruit.txt; wc -l fruit.txt; wc -l fruit.txt numbers.txt; wc fruit.txt mixed.txt none; echo $?; wc < numbers.txt | tr -s ' '; wc -c < numbers.txt; cat fruit.txt | wc -lw; wc -m mixed.txt; wc -l mixed.txt; ls | wc -l; wc -l *.txt",
        "x=$(wc -l < fruit.txt); [ \"$x\" -eq 5 ] && echo five; wc -l fruit.txt | awk '{ print $1 }'; printf 'a\\nb' | wc -l; wc -w sub/inner.txt; wc sub 2>/dev/null | grep -v sub",
        "head -n 1 fruit.txt numbers.txt; tail -n 1 fruit.txt none numbers.txt; echo $?; head -q -n 1 fruit.txt numbers.txt; head -v -n 1 fruit.txt; tail -n +5 fruit.txt numbers.txt; head -c 3 *.txt; tail -qn1 fruit.txt numbers.txt",
        "date -u -d @0 '+%Y-%m-%d %H:%M:%S %a %A %b %B %j %V %G %u %w %y %C %I %p %e %k %l %-d %-m %-H %_d|%n%t|%% %D %T %R %F %h %N %x %X %c'; date -u -d '2026-02-28 18:30' +%s; date -u -d '2026-12-31' +%j; date -ud 2024-02-29 +%F",
        "date -u -d '2026-01-31 +1 month' +%F; date -u -d '2026-03-01 1 day ago' +%F; date -u -d '2026-03-01 -2 weeks' +%F; date -u -d '2024-02-29 next year' +%F; date -u -d 'soon' 2>/dev/null; echo $?; date -u -d '2026-05-05 12:00 90 minutes' +%T; for i in 1 5 9; do date -ud \"2026-01-0$i\" '+%V %u'; done",
        "[ \"$(date -d yesterday +%s)\" -lt \"$(date +%s)\" ] && echo before; date -r none 2>/dev/null; echo $?; [ \"$(date -u -r fruit.txt +%Y)\" -ge 1970 ] && echo written; date -I | wc -c",
        "cp -n fruit.txt numbers.txt; cat numbers.txt; echo y | cp -i fruit.txt numbers.txt 2>/dev/null; cat numbers.txt; echo n | cp -i sub/inner.txt numbers.txt 2>/dev/null; cat numbers.txt; cp -i sub/inner.txt numbers.txt < /dev/null 2>/dev/null; cat numbers.txt; cp -n sub/inner.txt new; cat new",
        "echo n | mv -i fruit.txt numbers.txt 2>/dev/null; ls *.*; echo y | mv -i fruit.txt numbers.txt 2>/dev/null; ls *.*; mv -n numbers.txt mixed.txt; ls *.*; mv -if numbers.txt mixed.txt; ls *.*; cat mixed.txt",
        "printf 'y\\nn\\ny\\n' | rm -i fruit.txt mixed.txt numbers.txt 2>/dev/null; ls *.*; echo y | rm -i none 2>/dev/null; echo $?; rm -i table.csv < /dev/null 2>/dev/null; ls *.*; rm -fi mixed.txt < /dev/null 2>/dev/null; ls *.*; rm -if mixed.txt; ls *.*",
        "cp fruit.txt old; cp -u fruit.txt old; cp -u fruit.txt fresh; cat fresh; mkdir -p t; cp -u fruit.txt numbers.txt t; ls t",
        "mkdir -p a/b/c d; touch a/x a/b/y .h; ls -R a; rm -r *.* sub; ls -R; ls -R d; ls -R a d; ls -R a/x d; ls -R none 2>/dev/null; echo $?; ls -R a | grep -c :",
        "printf '1.5K\\n900\\n2M\\n1K\\n0\\n3G\\n-1K\\n' | sort -h; printf 'a10\\na9\\na1\\nb2\\na010x\\n' | sort -V; printf 'v1.10\\nv1.9\\nv1.2.3\\nv1.2\\n' | sort -V; printf '1K a\\n512 b\\n' | sort -rh; printf 'a 10K\\nb 9M\\n' | sort -k2 -h",
        "grep -s apple none fruit.txt; echo $?; grep -s x none; echo $?; grep -s apple none 2>&1 | wc -l; echo x | grep x - sub/inner.txt; echo inside | grep inside sub/inner.txt -; echo inside | grep -c in - sub/inner.txt; echo inside | grep -h inside - sub/inner.txt; echo inside | grep -l inside - fruit.txt",
        "sed -i.bak 's/red/RED/' fruit.txt; cat fruit.txt.bak fruit.txt; sed -n -i.old 2p fruit.txt numbers.txt; cat fruit.txt numbers.txt numbers.txt.old; ls *.*; sed -i -e s/2/x/ numbers.txt; cat numbers.txt",
        "seq -s , 5; seq -s ' ' 3 -1 1; seq -s '' 3; seq -s - 1; seq -s , 5 1; seq -ws : 8 11; echo \"[$(seq -s + 3)]\"; echo $(( $(seq -s + 4) ))",
    ]);
}

#[test]
fn small_tools() {
    same(&[
        "head -n 2 fruit.txt; head -2 fruit.txt; tail -n 2 fruit.txt; tail -2 fruit.txt; tail -n +4 fruit.txt; head -c 7 fruit.txt; echo; tail -c +60 fruit.txt; head -n1 numbers.txt",
        "cat fruit.txt sub/inner.txt | wc -l | tr -d ' '; cat -n sub/inner.txt; echo x | cat sub/inner.txt -; cat < sub/inner.txt",
        "sort numbers.txt; sort -n numbers.txt; sort -rn numbers.txt; sort -u numbers.txt; sort -nu numbers.txt; sort -k 2 -n fruit.txt; sort -k3 fruit.txt; sort -t, -k2,2 table.csv; sort -k2,2nr fruit.txt",
        "printf '1.5\\n-2\\n1.25\\n-10\\n0\\n' | sort -n; sort numbers.txt | uniq -c | sort -rn | head -n 1 | tr -s ' '; printf 'b\\na\\n' | sort -r",
        "paste numbers.txt sub/inner.txt; paste -d, numbers.txt fruit.txt; paste -s -d+ numbers.txt; paste -s -d ',;' numbers.txt; cat numbers.txt | paste - sub/inner.txt; paste -d'\\n' sub/inner.txt sub/inner.txt",
        "printf 'a\\nb\\nd\\n' > x; printf 'b\\nc\\nd\\n' > y; comm x y; comm -12 x y; comm -23 x y; comm -3 x y",
        "cmp fruit.txt fruit.txt; echo $?; cmp -s fruit.txt numbers.txt; echo $?; diff fruit.txt fruit.txt; echo $?; diff -q fruit.txt numbers.txt; echo $?",
        "sed '2d;s/date/fig/' fruit.txt > x; echo new >> x; diff fruit.txt x; echo $?; diff x fruit.txt; diff numbers.txt fruit.txt; sort numbers.txt | diff numbers.txt -",
        "seq 30 > a; sed '5d;6s/$/x/;20i\\\nnew' a > b; diff a b; diff -u a b | tail -n +3; diff -u b a | tail -n +3; : > e; diff e sub/inner.txt; diff -u sub/inner.txt e | tail -n +3",
        "touch new; [ -e new ] && [ ! -s new ] && echo empty; touch fruit.txt; head -n 1 fruit.txt; ls -d sub; ls -r *.txt; ls sub",
        "tac numbers.txt; echo abc | rev; printf 'a\\n\\nb\\n' | nl | tr -d ' '; echo 'one two three four' | fold -w 8; echo 'one two three four' | fold -s -w 9",
        "expr 1 + 2; expr 7 / 2; expr 2 '*' 3 + 1; expr '(' 1 + 2 ')' '*' 3; expr 5 '>' 3; expr a = b; echo $?; expr abc : 'a.'; expr abc : 'a\\(.\\)c'; expr 0; echo $?; expr '' '|' x; x=5; x=$(expr $x - 1); echo $x; expr length abcd; expr substr abcdef 2 3",
        "echo a b c | xargs echo x; echo a b c | xargs -n 1 echo x; printf 'a b\\nc\\n' | xargs -I {} echo '<{}>'; echo \"a 'b c' d\\\\ e\" | xargs -n1 echo; printf '' | xargs echo none; echo 1 2 3 | xargs",
        "ls *.txt | xargs wc -l | tail -n 1 | tr -s ' ' | cut -d ' ' -f 1 >/dev/null; ls sub/* | xargs cat; echo nosuch | xargs cat 2>/dev/null; echo $?; echo a | xargs false; echo $?; echo a | xargs -r echo b; printf '' | xargs -r echo b",
        "find sub -name '*.txt' -exec cat {} \\;; find sub -type f -exec echo f {} +; find . -name inner.txt; find sub -type d -print; find . -name '*.txt' -size -1k | wc -l | tr -d ' '; find . -empty; find sub -name '*.txt' -exec echo a{}b \\;",
        "touch t1 t2; find . -name 't[12]' -exec rm -f {} \\;; find . -name 't?' ; touch t1; find . -name t1 -delete; ls t1 2>/dev/null || echo gone; mkdir -p d/e; touch d/e/f; find d | sort; find d -path '*e/f'",
        "ls *.txt | xargs -n 2 echo | head -n 1; seq 5 | xargs -n 2 | while read a b; do echo \"$b-$a\"; done; echo a | xargs sh -c 2>/dev/null; :",
        "wc -l < fruit.txt | tr -d ' '; wc -w < fruit.txt | tr -d ' '; wc -c < fruit.txt | tr -d ' '; cut -d' ' -f1,3 fruit.txt; cut -c2-4 fruit.txt; cut -d, -f2 table.csv; tr a-z A-Z < sub/inner.txt; tr -d aeiou < fruit.txt; tr -s l < mixed.txt",
        "printf 'b\\nA\\na\\nB\\n' > c; sort c; sort -f c; sort -r c; sort -fu c; sort -k1,1f c; sort -c c; echo $?; sort c | sort -c && echo ok; sort -o c c; cat c; printf 'b\\nA\\na\\nA\\n' | sort | uniq -c | tr -s ' '; sort c > d; comm -12 c d; sort -cn numbers.txt; echo $?",
        "seq 5 | head -n -2; seq 3 | head -n -9; echo abcdef | tail -c 3; tail -c 5 mixed.txt; seq 2000 | tail -c 9; printf 'aäb' | wc -m | tr -d ' '; wc -lm < fruit.txt | tr -s ' ' | sed 's/^ //'; echo abc | cut -b 2; seq -w 8 11; nl -ba sub/inner.txt",
        "cp -p fruit.txt a; cp -a sub s2; cp -R sub s3; cat s2/inner.txt s3/inner.txt a; mkdir -m 755 m; mkdir -pm 700 m/n; ls m; rm -Rf m s2; ls -d s*; grep --color=auto red fruit.txt; ls --color=never sub",
        "mkdir -p d/e .g; touch d/a.c d/b.h d/e/c.c d/e/x .g/y; find d ! -name '*.c' | sort; find d -name '*.c' -o -name '*.h' | sort; find d -type f ! \\( -name '*.c' -o -name x \\); find d -name e -prune -o -type f -print | sort; find d -mindepth 1 -maxdepth 1 | sort; find d -not -type d -a -name '*c' | sort",
        "mkdir -p d/e; touch d/a d/b d/e/c; find d -name a -o -name b -print; find d -name a -o -name b -exec echo {} \\;; find d \\( -name a -o -name b \\) -exec echo {} + | tr ' ' '\\n' | sort; find d -name a -o -name b -delete; cat d/b; ls d/b 2>/dev/null || echo gone; find d ! -name 'c*' ! -type d; find d -name '* *' -print0 | xargs -0 echo; find d -type f -print0 | xargs -0 echo | tr ' ' '\\n' | sort; echo a > l; cat l$(echo x >> l) 2>/dev/null | cat; echo $(echo y >> l) | cat; cat l",
        "printf 'echo $# $1 ${0##*/}; exit 3\\n' > s; sh s 'a b' c; echo $?; sh -c 'echo $0 $1; x=5' n m; echo \"[$x]\"; sh -c 'exit 4'; echo $?; echo 'echo from $((1+1))' | sh; seq 2 | sed 's/^/echo n/' | sh | cat; y=1; export y; sh -c 'echo $y'; echo in | sh -c 'read a; echo $a'; echo a.txt | xargs -I {} sh -c 'echo \"<$1>\"' x {}",
        "mkdir -p r/s; rmdir r 2>/dev/null; echo $(($? > 0)); rmdir r/s; rmdir r; ls -d r 2>/dev/null; echo $(($? > 0)); f=$(mktemp); [ -f \"$f\" ] && [ ! -s \"$f\" ] && echo new; rm -f \"$f\"; d=$(mktemp -d); [ -d \"$d\" ] && echo folder; rmdir \"$d\"; t=$(mktemp ./x.XXXXXX); [ ${#t} -ge 8 ] && [ -e \"$t\" ] && echo here; [ \"$(mktemp -d ./y.XXXX)\" != \"$(mktemp -d ./y.XXXX)\" ] && echo two",
        "chmod +x fruit.txt; echo $?; umask 022; echo $?; egrep '(red|brown)$' fruit.txt; fgrep 'o.b' mixed.txt; egrep -c 'a|b' fruit.txt",
        "alias ll='echo long'\nll a b\nalias hi='echo hi' ho='echo ho'\nhi 1; ho 2\nunalias hi\nhi 2>/dev/null || echo gone",
        "basename /a/b.txt .txt; dirname /a/b.txt; seq 3; seq 2 2 6; echo b a | tr ' ' '\\n' | sort; uniq -d numbers.txt; printf 'a\\na\\nb\\n' | uniq -u; tee x < sub/inner.txt | cat; cat x",
    ]);
}

#[test]
fn awk() {
    same(&[
        "awk '{ print $1, $NF }' fruit.txt; awk -F, '{ print $2 }' table.csv; awk 'NR == 2' fruit.txt; awk '/an/' fruit.txt; awk '!/an/ { print NR \": \" $0 }' fruit.txt; awk '$NF ~ /^r/' fruit.txt",
        "awk '{ n += $1 } END { print n, n / NR, NR }' numbers.txt; awk 'BEGIN { print 1/3, 100000 * 100000, 1e20, 0.1 + 0.2, 1e-5, -0.5, 2^10, 7 % 3, -7 % 3, 2^0.5 }'",
        "awk '{ c[$NF]++ } END { for (k in c) print k, c[k] }' fruit.txt | sort; awk 'BEGIN { a[\"x\"]; if (\"x\" in a) print \"in\"; delete a[\"x\"]; if (!(\"x\" in a)) print \"out\"; a[1,2] = 3; for (k in a) { split(k, p, SUBSEP); print p[1], p[2], a[k] } print length(a) }'",
        "awk 'BEGIN { for (i = 0; i < 5; i++) { if (i == 1) continue; if (i == 4) break; print i } while (i > 0) i--; do { i += 2 } while (i < 5); print i; exit 3; print \"no\" } END { print \"end\" }'; echo $?",
        "awk 'BEGIN { s = \"hello world\"; print length(s), substr(s, 7), substr(s, 3, 2), index(s, \"wor\"), toupper(s), tolower(\"ABC\"); n = split(\"a:b:c\", p, \":\"); print n, p[1], p[3]; n = split(\"\", p); print n, length(p) }'",
        "awk '{ gsub(/a/, \"<&>\"); print } sub(/r+/, \"\\\\&\")' fruit.txt; awk 'BEGIN { s = \"aaa\"; print gsub(/x*/, \"-\", s), s; t = \"abc\"; sub(\"b\", \"[&]\", t); print t; a[1] = \"foo\"; gsub(/o/, \"0\", a[1]); print a[1]; print match(\"xxabbc\", /ab+/), RSTART, RLENGTH; print match(\"x\", /y/), RSTART, RLENGTH }'",
        "awk '{ $2 = \"x\"; print; print NF }' fruit.txt; awk '{ $5 = \"e\"; print; NF = 2; print; $0 = \"q w\"; print $2, NF }' sub/inner.txt; awk 'BEGIN { OFS = \"-\" } { $1 = $1; print }' fruit.txt; awk '{ $(1 + 1)++; print $2 }' fruit.txt",
        "awk 'BEGIN { printf \"%5d|%-5s|%05.1f|%c|%c|%x|%%|%e|%g\\n\", 42, \"ab\", 3.14159, 65, \"hello\", 255, 1234.5, 0.0001; printf \"%s %s\\n\", \"a\", 1e6; printf(\"%.3s|%*d\\n\", \"abcdef\", 6, 12) }'",
        "awk 'function f(n) { return n < 2 ? 1 : n * f(n - 1) } function fill(a, n,  i) { for (i = 1; i <= n; i++) a[i] = i * i } BEGIN { print f(10); fill(sq, 4); print sq[4], length(sq); print i \"\" }'",
        "awk 'NR == 2, NR == 4 { print $1 } /date/, 0 { print \"r\" $1 }' fruit.txt; awk 'NR == 1 { next } { print FILENAME, FNR, NR }' fruit.txt sub/inner.txt; awk 'END { print $0, NF }' fruit.txt",
        "awk -v x=5 -v 's=a\\tb' 'BEGIN { print x + 1, s }'; awk '{ print v, $1 }' v=1 sub/inner.txt v=2 sub/inner.txt; echo 'a b' | awk '{ print $2 $1 }'; echo x | awk '{ print FILENAME \"|\" $0 }' -; awk 'BEGIN { print ARGC }' >/dev/null",
        "awk 'BEGIN { while ((getline line < \"fruit.txt\") > 0) n++; print n, line; close(\"fruit.txt\"); getline < \"fruit.txt\"; print $1; print (getline z < \"nosuch\") }'; awk 'NR == 1 { getline; print } NR == 3 { getline x; print x, NR }' fruit.txt",
        "printf 'a b\\nc\\n\\n\\nd e\\nf\\n' | awk 'BEGIN { RS = \"\" } { print NR \": \" $1 \"-\" $NF, NF }'; printf 'a;b;c' | awk 'BEGIN { RS = \";\" } { print NR, $0 }'; echo 'a1b22c' | awk -F'[0-9]+' '{ print $1, $2, $3, NF }'; echo 'a|b' | awk -F'|' '{ print $2 }'; echo 'a.b' | awk -F. '{ print $2 }'",
        "echo '10 9' | awk '{ print ($1 > $2), ($1 \"\" > $2 \"\"), $1 < \"9\", 1 == 1.0, \"a\" < \"b\", \"10\" == 10 }'; echo ' 3 ' | awk '$0 == 3 { print \"yes\" }'; awk 'BEGIN { print x == 0, x == \"\", length(x), !x, !\"a\", !\"\" ; print 1 \" \" -1; print 2 * 3 \"x\" 4 - 1 }'",
        "awk 'BEGIN { print int(3.9), int(-3.9), int(\"12abc\"), sqrt(16), exp(0), log(1), sin(0), cos(0), atan2(0, -1), exp(1), log(10), sin(1), cos(2), atan2(1, 2), sqrt(2), 10 ^ -2, exp(-3.5), log(0.001) }'",
        "awk 'BEGIN { x = y = 3; x ^= 2; y %= 2; print x, y, x++ + ++y, x, y, x--, -x, 1 - 1 - 1, 2 ^ 3 ^ 2, -2 ^ 2, !0 + 1; a = 1; a += a += 2; print a; print 1 > 2 ? 3 : 4 }' 2>/dev/null; awk 'BEGIN { print (1 > 2) ? \"a\" : \"b\"; print 1, 2 > \"/dev/stdout\" }' >/dev/null 2>&1; awk 'BEGIN { CONVFMT = \"%.2g\"; a = 3.14159; b = a \"\"; print b; OFMT = \"%.3f\"; print a, 17, 1e3 }'",
        "awk 'BEGIN { if (1) print \"a\"; else print \"b\"; if (0) { print 1 } else if (1) print 2\nelse print 3\nfor (;;) { if (++i > 3) break }; print i } # word\n\nEND { print NR }' fruit.txt; awk 'BEGIN { print length() }' ; awk '{ print length, length() }' sub/inner.txt; awk 'BEGIN { print substr(\"hello\", 2); print \"a\" \"b\", \"c\" ; print(\"x\", \"y\") ; print (1)(2) }'",
        "awk 'BEGIN { print index(\"a/b\", \"/\"); print \"a/b\" ~ /a\\/b/, \"a/b\" ~ \"a/b\", \"x.y\" ~ /x\\.y/, \"xay\" ~ \"x\\\\.y\"; n = 6; print n /2/ 3; print \"tab\\there\", \"q\\\"q\", \"b\\\\\" }'",
        "awk '!seen[$1]++' numbers.txt; awk '{ a[NR] = $0 } END { for (i = NR; i > 0; i--) print a[i] }' numbers.txt; awk '{ if ($1 > m) m = $1 } END { print m }' numbers.txt; awk 'NF' mixed.txt; awk 'length > 14' fruit.txt; awk 1 sub/inner.txt; ls *.txt | awk -F. '{ print $1 }'",
        "printf '%s\\n' '{ print \"f\", $1 }' > p.awk; awk -f p.awk sub/inner.txt; awk 'BEGIN { srand(1); x = rand(); print x >= 0 && x < 1; print srand(5), srand() }'; awk 'function g(a) { a[\"k\"] = 1 } function h(b) { g(b) } BEGIN { h(z); print z[\"k\"] }'",
        "awk 'BEGIN { print length(\"äöü\") }' >/dev/null; awk -F'\\t' '{ print NF }' sub/inner.txt; printf 'a\\tb c\\n' | awk -F'\\t' '{ print $2 }'; printf 'a\\tb c\\n' | awk -Ft '{ print $1 }' >/dev/null; awk -F: -v OFS=, 'BEGIN { $3 = \"c\"; print; print NF }'",
    ]);
}

/// `cargo test --release -p flyback-shell --test posix -- --ignored --nocapture`: a Pi takes about five times as long.
#[test]
#[ignore]
fn time_of_a_turn() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let world = || {
        let mut w = Fake::new();
        w.slow = 0;
        w.put("/home/n", Kind::File, (0..60_000).map(|i| format!("{} some words {}\n", i * 7919 % 60_000, i % 10)).collect::<String>().as_bytes());
        w.put("/home/m", Kind::File, (0..9_000).map(|i| format!("{}\n", i * 7919 % 9_000)).collect::<String>().as_bytes());
        w.put("/home/s", Kind::File, (0..9_000).map(|i| format!("{}\n", i * 7919 % 9_001)).collect::<String>().as_bytes());
        w.put("/home/d", Kind::File, (0..2_000).map(|i| format!("@@ -{0} +{0} @@\n-{1}\n+x{1}\n", i * 4 + 1, i * 4 * 7919 % 9_000)).collect::<String>().as_bytes());
        w.put("/home/long", Kind::File, &vec![b'a'; 60_000]);
        w
        };
        for line in [
            "cat n | wc -l", "grep 'w.*[0-7]$' n | wc", "grep -c '\\(a*\\)*b' long", "sed 's/[a-z]*/<&>/g' n | wc", "sed 's/a/b/g' long | wc", "sort -n n | wc", "sort -u -k 2 n | wc", "sort -k 1.2,1n -k 1,1r m | wc", "sort -u m | wc", "patch m d | wc", "cksum n; uuencode n x | uudecode -o - | wc", "iconv -t UTF-16 n | iconv -f UTF-16 | wc", "expand n | unexpand -a | wc", "printf '%s\\n' 'g/7/s/1/2/' '1,$j' | ed -s m", "tac m | wc", "diff m s | wc", "comm m s | wc", "paste n n | wc",
            "fold -w 1 long | wc", "awk '{ c[$1]++ } END { for (k in c) n++; print n }' n", "awk '{ $3 = \"x\"; print }' n | wc", "awk '{ gsub(/a/, \"b\"); print length($0) }' long", "awk -F a '{ print NF }' long", "awk 'BEGIN { for (i = 0; i < 100000; i++) x = x \"a\"; print length(x) }'",
            "awk 'BEGIN { while (i < 60000) a[i++] = i; for (k in a) s += k; print s }'", "seq 3000 | xargs -n 1 echo | wc", "xargs echo < n | wc", "expr aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa : '\\(a*\\)*b'",
        ] {
            // Others work on this computer, too: the best of some, for each turn.
            let mut turns: Vec<std::time::Duration> = Vec::new();
            let mut said = String::new();
            for round in 0..7 {
                let mut d = Desk::new(world(), "/home", 80);
                d.settle();
                d.shell.text(&format!("{line}\n"));
                for n in 0..3_000_000 {
                    let begin = std::time::Instant::now();
                    d.shell.turn(&mut d.world, 80);
                    let took = begin.elapsed();
                    match turns.get_mut(n) {
                        Some(t) => *t = took.min(*t),
                        None if round == 0 => turns.push(took),
                        None => (),
                    }
                    if !d.shell.is_busy() {
                        break;
                    }
                }
                said = d.last().replace('\n', " / ").chars().take(80).collect();
            }
            let (at, most) = turns.iter().enumerate().max_by_key(|t| t.1).unwrap();
            println!("{most:9.1?} longest, at {at:6} of {:7} turns, {:9.1?} in all  {line}: {said}", turns.len(), turns.iter().sum::<std::time::Duration>());
        }
    }).unwrap().join().unwrap();
}

#[test]
fn bytes_and_sums() {
    same(&[
        "md5sum fruit.txt; sha256sum fruit.txt numbers.txt; printf '' | md5sum; md5sum < fruit.txt",
        "md5sum fruit.txt numbers.txt > l; md5sum -c l; echo x >> numbers.txt; md5sum -c l; echo $?",
        "sha256sum fruit.txt none.txt; echo $?",
        "seq 40 | base64; seq 40 | base64 -w 0; echo; seq 40 | base64 -w 7; printf ab | base64; printf a | base64; printf '' | base64",
        "seq 4000 | base64 | base64 -d | md5sum; echo aGk= | base64 -d; echo; echo 'a#G k=' | base64 -d -i",
        "echo 'a#Gk=' | base64 -d; echo $?",
        "od fruit.txt; od -c fruit.txt; od -An -tx1 fruit.txt; od -A x -t x4 numbers.txt; od -b fruit.txt; od -x fruit.txt; od -d fruit.txt",
        "od -t d1 fruit.txt; od -t d2 fruit.txt; od -t d4 fruit.txt; od -t u8 fruit.txt; od -t o2 fruit.txt; od -t x8 -N 3 fruit.txt",
        "head -c 100 /dev/null | od; yes a | head -n 40 | od -c; yes a | head -n 40 | od -v -x; od -j 3 -N 5 -c fruit.txt; od -w8 -c fruit.txt",
        "od -A d -t x1 fruit.txt; printf 'é\\0\\a' | od -c",
        "strings fruit.txt; printf 'ab\\0abcd\\1\\2hello you\\377xyz\\n12345' | strings; printf 'ab\\0abcd\\1\\2hello' | strings -n 2 -t d; printf 'ab\\0abcd\\1\\2hello' | strings -t x",
        "yes | head -n 3; yes a b | head -n 2",
        "cksum fruit.txt numbers.txt; cksum < table.csv; printf '' | cksum; seq 60000 | cksum; cksum none fruit.txt; echo $?",
        "sum fruit.txt; seq 9000 | sum; printf '' | sum",
    ]);
}

#[test]
fn joined_and_split() {
    same(&[
        "printf 'a 1\\nb 2\\nd 4\\n' > x; printf 'a x\\nb y\\nb z\\nc w\\n' > y; join x y; join -a 1 x y; join -a 2 x y; join -v 1 x y; join -v 2 x y; join -a 1 -a 2 x y",
        "printf '1,a\\n2,b\\n' > x; printf 'a,p,q\\nb,r,s\\n' > y; join -t , -1 2 -2 1 x y; join -t , -j 1 x x; join -1 2 -t , x y",
        "printf 'b 1\\nb 2\\n' > x; printf 'b 3\\nb 4\\n' > y; join x y; join x - < y",
        "printf ' a  1\\n' > x; printf 'a   2 3\\n' > y; join x y",
        "seq 25 | split -l 10; ls x*; cat xac; seq 25 | split -b 20 - p.; ls p.*; cat p.aa; cat p.* | md5sum",
        "seq 5 > n; split -l 2 -d n q; ls q*; split -a 3 -l 4 n r; ls r*; split -b 1k n t; ls t*",
    ]);
}

/// What `patch` says and makes, and `diff` for it.
#[test]
fn diff_and_patch() {
    let patches = is_here("patch");
    const CHANGED: &str = "sed -e 's/apple 3/apple 4/' -e '/date/d' -e '$a\\\nfig 2 blue' fruit.txt > new.txt; seq 40 > n; sed -e '5s/$/ five/' -e '20d' -e '33i\\\nmore' n > m; ";
    let all: Vec<&'static str> = [
        // Without the lines that have the time in them.
        "diff -u n m | tail -n +3; diff -U 1 n m | tail -n +3; diff -c n m | tail -n +3; diff -C 1 n m | tail -n +3; diff -e n m; diff n m",
        "diff -u n m > d; patch n d; cmp n m && echo same; ls | sort",
        "diff -c n m > d; patch n d; cmp n m && echo same",
        "diff n m > d; patch n d; cmp n m && echo same",
        "diff -u n m | patch n; diff -u n m; cp n o; diff -u fruit.txt new.txt | patch -R new.txt; cmp fruit.txt new.txt",
        "cp n o; diff -u o m > d; sed '1,3d' o > n; patch n d; echo $?; cat n; ls | sort",
        "cp n o; diff -u o m > d; (seq 100 109; cat o) > n; patch n d; echo $?; cat n",
        "cp n o; diff -u o m > d; sed -e 's/^3$/drei/' -e 's/^22$/zz/' o > n; patch n d; echo $?; cat n",
        "cp n o; diff -u o m > d; sed -e 's/^3$/drei/' -e 's/^19$/zz/' -e 's/^20$/yy/' o > n; patch n d; echo $?; cat n; tail -n +3 n.rej; ls | sort",
        "cp n o; diff -u o m > d; sed 's/^/x/' o > n; patch n d; echo $?; cat n.rej | tail -n +3; rm -f n.orig; ls | sort",
        "diff -u n m > d; patch --dry-run n d; echo $?; ls | sort; head -5 n",
        "diff -u n m > d; patch -o there n d; cmp there m; head -5 n; patch -b n d; ls | sort",
        "printf 'a\nb' > x; printf 'a\nb\n' > y; diff -u x y | tail -n +3; diff x y; diff -u x y | patch x; cmp x y; diff -c y mixed.txt | patch y; cmp y mixed.txt",
        "printf 'a\nb' > x; printf 'a\nc' > y; diff -u x y | tail -n +3; diff -c x y | tail -n +3; diff x y > d; patch x d; cmp x y; diff -u y x",
        "mkdir a b a/s b/s; echo 1 > a/one; echo 2 > b/one; echo x > a/s/gone; echo y > b/s/came; cp n a/s/n; cp m b/s/n; diff -r a b; echo $?; diff -rq a b; diff -r a a; echo $?",
        "mkdir a b a/s b/s; echo 1 > a/one; echo 2 > b/one; echo x > a/s/gone; echo y > b/s/came; cp n a/s/n; cp m b/s/n; diff -ruN a b > d; cd a; patch -p1 < ../d; echo $?; cd ..; diff -r a b && find a | sort",
        "mkdir a b a/s b/s; echo 1 > a/one; echo 2 > b/one; echo x > a/s/gone; echo y > b/s/came; cp n a/s/n; cp m b/s/n; diff -rcN a b > d; cd b; patch -R -p1 -i ../d; echo $?; cd ..; diff -r a b && find b | sort",
        "echo 'a  b' > x; echo 'a b ' > y; diff -b x y; echo $?; diff -w x y; echo $?; echo 'A b' > z; diff -i z x > /dev/null; echo $?; diff -s x x; diff -q x y; diff x x; echo $?",
        "echo a > x; echo b > y; diff x sub; echo $?; cp y sub/x; diff x sub; diff sub x; echo c | diff - x; echo c | diff x -",
        "printf 'one\ntwo\n' > x; printf 'one\r\nzwei\r\n' > y; diff -u x y | patch x; cmp x y",
        "printf '%s\n' '--- a/new/file.txt' '+++ b/new/file.txt' '@@ -0,0 +1,2 @@' '+hello' '+there' > d; patch -p1 < d; echo $?; cat new/file.txt",
        "printf '%s\n' 'From: me' '' 'diff --git a/n b/n' 'index 1..2 100644' '--- a/n' '+++ b/n' '@@ -4,3 +4,4 @@ some words' ' 4' ' 5' '+5b' ' 6' '-- ' '2.1' > d; patch -p1 < d; echo $?; head -8 n",
        "printf '%s\n' '@@ -4,3 +4,4 @@' ' 4' '*5' '+5b' > d; patch n d > no 2>&1; echo $?; cat n | wc -l; echo nothing | patch n 2>/dev/null; echo $?",
        "echo a > 'my file'; echo b > other; diff -u 'my file' other > d; rm other; patch < d; echo $?; cat 'my file'",
        "diff -U0 n m > d; patch n d; echo $?; cmp n m; seq 3 > x; (echo 0; seq 3) > y; diff -U0 x y | patch x; cat x; diff y /dev/null | patch y; wc -c < y",
        "diff -u n m > d; sed 's/^ 4$/  4/' d > e; patch -l n e; cmp n m; cp n o; seq 5 > p; diff -u p /dev/null | patch -E p; ls | sort",
    ]
    .into_iter()
    .filter(|s| patches || !s.contains("patch"))
    .map(|s| &*String::leak(CHANGED.replace("\\\\", "\\") + s))
    .collect();
    same(all.leak());
}

/// Many computers have no `ed` by now, and small ones no `patch`: what needs them is left out there.
fn is_here(name: &str) -> bool {
    let here = Command::new(name).arg("--version").stdout(Stdio::null()).status().is_ok();
    if !here {
        eprintln!("no {name} on this computer");
    }
    here
}

#[test]
fn ed() {
    if !is_here("ed") {
        return;
    }
    // Commands, a file and what becomes of it.
    let edits: Vec<&'static str> = [
        "2p\n/date/\n//\n?red?\n.=\n=\nq", ",n\n$-1l\n1,2j\np\nu\n1,2p\nQ", "a\nhello\n\n.\n,p\n0a\nfirst\n.\n1i\nzero\n.\n2,3c\nchanged\n.\n.=\n,p\nw\nq", "1,3d\np\nu\n.=\n,p\nu\n,p\nQ",
        "g/e/s//E/g\\\np\n,p\nu\n,p\nQ", "v/r/d\n,p\nu\ng/an/m0\n,p\ng/^/m0\n,p\ng/a/t.\n,p\nw\nq", "2kx\n$m0\n'xp\n'x,$p\n1,2t$\n,n\nQ", "s/apple/[&]/\n$s/$/ behind/p\n1,3s/e/E/2\n,p\ns/zzz/x/\n1s/a/b/\ns\np\nQ",
        "2s/ /\\\n/g\n,n\n.=\nu\n,p\nQ", "1s/\\(a.\\)ple \\(3\\)/\\2 & \\1/p\n2s,1,/,p\n3s/c/C\n3s/x*/-/p\nQ", "g/date/a\\\nx\\\ny\\\n.\\\n-p\n,p\nQ", "2,3w part\nr part\n.p\n0r part\n1p\n$r numbers.txt\n=\nw all\nf\nf new\nw\nq",
        "9p\n1p\n-p\nzz\n2,1p\n2x\np4\nQ", "9p\nH\n1p\nh\nQ", "2d\nq\nq", "2d", "1\n\n\n\n\n\nQ", "3;+1p\n1;p\n;p\n,3p\n2,p\n3,+1p\n1,2,3p\n3-1p\n3-\n1+++p\n1 2p\n-1p\nQ", "%\nQ", "/b.*n/,/date/p\n/e/;//p\n?a?-1p\nQ",
        "E numbers.txt\n,p\ne table.csv\n1d\ne numbers.txt\ne numbers.txt\n1p\nQ", "a\ntwo\\\nlines\n.\n.l\n$a\ntab\tand \\\n.\n.l\nQ", ",j\n.l\nQ", "1,2jp\n1j\n1kA\n'yp\nQ", "g/xyz/p\nv/./p\n1p\nQ", "$=p\n2=n\n.=\nQ",
        "1,$s/ .*//\n1,2w part\n$a\nend\n.\nw out\nwq", "3,1p\n2;4;1p\n.=\n/b/;+1n\n,;p\nQ", "a\n1\n2\n3\n.\ng/[12]/s//&&/\\\nm0\nu\ng/n/s/ /,\\\n:/g\\\ns/:/;/p\n,p\nu\n,p\nw\nw part\ne part\nu\nQ", "1G/a/\nG/a/\n\ns/a/A/\n&\nq\n,p\nQ", "1s/a/%/p\n2s/n/%/p\n2s/x*$/&&/p\n3s/[/]/x/\nQ", "0p\n0d\n0i\nnew\n.\n1p\n0c\nx\n.\n1p\nQ", "$t0\n1,2m$\n3m3\n2,3m2\n,p\n5t9\n1m4\n.=\nQ", "2d\nw\n/apple\n?cherry\ns/ch/CH\nQ",
    ].into();
    let mut all = Vec::new();
    for e in edits {
        for (from, option) in [("sed '' c |", ""), ("sed '' c |", "-s"), ("< c", "-s")] {
            all.push(&*format!("cat > c <<'END'\n{e}\nEND\n{from} ed {option} fruit.txt > said; echo $?; cat said; for f in fruit.txt part all new out; do if [ -e $f ]; then echo $f; cat $f; fi; done").leak());
        }
    }
    all.extend(["printf 'a\\nx\\n.\\nw new\\n' | ed -s; cat new; printf 'w\\n,p\\nq\\n' | ed mixed.txt; tail -c 5 mixed.txt | od -c", "printf '1p\\nq\\n' | ed -p '> ' fruit.txt; echo; seq 30 > a; sed '/7/d;s/2/zwei/;$a\\\nmore' a > b; (diff -e a b; echo w) | ed -s a; cmp a b && echo same"]);
    same(all.leak());
}

/// Small scripts as people write them: what they do most is in here.
#[test]
fn well_known_scripts() {
    same(&[
        // As configure has it.
        r#"
        if (echo "testing\c"; echo 1,2,3) | grep c >/dev/null; then n=-n c=; else n= c='\c'; fi
        as_me=`echo "$0" | sed 's,.*[\\/],,'`
        for ac_option do
          case "$ac_option" in
            -*=*) ac_optarg=`echo "$ac_option" | sed 's/[-_a-zA-Z0-9]*=//'` ;;
            *) ac_optarg= ;;
          esac
        done
        test "x$prefix" = xNONE && prefix=/usr/local
        test -n "$CC" || CC=cc
        for ac_prog in gcc cc c99 none; do
          set dummy $ac_prog; ac_word=$2
          echo "checking for $ac_word"
        done
        echo "${as_me%.sh}: $CC [$prefix]"
        "#,
        r#"
        cat > conftest.in <<_ACEOF
#define NAME "@NAME@"
#undef HAVE_X
prefix=@prefix@
_ACEOF
        sed -e "s|@NAME@|beam|g;s|@prefix@|/usr/local|g" -e 's/^#undef \(HAVE_X\)$/#define \1 1/' conftest.in > config.h
        if cmp -s conftest.in config.h; then echo unchanged; else echo changed; fi
        cat config.h; rm -f conftest*; ls conf*
        "#,
        r#"
        exec 3>config.log
        echo "first" >&3
        { echo "both"; echo "err" >&2; } >&3 2>&3
        echo "to the screen"
        exec 3>&-
        cat config.log
        "#,
        r#"
        exec 3< fruit.txt
        read a <&3; read b rest <&3
        echo "$a / $b / $rest"
        while read -r name n colour <&3; do echo "$name=$colour"; done
        exec 3<&-
        "#,
        r#"
        exec 4>&1 >out.txt
        echo "into the file"; echo "seen" >&4
        exec >&4 4>&-
        echo "seen again"; cat out.txt
        "#,
        r#"
        while IFS= read -r line <&3; do
          read -r answer || answer=none
          echo "$line -> $answer"
        done 3< numbers.txt <<END
one
two
END
        "#,
        r#"
        status=$( { { echo out; (exit 3); echo $? >&3; } | tr a-z A-Z >&2; } 3>&1 ) 2>/dev/null
        echo "status $status"
        "#,
        r#"
        log() { printf '%s: %s\n' "$1" "$2" >&2; }
        die() { log error "$*"; exit 2; }
        x=$( { log a b; echo c; } 2>&1 ); echo "$x"
        [ -f none.txt ] || die "no file" "here"
        "#,
        // Options.
        r#"
        usage() { echo "usage: ${0##*/} [-v] [-o file] name..."; exit 1; }
        verbose=0 out=-
        set -- -vo x.txt -v a 'b c'
        while getopts :vo:h opt; do
          case $opt in
            v) verbose=$((verbose + 1)) ;;
            o) out=$OPTARG ;;
            h) usage ;;
            \?) echo "unknown -$OPTARG"; usage ;;
            :) echo "-$OPTARG needs something"; usage ;;
          esac
        done
        shift $((OPTIND - 1))
        echo "$verbose $out $#"; for f in "$@"; do echo "<$f>"; done
        OPTIND=1; set -- -z; getopts :vo: opt; echo "$opt $OPTARG"
        OPTIND=1; set -- -o; getopts :vo: opt; echo "$opt $OPTARG"
        "#,
        r#"
        set -- --name=beam -n 3 --quiet -- file1 file2
        while [ $# -gt 0 ]; do
          case $1 in
            --name=*) name=${1#*=} ;;
            -n) shift; n=$1 ;;
            -q|--quiet) quiet=yes ;;
            --) shift; break ;;
            -*) echo "what is $1" >&2; exit 1 ;;
            *) break ;;
          esac
          shift
        done
        echo "$name $n $quiet: $*"
        "#,
        // Files.
        r#"
        touch 'A File.DOC' b.DOC c.txt
        for f in *.DOC; do mv -- "$f" "${f%.DOC}.txt"; done
        for f in *' '*; do [ -e "$f" ] || continue; mv "$f" "$(echo "$f" | tr ' ' '_' | tr '[:upper:]' '[:lower:]')"; done
        for f in *.txt; do echo "$f"; done
        "#,
        r#"
        n=1; for f in *.txt; do cp "$f" "$(printf 'pic%03d.dat' $n)"; n=$((n+1)); done; echo pic*
        ls *.dat | sed 's/\(.*\)\.dat$/mv & \1.old/' | sh; echo pic*
        ls *.old | while read f; do echo "${f%.old}"; done | tr '\n' ' '; echo
        "#,
        r#"
        find . -type f -name '*.txt' | sort | while IFS= read -r f; do
          printf '%-14s %s\n' "$(basename "$f" .txt)" "$(dirname "$f")"
        done
        find . -name '*.txt' -exec grep -l red {} \; ; find . -type f -exec basename {} .txt \; | sort
        find . -name 'f*.txt' -exec grep -q red {} \; -print; find . -name '*.txt' -exec wc -l {} + | tail -n 1
        find . -type f ! -name '*.txt' -print; find sub -type f -exec sh -c 'for f; do echo "[$f]"; done' sh {} +
        "#,
        r#"
        find . -name '*.txt' -print0 | xargs -0 grep -l apple; find . -name '*.txt' | sort | xargs -n 1 basename
        echo a b c d e | xargs -n 2 echo x; printf '1\n2\n' | xargs -I{} echo 'n {} n'; echo | xargs echo none
        "#,
        r#"
        tmp=/tmp/x.$$; tmp=./tmp.dir; mkdir -p "$tmp/a/b" || exit 1
        trap 'rm -rf "$tmp"; echo cleaned' EXIT
        trap 'exit 1' HUP INT TERM
        echo hello > "$tmp/a/b/f"; (cd "$tmp/a" && cat b/f); ls -d "$tmp"
        "#,
        r#"
        backup() { [ -f "$1" ] || return 1; cp -p "$1" "$1.bak" && echo "saved $1"; }
        backup fruit.txt; backup none || echo "nothing"; cmp fruit.txt fruit.txt.bak && echo same
        lock=./lock.d; if mkdir "$lock" 2>/dev/null; then echo got it; fi; mkdir "$lock" 2>/dev/null || echo taken; rmdir "$lock"
        "#,
        // Reports.
        r#"
        cat > log <<'END'
10.0.0.1 - - [10/Oct/2000:13:55:36] "GET /a HTTP/1.0" 200 2326
10.0.0.2 - - [10/Oct/2000:13:55:37] "GET /b HTTP/1.0" 404 12
10.0.0.1 - - [10/Oct/2000:13:56:00] "GET /a HTTP/1.0" 200 2326
10.0.0.3 - - [10/Oct/2000:14:00:01] "POST /c HTTP/1.0" 500 0
END
        cut -d' ' -f1 log | sort | uniq -c | sort -rn | awk '{ print $2, $1 }'
        awk '{ n[$7]++; b[$7] += $NF } END { for (p in n) printf "%-5s %3d %6d\n", p, n[p], b[p] }' log | sort
        awk -F'"' '{ print $2 }' log | cut -d' ' -f2 | sort -u | tr '\n' ,; echo
        grep -c ' 200 ' log; awk '$9 >= 400' log | wc -l | tr -d ' '; sed -n 's/.*\[\([^]]*\)\].*" \([0-9]*\) .*/\2 \1/p' log
        "#,
        r#"
        awk '/red/ { print > "red.txt"; next } { print $1 > "other.txt" } END { close("red.txt"); while ((getline l < "red.txt") > 0) print "r:", l }' fruit.txt
        cat red.txt other.txt
        awk '{ print $1 >> "all.txt"; printf "%s;", $2 >> "all.txt" }' fruit.txt; cat all.txt; echo
        awk '{ print $3 " " $1 > ($3 ".lst") }' fruit.txt; cat red.lst yellow.lst
        awk 'BEGIN { print "seen" > "/dev/stdout"; print "not" > "/dev/stderr" }'
        "#,
        r#"
        awk '{ print $1 | "sort -r" } END { close("sort -r"); print "end" }' fruit.txt
        awk 'BEGIN { "echo hello" | getline x; print x; while (("cat numbers.txt" | getline n) > 0) s += n; print s; r = system("exit 3"); print r }'
        "#,
        r#"
        awk 'BEGIN { FS = "," } NR == 1 { for (i = 1; i <= NF; i++) h[i] = $i; next } { for (i = 1; i <= NF; i++) printf "%s=%s%s", h[i], $i, (i < NF ? ";" : "\n") }' table.csv
        tail -n +2 table.csv | while IFS=, read -r id name size; do echo "$id:$name:${size:-0}"; done
        (IFS=,; set -- $(sed -n 2p table.csv); echo "$1 $3 $#"); paste -d, numbers.txt numbers.txt | head -n 2
        "#,
        r#"
        total=0; while read -r n; do total=$((total + n)); done < numbers.txt; echo $total
        sort -n numbers.txt | uniq | tr '\n' ' '; echo; sort -n numbers.txt | awk '{ a[NR] = $1 } END { print a[int((NR + 1) / 2)] }'
        max=; for n in $(cat numbers.txt); do [ -z "$max" ] || [ "$n" -gt "$max" ] && max=$n; done; echo $max
        expr 3 + 4 \* 2; expr length hello 2>/dev/null; expr abc.txt : '\(.*\)\.txt'; expr 5 \> 3
        "#,
        r#"
        tr -cs 'A-Za-z' '\n' < mixed.txt | tr A-Z a-z | sort | uniq -c | sort -k1,1nr -k2 | head -n 3
        sort -t, -k2,2 table.csv; sort -k3,3 -k2,2n fruit.txt; sort -k 2.2,2.3 fruit.txt; sort -t, -k3n table.csv; sort -k1.2 fruit.txt
        fold -w 10 fruit.txt | head -n 3; nl fruit.txt | head -n 2; wc -w < fruit.txt
        "#,
        r#"
        printf 'a:x:1\nb:y:2\n' > db
        lookup() { while IFS=: read -r k v rest; do [ "$k" = "$1" ] && { echo "$v"; return 0; }; done < db; return 1; }
        lookup b; lookup c || echo "not there"; oldIFS=$IFS; IFS=:; for p in a:b::c; do echo "[$p]"; done; IFS=$oldIFS
        while IFS=: read -r a b c; do echo "$c$b$a"; done < db; printf '%s\n' "$IFS" | od -c
        "#,
        r#"
        sed -e :a -e '/\\$/N; s/\\\n//; ta' <<'END'
one \
two \
three
four
END
        sed '/^$/d; s/^[[:blank:]]*//; s/[[:space:]]*$//' mixed.txt; echo; sed -n '$=' fruit.txt; sed '1!G;h;$!d' numbers.txt
        sed 's/[^,]*,//' table.csv; sed '/banana/,/date/!d' fruit.txt; sed '/cherry/{x;p;x;}' fruit.txt; sed 's/\([a-z]*\) \([0-9]*\)/\2 \1/;1q' fruit.txt
        "#,
        // Words.
        r#"
        path=/usr/local/lib/libfoo.so.1; echo "${path##*/} ${path%/*} $(basename $path) $(dirname $path)"
        s="hello world"; echo "$(echo "$s" | cut -c1-5) ${#s} $(printf %s "$s" | wc -c | tr -d ' ')"
        case $s in *wor*) echo has;; esac; case $s in hello*) echo begins;; esac; first=${s%% *}; echo "${s#"$first" }"
        n=007; echo $((1$n - 1000)); x=5; echo "$((x > 3 && x < 10)) $((x << 2 | 1)) $((-x / 2)) $((-x % 3)) $((0x1f))"
        "#,
        r#"
        is_number() { case $1 in ''|*[!0-9]*) return 1;; *) return 0;; esac; }
        for x in 12 a1 '' 0; do if is_number "$x"; then echo "$x yes"; else echo "$x no"; fi; done
        trim() { t=${1#"${1%%[![:space:]]*}"}; t=${t%"${t##*[![:space:]]}"}; printf '[%s]\n' "$t"; }; trim '  a b  '
        join() { d=$1; shift; printf %s "$1"; shift; for x; do printf '%s%s' "$d" "$x"; done; echo; }; join , a b c
        quote() { printf "'%s'\n" "$(printf %s "$1" | sed "s/'/'\\\\''/g")"; }; q=$(quote "it's"); echo "$q"; eval "echo $q"
        "#,
        r#"
        printf '%5.2f|%-6s|%06d|%x|%o|%c|%%|%e\n' 3.14159 ab 42 255 8 hello 12345.678; printf '%s=%d\n' a 1 b 2
        printf '%b' 'a\tb\n\0101\n'; printf '\101\t\x41\n' | head -c 2; echo; printf "%d %d\n" "'a" 0x10; printf '%*d|%.3s\n' 5 42 abcdef
        printf '\303\244\n'; printf '\001\377' | od -An -tx1; printf %s ''; printf '%s\n'; printf '[%s] ' a b c; echo
        "#,
        r#"
        i=0; while :; do i=$((i + 1)); [ $((i % 15)) -eq 0 ] && echo FizzBuzz && [ $i -ge 15 ] && break; [ $((i % 3)) -eq 0 ] && echo Fizz && continue; [ $((i % 5)) -eq 0 ] && echo Buzz && continue; [ $((i % 15)) -ne 0 ] && echo $i; done
        fact() { [ "$1" -le 1 ] && echo 1 || echo $(( $1 * $(fact $(($1 - 1))) )); }; fact 10
        n=10; a=0; b=1; while [ $n -gt 0 ]; do printf '%s ' $a; t=$((a + b)); a=$b; b=$t; n=$((n - 1)); done; echo
        "#,
        r#"
        eval 'name="fruit"; file=$name.txt'; [ -s "$file" ] && echo "$file"; for v in name file; do eval "echo $v=\$$v"; done
        unset nothing; : "${nothing:=set}"; echo "$nothing"; (: "${other:?is missing}"; echo never) 2>/dev/null || echo "stopped"
        set -- a b c; for last; do :; done; echo "$last"; eval "echo \${$#}"; set -- "$@" d; echo $#; set --; echo "$#[$*]"
        "#,
        r#"
        [ -r fruit.txt ] && [ -w fruit.txt ] && ! [ -d fruit.txt ] && [ -d sub ] && [ -x sub ] && ! [ -L sub ] && ! [ -h fruit.txt ] && ! [ -p fruit.txt ] && ! [ -c fruit.txt ] && ! [ -b sub ] && ! [ -S sub ] && echo kinds
        [ a = a -a b != c ] && echo and; [ a = b -o 1 -eq 1 ] && echo or; [ ! -e none ] && echo not; [ \( a = a \) -a \( 1 -lt 2 \) ] && echo brackets
        [ "" ] || echo empty; [ -n "" ] || echo n; [ -z ] && echo z; test -t 0 || echo "no terminal"; [ fruit.txt -ef ./fruit.txt ] && echo same
        ! [ -u fruit.txt ] && ! [ -g fruit.txt ] && ! [ -k fruit.txt ] && echo bits; [ 1 -eq x ] 2>/dev/null; echo $?
        "#,
        r#"
        cat <<-END | tr a-z A-Z
		tabs $(echo go) `echo too`
		${USER_NAME:-nobody} \$HOME \\ "quoted"
		END
        cat <<A; cat <<"B"
$((2 * 3))
A
$x `y`
B
        wc -l <<END
a
END
        "#,
        r#"
        menu() { cat <<END
1) list
2) quit
END
        }
        printf '1\n9\n2\n' | while menu; read -r choice; do case $choice in 1) echo listing;; 2) echo bye; break;; *) echo "what is $choice?";; esac; done
        "#,
        r#"
        compute() { sleep 0; echo "$1"; }; for i in 1 2; do compute $i; done; command -v cat >/dev/null && echo "has cat"; command -v nonesuch || echo "has none"; type nonesuch >/dev/null 2>&1 || echo no
        if ! command -v git-nonesuch >/dev/null 2>&1; then echo "git is missing" ; fi; hash cat && echo hashed; PATH=$PATH:/none; case :$PATH: in *:/none:*) echo in;; esac
        umask 022; umask; ulimit -n >/dev/null; wait; echo done
        "#,
        r#"
        dd if=fruit.txt of=part bs=1 skip=6 count=5 2>/dev/null; cat part; echo; dd if=/dev/zero bs=10 count=2 2>/dev/null | od -c
        head -c 5 fruit.txt; echo; tail -c 6 fruit.txt; tail -n +4 fruit.txt; head -n -3 fruit.txt; tee copy < numbers.txt | wc -l; cmp copy numbers.txt && echo same; tee -a copy < numbers.txt >/dev/null; wc -l < copy
        "#,
        r#"
        comm -12 numbers.txt numbers.txt 2>/dev/null | head -n 1; sort numbers.txt > s1; seq 5 | sort > s2; comm s1 s2; comm -23 s1 s2; diff s1 s2 >/dev/null || echo differ; join s1 s2
        expand -t 4 mixed.txt | sed -n 6p; echo 'a       b' | unexpand -a | od -c; printf 'a\tb\n' | expand; paste -s -d+ numbers.txt | sed 's/+$//'
        "#,
        r#"
        date -u -d @0 '+%Y-%m-%d %H:%M:%S' ; date -u -d @86400 +%j; stamp=$(date +%Y%m%d); echo ${#stamp}
        "#,
        r#"
        x=$(printf 'a\nb\n\n\n'); echo "[$x]"; nl='
'; echo "a${nl}b"; echo a\
b; echo 'single $x `y`' "double \$x \`y\` $(echo "in 'ner'")"; echo $'x' | wc -c | tr -d ' '; echo ~ | grep -c /; a=~/x; echo "${a#"$HOME"}"
        "#,
        r#"
        ( trap 'echo out' 0; echo in ); (set -e; f() { false; echo "in f"; }; f || echo "f failed"; false; echo never); echo $?
        trap 'echo bye; exit 5' EXIT; echo working; exit 3
        "#,
        r#"
        pathchk fruit.txt && echo fine; pathchk -p 'a b*' 2>/dev/null || echo "not portable"; pathchk "$(printf '%0300d' 0)" 2>/dev/null || echo long; logname >/dev/null 2>&1; echo "$(getconf NAME_MAX .)"; getconf ARG_MAX >/dev/null && echo max
        "#,
        r#"
        od -An -c numbers.txt | head -n 1; od -An -tu1 -j2 -N3 numbers.txt; od -t x1 -t c fruit.txt | head -n 4; od -tx1z fruit.txt | head -n 1; printf 'hi' | od -An -tx1 | tr -d ' \n'; echo; printf '\1\2' | od -An -tu2
        "#,
        r#"
        echo hello | tr '[:lower:]' '[:upper:]'; echo aabbcc | tr -s a-c; echo 'a1b2' | tr -d '[:digit:]'; echo abc | tr a-c '[x*]'; echo hello | tr -c 'a-z\n' '-'; echo 'a b' | tr ' ' '\n'; echo abc | tr '\141' z; echo ab | tr -d '\n'; echo; echo 'a-b' | tr -- - _; echo '[x]' | tr '[]' '()' ; echo abc | tr 'a-c' 'A'; echo aXbY | tr -sc 'a-z' '\n'
        "#,
        r#"
        printf 'gr\374n\n' | iconv -f ISO-8859-1 -t UTF-8; printf 'grün\n' | iconv -f utf-8 -t latin1 | od -An -tx1; printf 'gr\201n\n' | iconv -f CP437 -t UTF-8; printf '\212\n' | iconv -f MACINTOSH -t UTF-8
        "#,
        r#"
        cleanup() { rc=$?; echo "rc $rc"; exit $rc; }; trap cleanup EXIT; set -eu; count=0
        for f in *.txt; do count=$((count + $(wc -l < "$f"))); done; echo "$count"; grep -q nothing fruit.txt && echo found; grep none fruit.txt; echo never
        "#,
        r#"
        retry() { n=$1; shift; i=1; until "$@"; do [ $i -ge $n ] && return 1; i=$((i + 1)); done; echo "after $i"; }; tries=0; third() { tries=$((tries + 1)); [ $tries -eq 3 ]; }; retry 5 third; retry 2 false || echo "gave up"
        hr() { printf '%*s\n' "${1:-20}" '' | tr ' ' -; }; hr 10; bar() { printf '%s' '['; i=0; while [ $i -lt 10 ]; do [ $i -lt "$1" ] && printf '#' || printf .; i=$((i+1)); done; echo ']'; }; bar 4
        "#,
        r#"
        crypt=$(echo 'Hello' | tr 'A-Za-z' 'N-ZA-Mn-za-m'); echo $crypt; rev=$(echo abc | sed '/\n/!G;s/\(.\)\(.*\n\)/&\2\1/;//D;s/.//'); echo $rev; echo 255 | awk '{ printf "%x %o %c\n", $1, $1, 65 }'
        awk 'BEGIN { srand(1); x = rand(); print (x >= 0 && x < 1); print length("abc"), index("hello", "l"), substr("hello", 2, 3), toupper("a"), sprintf("%03d", 7); n = split("a b c", p); print n, p[3]; s = "aaa"; print gsub(/a/, "b", s), s; print 1e3, 0.1 + 0.2, 100000 * 100000, 1 / 3; print match("foobar", /o+/), RSTART, RLENGTH; print -3 % 2, 2 ^ 10, int(-3.7) }'
        "#,
    ]);
}

/// `exec 3> file` and what goes with it.
#[test]
fn other_numbers() {
    same(&[
        r#"exec 3>config.log
echo "first" >&3
{ echo "both"; echo "err" >&2; } >&3 2>&3
echo "to the screen"
exec 3>&-
cat config.log
"#,
        r#"exec 3< fruit.txt
read a <&3; read b rest <&3
echo "$a / $b / $rest"
while read -r name n colour <&3; do echo "$name=$colour"; done
exec 3<&-
"#,
        r#"exec 4>&1 >out.txt
echo "into the file"; echo "seen" >&4
exec >&4 4>&-
echo "seen again"; cat out.txt
"#,
        r#"while IFS= read -r line <&3; do
  read -r answer || answer=none
  echo "$line -> $answer"
done 3< numbers.txt <<END
one
two
END
"#,
        r#"status=$( { { echo out; (exit 3); echo $? >&3; } | tr a-z A-Z >&2; } 3>&1 ) 2>/dev/null
echo "status $status"
"#,
        r#"{ { echo out; echo err >&2; } 2>&1 >&3 | sed 's/^/E:/'; } 3>&1 | sort
"#,
        r#"f() { echo o; echo e >&2; }; exec 5>&1; x=$(f 2>&5); echo "[$x]"; { x=$( { f 2>&3; } 3>&2 2>/dev/null ); } 2>&1; echo "[$x]"
"#,
        r#"seq 3 | while read x; do read y <&4 || y=-; echo "$x$y"; done 4< numbers.txt; printf '1\n2\n' | { read a; while read b <&3; do echo "$a $b"; done 3<&0; }
"#,
        r#"exec 3>a 4>b; echo 1 >&3; echo 2 >&4; echo 3 >&3; cat a b; exec 3>>a; echo 4 >&3; cat a; f() { echo in >&4; }; f; cat b
"#,
        r#"(exec 3>a; echo x >&3); cat a; { echo hi >&9; } 9>c; cat c; echo a > d 3>&1; cat d; { echo a; echo b >&3; } > d 3>&1; cat d
"#,
        r#"true <&3 3<<END; echo on
hello
END
"#,
        r#"cat 3<<END <&3
hello
END
exec 3<<END
a
b
END
cat <&3
"#,
        r#"sort <&3 3< numbers.txt; exec 3< numbers.txt; head -n 1 <&3 >/dev/null; exec 3<&-; ls >/dev/null 3>&1; (echo sub >&3) 3>&1; x=$(echo in 3>&1 >&3); echo "[$x]"
"#,
        r#"echo x 3>a >&3; cat a; echo on; { exec 6>none/x; echo never; } | cat; echo on
"#,
        r#"trap 'echo "bye" >&3' EXIT; exec 3>&1 >/dev/null 2>&1; echo hidden; ls none; echo shown >&3
"#,
        r#"exec 3>&1; (echo a; echo b >&3) | sed 's/^/p /' | cat | sort; echo x | tee /dev/null >&3
"#,
    ]);
}

/// `awk` that writes files and has a shell inside.
#[test]
fn awk_and_others() {
    same(&[
        r#"awk '/red/ { print > "red.txt"; next } { print $1 > "other.txt" } END { close("red.txt"); while ((getline l < "red.txt") > 0) print "r:", l }' fruit.txt
cat red.txt other.txt
awk '{ print $1 >> "all.txt"; printf "%s;", $2 >> "all.txt" }' fruit.txt; cat all.txt; echo
awk '{ print $3 " " $1 > ($3 ".lst") }' fruit.txt; cat red.lst yellow.lst
awk 'BEGIN { print "seen" > "/dev/stdout"; print "not" > "/dev/stderr"; print "none" | "cat 1>&2" }'
"#,
        r#"awk '{ print $1 | "sort -r" } END { close("sort -r"); print "end" }' fruit.txt
awk 'BEGIN { "echo hello" | getline x; print x; while (("cat numbers.txt" | getline n) > 0) s += n; print s; r = system("exit 3"); print r }'
"#,
        r#"awk 'BEGIN { "date +%Y" | getline; print length($0); "echo a; echo b" | getline y; print y; "echo a; echo b" | getline y; print y; close("echo a; echo b"); "echo a; echo b" | getline y; print y; print NR }' < /dev/null
"#,
        r#"awk 'BEGIN { for (i = 0; i < 9000; i++) print i % 1000 | "sort -n | uniq -c | tail -n 2 | sed s/^\\ *//" }'
"#,
        r#"awk 'BEGIN { system("echo one; echo two"); x = system("false"); print x; print "a" > "/dev/null"; printf "%s-%d\n", "x", 5 > "p"; close("p"); system("cat p") }'
"#,
        r#"awk 'BEGIN { print "x" > "sub" }'; [ $? != 0 ] && echo bad; awk 'BEGIN { print 1 > 2 ? "a" : "b" }' 2>/dev/null; ls [0-9]* 2>/dev/null | wc -l | tr -d ' '; awk 'BEGIN { print (1 > 2) ? "a" : "b"; print(1, 2) > "q"; print(1)(2) }'; cat q
"#,
        r#"awk 'BEGIN { print ENVIRON["HOME"] != ""; x["a"]; print length(x); if ("a" in x) print "in"; print substr("hello", 0), ARGC, ARGV[1] }' foo bar
"#,
        r#"yes | head -n 5 | awk '{ print NR | "cat" }'; awk '{ cmd = "echo " $1; cmd | getline r; close(cmd); print r "!" }' fruit.txt; awk 'BEGIN { while ("ls" | getline f) n++; print n }'
"#,
        r#"x=5 awk 'BEGIN { print ENVIRON["x"], ENVIRON["none"] "."; for (i = 1; i < ARGC; i++) print ARGV[i] }' a b=c 'd e'; awk 'BEGIN { exit 3 } { print }' none; echo $?; awk -v x=1 'END { print NR, x }' fruit.txt x=2
"#,
    ]);
}

/// Several keys, and parts of fields.
#[test]
fn sort_by_keys() {
    same(&[
        r#"sort -t, -k2,2 table.csv; sort -k3,3 -k2,2n fruit.txt; sort -k 2.2,2.3 fruit.txt; sort -t, -k3n table.csv; sort -k1.2 fruit.txt; sort -k 2 fruit.txt; sort -b -k2 fruit.txt
"#,
        r#"printf 'b 2\na 2\nc 1\na 10\nb 1\n' > x; sort -k2,2n -k1,1r x; sort -k2,2nr -k1,1 x; sort -r -k2,2n x; sort -s -k2,2n x; sort -s -r -k2,2n x; sort -u -k1,1 x; sort -r -u -k1,1 x; sort -k1,1 -k2,2nr x; sort -rn -k2 x; sort -k2n,2 x; sort -c -k1,1 x; echo $?; sort -k2.1b,2.1b x
"#,
        r#"printf '  b\n a\nc\n' | sort; printf '  b\n a\nc\n' | sort -b; printf 'a:b:c\na::d\n:x:y\nz\n' | sort -t: -k2; printf 'a:b:c\na::d\n:x:y\nz\n' | sort -t: -k3,3r; printf 'x1.2\nx1.10\n' | sort -t. -k2n; printf 'a\tb c\nb\ta c\n' | sort -t "$(printf '\t')" -k2; printf 'B\na\nA\nb\n' | sort -f; printf 'B 1\na 2\nA 3\nb 0\n' | sort -k1,1f; printf '1\n1.0\n01\n' | sort -n -u
"#,
    ]);
}

/// `find -exec` as a test, `od` with several kinds of numbers.
#[test]
fn find_and_od() {
    same(&[
        r#"find . -name 'f*.txt' -exec grep -q red {} \; -print; find . -name '*.txt' -exec wc -l {} + | tail -n 1
find . -type f ! -name '*.txt' -print; find sub -type f -exec sh -c 'for f; do echo "[$f]"; done' sh {} +
"#,
        r#"find . -name '*.txt' -exec grep -q red {} \; -exec wc -l {} \; ; find . -name 'n*' -print -exec cat {} \; | head -n 2; find sub -name 'i*' -print -delete; ls sub
"#,
        r#"find . -name '*.txt' -exec grep -l red {} \; ; find . -type f -exec basename {} .txt \; | sort; find . -name '*.txt' -exec echo a {} b {} \; | sort | head -n 1; find . -name none -exec echo {} +; echo $?
"#,
        r#"touch 'a b' -- '-n'; find . -name '*-n' -exec true {} \; -print; find . -name 'a *' -print0 | xargs -0 ls; find . -maxdepth 1 -name 'a*' -exec mv {} c \; ; ls c
"#,
        r#"od -t x1 -t c fruit.txt; od -tx1z fruit.txt | head -n 2; od -tx1 -tx2 -c -tu4 fruit.txt; od -An -tx1 -to1 -N 5 fruit.txt; od -c -tx1 -w8 numbers.txt; od -tx1z -N 16 fruit.txt
"#,
        r#"od -An -c numbers.txt | head -n 1; od -An -tu1 -j2 -N3 numbers.txt; printf 'hi' | od -An -tx1 | tr -d ' \n'; echo; printf '\1\2' | od -An -tu2; od -t x1 -t x1 numbers.txt; od -bc numbers.txt
"#,
    ]);
}

/// `dd`, `iconv`, `expand` and others.
#[test]
fn rare_tools() {
    same(&[
        r#"dd if=fruit.txt of=part bs=1 skip=6 count=5 2>/dev/null; cat part; echo; dd if=/dev/zero bs=10 count=2 2>/dev/null | od -c; dd if=fruit.txt bs=4 count=2 2>/dev/null; echo; cat fruit.txt | dd of=x 2>/dev/null; cmp x fruit.txt && echo same; dd bs=1k < numbers.txt 2>/dev/null | wc -c | tr -d ' '
"#,
        r#"printf XY | dd of=fruit.txt bs=1 seek=3 conv=notrunc 2>/dev/null; cat fruit.txt; printf Z | dd of=numbers.txt bs=1 seek=4 2>/dev/null; od -c numbers.txt; printf q | dd of=new bs=1 seek=20 2>/dev/null; od -c new; dd if=sub/inner.txt of=table.csv conv=notrunc 2>/dev/null; cat table.csv; dd if=fruit.txt of=fruit.txt bs=1 skip=2 count=4 seek=10 conv=notrunc 2>/dev/null; cat fruit.txt; dd bs=0 2>/dev/null; echo $?
"#,
        r#"expand -t 4 mixed.txt | sed -n 6p; echo 'a       b' | unexpand -a | od -c; printf 'a\tb\n' | expand; printf '\ta\tb\n  \tc' | expand -i -t 4; printf '\ta\tb\n' | expand -i -t 4
"#,
        r#"printf '        a       b\n    c   d  e        f g\n          x\n \ty\n  \t  z\na        b\nabcdefg h\nabcdef  h\n' > t; unexpand t | od -c; unexpand -a t | od -c; unexpand -t 4 t | od -c
"#,
        r#"printf 'gr\374n\n' | iconv -f ISO-8859-1 -t UTF-8; printf 'grün\n' | iconv -f utf-8 -t latin1 | od -An -tx1; printf 'gr\201n\n' | iconv -f CP437 -t UTF-8; printf '\212\n' | iconv -f MACINTOSH -t UTF-8
"#,
        r#"printf 'a€b\n' | iconv -t CP1252 | od -An -tx1; printf '\200\201x\237' | iconv -c -f WINDOWS-1252 -t UTF-8 | head -c 3; echo; printf 'aé😀' | iconv -t UTF-16LE | od -An -tx1; printf 'aé😀' | iconv -t UTF-16BE | od -An -tx1; printf 'aé😀' | iconv -t UTF-16 | od -An -tx1; printf '\377\376a\0b\0' | iconv -f UTF-16; echo; printf '\376\377\0a\0b' | iconv -f UTF-16; echo; printf '\244\246' | iconv -f ISO-8859-15 -t UTF-8; echo; printf 'a\377b' | iconv -c; echo; printf 'aéb' | iconv -c -t ASCII; echo; printf 'a\377b' | iconv >/dev/null 2>&1; echo $?; printf 'é' | iconv -t ascii 2>/dev/null; echo $?
"#,
        r#"pathchk fruit.txt && echo fine; pathchk -p 'a b*' 2>/dev/null || echo "not portable"; pathchk "$(printf '%0300d' 0)" 2>/dev/null || echo long; getconf NAME_MAX .; getconf ARG_MAX >/dev/null && echo max; getconf NOPE 2>/dev/null || echo no; umask; pathchk -p '' 2>/dev/null; echo $?
"#,
        r#"printf '\303\244\n'; printf '\001\377' | od -An -tx1; printf '%b' '\0344\0' | od -An -tx1; x=$(printf '\303\244'); echo ${#x}; printf '\344x\n' | wc -c | tr -d ' '
"#,
        r#"echo abc | tr a-c '[x*]'; echo abc | tr '\141' z; echo hello | tr 'a-y' 'b-z'; printf 'a\001b' | tr -d '\001'; echo; echo abcde | tr a-e '[x*2]yz'; echo 'a.b!' | tr -d '[:punct:]'; printf 'a\tb\001\n' | tr -cd '[:print:]\n'; echo a1f | tr -d '[:xdigit:]'; echo hELLO | tr '[:lower:][:upper:]' '[:upper:][:lower:]'; printf 'a\\b' | tr '\\' /; echo; echo 'a-b' | tr 'a\-b' 123
"#,
        r#"awk 'BEGIN { printf "\303\244\n"; x = "a\tb\\"; print x, length("\303\244") }'; printf %s "$IFS" | od -c
"#,
    ]);
}

/// Classes in patterns, quotes over several lines.
#[test]
fn patterns_and_quotes() {
    same(&[
        r#"nl='
'; echo "a${nl}b"
"#,
        r#"echo a\
b
"#,
        r#"echo 'single $x `y`' "double \$x \`y\` $(echo "in 'ner'")"
"#,
        r#"echo $'x' | wc -c | tr -d ' '; echo ~ | grep -c /
"#,
        r#"t='a b  '; echo "[${t##*[![:space:]]}]"
"#,
        r#"t='a b  '; echo "[${t##*[! ]}]"; echo "[${t##*[!c]}]"; echo "[${t##*b}]";  echo "[${t#*[! ]}]"
"#,
        r#"for x in a1 _ ' ' B ] - '[' ':'; do case $x in [[:alpha:]]*) echo alpha;; [[:space:]]) echo space;; [!]a-]) echo "other $x";; [[:foo:]]) echo foo;; []-]) echo "bracket $x";; esac; done
"#,
        r#"echo [[:lower:]]*.txt; case a in [a) echo open;; '[a') echo no;; *) echo else;; esac; case '[a' in [a) echo open;; esac; case - in [a-]) echo minus;; esac; case b in [a-c]) echo range; esac; case '-' in ['a-c']) echo q;; esac
"#,
        r#"printf %s "$IFS" | od -c; IFS=:; set -- $(echo a:b); echo $1; unset IFS; set -- $(echo a b:c); echo $1 $2 "$*"
"#,
        r#"echo a'b
c'd; x='it'"'"'s'; echo "$x"; echo don\'t
"#,
    ]);
}

/// Scripts out of a file, with a line `---` between them: `SCRIPTS=/tmp/a cargo test ... --test posix -- --ignored by_hand`.
#[test]
#[ignore]
fn by_hand() {
    let Ok(file) = std::env::var("SCRIPTS") else { return };
    let text: &'static str = fs::read_to_string(file).unwrap().leak();
    same(text.split("\n---\n").collect::<Vec<_>>().leak());
}
