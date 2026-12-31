//! What the servers of the old services say: to `ftp` and its relatives.

use super::{Input, KB, MB, pieces};
use crate::Target;
use luneo_beam_classic::{Lines, flow, ftp, gemini, gopher, irc, mime, nntp, text, tftp, whois};

pub const ALL: &[Target] = &[
    Target { name: "ftp", seeds: transfers, run: transfer, longest: 40 * KB, memory: 2 * MB, cases: 6000 },
    Target { name: "gopher", seeds: burrows, run: burrow, longest: 20 * KB, memory: 4 * MB, cases: 6000 },
    Target { name: "gemini", seeds: capsules, run: capsule, longest: 20 * KB, memory: 4 * MB, cases: 6000 },
    Target { name: "news", seeds: papers, run: paper, longest: 20 * KB, memory: 4 * MB, cases: 8000 },
    Target { name: "irc", seeds: talks, run: talk, longest: 20 * KB, memory: 4 * MB, cases: 6000 },
    Target { name: "tftp", seeds: packets, run: packet, longest: 2 * KB, memory: 64 * KB, cases: 6000 },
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
            match replies.reply() {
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
        // With its odd letters written as numbers it may be longer than an address can be.
        let written = a.to_string();
        if written.len() <= 2000 {
            assert_eq!(ftp::Address::parse(&written).map(|b| (b.host, b.port, b.path)), Ok((a.host, a.port, a.path)));
        }
    }
    let mut ends = ftp::Ends::default();
    assert!(ends.here(list).len() <= list.len());
}

/// The first line, a page, and an address with a link on it.
fn capsules() -> Vec<Vec<u8>> {
    let page = b"# A \x1b[31mcapsule\r\nwords\r\n=> ../x/./y.gmi?a#b The next\n=>//b.example:1966\n=> gopher://a/0/t\n=> https://b/ Web\n* one\n> said\n```art\n  /\\_/\\\n```\n## B\n";
    vec![pieces(&[b"20 text/gemini; lang=en\r\n", page, b"gemini://a.example:1965/x/y%20z?q", b"../b"]), pieces(&[b"31 /new\r\n", b"=> ?\n", b"gemini://a", b"?a b"])]
}

