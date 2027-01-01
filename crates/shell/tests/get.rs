//! `get` against a web that is made up: the archive, CSDb and a list of one's own, on its page and as text.
mod common;
#[path = "common/classics.rs"]
#[allow(dead_code)]
mod classics;
#[path = "common/pack.rs"]
#[allow(dead_code)]
mod pack;
#[path = "common/sockets.rs"]
#[allow(dead_code)]
mod sockets;

use classics::{picture, screen, shows, until};
use common::{Desk, Fake};
use flyback_home::{Fault, Gift, Given, Ipv4Addr, Kind, LineId, Link, Net, News, Reply, SocketAddrV4, Stage, Waiting, Way, World};
use std::{collections::VecDeque, io::{Read, Write}, net::TcpListener, sync::{Arc, Mutex}, thread, time::Duration};

const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 1);
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const DOWN: u8 = 0x51;
const RIGHT: u8 = 0x4F;
/// As the archive has it for what is made up below.
const TINY: &str = "TINY MADE UP PROGRAM";
const TINY_MD5: &str = "1607f59765190b9ed9162a13a2668d58";

/// The network of this computer, where every server of the web is one of its ports, and every name is out there.
struct Out {
    sockets: sockets::Sockets,
    port: u16,
    names: VecDeque<News>,
}

impl Net for Out {
    fn link(&self) -> Option<Link> {
        self.sockets.link().map(|l| Link { names: vec![ROUTER], ..l })
    }
    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        let web = |to: SocketAddrV4| SocketAddrV4::new(*to.ip(), if [80, 443].contains(&to.port()) { self.port } else { to.port() });
        self.sockets.open(match way {
            Way::Tls { to, host } => Way::Tls { to: web(to), host },
            Way::Tcp(to) => Way::Tcp(web(to)),
            other => other,
        })
    }
    fn stage(&mut self, line: LineId) -> Stage {
        self.sockets.stage(line)
    }
    fn send(&mut self, line: LineId, data: &[u8]) -> usize {
        self.sockets.send(line, data)
    }
    fn send_to(&mut self, line: LineId, to: SocketAddrV4, data: &[u8], hops: Option<u8>) -> Option<u64> {
        if to.port() != 53 {
            return self.sockets.send_to(line, to, data, hops);
        }
        let mut all = data.to_vec();
        (all[2], all[3], all[7]) = (0x81, 0x80, 1);
        all.extend([0xC0, 12, 0, 1, 0, 1, 0, 0, 1, 44, 0, 4, 8, 8, 8, 8]);
        self.names.push_back(News::Packet { from: to, data: all, at: 1 });
        Some(1)
    }
    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }
    fn news(&mut self, line: LineId) -> Option<News> {
        self.names.pop_front().or_else(|| self.sockets.news(line))
    }
    fn finish(&mut self, line: LineId) {
        self.sockets.finish(line);
    }
    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
    fn close(&mut self, line: LineId) {
        self.sockets.close(line);
    }
}

fn disks() -> Vec<u8> {
    pack::zip(&[("Two/b side.d64", &[2; 1000]), ("Two/A side.d64", &[1; 1000]), ("Two/doc/read?me.txt", b"hello"), ("Two/shot.png", b"no picture")])
}

