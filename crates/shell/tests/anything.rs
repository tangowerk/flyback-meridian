//! Whatever somebody does, and whenever: nothing falls over, and the focus is always on something.
mod common;

use common::{Desk, Fake};
use flyback_home::{BarSpot, Kind, Part, Place, Transcript};
use flyback_shell::{Button, Key};

/// Without optimization functions that call themselves need much more of the stack.
fn deep(test: fn()) {
    std::thread::Builder::new().stack_size(128 << 20).spawn(test).unwrap().join().unwrap();
}

fn is_open(t: &Transcript) -> bool {
    t.blocks.iter().flat_map(|b| &b.parts).any(|p| matches!(p, Part::Page(_)))
}

#[test]
fn anything_1() {
    deep(|| anything(1));
}

#[test]
fn anything_2() {
    deep(|| anything(2));
}

#[test]
fn anything_3() {
    deep(|| anything(3));
}

#[test]
fn anything_4() {
    deep(|| anything(4));
}

fn anything(seed: u64) {
    const LINES: &[&str] = &[
        "ls", "ls /games/c64", "ls /c64/states", "cat ~/notes.txt", "volume", "set", "rm -r ~/saves", "rm x", "cp /games ~/g", "mv ~/g ~/h", "run /games/c64/gal", "stop", "go", "clear",
        "help", "cd /games", "cd ..", "ls | sort | head -n 2", "hex /c64/memory | from $0400 | head -n 30", "echo a > ~/x", "cat ~/x >> ~/y", "/c64/video/border = 3", "hex /c64/memory", "\"", "a > ", "= 3",
        "for f in *; do echo $f; done", "while true; do x=$((x + 1)); done", "for i in $(seq 300); do echo $i; done", "ls | while read a; do echo \"$a\"; done | grep s", "read x; echo $x", "sleep 1",
        "f() { local a=$1; echo $a; f $a; }; f 1", "run gal; echo back", "if [ -e ~/x ]; then rm ~/x; fi", "cd /games && ls || pwd", "{ ls; foo; } > ~/all 2>&1", "volume=$((volume + 1))",
        "edit ~/notes.txt", "edit ~/new.sh", "edit /games/list.txt", "edit /c64/disk/scores.seq", "edit /games", "edit ~/new.sh; echo left",
        "vi ~/notes.txt", "vi ~/new.sh", "vi /games/list.txt", "vi ~/vi.txt; echo left", "dw", "3ddp", "ci(x", ":%s/a/b/g", ":w ~/copy", "/a", "vjd", "u.",
        "cat <<E", "E", "cat <<E | tr a-z A-Z", "eval 'echo $x'", "( trap 'echo bye' EXIT; sleep 1 )", "find / | tee ~/all | head -n 3", "du /", "history", "ping 192.0.2.1", "nc -l 80", "dig a.example mx", "echo a | nc -u 192.0.2.1 7", "find ~ -name '*.txt' | cut -c 1-3 | uniq",
        "grep -rn a ~", "ls -l | sed 's/a/b/g;$d'", "cat ~/notes.txt | awk '{ n[$1]++ } END { for (k in n) print k, n[k] }'", "awk 'BEGIN { while (1) x++ }'", "find ~ -type f | xargs wc -l", "find ~ -name 'x*' -exec cat {} +",
        "diff ~/notes.txt ~/x", "sort -u -k 2 ~/notes.txt | paste - ~/notes.txt | tac | rev | nl | fold -w 20", "columns 40", "columns",
        "[[ $x == a* && ! -e ~/x ]] && echo a", "[[ a", "((x++))", "(( 1 / 0 ))", "sh ~/x", "echo 'sh ~/r; echo $x' > ~/r; sh ~/r", "ls | sh", "sh", "alias ll='ls -l'; ll", "alias ls='ls -a'", "unalias ls", "mktemp",
        "find ~ ! \\( -name 'n*' -o -type d \\) -print0 | xargs -0 cat", "head -n -2 ~/notes.txt | sort -c", "sort -o ~/x ~/notes.txt",
        "less ~/notes.txt", "less -N /games/list.txt", "seq 3000 | less -S", "yes | less", "man ls", "watch -n 0.1 ls", "/1", "G", "?a", "n", "50%", "q",
        "tree /", "stat *", "file ~/*", "bc", "scale=30; 2/3", "while (1) x += 1", "quit", "echo '2^9999' | bc", "yes | md5sum", "cat ~/x | base64 | base64 -d | xxd | xxd -r | od -c", "cal", "seq 90 | split -l 9 - ~/p.",
        "exec > ~/x; ls; cat ~/none", "exec 2>&1; { exec > ~/y; ls; } | cat; ls", "for ((i = 0; i < 9; i++)); do echo $i; done", "for ((;;)); do :; done", "read -n 2 x; echo $x", "read -s x; read -t 1 y", "ls | read -d , x; echo $x",
        "case $x in a) ;& *) echo b ;;& c) echo c; esac", "env -i A=1 sh -c 'env'", "declare -i n=1; n+=n; declare", "( trap 'false; echo $?' ERR; false; exec > ~/x; false )", "alias .. 'x=cd ..' x='x x'; x", "cat /dev/zero | head -c 9", "echo a > /dev/tty", "history -c", "let x++ 'y = x / 0'", "exec 3> ~/x; ls >&3; exec 3>&-", "while read a <&3; do echo $a; done 3< ~/notes.txt", "ls | awk '{ print | \"sort -r\"; print > \"x\" }'", "ed ~/notes.txt", "1,$p", "a", ".", "w", "diff -u ~/notes.txt ~/x | patch ~/notes.txt", "dd if=/dev/zero of=~/z bs=100 count=9", "sort -k 2n -k 1.2r ~/notes.txt | uuencode x | uudecode -o -", "printf -v x %q \"$x $x\"",
    ];
    const BUTTONS: [Button; 8] = [Button::Up, Button::Down, Button::Left, Button::Right, Button::Ok, Button::Back, Button::PageUp, Button::PageDown];
    let mut random = seed;
    let mut dice = move |n: usize| {
        random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (random >> 33) as usize % n
    };
    for _ in 0..20 {
        let mut d = Desk::new(Fake::new(), "/", [1, 20, 40, 80][dice(4)]);
        for _ in 0..600 {
            match dice(17) {
                0 | 1 => d.shell.text(&format!("{}\n", LINES[dice(LINES.len())])),
                2 => d.shell.text(["ä", "ls ", "/", "\"", "r", "k", " ", "~"][dice(8)]),
                3 | 4 => d.shell.button(BUTTONS[dice(8)], dice(2) == 0),
                5 | 6 => {
                    let usage = 0x28 + dice(0x2C) as u8;
                    d.shell.key(usage, true);
                    d.shell.key(usage, false);
                }
                7 => d.shell.key(0xE0 + dice(8) as u8, dice(2) == 0),
                8 => {
                    let place = Place { block: dice(8), part: dice(3), choice: dice(6) };
                    if dice(2) == 0 { d.shell.click(place) } else { d.shell.drag(place, dice(200) as i32) }
                }
                9 => d.shell.wheel(dice(40) as i32 - 20),
                13 => {
                    let place = Place { block: dice(8), part: dice(3), choice: dice(6) };
                    let _ = d.shell.does(place);
                    match dice(8) {
                        0 => d.shell.take_name(place),
                        1 => d.shell.click(place),
                        2 => d.shell.context(None),
                        _ => d.shell.context(Some(place)),
                    }
                }
                10 => {
                    let place = d.shell.transcript().focus.unwrap_or(Place { block: 0, part: 0, choice: 0 });
                    d.shell.click_text(place, dice(20), dice(90));
                    d.shell.drag_text(place, dice(20), dice(90));
                }
                11 => d.shell.set_rows(dice(30), 30),
                14 | 15 => {
                    let spot = [None, Some(BarSpot::Ground), Some(BarSpot::Title(dice(7))), Some(BarSpot::Entry(dice(12)))][dice(4)];
                    match dice(9) {
                        0 => d.shell.menu_key(dice(2) == 0),
                        1 => d.shell.set_over(dice(3) == 0),
                        2 => d.shell.call_bar(),
                        3 => d.shell.leave_bar(),
                        4 => d.shell.reopen_bar(),
                        5 => _ = d.shell.bar_down(spot),
                        6 => _ = d.shell.bar_move(spot),
                        7 => _ = d.shell.bar_up(spot),
                        _ => d.shell.press_key([Key::F(2), Key::Down { shift: false }, Key::Enter][dice(3)], false, false, false),
                    }
                }
                12 if d.world.guest.is_some() => d.world.freeze(),
                _ => (0..dice(200)).for_each(|_| d.turn()),
            }
            d.turn();
            let t = d.shell.transcript();
            assert!(t.cursor <= t.typing.chars().count());
            if let Some(open) = &t.bar.open {
                assert!(t.bar.called && open.title < t.bar.titles.len() && open.mark.is_none_or(|m| open.entries[m].kind == flyback_home::bar::Kind::Choice));
            }
            if let Some(f) = t.focus {
                assert!(f.choice < t.blocks[f.block].parts[f.part].choices(), "{f:?}");
            }
            for page in t.blocks.iter().flat_map(|b| &b.parts).filter_map(|p| if let Part::Page(p) = p { Some(p) } else { None }) {
                let width = |l: &[flyback_home::Span]| l.iter().map(|s| s.text.chars().count()).sum::<usize>();
                let (rows, columns) = if page.whole { (30, 80) } else { (26, 78) };
                assert!(page.rows.len() <= rows && page.rows.iter().all(|r| width(&r.line) <= columns && r.marked.end <= columns));
                assert!(page.cursor.is_none_or(|(row, column)| row < page.rows.len() + page.status.len() && column < 80));
            }
        }
        // In the end it still works. Alt or Ctrl may be held.
        d.shell.release();
        d.shell.set_over(false);
        d.shell.close_bar();
        // A text is left, and discarded if it asks; what is at work is stopped, for it may never end.
        for _ in 0..12 {
            if d.world.guest.is_some() {
                d.world.freeze();
            }
            // The back button leaves a text, also in vi, and `d` discards it.
            if is_open(d.shell.transcript()) {
                [true, false].into_iter().for_each(|down| d.shell.button(Button::Back, down));
                (0..40).for_each(|_| d.turn());
                if is_open(d.shell.transcript()) {
                    [true, false].into_iter().for_each(|down| d.shell.key(0x07, down));
                    (0..40).for_each(|_| d.turn());
                }
                continue;
            }
            for (held, usage) in [(0, 0x29), (0xE0, 0x06)] {
                [(held, true), (usage, true), (usage, false), (held, false)].into_iter().filter(|k| k.0 > 0).for_each(|(k, down)| d.shell.key(k, down));
                (0..40).for_each(|_| d.turn());
            }
        }
        d.settle();
        d.shell.click_line(1000);
        for _ in 0..5000 {
            if d.shell.transcript().typing.is_empty() {
                break;
            }
            d.press(0x2A);
        }
        assert_eq!(d.run("echo there"), "there", "{}", common::whole(d.shell.transcript(), 80));
    }
}

