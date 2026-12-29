//! Nothing a person or a script can type takes memory without an end: a failed allocation outside a game stops the whole device.

mod common;

use common::*;
use luneo_beam_home::Kind;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// Counts what each thread has.
struct Counting;

thread_local! {
    static NOW: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn count(n: isize) {
    let now = NOW.get() + n;
    NOW.set(now);
    PEAK.set(PEAK.get().max(now));
}

// SAFETY: the system's own does the work.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // Both are there while it is copied.
        count(size as isize);
        count(-(layout.size() as isize));
        unsafe { System.realloc(at, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The most that was there at once, beyond what was there before.
fn peak(work: impl FnOnce()) -> isize {
    let before = NOW.get();
    PEAK.set(before);
    work();
    PEAK.get() - before
}

const MOST: isize = 8 << 20;

/// Every line on a new shell; those that take too much are all told. Without optimizing each step needs far more of the stack.
fn all_below(most: isize, world: impl Fn() -> Fake + Send + 'static, lines: &'static [&str]) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || each_below(most, world, lines)).unwrap().join().unwrap()
}

fn each_below(most: isize, world: impl Fn() -> Fake, lines: &[&str]) {
    let mut bad = Vec::new();
    for line in lines {
        let mut d = Desk::new(world(), "/", 80);
        d.settle();
        let start = std::time::Instant::now();
        let mut said = String::new();
        let n = peak(|| {
            d.shell.exec(line);
            for _ in 0..200_000 {
                d.turn();
                if !d.shell.is_busy() || start.elapsed().as_secs() >= 3 {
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
        "cat /a; cat /a | grep a; sort /a; tail -n 9999 /a; x=$(cat /a); while read x; do echo $x; done < /a | tail",
        "x=abcdefgh; for i in $(seq 14); do x=$x$x; done; echo $((${x%c*})) ${x##*a}; tr $x b < /dev/null; hex /$x; [ $x -eq 2 ]",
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
    println!("{} KB", n >> 10);
    assert!(n < 2 * MOST && d.shell.transcript().typing.contains("a file with a name"), "{n} {}", d.shell.transcript().typing);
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
