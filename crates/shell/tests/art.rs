//! `art`: our own drawings, files of others, and what comes from the network.
mod common;
#[path = "common/classics.rs"]
#[allow(dead_code)]
mod classics;
#[path = "common/sockets.rs"]
#[allow(dead_code)]
mod sockets;

use classics::picture;
use common::{Desk, Fake};
use flyback_home::{Cells, Fault, Ipv4Addr, Kind, LineId, Link, Net, News, Part, Reply, SocketAddrV4, Stage, Way};
use std::{collections::VecDeque, io::{Read, Write}, net::TcpListener, sync::{Arc, Mutex}, thread};

const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 1);

/// The network of this computer, where the museum is at one of its ports, and every name is out there.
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
        self.sockets.open(match way {
            Way::Tls { to, host } => Way::Tls { to: SocketAddrV4::new(*to.ip(), if to.port() == 443 { self.port } else { to.port() }), host },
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

/// Left half white, right half red, 24 bits.
fn bmp(width: usize, height: usize) -> Vec<u8> {
    let line = (width * 3).next_multiple_of(4);
    let mut all = b"BM".to_vec();
    let mut put = |n: usize, bytes: usize| all.extend(&n.to_le_bytes()[..bytes]);
    for (n, bytes) in [(54 + line * height, 4), (0, 4), (54, 4), (40, 4), (width, 4), (height, 4), (1, 2), (24, 2), (0, 4), (0, 4), (0, 4), (0, 4), (0, 4), (0, 4)] {
        put(n, bytes);
    }
    for _ in 0..height {
        let mut row: Vec<u8> = (0..width).flat_map(|x| if x < width / 2 { [255; 3] } else { [0, 0, 255] }).collect();
        row.resize(line, 0);
        all.extend(row);
    }
    all
}

/// How it answers: how many paintings there are, and what it says about each.
fn museum(total: usize, licence: &'static str) -> (Desk, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard: Arc<Mutex<Vec<String>>> = asked.clone();
    thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            let (mut data, mut some) = (Vec::new(), [0; 4096]);
            while !data.ends_with(b"\r\n\r\n") {
                match socket.read(&mut some) {
                    Ok(n @ 1..) => data.extend(&some[..n]),
                    _ => break,
                }
            }
            let text = String::from_utf8_lossy(&data).into_owned();
            let path = text.split(' ').nth(1).unwrap_or("").to_string();
            heard.lock().unwrap().push(text);
            let body = match path.rsplit_once("&skip=").map(|p| p.1.parse::<usize>().unwrap()) {
                Some(n) if n < total => format!(r#"{{"info":{{"total":{total}}},"data":[{{"share_license_status":"{licence}","title":"Number {n}","creation_date":"1889","url":"https://clevelandart.org/art/1.{n}",
                    "images":{{"web":{{"url":"https://openaccess-cdn.clevelandart.org/1.{n}/1.{n}_web.jpg"}}}},"creators":[{{"description":"Kim Example (nowhere, 1850–1900)","qualifier":null}}]}}]}}"#).into_bytes(),
                Some(_) => format!(r#"{{"info":{{"total":{total}}},"data":[]}}"#).into_bytes(),
                None => bmp(400, 300),
            };
            let _ = socket.write_all(&[format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes(), body].concat());
        }
    });
    let mut world = Fake::new();
    world.net = Box::new(Out { sockets: sockets::Sockets::default(), port, names: VecDeque::new() });
    (Desk::new(world, "/home", 80), asked)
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

/// The picture of the last command, and its lines.
fn shown(d: &Desk) -> (Arc<Cells>, Vec<String>) {
    let cells = d.shell.transcript().blocks.last().unwrap().parts.iter().find_map(|p| if let Part::Cells(c) = p { Some(c.clone()) } else { None }).expect("no picture");
    let lines = cells.cells.chunks(cells.columns).map(|r| r.iter().map(|c| c.letter).collect::<String>().trim_end().to_string()).collect();
    (cells, lines)
}

#[test]
fn of_the_day() {
    let (mut d, asked) = museum(922, "CC0");
    let first = run(&mut d, "art -d");
    assert!(first.contains("Number ") && first.contains("Kim Example (nowhere, 1850–1900), 1889") && first.contains("The Cleveland Museum of Art, CC0: clevelandart.org/art/1."), "{first}");
    let (cells, lines) = shown(&d);
    assert!((cells.columns, cells.rows, cells.open) == (80, 18, false) && lines[5].contains("##") && cells.colours.len() > 2, "{lines:?}");
    // The same one all day, and in a pipe its letters.
    let piped = run(&mut d, "art -d | cat");
    assert!(piped.contains("####") && piped.ends_with(first.lines().last().unwrap()), "{piped}");
    let said = std::mem::take(&mut *asked.lock().unwrap());
    let places: Vec<&str> = said.iter().map(|s| s.lines().next().unwrap()).collect();
    assert!(said.len() == 4 && places[0] == places[2] && places[0].contains("cc0=1"), "{places:?}");
    // It hears what is wanted, and nothing about who wants it.
    for s in &said {
        let names: Vec<&str> = s.lines().skip(1).filter_map(|l| l.split_once(':')).map(|l| l.0).collect();
        assert_eq!(names, ["Host", "User-Agent", "Accept", "Connection"], "{s}");
        assert!(s.contains("User-Agent: flyback/"));
    }
    // Another one by chance.
    run(&mut d, "art");
    assert_ne!(asked.lock().unwrap()[0].lines().next(), Some(places[0]));
}

