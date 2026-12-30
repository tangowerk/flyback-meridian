//! Nothing a person or a script can type takes memory without an end: a failed allocation outside a game stops the whole device.

mod common;
#[path = "common/counting.rs"]
mod counting;

use common::*;
use counting::peak;
use luneo_beam_home::Kind;

const MOST: isize = 8 << 20;

/// Every line on a new shell; those that take too much are all told. Without optimizing each step needs far more of the stack.
fn all_below(most: isize, world: impl Fn() -> Fake + Send + 'static, lines: &'static [&str]) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || each_below(most, world, lines, false)).unwrap().join().unwrap()
}

/// `deaf`: whoever sent the line doesn't take what it says.
fn each_below(most: isize, world: impl Fn() -> Fake, lines: &[&str], deaf: bool) {
    let mut bad = Vec::new();
    for line in lines {
        for typed in [false, true] {
            let mut d = Desk::new(world(), "/", 80);
            d.settle();
            let start = std::time::Instant::now();
            let mut said = String::new();
            let n = peak(|| {
                if typed { d.shell.run(line) } else { d.shell.exec(line) };
                for _ in 0..200_000 {
                    d.turn();
                    if !deaf {
                        d.shell.hear();
                    }
                    if d.shell.transcript().focus.is_some() {
                        // It asks something: yes.
                        d.shell.button(luneo_beam_shell::Button::Ok, true);
                        d.shell.button(luneo_beam_shell::Button::Ok, false);
                    }
                    if !d.shell.is_busy() || start.elapsed().as_secs() >= 1 {
                        break;
                    }
                }
            });
            said.push_str(&d.last().chars().rev().take(150).collect::<Vec<_>>().into_iter().rev().collect::<String>());
            println!("{:9} KB {:6} ms  {}\n      {}", n >> 10, start.elapsed().as_millis(), line.chars().take(150).collect::<String>(), said.replace('\n', " / "));
            if n > most {
                bad.push(*line);
            }
        }
    }
    assert!(bad.is_empty(), "more than {most} bytes: {bad:#?}");
}

fn files() -> Fake {
    let mut w = Fake::new();
    w.put("/numbers", Kind::File, (0..700_000).map(|i| format!("{i}\n")).collect::<String>().as_bytes());
    w.put("/none", Kind::File, &vec![0; 5 << 20]);
    w.put("/a", Kind::File, &vec![b'a'; 5 << 20]);
    w
}