/// What is at an address: status, more lines of the head, and all of it.
fn page(host: &str, path: &str) -> (u16, String, Vec<u8>) {
    let ok = |body: &[u8]| (200, String::new(), body.to_vec());
    let to = |place: &str| (302, format!("Location: {place}\r\n"), Vec::new());
    let item = |meta: &str, files: &str| ok(format!(r#"{{"metadata":{{{meta}}},"files":[{files}]}}"#).as_bytes());
    let file = |name: &str, size: usize, md5: &str| format!(r#"{{"name":"{name}","source":"original","size":"{size}","md5":"{md5}"}}"#);
    match (host, path) {
        ("archive.org", p) if p.starts_with("/advancedsearch.php") => {
            if p.contains("nothing") {
                return ok(br#"{"response":{"numFound":0,"docs":[]}}"#);
            }
            let page: usize = p.split("&page=").nth(1).unwrap().split('&').next().unwrap().parse().unwrap();
            let mut docs = vec![
                r#"{"identifier":"tiny","title":"Tiny draughts, the last one that was ever made by hand","creator":"Kim Example","year":1993,"item_size":596710,"licenseurl":"https://creativecommons.org/licenses/by/4.0/","emulator":"dosbox","emulator_ext":"exe"}"#.to_string(),
                r#"{"identifier":"two","title":"Two disks \u001b[31mred","creator":["Pat","Kim"],"year":"1988","item_size":300827}"#.into(),
                r#"{"identifier":"many","title":"Many files","item_size":12}"#.into(),
                r#"{"identifier":"large","title":"Large","item_size":70000000}"#.into(),
                r#"{"identifier":"astray","title":"Astray"}"#.into(),
                r#"{"identifier":"wrong","title":"Wrong"}"#.into(),
                r#"{"identifier":"lent","title":"Only lent"}"#.into(),
            ];
            docs.extend((docs.len()..50).map(|i| format!(r#"{{"identifier":"x{i}","title":"Number {i}"}}"#)));
            if page == 2 {
                docs = vec![r#"{"identifier":"last","title":"The last one"}"#.into()];
            }
            ok(format!(r#"{{"response":{{"numFound":51,"start":0,"docs":[{}]}}}}"#, docs.join(",")).as_bytes())
        }
        ("archive.org", "/metadata/tiny") => item(
            r#""title":"Tiny draughts","creator":"Kim Example","date":"1993-05-01","emulator":"dosbox","licenseurl":"https://creativecommons.org/licenses/by/4.0/","rights":"<b>Free</b> for all","description":"<div>Plays draughts,</div><div>and wins.</div>""#,
            &[file("tiny.prg", TINY.len(), TINY_MD5), file("shot.png", 10, "")].join(","),
        ),
        ("archive.org", "/metadata/two") => item(r#""title":"Two disks","emulator":"c64""#, &file("two.zip", disks().len(), "")),
        ("archive.org", "/metadata/many") => item(r#""title":"Many""#, &[file("a one.d64", 3, ""), file("b.d64", 3, "")].join(",")),
        ("archive.org", "/metadata/large") => item(r#""title":"Large""#, &file("large.d64", 70_000_000, "")),
        ("archive.org", "/metadata/astray") => item(r#""title":"Astray""#, &file("astray.prg", 5, "")),
        ("archive.org", "/metadata/wrong") => item(r#""title":"Wrong""#, &file("wrong.prg", 5, TINY_MD5)),
        ("archive.org", "/metadata/lent") => item(r#""title":"Lent","access-restricted-item":"true""#, &file("lent.prg", 5, "")),
        ("archive.org", p) if p.starts_with("/metadata/") => ok(b"{}"),
        ("archive.org", "/download/astray/astray.prg") => to("https://evil.example/x.prg"),
        ("archive.org", p) if p.starts_with("/download/") => to(&format!("https://dn1.ca.archive.org{p}")),
        ("dn1.ca.archive.org", "/download/tiny/tiny.prg") => ok(TINY.as_bytes()),
        ("dn1.ca.archive.org", "/download/two/two.zip") => ok(&disks()),
        ("dn1.ca.archive.org", "/download/many/a%20one.d64") => ok(b"one"),
        ("dn1.ca.archive.org", "/download/wrong/wrong.prg") => ok(b"wrong"),
        ("csdb.dk", p) if p.starts_with("/search/") && p.ends_with("=one") => to("/release/?id=11"),
        ("csdb.dk", p) if p.starts_with("/search/") => ok(br#"<ol><li><a href="/release/?id=11">Red &amp; Blue</a> (C64 Demo) by <a href="/group/?id=1">Kim</a></li><li><a href="/release/?id=12">Redder</a> (C64 Music)</li></ol>"#),
        ("csdb.dk", "/webservice/?type=release&id=11&depth=2") => ok(br#"<CSDbData><Release><ID>11</ID><Name>Red &amp; Blue</Name><Type>C64 Demo</Type><ReleaseYear>1991</ReleaseYear><ReleasedBy><Group><Name>Kim</Name></Group></ReleasedBy>
            <DownloadLinks><DownloadLink><Link>http://csdb.dk/getinternalfile.php/1/red.prg</Link><Status>Ok</Status></DownloadLink><DownloadLink><Link>ftp://files.example/red.d64</Link></DownloadLink></DownloadLinks></Release></CSDbData>"#),
        ("csdb.dk", "/getinternalfile.php/1/red.prg") => ok(b"RED"),
        ("club.example", "/list.txt") => ok(b"# ours\nCave | files/cave.zip | Kim | 1990 | 500 | CC0\nSong | song.mod\nDisk | disk.img\nStory | story.z5\nThing | thing.xyz\nTraps | traps.zip\nSlow | slow.prg\nUnknown | unknown.prg\n"),
        ("club.example", "/files/cave.zip") => ok(&pack::zip(&[("CAVE.EXE", b"MZ"), ("CAVE.DAT", b"x"), ("TITLE.GIF", b"x")])),
        ("club.example", "/files/999.zip") => ok(&pack::zip(&[("000-lo.lo", b"x"), ("999-c1.c1", b"x"), ("999-c2.c2", b"x"), ("999-m1.m1", b"x"), ("999-p1.p1", b"x"), ("sp-s2.sp1", b"x")])),
        ("club.example", "/song.mod") => ok(b"MOD"),
        ("club.example", "/disk.img") => ok(b"DISK"),
        ("club.example", "/story.z5") => ok(b"Z5"),
        ("club.example", "/thing.xyz") => ok(b"XYZ"),
        ("club.example", "/slow.prg") => (200, "Slow: yes\r\n".into(), vec![7; 5000]),
        ("club.example", "/unknown.prg") => (200, "Endless: yes\r\n".into(), Vec::new()),
        ("club.example", "/to-csdb.prg") => to("https://csdb.dk/getinternalfile.php/1/red.prg"),
        _ => (404, String::new(), b"no".to_vec()),
    }
}

/// Every request, as `host path`.
type Asked = Arc<Mutex<Vec<String>>>;

fn web(columns: usize) -> (Desk, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Asked::default();
    let heard = asked.clone();
    thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            let heard = heard.clone();
            thread::spawn(move || {
                let (mut data, mut some) = (Vec::new(), [0; 4096]);
                while !data.ends_with(b"\r\n\r\n") {
                    match socket.read(&mut some) {
                        Ok(n @ 1..) => data.extend(&some[..n]),
                        _ => return,
                    }
                }
                let text = String::from_utf8_lossy(&data).to_lowercase();
                let host = text.lines().find_map(|l| l.strip_prefix("host: ")).unwrap_or("").to_string();
                let path = String::from_utf8_lossy(&data).split(' ').nth(1).unwrap_or("").to_string();
                // Nothing about who asks.
                assert!(text.lines().skip(1).all(|l| ["host: ", "user-agent: flyback/", "accept", "connection: ", ""].iter().any(|h| if h.is_empty() { l.is_empty() } else { l.starts_with(h) })), "{text}");
                heard.lock().unwrap().push(format!("{host} {path}"));
                let (status, more, body) = page(&host, &path);
                if more.starts_with("Endless") {
                    let _ = socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
                    while socket.write_all(&[1; 60_000]).is_ok() {}
                    return;
                }
                let _ = socket.write_all(format!("HTTP/1.1 {status} OK\r\n{more}Content-Length: {}\r\n\r\n", body.len()).as_bytes());
                if more.starts_with("Slow") {
                    let _ = socket.write_all(&body[..1000]);
                    thread::sleep(Duration::from_secs(20));
                }
                let _ = socket.write_all(&body);
            });
        }
    });
    let mut world = Fake::new();
    world.net = Box::new(Out { sockets: sockets::Sockets::default(), port, names: VecDeque::new() });
    (Desk::new(world, "/home", columns), asked)
}

fn run(d: &mut Desk, line: &str) -> String {
    d.shell.text(&format!("{line}\n"));
    for _ in 0..400_000 {
        d.turn();
        if !d.shell.is_busy() {
            d.settle();
            return d.last();
        }
    }
    panic!("{line}: never ends");
}

fn known(d: &mut Desk) {
    d.world.put("/home/sources.txt", Kind::File, b"club http://club.example/list.txt\nbad ftp://x/\n");
}

fn letters(d: &mut Desk, text: &str) {
    d.shell.text(text);
    d.turn();
}

#[test]
fn as_text() {
    let (mut d, asked) = web(80);
    // The first time it says whose matter it is, and writes a list that only explains itself.
    let all = run(&mut d, "get -l tiny draughts");
    assert!(all.contains("up to you to know") && d.world.data("/home/sources.txt").lines().all(|l| l.starts_with('#')), "{all}");
    let all = run(&mut d, "get -l tiny draughts | cat");
    assert!(all.starts_with("  1  archive:tiny  Tiny draughts") && all.contains("Kim Example, dosbox, 1993, 582k, CC BY 4.0") && !all.contains("up to you") && !all.contains('\x1b'), "{all}");
    let all = run(&mut d, "get -l tiny draughts");
    assert!(all.trim_end().ends_with("There are 51: -p 2 has the next ones"), "{all}");
    assert_eq!(run(&mut d, "get -l -p 2 tiny"), " 51  archive:last  The last one");
    assert_eq!(run(&mut d, "get -l -c tiny | wc -l").trim(), "1");
    assert!(asked.lock().unwrap().last().unwrap().contains("licenseurl%3A%2A"));
    // By its number and by its name, to where the system for it looks.
    assert_eq!(run(&mut d, "get -n 1 tiny"), "saved: /games/c64/tiny.prg, 20");
    assert_eq!(d.world.data("/games/c64/tiny.prg"), TINY);
    let all = run(&mut d, "get archive:two");
    assert_eq!(all, "saved: /games/c64/two, 4 files, 1.9k");
    for name in ["A side.d64", "b side.d64", "doc/read_me.txt", "shot.png"] {
        assert!(d.world.has(&format!("/games/c64/two/{name}")), "{name}");
    }
    assert!(!d.world.has("/tmp/get.zip"));
    let all = run(&mut d, "get archive:many");
    assert!(all.contains("several files") && all.contains("get archive:many/a%20one.d64  3"), "{all}");
    assert_eq!(run(&mut d, "x=$(get https://archive.org/details/many/a%20one.d64); echo =$x="), "=/games/c64/a one.d64=");
    assert_eq!(run(&mut d, "get -o /home/as.is archive:two"), "saved: ~/as.is, 499");
    d.world.put("/net/pub", Kind::Folder, b"");
    assert_eq!(run(&mut d, "get -o /net/pub/as.is archive:two"), "saved: /net/pub/as.is, 499");
    for (line, says) in [
        ("get nothing | cat", "has nothing for nothing"), ("get archive:none", "there is no none"), ("get archive:lent", "can't be loaded"), ("get archive:astray", "it leads to evil.example"), ("get archive:wrong", "isn't what the server says"),
        ("get archive:a/../b -l", "there is no a"), ("get archive:..", "no such names"), ("get -l csdb:11", "only answers people"), ("get -s csdb -l red", "only answers people"), ("get -l https://csdb.dk/getinternalfile.php/1/red.prg", "only answers people"),
        ("get -l http://club.example/to-csdb.prg", "isn't its own"), ("get -s none x", "there is no such source. There are archive, csdb"), ("get -t none x", "there is no such system"), ("get -n 0 x", "no number"), ("get -l gopher://x/", "only addresses with http"),
        ("get -n 60 tiny", "there are only 51"),
    ] {
        let all = run(&mut d, line);
        assert!(all.contains(says), "{line}: {all}");
    }
    assert!(!asked.lock().unwrap().iter().any(|a| a.starts_with("csdb.dk") || a.starts_with("evil")), "{asked:?}");
    assert!(!d.world.has("/games/c64/wrong.prg") && !d.world.has("/games/c64/astray.prg"));
}

#[test]
fn a_list_of_ones_own() {
    let (mut d, _) = web(80);
    known(&mut d);
    let all = run(&mut d, "get -l");
    assert!(all.contains("club  club.example") && all.contains("line 2: ftp://x/"), "{all}");
    let all = run(&mut d, "get -l -s club cave");
    assert_eq!(all, "  1  http://club.example/files/cave.zip  Cave, Kim, 1990, 500, CC0");
    let all = run(&mut d, "get -n 1 -s club cave");
    assert!(all.contains("saved: /games/pc/cave.zip") && all.contains("hdimage /games/pc/cave.zip makes a disk of it"), "{all}");
    // The chips of a cartridge stay together.
    let all = run(&mut d, "get http://club.example/files/999.zip");
    assert!(all.starts_with("saved: /games/neogeo/999.zip, ") && !d.world.has("/games/neogeo/999/999-p1.p1"), "{all}");
    assert_eq!(run(&mut d, "get http://club.example/song.mod"), "saved: /music/song.mod, 3");
    // Two systems have such files.
    assert_eq!(run(&mut d, "get -t mac http://club.example/disk.img"), "saved: /games/mac/disk.img, 4");
    assert!(run(&mut d, "get http://club.example/story.z5").contains("run /games/story/story.z5 begins it"));
    assert_eq!(run(&mut d, "get http://club.example/thing.xyz"), "saved: ~/thing.xyz, 3");
    assert!(d.world.has("/home/thing.xyz"));
    // What is there stays, unless somebody says so.
    d.world.put("/music/song.mod", Kind::File, b"MINE");
    d.shell.text("get http://club.example/song.mod\n");
    until(&mut d, "question", |d| d.last().contains("Replace it?"));
    d.shell.text("k");
    until(&mut d, "over", |d| !d.shell.is_busy());
    assert_eq!(d.world.data("/music/song.mod"), "MINE");
    run(&mut d, "get -f http://club.example/song.mod");
    assert_eq!(d.world.data("/music/song.mod"), "MOD");
    // Without an end, and nobody wants that much.
    d.shell.text("get http://club.example/unknown.prg\n");
    until(&mut d, "question", |d| d.last().contains("Load it?"));
    d.shell.text("n");
    until(&mut d, "over", |d| !d.shell.is_busy());
    assert!(!d.world.has("/games/c64/unknown.prg"));
}

#[test]
fn on_its_page() {
    for columns in [80, 40] {
        let (mut d, asked) = web(columns);
        d.shell.text("get tiny draughts\n");
        shows(&mut d, "I know that");
        picture(&d, "get-first");
        assert!(asked.lock().unwrap().is_empty());
        d.press(ENTER);
        shows(&mut d, "1-50 of 51");
        assert!(d.world.has("/home/sources.txt"));
        picture(&d, "get-list");
        letters(&mut d, "n");
        shows(&mut d, "The last one");
        letters(&mut d, "n");
        shows(&mut d, "that was all");
        d.press(ENTER);
        letters(&mut d, "p");
        shows(&mut d, "1-50 of 51");
        d.press(ENTER);
        shows(&mut d, "Free for all");
        let s = screen(&d).join("\n");
        assert!(s.contains("CC BY 4.0") && s.contains("tiny.prg") && s.contains("Plays draughts,") && s.contains("archive.org/details/tiny"), "{s}");
        picture(&d, "get-about");
        // The shell asks whether it is to start, and it comes back.
        d.press(ENTER);
        shows(&mut d, "Start tiny.prg now?");
        picture(&d, "get-start");
        letters(&mut d, "n");
        shows(&mut d, "saved: ");
        d.press(ESCAPE);
        shows(&mut d, "1-50 of 51");
        // A .zip out of the list, without a look at it before.
        d.press(DOWN);
        letters(&mut d, "l");
        shows(&mut d, "Start A side.d64 now?");
        // This world only starts what it was told is a game.
        d.world.nodes.iter_mut().find(|n| n.0.eq_ignore_ascii_case("/games/c64/two/A side.d64")).unwrap().1.kind = Kind::Game;
        d.press(ENTER);
        until(&mut d, "started", |d| d.world.started.iter().any(|l| l.contains("/games/c64/two/A side.d64")));
        (d.world.guest, d.world.on_screen) = (None, false);
        shows(&mut d, "saved: /games/c64/two");
        letters(&mut d, "s");
        shows(&mut d, "Where to look for programs");
        picture(&d, "get-sources");
        letters(&mut d, "q");
        until(&mut d, "over", |d| !d.shell.is_busy());
    }
}

/// Nothing is asked there that nobody has pressed a key for, and never twice in a moment.
#[test]
fn csdb_waits_for_a_key() {
    let (mut d, asked) = web(80);
    known(&mut d);
    d.shell.text("get -s csdb red\n");
    shows(&mut d, "CSDb: red");
    for _ in 0..500 {
        d.turn();
    }
    let n = |asked: &Asked| asked.lock().unwrap().iter().filter(|a| a.starts_with("csdb.dk")).count();
    assert_eq!(n(&asked), 0);
    d.press(ENTER);
    shows(&mut d, "Redder");
    picture(&d, "get-csdb");
    assert_eq!(n(&asked), 1);
    let before = d.now;
    d.press(ENTER);
    shows(&mut d, "CSDb gets a moment");
    shows(&mut d, "red.d64");
    assert!(d.now - before > 2_500_000, "{}", d.now - before);
    assert_eq!(n(&asked), 2);
    assert!(screen(&d).join("\n").contains("csdb.dk/release/?id=11"));
    d.press(ENTER);
    shows(&mut d, "Start red.prg now?");
    letters(&mut d, "n");
    assert_eq!((n(&asked), &*d.world.data("/games/c64/red.prg")), (3, "RED"));
    // On another kind of server.
    shows(&mut d, "saved: ");
    d.press(DOWN);
    d.press(ENTER);
    shows(&mut d, "ftp://files.example/red.d64 fetches it");
    d.press(ENTER);
    // The only one: it leads to a page for people, which isn't asked for.
    letters(&mut d, "w");
    shows(&mut d, "CSDb: red");
    for _ in 0..3 {
        d.press(0x2A);
    }
    letters(&mut d, "one");
    d.press(ENTER);
    shows(&mut d, "Release 11");
    assert!(!asked.lock().unwrap().iter().any(|a| a.contains("/release/")), "{asked:?}");
    assert_eq!(n(&asked), 4);
    letters(&mut d, "q");
    until(&mut d, "over", |d| !d.shell.is_busy());
}

#[test]
fn a_key_stops_it() {
    let (mut d, _) = web(80);
    known(&mut d);
    d.shell.text("get -s club slow\n");
    shows(&mut d, "Slow");
    letters(&mut d, "l");
    shows(&mut d, "0.9k of 4.8k, 20 %");
    picture(&d, "get-loads");
    letters(&mut d, " ");
    shows(&mut d, "Nothing was loaded");
    until(&mut d, "gone", |d| !d.world.has("/games/c64/slow.prg"));
    // It asks for which system a file is, and where to if nobody knows.
    d.press(ESCAPE);
    letters(&mut d, "w");
    for _ in 0..4 {
        d.press(0x2A);
    }
    letters(&mut d, "disk");
    d.press(ENTER);
    shows(&mut d, " Disk");
    letters(&mut d, "l");
    shows(&mut d, "For which system is disk.img?");
    picture(&d, "get-system");
    d.press(ESCAPE);
    shows(&mut d, "Nothing was loaded");
    letters(&mut d, "q");
    until(&mut d, "over", |d| !d.shell.is_busy());
    assert!(!d.world.has("/games/mac/disk.img") && !d.world.has("/games/pc/disk.img"));
}

const MINE: &str = "/home/apps/flash/load";

/// An app hands this file over, as the kernel has it.
fn hands(d: &mut Desk, name: &str, from: &str) -> Waiting {
    let path = format!("{MINE}/{name}");
    let (gift, waiting) = Gift::new("Flash".into(), path.clone(), from.into());
    d.world.door().gift = Some(gift);
    assert!(d.shell.take_gift(&path), "nobody asks");
    until(d, "question", |d| d.last().contains("Shall Flyback put it where files like it are?"));
    waiting
}

/// So long nothing counts that is pressed.
fn wait(d: &mut Desk) {
    (0..800).for_each(|_| d.turn());
}

fn over(d: &mut Desk) {
    until(d, "over", |d| !d.shell.is_busy());
}

#[test]
fn an_app_hands_files_over() {
    let (mut d, asked) = web(80);
    let kept = |path: &str, started| Some(Given::Kept { path: path.into(), started });
    d.world.put(&format!("{MINE}/Elite.d64"), Kind::Game, b"DISK");
    let waiting = hands(&mut d, "Elite.d64", "example.org");
    assert!(d.last().contains("Flash has loaded Elite.d64, it says from \"example.org\"."), "{}", d.last());
    // Somebody was still typing for the app.
    d.press(ENTER);
    assert!(waiting.poll().is_none() && d.shell.is_busy());
    assert!(d.world.has(&format!("{MINE}/Elite.d64")) && !d.world.has("/games/c64/Elite.d64"), "nothing without a yes");
    wait(&mut d);
    d.press(ENTER);
    until(&mut d, "a start", |d| !d.world.started.is_empty());
    assert_eq!((d.world.started.clone(), waiting.poll()), (vec!["/games/c64/Elite.d64".to_string()], kept("/games/c64/Elite.d64", true)));
    assert_eq!((d.world.data("/games/c64/Elite.d64"), d.world.has(&format!("{MINE}/Elite.d64"))), ("DISK".into(), false));
    d.world.freeze();
    over(&mut d);

    // The same name again: the one that is there stays, and so does this one.
    d.world.put(&format!("{MINE}/Elite.d64"), Kind::File, b"OTHER");
    let waiting = hands(&mut d, "Elite.d64", "");
    assert!(d.last().contains("has loaded Elite.d64. Shall"), "{}", d.last());
    wait(&mut d);
    letters(&mut d, "y");
    until(&mut d, "question", |d| d.last().contains("Replace it?"));
    d.shell.text("k");
    over(&mut d);
    assert!(matches!(waiting.poll(), Some(Given::No(_))));
    assert_eq!((d.world.data("/games/c64/Elite.d64"), d.world.data(&format!("{MINE}/Elite.d64"))), ("DISK".into(), "OTHER".into()));
    // Yes, but not now; it takes the place of the other one.
    let waiting = hands(&mut d, "Elite.d64", "");
    wait(&mut d);
    d.press(RIGHT);
    d.press(ENTER);
    until(&mut d, "question", |d| d.last().contains("Replace it?"));
    d.shell.text("r");
    over(&mut d);
    assert_eq!((waiting.poll(), d.world.started.len()), (kept("/games/c64/Elite.d64", false), 1));
    assert_eq!((d.world.data("/games/c64/Elite.d64"), d.world.has(&format!("{MINE}/Elite.d64"))), ("OTHER".into(), false));
    assert!(asked.lock().unwrap().is_empty(), "it went into the network");
}

#[test]
fn what_an_app_hands_over_may_be_anything() {
    let (mut d, _) = web(80);
    let yes = |d: &mut Desk| {
        wait(d);
        d.press(RIGHT);
        d.press(ENTER);
    };
    // One that nobody knows, and one that ends in the middle.
    d.world.put(&format!("{MINE}/a.qqq"), Kind::File, b"?");
    let waiting = hands(&mut d, "a.qqq", "");
    yes(&mut d);
    over(&mut d);
    assert!(matches!(waiting.poll(), Some(Given::No(why)) if why.contains("doesn't know what to do with a.qqq")));
    d.world.put(&format!("{MINE}/a.zip"), Kind::File, &disks()[..100]);
    let waiting = hands(&mut d, "a.zip", "");
    yes(&mut d);
    over(&mut d);
    assert!(matches!(waiting.poll(), Some(Given::No(_))) && d.world.has(&format!("{MINE}/a.zip")));
    // A whole one is unpacked as always, and gone afterwards.
    d.world.put(&format!("{MINE}/two.zip"), Kind::File, &disks());
    let waiting = hands(&mut d, "two.zip", "");
    yes(&mut d);
    over(&mut d);
    assert_eq!(waiting.poll(), Some(Given::Kept { path: "/games/c64/two".into(), started: false }));
    assert!(d.world.has("/games/c64/two/A side.d64") && !d.world.has(&format!("{MINE}/two.zip")));
    // Two systems have such files: it is asked for.
    d.world.put(&format!("{MINE}/disk.img"), Kind::File, b"disk");
    let waiting = hands(&mut d, "disk.img", "");
    yes(&mut d);
    until(&mut d, "question", |d| d.last().contains("For which system is disk.img?"));
    wait(&mut d);
    d.press(ENTER);
    over(&mut d);
    assert!(matches!(waiting.poll(), Some(Given::Kept { started: false, .. })), "{}", d.last());
    // What is stopped is a no, and a long name is shortened.
    let long = format!("{}.d64", "x".repeat(200));
    d.world.put(&format!("{MINE}/{long}"), Kind::File, b"DISK");
    let waiting = hands(&mut d, &long, "");
    assert!(!d.last().contains(&"x".repeat(81)), "{}", d.last());
    for (key, down) in [(0xE0, true), (6, true), (6, false), (0xE0, false)] {
        d.shell.key(key, down);
    }
    over(&mut d);
    assert!(matches!(waiting.poll(), Some(Given::No(_))));
    // Somebody may type it, too, and gets nowhere where nobody has business.
    d.world.put("/home/b.d64", Kind::File, b"DISK");
    run(&mut d, "get -g b.d64 | cat");
    assert!(d.world.has("/games/c64/b.d64") && !d.world.has("/home/b.d64"), "{}", d.last());
    d.world.put("/system/ssh/key.d64", Kind::File, b"KEY");
    assert!(run(&mut d, "get -g /system/ssh/key.d64").contains("no business there"), "{}", d.last());
    assert!(d.world.has("/system/ssh/key.d64"));
}

fn is_said(d: &Desk, words: &str) -> bool {
    d.shell.transcript().blocks.iter().rev().take(3).any(|b| common::parts(&b.parts, 200).contains(words))
}

/// Back in the app before the question was there, or without an answer: it waits in the shell, and for the app it is over at some time.
#[test]
fn a_question_that_nobody_answers() {
    let (mut d, _) = web(80);
    // It stands for the app here.
    d.world.put("/games/c64/Other.d64", Kind::Game, b"");
    d.world.put(&format!("{MINE}/Elite.d64"), Kind::Game, b"DISK");
    let give = |d: &mut Desk| {
        let path = format!("{MINE}/Elite.d64");
        let (gift, waiting) = Gift::new("Flash".into(), path.clone(), "example.org".into());
        d.world.door().gift = Some(gift);
        assert!(d.shell.take_gift(&path));
        waiting
    };
    let asks = |d: &Desk| d.shell.question().is_some_and(|q| q.contains("Flash has loaded Elite.d64") && q.ends_with("<Yes, and start it> <Yes> <No>"));
    d.run("run /games/c64/Other.d64");
    let ms = |d: &mut Desk, n: usize| (0..n).for_each(|_| d.turn());
    // As the kernel does it: the line first, then the app stands still, and the shell would go on with it.
    let waiting = give(&mut d);
    d.world.freeze();
    while d.shell.transcript().focus.is_none() {
        d.turn();
    }
    assert!(!asks(&d), "too late for this test");
    // What is pressed before the question comes was meant for the app, and doesn't lead back to it.
    d.shell.key(ENTER, true);
    d.shell.key(ENTER, false);
    d.shell.button(flyback_shell::Button::Ok, true);
    d.shell.button(flyback_shell::Button::Ok, false);
    until(&mut d, "question", asks);
    assert!(d.world.guest.as_ref().is_some_and(|g| g.frozen), "back in the app");
    // In front again: nothing goes on here, and the question is there afterwards.
    d.world.guest.as_mut().unwrap().frozen = false;
    ms(&mut d, 3000);
    d.world.freeze();
    ms(&mut d, 1000);
    assert!(asks(&d) && waiting.poll().is_none());
    // The app has heard that nobody answers.
    d.world.guest.as_mut().unwrap().frozen = false;
    ms(&mut d, 100);
    drop(waiting);
    d.world.freeze();
    over(&mut d);
    assert!(d.shell.question().is_none() && is_said(&d, "Flash doesn't wait for an answer any more: Elite.d64 stays there"), "{}", d.last());
    assert!(d.world.has(&format!("{MINE}/Elite.d64")) && !d.world.has("/games/c64/Elite.d64"));

    // The same in the middle of it, where a file with this name is there already.
    d.world.put("/games/c64/Elite.d64", Kind::Game, b"OLD");
    let waiting = give(&mut d);
    until(&mut d, "question", asks);
    wait(&mut d);
    letters(&mut d, "y");
    until(&mut d, "question", |d| d.last().contains("Replace it?"));
    drop(waiting);
    d.shell.text("r");
    over(&mut d);
    assert!(is_said(&d, "Flash doesn't wait for an answer any more"), "{}", d.last());
    assert_eq!((d.world.data("/games/c64/Elite.d64"), d.world.data(&format!("{MINE}/Elite.d64"))), ("OLD".into(), "DISK".into()));
}