#[test]
fn a_museum_with_nothing_for_us() {
    // Fewer than there were: it is asked again, for one of those.
    let (mut d, asked) = museum(3, "CC0");
    assert!(run(&mut d, "art").contains("Number "), "{}", d.last());
    assert!(asked.lock().unwrap().len() <= 3);
    // Nothing free: never a picture of it, and one of our own.
    for (total, licence) in [(922, "Copyrighted"), (0, "CC0")] {
        let (mut d, asked) = museum(total, licence);
        let said = run(&mut d, "art");
        assert!(said.contains("Drawn for Flyback") && said.contains("as the museum can't be asked: it has nothing for today"), "{said}");
        assert!(asked.lock().unwrap().iter().all(|a| a.contains("&skip=")) && shown(&d).1.len() > 10);
    }
    // No network at all.
    let mut d = Desk::new(Fake::new(), "/home", 40);
    let said = d.run("art; echo $?");
    assert!(said.contains("Drawn for Flyback") && said.ends_with("\n0"), "{said}");
    assert!(shown(&d).0.columns == 40);
    assert!(!d.run("art -o").contains("museum"));
}

#[test]
fn in_a_script() {
    // Nobody may be there to be asked, but the colours can be seen: with the start, and later.
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.put("/home/autoexec.sh", Kind::File, b"art -o\n");
    d.shell.startup("/home/autoexec.sh");
    for _ in 0..10_000 {
        d.turn();
    }
    assert!(!d.shell.is_in_startup() && shown(&d).0.colours.len() > 2);
    d.run("sh autoexec.sh");
    assert!(shown(&d).0.colours.len() > 2);
    let is_plain = |d: &Desk| d.shell.transcript().blocks.last().unwrap().parts.iter().all(|p| !matches!(p, Part::Cells(_)));
    d.world.put("/home/more.sh", Kind::File, b"x=$(art -o); echo \"$x\"; art -o | cat\n");
    assert!(d.run("sh more.sh").contains("Drawn for Flyback") && is_plain(&d));
}

#[test]
fn files() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.put("/home/x.bmp", Kind::File, &bmp(400, 300));
    d.world.put("/home/small.bmp", Kind::File, &bmp(2, 1));
    d.world.put("/home/cut.bmp", Kind::File, &bmp(400, 300)[..2000]);
    d.run("art x.bmp");
    let (cells, lines) = shown(&d);
    // 4:3, in letters that are higher than wide, in the middle.
    assert_eq!((cells.rows, lines[9].trim_start().chars().next()), (18, Some('#')));
    let filled = cells.cells[..80].iter().filter(|c| c.paper > 0).count();
    assert!((54..=60).contains(&filled), "{filled}");
    assert!(d.run("cat x.bmp | art -p").contains("####"));
    d.run("art small.bmp");
    assert!(d.run("art cut.bmp").contains("damaged"), "{}", d.last());
    assert_eq!(d.run("mkdir f; art nowhere.png; art f"), "art: ~/nowhere.png: not found\nart: ~/f: is a folder");
    // Drawings: of a PC with who has made it, and of today.
    let mut ansi = b"\x1b[1;31m\xDB\xDB\x1b[0m two\n \x1b[44mthree\x1b[0m\r\n\x1a".to_vec();
    let mut sauce = [b' '; 128];
    sauce[..7].copy_from_slice(b"SAUCE00");
    sauce[7..12].copy_from_slice(b"Boxes");
    sauce[42..45].copy_from_slice(b"Kim");
    sauce[90..].fill(0);
    (sauce[94], sauce[96]) = (1, 40);
    ansi.extend(sauce);
    d.world.put("/home/a.ans", Kind::File, &ansi);
    assert!(d.run("art a.ans").ends_with("\nBoxes\nby Kim"), "{}", d.last());
    let (cells, lines) = shown(&d);
    let left = (80 - 6) / 2;
    assert_eq!(lines, [format!("{}██ two", " ".repeat(left)), format!("{} three", " ".repeat(left))]);
    assert_eq!((cells.colour(cells.cells[left].ink), cells.colour(cells.cells[80 + left + 1].paper)), (0xFF5555, 0x0000AA));
    d.world.put("/home/b.txt", Kind::File, "┌─┐\n└─┘\n".as_bytes());
    assert_eq!(d.run("art b.txt | cat"), "┌─┐\n└─┘");
    d.world.put("/home/long.txt", Kind::File, "line\n".repeat(300).as_bytes());
    assert!(d.run("art long.txt").contains("Its first 100 lines"), "{}", d.last());
    for (name, data) in [("empty", &b""[..]), ("zero", b"\0\0\0"), ("spaces", b"   \n  \n")] {
        d.world.put(&format!("/home/{name}"), Kind::File, data);
        assert!(d.run(&format!("art {name}")).starts_with("art: "), "{name}: {}", d.last());
    }
    assert!(d.run("art a b").contains("Use: art") && d.run("art -d x.bmp").contains("Use: art"), "{}", d.last());
}

/// To look at: PICTURES=folder ART=folder with some.jpg cargo test --test art -- --ignored
#[test]
#[ignore]
fn look_at_it() {
    for columns in [80, 40] {
        for file in std::env::var("ART").iter().flat_map(|f| std::fs::read_dir(f).unwrap()).flatten().filter(|f| f.path().extension().is_some_and(|e| e == "jpg")) {
            let mut d = Desk::new(Fake::new(), "/home", columns);
            d.world.put("/home/x.jpg", Kind::File, &std::fs::read(file.path()).unwrap());
            d.run("art x.jpg");
            picture(&d, &file.file_name().to_string_lossy());
        }
        for n in 0..7 {
            let mut d = Desk::new(Fake::new(), "/home", columns);
            (0..n * 7).for_each(|_| d.turn());
            d.run("art -o");
            picture(&d, &format!("own{n}"));
        }
    }
}
