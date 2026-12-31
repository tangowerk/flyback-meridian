//! What the servers of the old services say: to `ftp` and its relatives.

use super::{Input, KB, MB, pieces};
use crate::Target;
use luneo_beam_classic::{Lines, flow, ftp, gopher, mime, text};

pub const ALL: &[Target] = &[
    Target { name: "ftp", seeds: transfers, run: transfer, longest: 40 * KB, memory: 2 * MB, cases: 6000 },
    Target { name: "gopher", seeds: burrows, run: burrow, longest: 20 * KB, memory: 4 * MB, cases: 6000 },
    Target { name: "mime", seeds: letters, run: letter, longest: 20 * KB, memory: 4 * MB, cases: 8000 },
];

/// Nothing that a screen could obey.
fn is_calm(line: &str) {
    assert!(!line.chars().any(|c| c.is_control() || ('\u{202A}'..='\u{202E}').contains(&c)), "{line:?}");
}

/// Answers, a list, an address.
fn transfers() -> Vec<Vec<u8>> {
    let talk = b"220-Welcome\r\n to us\r\n220 Ready\r\n331 Password?\r\n230 in\r\n211-Has\r\n MLST type*;\r\n211 End\r\n229 ok (|||6446|)\r\n227 ok (10,0,0,1,19,137)\r\n257 \"/a \"\"b\" is it\r\n213 77\r\n";
    let unix = b"total 2\r\n-rw-r--r--   1 ftp  ftp   1234 Dec 31 12:00 a file.txt\r\ndrwxr-xr-x 2 0 4096 Jan  5  2020 pub\r\nlrwxrwxrwx 1 r w 7 Jan 5 2020 new -> pub/new\r\n";
    let others = b"12-31-26  11:20PM       <DIR>          My Games\r\n12-31-2026  11:20PM   99 a.zip\r\ntype=dir;size=0; in\r\nType=file;Size=12; a b\r\n";
    vec![pieces(&[talk, unix, b"ftp://kim%40home:a@ftp.example:2121/pub/a%20b.txt;type=i"]), pieces(&[talk, others, b"ftp.example"])]
}

fn transfer(data: &[u8]) {
    let mut input = Input(data);
    let [talk, list, address] = [0; 3].map(|_| input.piece());
    let mut replies = ftp::Replies::default();
    'all: for piece in talk.chunks(7) {
        replies.feed(piece);
        loop {
            match replies.next() {
                Ok(Some(reply)) => {
                    reply.lines.iter().for_each(|l| is_calm(l));
                    is_calm(reply.words());
                    assert!(reply.port() != Some(0) && (100..600).contains(&reply.code));
                    let _ = (reply.folder(), reply.size(), reply.has("MLST"));
                }
                Ok(None) => break,
                Err(_) => break 'all,
            }
        }
    }
    let mut rows = Lines::new(200);
    for piece in list.chunks(50) {
        rows.feed(piece);
        while let Some(row) = rows.line() {
            for entry in [ftp::listed(&row), ftp::told(&row)].into_iter().flatten() {
                assert!(!entry.name.is_empty() && !entry.name.contains(['/', '\0', '\n']));
                is_calm(&text::line(entry.name.as_bytes()));
            }
        }
    }
    if let Ok(a) = ftp::Address::parse(&String::from_utf8_lossy(address)) {
        assert!(ftp::command("RETR", &a.path).is_some_and(|c| c.iter().filter(|b| **b == b'\n').count() == 1));
        assert_eq!(ftp::Address::parse(&a.to_string()).map(|b| (b.host, b.port, b.path)), Ok((a.host, a.port, a.path)));
    }
    let mut ends = ftp::Ends::default();
    assert!(ends.here(list).len() <= list.len());
}

/// A menu or a text, an address, and how wide the screen is.
fn burrows() -> Vec<Vec<u8>> {
    let menu = b"iWelcome\t\terror.host\t1\r\n1A \x1b[31mmenu\t/a\tHost.example\t70\r\n0Text\t/t\thost.example\t7070\t+\r\n3No\t\t\t\r\nno tabs\r\nhWeb\tURL:http://x/\th\t70\r\n.\r\n";
    let text = b"A paragraph that somebody has written for a terminal with\r\neighty columns, and that goes on.\r\n\r\n> quoted\r\n..x\r\n  /\\_/\\ ----------- /\\\r\n.\r\n";
    vec![pieces(&[menu, b"gopher://a.example:7070/7/find%09two%20words", b"("]), pieces(&[text, b"a.example/0/a%20b.txt", b"P"])]
}

fn burrow(data: &[u8]) {
    let mut input = Input(data);
    let [page, address, width] = [0; 3].map(|_| input.piece());
    let width = usize::from(width.first().copied().unwrap_or(40));
    let is_sent = |a: &gopher::Address| assert!(a.request().is_none_or(|r| r.iter().filter(|b| matches!(b, b'\r' | b'\n' | 0)).count() == 2));
    for item in gopher::menu(page) {
        is_calm(&item.name);
        if let Some(to) = &item.to {
            is_sent(to);
            is_calm(&to.name());
            is_calm(&to.elsewhere().unwrap_or_default());
            assert!(to.request().is_some() && gopher::Address::parse(&to.to_string()).is_ok_and(|a| a.selector == to.selector || to.selector.is_empty()), "{to}");
        }
    }
    let text = gopher::plain(page);
    for line in flow::flow(text.lines(), width) {
        is_calm(&line);
        assert!(line.chars().count() <= width.max(4));
    }
    if let Ok(a) = gopher::Address::parse(&String::from_utf8_lossy(address)) {
        is_sent(&a);
        assert_eq!(gopher::Address::parse(&a.to_string()), Ok(a));
    }
}

fn letters() -> Vec<Vec<u8>> {
    let plain = "Subject: =?utf-8?Q?Gr=C3=BC=C3=9Fe?= =?koi8-r?B?8NLJ18XU?=\r\nContent-Type: text/plain; charset=iso-8859-15; format=flowed; delsp=yes\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nthis goes =\r\non \r\n> =A4\r\n-- \r\nme\r\n";
    let parts = "Content-Type: multipart/mixed; boundary=\"a b\"\n\n--a b\nContent-Type: multipart/alternative; boundary=c\n\n--c\nContent-Type: text/html\n\n<h1>A</h1><p>page &amp; &#65;<script>x</script><!-- y --><li>z\n--c--\n--a b\nContent-Type: image/png; name*=utf-8''%C3%BC.png\nContent-Transfer-Encoding: base64\n\neHg=\n--a b--\n";
    vec![plain.into(), parts.into()]
}

fn letter(data: &[u8]) {
    let message = mime::Message::read(data);
    is_calm(&message.header("subject"));
    let (_, others) = message.text();
    others.iter().for_each(|o| is_calm(o));
    mime::strip(&String::from_utf8_lossy(data)).lines().for_each(is_calm);
    let word = message.header("subject");
    assert!(mime::to_words(&word).split("\r\n ").all(|w| w.is_ascii()));
}