fn capsule(data: &[u8]) {
    let mut input = Input(data);
    let [first, page, address, link] = [0; 4].map(|_| input.piece());
    if let Ok(Some((head, n))) = gemini::Head::read(first) {
        assert!((10..70).contains(&head.code) && n <= first.len());
        is_calm(&head.meta);
    }
    let Ok(from) = gopher::Address::parse(&String::from_utf8_lossy(address)) else { return };
    let good = |a: &gopher::Address| {
        if a.gemini {
            let line = a.request().expect("a line");
            assert!(line.len() <= 1026 && line.iter().filter(|b| b.is_ascii_control()).count() == 2 && line.is_ascii() && line.starts_with(b"gemini://"));
            assert_eq!(gopher::Address::parse(&a.to_string()).as_ref(), Ok(a));
        }
        is_calm(&a.name());
    };
    good(&from);
    if !from.gemini {
        return;
    }
    let link = String::from_utf8_lossy(link);
    gemini::join(&from, &link).iter().for_each(good);
    gemini::with_answer(&from, &link).iter().for_each(good);
    let items = gemini::page(page, &from);
    assert!(items.len() <= gopher::MOST_ITEMS);
    for item in &items {
        is_calm(&item.name);
        item.to.iter().for_each(good);
    }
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

/// What a server for news says, the marks of what was read, and an article that somebody answers to.
fn papers() -> Vec<Vec<u8>> {
    let said = b"200 hello\r\n211 3 10 12 comp.sys.pi\r\n5\tRe: =?utf-8?Q?=C3=A4?=\tKim <k@a>\t31 Dec 2026 18:05:09 +0100\t<5@a>\t<1@a> <2@a>\t100\t3\r\n6\tRe: x\tk@a (Kim)\t1 Jan 70\t<6@a>\t<5@a>\t1\t1\r\ncomp.x 12 10 y\r\n..x\r\n.\r\n";
    let article = b"From: Jo <jo@a.example>\r\nSubject: Re: x\r\nMessage-ID: <2@a>\r\nReferences: <1@a>\r\nFollowup-To: a.b\r\n\r\nhello\r\n> before\r\n-- \r\nJo\r\n";
    vec![pieces(&[said, b"1-5,7,20-30,18446744073709551615", article])]
}

fn paper(data: &[u8]) {
    let mut input = Input(data);
    let [said, marks, article] = [0; 3].map(|_| input.piece());
    let mut answers = nntp::Answers::default();
    answers.feed(said);
    while let Ok(Some(status)) = answers.status() {
        is_calm(&status.words());
        let _ = status.group();
    }
    let mut answers = nntp::Answers::default();
    answers.feed(said);
    let mut heads = Vec::new();
    while let Some(row) = answers.row() {
        let Some(row) = row else { continue };
        if let Some(g) = nntp::active(&row) {
            is_calm(&g.name);
        }
        if let Some(h) = nntp::head(&row) {
            is_calm(&h.subject);
            is_calm(&h.from);
            heads.push(h);
        }
    }
    let mut order: Vec<usize> = nntp::threads(&heads).into_iter().map(|t| t.0).collect();
    order.sort_unstable();
    assert!(order.into_iter().eq(0..heads.len()), "each once");
    let mut read = nntp::Read::parse(&String::from_utf8_lossy(marks));
    assert_eq!(nntp::Read::parse(&read.to_string()), read);
    let n = marks.first().copied().unwrap_or(3).into();
    read.add(n, n);
    assert!(read.has(n));
    read.remove(n);
    assert!(!read.has(n) && read.unread(0, u64::MAX) > 0);
    let draft = nntp::draft("a.b", "Kim <kim@a.example>", Some(&mime::Message::read(article)));
    if let Ok(sent) = nntp::article(&(draft + "new\n"), "x") {
        let sent = String::from_utf8(sent).unwrap();
        // Only its last line is a point: else the rest would be commands.
        assert!(sent.ends_with("\r\n.\r\n") && sent.matches("\r\n.\r\n").count() == 1 && sent.lines().all(|l| !l.contains('\r')));
    }
}

fn talks() -> Vec<Vec<u8>> {
    vec![b"@time=1 :Kim!k@a PRIVMSG #tv :hello \x02all\x02 \x0304,12red\x03\r\n:a 353 me = #tv :@a +b\r\nPING :x\r\n:k!k@a PRIVMSG me :\x01ACTION waves\x01\r\n".to_vec()]
}

fn talk(data: &[u8]) {
    let mut incoming = irc::Incoming::default();
    data.chunks(100).for_each(|c| incoming.feed(c));
    while let Some(m) = incoming.message() {
        is_calm(&m.from);
        for word in &m.words {
            irc::spans(word).iter().for_each(|s| is_calm(&s.text));
            if let Some((name, _)) = irc::ctcp(word) {
                is_calm(&name);
            }
            irc::names(word, &m.from);
            for piece in irc::pieces("#tv", word) {
                assert!(irc::command(&format!("PRIVMSG #tv :{piece}")).is_none_or(|c| c.len() <= 512));
            }
            assert!(!irc::is_target(word) || irc::same(word, &irc::folded(word)));
        }
    }
}

fn packets() -> Vec<Vec<u8>> {
    vec![tftp::data(1, b"some bytes"), tftp::got(1), b"\0\x06blksize\x001024\0tsize\x0099\0".to_vec(), b"\0\x05\0\x01no \x1b[31mfile\0".to_vec(), b"refer: whois.a.example\n".to_vec()]
}

fn packet(data: &[u8]) {
    match tftp::parse(data) {
        Some(tftp::Packet::Fault(why)) => is_calm(&why),
        Some(tftp::Packet::Agreed(each, _)) => assert!((8..=tftp::WANTED).contains(&each)),
        _ => (),
    }
    if let Some(host) = whois::next(&String::from_utf8_lossy(data)) {
        assert!(luneo_beam_classic::is_host(&host));
    }
}
