//! What a Linux computer has, too: what comes out of it is written down here as it came out there.
//! Those that every computer has are compared with it in posix.rs.
mod common;

use common::{Desk, Fake};
use flyback_home::Kind;

fn desk() -> Desk {
    let mut w = Fake::new();
    for (name, data) in [
        ("w/a.txt", &b"apple 3 red\nbanana 12 yellow\n"[..]), ("w/sub/deep/b", b"x\n"), ("w/sub/c.sh", b"#!/bin/sh\necho a\n"), ("w/.hidden", b""), ("w/pic", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
        ("w/bin", &[1, 2, 3, 0, 255]), ("w/dos", b"a\r\nb\r\n"), ("w/uni", "Grüße\n".as_bytes()),
    ] {
        let path = format!("/home/{name}");
        for (i, _) in path.match_indices('/').skip(1) {
            if !w.has(&path[..i]) {
                w.put(&path[..i], Kind::Folder, b"");
            }
        }
        w.put(&path, Kind::File, data);
    }
    Desk::new(w, "/home/w", 80)
}

fn all(cases: &[(&str, &str)]) {
    let mut d = desk();
    for (line, wanted) in cases {
        d.shell.text(&format!("{line}\n"));
        d.turn();
        while d.shell.is_busy() {
            d.turn();
        }
        let said = d.last();
        assert_eq!(said.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim_end(), *wanted, "{line}");
    }
}

#[test]
fn about_files() {
    all(&[
        ("tree sub a.txt", "sub\n├── deep\n│   └── b\n└── c.sh\na.txt\n\n2 directories, 3 files"),
        ("tree -L 1 sub", "sub\n├── deep\n└── c.sh\n\n2 directories, 1 file"),
        ("tree -d", ".\n└── sub\n    └── deep\n\n3 directories"),
        ("tree -a | grep hidden", "├── .hidden"),
        ("tree -L 0", "tree: -L how deep?"),
        ("tree none", "tree: ~/w/none: not found"),
        ("stat -c '%n %s %F' a.txt .hidden sub", "a.txt 29 regular file\n.hidden 0 regular empty file\nsub 0 directory"),
        ("stat -c %s a.txt none; echo $?", "stat: ~/w/none: not found\n29\n1"),
        ("stat", "stat: which file? Use: stat [-c format] file ..."),
        ("file -b a.txt uni dos sub .hidden bin pic sub/c.sh", "ASCII text\nUnicode text, UTF-8 text\nASCII text, with CRLF line terminators\ndirectory\nempty\ndata\nPNG image data\nsh script, ASCII text"),
        ("file a.txt sub", "a.txt: ASCII text\nsub:   directory"),
    ]);
}

#[test]
fn about_the_device() {
    all(&[
        ("free", "           total     used     free\nMem:        112M     4.0M     108M\nGames:      256M      32M     224M"),
        ("free -m | cut -c 1-22", "           total     u\nMem:         112\nGames:       256"),
        ("uname", "Flyback"), ("hostname", "beam"), ("hostname -I", "192.0.2.17"), ("uname -sn", "Flyback beam"),
        ("uptime -s", "2026-12-28 00:00:00"),
        ("cal 2 2027", "    February 2027\nMo Tu We Th Fr Sa Su\n 1  2  3  4  5  6  7\n 8  9 10 11 12 13 14\n15 16 17 18 19 20 21\n22 23 24 25 26 27 28"),
        ("cal -s 2 2027 | head -n 3", "    February 2027\nSu Mo Tu We Th Fr Sa\n    1  2  3  4  5  6"),
        ("cal 2028 | sed -n 3,5p", "       January               February                 March\nMo Tu We Th Fr Sa Su   Mo Tu We Th Fr Sa Su   Mo Tu We Th Fr Sa Su\n                1  2       1  2  3  4  5  6          1  2  3  4  5"),
        ("cal 13 2027; echo $?", "cal: 13 isn't a month\n1"),
    ]);
}

#[test]
fn bytes() {
    all(&[
        ("xxd a.txt", "00000000: 6170 706c 6520 3320 7265 640a 6261 6e61  apple 3 red.bana\n00000010: 6e61 2031 3220 7965 6c6c 6f77 0a         na 12 yellow."),
        ("xxd -c 8 -g 1 -u -s 5 -l 9 a.txt", "00000005: 20 33 20 72 65 64 0A 62   3 red.b\n0000000d: 61                       a"),
        ("xxd -p a.txt", "6170706c652033207265640a62616e616e612031322079656c6c6f770a"),
        ("xxd a.txt | xxd -r", "apple 3 red\nbanana 12 yellow"),
        ("echo '48 65 6c6c6f 0a' | xxd -r -p", "Hello"),
        ("echo 'a#Gk=' | base64 -d; echo $?", "base64: that isn't base64\n1"),
        ("od -t f4 a.txt", "od: -t f4 isn't like x1, o2, d4, u8 or c"),
        ("dd of; dd if=a.txt bs=x", "dd: of isn't like if=a of=b bs=512 count=1 skip=2 seek=3 conv=notrunc\ndd: bs=x isn't like if=a of=b bs=512 count=1 skip=2 seek=3 conv=notrunc"),
        ("dd if=a.txt of=sub; echo x | dd of=sub seek=1; dd if=none of=n", "dd: ~/w/sub: is a folder\ndd: ~/w/sub: is a folder\ndd: ~/w/none: not found"),
        ("dd if=a.txt of=b.txt bs=1 seek=99999999999", "dd: 93G are to be copied, but ~/w has only 0.9G free"),
        ("iconv -f ebcdic a.txt; iconv -t ascii uni", "iconv: ebcdic isn't among UTF-8 UTF-16 UTF-16LE UTF-16BE ASCII ISO-8859-1 ISO-8859-15 CP1252 CP437 MACINTOSH\niconv: ascii has no ü. -c leaves it out, -t ascii//TRANSLIT makes a ? of it"),
        ("iconv -t ascii//TRANSLIT uni; printf 'gr\\374n' | iconv", "Gr??e\niconv: byte 2 is no letter there. -c leaves out what doesn't go"),
        ("echo a | ts '%Y x'; ts", "2026 x a\nts: takes lines out of a pipe. Use: ts [format]"),
        ("pathchk a:b sub/x; pathchk -p 'a b'; echo $?; getconf X", "pathchk: a:b: can't be a name on the card\npathchk: a b: isn't portable: 14 letters, A-Z a-z 0-9 . _ -\n1\ngetconf: X: nobody knows that here. Use: getconf name"),
        ("make; at; who", "make: no such command, a script does it, with [ new -nt old ] in front of what takes long\nat: no such command, nothing starts by the clock. watch and sleep wait in the front\nwho: no such command, there is only one user here, who may do everything"),
        ("od -t q a.txt", "od: -t q isn't like x1, o2, d4, u8 or c"),
        ("echo no list | md5sum -c; echo $?", "md5sum: no line in there is a sum and a name\n1"),
        ("split -l 0 a.txt; echo $?", "split: pieces of nothing never end\n1"),
        ("yes | split -b 1; echo $?; ls x* | wc -l", "split: that would be more than 676 files\n1\n676"),
    ]);
}

#[test]
fn patches() {
    all(&[
        ("printf '%s\\n' '--- a/../../../x' '+++ b/../../../x' '@@ -0,0 +1 @@' '+evil' > d; patch -p1 < d; echo $?; ls -d /x /home/x", "Can't find the file for a/../../../x\n1\nls: /x: not found\nls: ~/x: not found"),
        ("printf '%s\\n' '--- /home/w/a.txt' '+++ /home/w/a.txt' '@@ -1 +1 @@' '-apple 3 red' '+x' > d; patch -p0 < d; echo $?", "Can't find the file for /home/w/a.txt. It is there with -p3\n1"),
        ("printf '%s\\n' '--- one/sub/c.sh' '+++ two/sub/c.sh' '@@ -2 +2 @@' '-echo a' '+echo b' > d; patch < d", "Can't find the file for one/sub/c.sh. It is there with -p1"),
        ("patch -p1 < d; sh sub/c.sh; patch -p1 < d; patch -R -p1 < d; sh sub/c.sh; patch -Rp1 < d", "patching file sub/c.sh\nb\npatching file sub/c.sh\nThat is in there already. patch -R takes it back.\n1 out of 1 hunk ignored -- saving rejects to file sub/c.sh.rej\npatching file sub/c.sh\na\npatching file sub/c.sh\nThat isn't in there: nothing to take back.\n1 out of 1 hunk ignored -- saving rejects to file sub/c.sh.rej"),
        // Not UTF-8: each byte stays.
        ("echo 6772fc6e0a626c61750a | xxd -r -p > old; echo 6772fc6e0a726f7420e40a | xxd -r -p > new; diff -u old new > d; patch old d; cmp old new && od -An -tx1 old", "patching file old\n 67 72 fc 6e 0a 72 6f 74 20 e4 0a"),
        ("diff bin pic", "Binary files bin and pic differ"),
        ("printf '%s\\n' '--- /dev/null' '+++ a.txt' '@@ -0,0 +1 @@' '+x' > d; patch < d; head -n 1 a.txt", "patching file a.txt\na.txt is there already, and the diff would make it. Left as it is.\n1 out of 1 hunk ignored -- saving rejects to file a.txt.rej\napple 3 red"),
        ("printf '%s\\n' '--- ' '+++ ' '*** ' 'Index: ' '@@ -1 +1 @@' '-apple 3 red' '+x' | patch -C a.txt; echo $?", "checking file a.txt\n0"),
        ("echo '@@ -1 +1 @@' | patch", "patch: the diff ends too early"),
        ("printf '%s\\n' '@@ -4000000000 +4000000000 @@' '-no' '+x' | patch a.txt; echo $?", "patching file a.txt\nHunk #1 FAILED at 4000000000.\n1 out of 1 hunk FAILED -- saving rejects to file a.txt.rej\n1"),
    ]);
}

#[test]
fn letters_of_old_mails() {
    all(&[
        ("uuencode a.txt b.txt", "begin 644 b.txt\n=87!P;&4@,R!R960*8F%N86YA(#$R('EE;&QO=PH`\n`\nend"),
        ("uuencode bin new > u; echo Hello | cat - u > mail; uudecode mail; cmp bin new && echo same", "same"),
        ("uudecode u; echo $?; uudecode -f u; uudecode -o - u | xxd -p; uudecode -o other u; echo oth*", "uudecode: new is there already. -f replaces it, -o name gives another one\n1\n01020300ff\nother"),
        ("seq 5000 > n; uuencode n m | uudecode; cmp n m && echo same", "same"),
        ("printf 'begin 644 ../../evil\\n#86)C\\n`\\nend\\n' | uudecode; echo ev*; cat evil", "evil\nabc"),
        ("printf 'begin 644 ..\\n' | uudecode", "uudecode: .. isn't a name for a file. -o name gives another one"),
        ("printf 'begin 644 short\\n#86)C\\n' | uudecode; ls short", "uudecode: it ends too early\nls: ~/w/short: not found"),
        ("printf 'begin 644 a b\\nMé\\n' | uudecode; uudecode a.txt", "uudecode: that isn't as it should be\nuudecode: there is no line begin 644 name"),
        ("sed -i 'w x' a.txt u", "sed: w and -i go together only for one file"),
        ("sed 'w a.txt' a.txt; cat a.txt", "sed: w a.txt: is being read by the same line\napple 3 red\nbanana 12 yellow"),
        ("sed w a.txt", "sed: w: into which file?"),
    ]);
}

#[test]
fn calculator() {
    all(&[
        ("echo '2^100; -7/2; -7%3; scale=5; 10/3; 2^-3; 1.5*1.25; .5; -0.50; sqrt(2)' | bc", "1267650600228229401496703205376\n-3\n-1\n3.33333\n.12500\n1.875\n.5\n-.50\n1.41421"),
        ("echo 'x=5; x++; x; x^=2; x; (x=7); a[3]=9; a[3]--; a[3]; 2^3^2; -2^2' | bc", "5\n6\n36\n7\n9\n8\n512\n4"),
        ("echo 'obase=16; 255; .5; obase=2; 10; obase=100; 12345.5; obase=10; ibase=16; FF; A.8' | bc", "FF\n.8\n1010\n 01 23 45.50\n255\n10.5"),
        ("echo 'define f(n) { if (n <= 1) return 1; return n * f(n - 1) }; f(30)' | bc", "265252859812191058636308480000000"),
        ("echo 'for (i = 0; i < 9; i++) { if (i == 1) continue; if (i == 4) break; i }; while (i) i -= 1; i' | bc", "0\n2\n3\n0"),
        ("echo '2^300' | bc", "20370359763344860862684456884093781610514683936659362506361404493543\\\n81299763336706183397376"),
        ("echo 'print \"a+b\", 1, \"!\"; \"text\"; 1 == 1 && !0' | bc", "a+b1!text1"),
        ("echo 'e(1); l(2); 4*a(1); s(1); c(1); s(-20.5)' | bc -l", "2.71828182845904523536\n.69314718055994530941\n3.14159265358979323844\n.84147098480789650665\n.54030230586813971740\n-.99682979427879924756"),
        ("echo 'scale=60; 4*a(1)' | bc -l", "3.141592653589793238462643383279502884197169399375105820974944"),
        ("echo '1/0' | bc; echo $?", "bc: divided by 0\n1"),
        ("echo '1 +' | bc", "bc: a number is missing at the end of a line"),
        ("echo 's(1)' | bc", "bc: s() is only there with -l"),
        // 0 with places behind the point: they must not double with every bit of the power.
        ("echo 'x=.00^9223372036854775807; x; scale(x); x+1.5; .00^2000000000000000000; .000^2000000000^2+2' | bc", "0\n2\n1.50\n0\n2.000"),
        ("echo '9^9^9' | bc", "bc: a number with more than 4000 digits"),
        ("echo 'define f(x) { return f(x) }; f(1)' | bc", "bc: too many functions inside each other"),
        ("echo 'for (i = 0; 1; i++) a[i] = 1' | bc", "bc: more than 10000 names"),
        ("echo 'scale = 3000' | bc", "bc: scale is from 0 to 2000"),
    ]);
}

/// Line by line, until `quit`.
#[test]
fn talking() {
    let mut d = desk();
    d.run("bc");
    for (line, wanted) in [("2 + 3", "5"), ("x = 4", ""), ("x * 2", "8"), ("1 / 0", "bc: divided by 0"), ("x", "4"), ("define f(x) {", ""), ("return x * 3", ""), ("}", ""), ("f(5)", "15")] {
        d.shell.text(&format!("{line}\n"));
        d.settle();
        let said = d.last();
        assert!(wanted.is_empty() || said.lines().last() == Some(wanted), "{line}: {said}");
    }
    d.shell.text("quit\n");
    d.settle();
    assert_eq!(d.run("echo ok"), "ok");
}

/// `ed` of a script, as it is told by a computer that has one (posix.rs compares more where there is one).
#[test]
fn line_editor() {
    all(&[
        ("printf '1a\\nmiddle\\n.\\n,s/a/A/g\\n,n\\nw\\nq\\n' | ed a.txt; cat a.txt", "29\n1       Apple 3 red\n2       middle\n3       bAnAnA 12 yellow\n36\nApple 3 red\nmiddle\nbAnAnA 12 yellow"),
        ("printf 'g/A/m0\\\\\\n-p\\n' | ed -s a.txt; echo $?", "?\n?\n2"),
        // The first mistake in a file of commands is the end: nothing is stored.
        ("printf '1d\\n9d\\nw\\nq\\n' > c; ed -s a.txt < c; echo $?; wc -l < a.txt", "?\n1\n3"),
        // Not UTF-8: each byte stays.
        ("echo 6772fc6e0a62e461750a | xxd -r -p > old; printf '2s/$/er/\\n1p\\nw\\nq\\n' | ed -s old; od -An -tx1 old", "grün\n 67 72 fc 6e 0a 62 e4 61 75 65 72 0a"),
        ("printf '1p\\nw a.txt\\n' | ed -s nothing.txt", "?\n?"),
        ("printf 'a\\nnew\\n.\\nw\\n' | ed new.txt; cat new.txt; echo '!ls' | ed -s; ed new.txt | cat", "?\n4\nnew\n?\ned: its commands come through the pipe: ed file < commands. edit is for people"),
    ]);
}

/// A person in front of it.
#[test]
fn line_editor_by_hand() {
    let mut d = desk();
    d.run("ed a.txt");
    for (line, wanted) in [("p", "banana 12 yellow"), ("0a", ""), ("one more", ""), (".", ""), (",n", "3\tbanana 12 yellow"), ("5p", "Invalid address"), ("q", "The text isn't stored yet: w does it. The same again goes without")] {
        d.shell.text(&format!("{line}\n"));
        d.settle();
        let said = d.last();
        assert!(wanted.is_empty() || said.lines().last() == Some(wanted), "{line}: {said}");
    }
    // Somebody ends it as everything else: the text isn't lost.
    [(0xE0, true), (6, true), (6, false), (0xE0, false)].into_iter().for_each(|(key, down)| d.shell.key(key, down));
    d.settle();
    assert!(d.last().contains("clip > file"), "{}", d.last());
    assert_eq!(d.run("clip"), "one more\napple 3 red\nbanana 12 yellow");
    d.run("ed a.txt");
    for line in ["1d\n", "w\n", "q\n"] {
        d.shell.text(line);
        d.settle();
    }
    assert_eq!(d.run("cat a.txt"), "banana 12 yellow");
}

/// Whatever it is about, others get their turn: what takes longest here is a small part of a picture on the Pi, too.
#[test]
fn no_turn_asks_too_often() {
    let mut d = desk();
    let (asked, start) = (d.world.asked, d.now);
    d.run("seq 30000 | md5sum; yes | head -n 9000 | od -v | tail -n 1; echo 'while (x < 9000) x += 1; x' | bc");
    assert!(d.world.asked - asked < 10, "{}", d.world.asked - asked);
    assert!(d.now - start < 5_000_000, "{}", d.now - start);
}

/// How some were typed up to 0.3.0 does nothing but to say how it is now. What is right on any Unix is never taken for it.
#[test]
fn old_ways_say_the_new_one() {
    all(&[
        ("printf '3\\n1\\n2\\n' | sort size", "sort: that is now sort -k size"),
        ("seq 9 | head 2", "head: that is now head -n 5"),
        ("seq 9 > l; head 2 l; echo $?", "head: that is now head -n 5\n2"),
        ("tail 2 l | wc -l", "tail: that is now tail -n 5\n0"),
        ("sort name l; sort name l -o l; wc -l l", "sort: that is now sort -k name\nsort: that is now sort -k name\n9 l"),
        ("seq 3 > 2; head 2 l | tail -n 1; rm -f 2 l > /dev/null", "9"),
        ("seq 9 | tail 2; echo $?", "tail: that is now tail -n 5\n2"),
        ("echo b > size; echo a >> size; sort size; echo c > 2; head 2", "a\nb\nc"),
        ("seq 9 | head -2", "1\n2"),
        ("seq 9 | tail --lines=2", "8\n9"),
        ("mkdisk new.d64 GAMES; ls new.d64", "mkdisk: that is now mkdisk -n NAME FILE, or with a size mkdisk -s 20M FILE\nls: ~/w/new.d64: not found"),
        ("mkdisk -s 1M new.d64", "mkdisk: new.d64 has one size only"),
    ]);
}