/// The time of a turn, with much to do. `cargo test --release -p flyback-shell -- --ignored --nocapture time`
#[test]
#[ignore]
fn time_of_a_turn() {
    let mut w = Fake::new();
    w.slow = 0;
    w.put("/home/long", Kind::File, "some words in a line\n".repeat(9000).as_bytes());
    w.put("/home/empty", Kind::File, &b"\n".repeat(9000));
    w.put("/games/many", Kind::Folder, b"");
    for i in 0..3000 {
        w.put(&format!("/games/many/Game number {i} (1987).d64"), Kind::Game, b"");
    }
    let mut d = Desk::new(w, "/home", 80);
    for line in ["pwd", "cat long", "cat empty", "sort long | tail -n 3", "grep o long | wc", "ls /games/many", "ls /games/many | grep 9", "ls /games/many | sort | head -n 3", "cat /games/many/G", "clear", "{ seq 20000; } | wc", "{ cat long; } | grep x | wc"] {
        d.shell.text(line);
        (0..30).for_each(|_| d.turn());
        d.shell.text("\n");
        let mut longest = std::time::Duration::ZERO;
        let mut at = 0;
        for turn in 0..3000 {
            let start = std::time::Instant::now();
            d.shell.turn(&mut d.world, 80);
            let took = start.elapsed();
            if took > longest {
                (longest, at) = (took, turn);
            }
        }
        println!("{line}: {longest:?} in turn {at}");
    }
    // With a full transcript.
    for line in ["seq 20000", "cat long", "seq 20000 >&2", "for i in $(seq 300); do echo $i; done"] {
        for _ in 0..30 {
            d.run("seq 200");
        }
        assert!(d.shell.exec(line));
        let mut longest = Vec::new();
        for turn in 0..6000 {
            let start = std::time::Instant::now();
            d.shell.turn(&mut d.world, 80);
            longest.push((start.elapsed(), turn));
            d.shell.hear();
        }
        longest.sort();
        println!("from elsewhere, {line}: {:?}", &longest[5996..]);
    }
}