#[test]
fn scripts() {
    all_below(MOST, files, &[
        "x=abcdefgh; for i in $(seq 40); do x=$x$x; done",
        "x=abcdefgh; for i in $(seq 40); do x=\"$x$x\"; done",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; echo $x$x$x$x$x$x$x$x$x$x$x$x$x$x$x$x | wc",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; for i in $(seq 500); do eval \"y$i=\\$x\"; done",
        "for i in $(seq 9000); do eval \"y$i=$i\"; done; echo a | cat | cat | cat | cat | cat | cat | cat | cat | cat | cat",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; f() { f $x $x \"$@\"; }; f",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; f() { local x=$x; f; }; f",
        "x=abcdefgh; for i in $(seq 12); do x=$x$x; done; for i in $(seq 5000); do eval \"f$i() { echo '$x'; }\"; done",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; set -- $x $x $x $x $x $x $x $x; for i in $(seq 40); do set -- \"$@\" \"$@\"; done",
        "x=abcdefgh; for i in $(seq 15); do x=$x$x; done; eval \"echo '$x'\" | wc",
        "x=\"a b c d \"; for i in $(seq 14); do x=\"$x$x\"; done; for i in $x; do true; done",
        "for i in $(seq 9000); do printf abcdefghijklmnop; done",
        "for i in $(seq 9000); do echo abcdefghijklmnop; done",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; for i in $(seq 200); do echo $x; done",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; for i in $(seq 200); do echo $x; done | sort",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; for i in $(seq 200); do echo $x; done | tail -n 9999",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; for i in $(seq 300); do echo $x; done | grep a",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; cat $x; ls $x; $x",
        "printf '%1000s%1000s%1000s%1000s\\n' $(seq 9999)",
        "echo $(echo $(echo $(seq 40000)) $(seq 40000)) | wc",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; f() { cat <<E | f\n$x\nE\n}; f",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; f() { echo $(f; echo $x); }; f | wc",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; f() { (y=$x$x; f); }; f",
        "printf '%1000s%1000s%1000s%1000s\\n' $(seq 60) | grep ' '",
        "x='a b '; for i in $(seq 12); do x=\"$x$x\"; done; for i in $(seq 200); do echo $x; done | grep a",
        "printf \"$(seq 40000)\" | hex",
        "cat /numbers | sort; tail -n 9999 /numbers; hex /numbers",
        "cat /none; sort /none; hex /none | sort; cat /none | tr a b | grep b",
        "grep -n 9 /numbers | tail; grep -C 5 7 /numbers | head; grep -c a /a; sed 's/9/99/g' /numbers | tail; sed -n 'H;$x;$p' /numbers; sed ':a;N;$!ba;s/x/y/' /numbers; sed 's/a/bb/g' /a",
        "awk '{ a[NR] = $0 } END { print NR }' /numbers", "awk 'BEGIN { x = \"ab\"; while (1) x = x x }'", "awk 'BEGIN { while (1) a[i++] = i }'", "awk '{ s = s $0 } END { print length(s) }' /numbers", "awk 'function f(n) { return f(n + 1) } BEGIN { f(1) }'",
        "awk '{ print }' /a; awk -F '' '{ print NF }' /a; awk 'BEGIN { RS = \"x\" } 1' /a", "awk 'BEGIN { $20000 = 1; while (1) $1 = $0 }'", "awk 'BEGIN { printf \"%999999999d\", 1 }' | wc; awk 'BEGIN { while (1) print \"aaaaaaaaaaaaaaaa\" }' | sort",
        "tac /numbers; rev /a; diff /numbers /a; diff /numbers /none; paste /numbers /numbers | tail; comm /numbers /a; nl /numbers | tail; fold -w 1 /a | tail; paste -s /numbers; cmp /none /a", "cat /a | xargs echo; cat /numbers | xargs echo | tail; sort -u -k 1 /numbers",
        "cat /a; cat /a | grep a; sort /a; tail -n 9999 /a; x=$(cat /a); while read x; do echo $x; done < /a | tail",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; echo $((${x%c*})) ${x##*a}; tr $x b < /dev/null; hex /$x; [ $x -eq 2 ]",
        "x=aaaaaaaa; for i in $(seq 14); do x=$x$x; done; y=${x//a/$x}; y=${x//a*b/c}; echo ${x:1:100000} ${x^^} | wc",
        "set -x; x=abcdefgh; for i in $(seq 14); do x=$x$x; done; echo $x | cat | wc",
        "echo -e '\\0101' $(seq 40000) | wc; printf '%1000.1000f' $(seq 9999)",
        "while :; do { echo a; } | true; done",
        "[ a $(for i in $(seq 4000); do echo -a a; done) ]",
        "trap 'echo x' EXIT; f() { local $(for i in $(seq 9000); do echo a$i; done); f; }; f",
    ]);
}

/// As many as fit into one folder of a card, and folders in folders.
fn many() -> Fake {
    let mut w = Fake::new();
    for i in 0..60_000 {
        w.put(&format!("/many/a file with a name {i}"), Kind::File, b"");
    }
    w.put("/many", Kind::Folder, b"");
    let mut path = String::from("/deep");
    for _ in 0..210 {
        w.put(&path, Kind::Folder, b"");
        path += "/x";
    }
    w
}

#[test]
fn folders() {
    // The list itself is most of it.
    all_below(MOST * 5 / 4, many, &[
        "ls /many | wc",
        "ls /many",
        "ls -l /many | tail -n 3",
        "ls /many /many",
        "cat /many/*",
        "echo /many/*",
        "find /many | wc",
        "find /deep | wc",
        "du /many",
        "du /deep",
        "rm -r /many",
        "rm -rf /deep",
        "rm -f /many/a*",
        "cp -r /many /new",
        "cp -r /deep /new",
        "ls /many | sort",
        "run a",
    ]);
}

/// Tab in there.
#[test]
fn names() {
    let mut d = Desk::new(many(), "/many", 80);
    let n = peak(|| {
        d.shell.text("cat a");
        d.press(0x2b);
        d.press(0x2b);
    });
    assert!(n < 2 * MOST && d.shell.transcript().typing.contains("a file with a name"), "{n} {}", d.shell.transcript().typing);
}

#[test]
fn nobody_listens() {
    let lines = ["while true; do nosuch; done", "while true; do echo abc; done", "while true; do echo abc >&2; done", "cat /numbers", "while true; do ls /; done", "while true; do volume; done", "while true; do printf x; done"];
    each_below(MOST / 4, files, &lines, true);
}

/// Whoever has filled everything can still forget something.
#[test]
fn full() {
    let mut d = Desk::new(Fake::new(), "/", 80);
    let mut run = |line: &str| {
        d.shell.run(line);
        d.turn();
        while d.shell.is_busy() {
            d.turn();
        }
        d.last()
    };
    run("x=abcdefgh; for i in $(seq 12); do x=$x$x; done; for i in $(seq 200); do eval \"y$i=\\$x\"; done");
    // What is left then is too little for one more, so small ones fill it; the words of a `for` would need some of it themselves.
    run("i=0; while [ $i -lt 700 ]; do i=$((i + 1)); eval \"z$i=1\"; done 2>/dev/null");
    let said = run("a=\"$x\"");
    assert!(said.contains("all values together have 3.5M"), "{said}");
    assert_eq!(run("unset y1 y2; a=\"$x\"; echo ${#a}"), "32768");
}

/// The last picture of every game stays on the screen.
#[test]
fn stills() {
    let mut w = Fake::new();
    w.size = (768, 576);
    let mut d = Desk::new(w, "/games/c64", 80);
    let n = peak(|| {
        for _ in 0..40 {
            d.run("run galaga");
            d.world.freeze();
            d.settle();
            d.run("stop");
        }
    });
    let stills = d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).filter(|p| matches!(p, luneo_beam_home::Part::Guest { still: Some(_), .. })).count();
    assert!(stills > 20 && n < MOST + (2 << 20), "{stills} {n}");
}

#[test]
fn long_lines() {
    let long = |piece: &str| Box::leak(piece.repeat(65_000 / piece.len()).into_boxed_str()) as &'static str;
    let lines = [
        long(":;"), long("a "), long("$a"), long(":|"), long(": \"\" "), long("'a'"), long("f(){ :;};"), long("a=b "), long("`:`"), long("$((1))"), long("case a in b);;esac;"), long("(:);"),
        long("x"),
    ];
    let lines: Vec<&'static str> = lines.into_iter().map(|l| l.trim_end_matches(['|', ';']).trim_end()).collect();
    all_below(MOST, Fake::new, lines.leak());
}
