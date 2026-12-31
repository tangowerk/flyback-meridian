//! What the servers of the old services say: to `ftp` and its relatives.

use super::{Input, KB, MB, pieces};
use crate::Target;
use luneo_beam_classic::{Lines, ftp, text};

pub const ALL: &[Target] = &[Target { name: "ftp", seeds: transfers, run: transfer, longest: 40 * KB, memory: 2 * MB, cases: 6000 }];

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
