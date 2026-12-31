//! `curl` and `wget` against a server that behaves in all the ways there are, over real sockets of this computer.
mod common;
#[path = "common/sockets.rs"]
mod sockets;

use common::{Desk, Fake};
use luneo_beam_home::Kind;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

fn large() -> Vec<u8> {
    (0..3_000_000u32).map(|i| (i.wrapping_mul(i) >> 9) as u8).collect()
}

/// Port of a server, and all that it was asked.
fn server() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let all = asked.clone();
    thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let all = all.clone();
            thread::spawn(move || {
                let _ = answer(socket, port, &all);
            });
        }
    });
    (port, asked)
}

fn answer(mut socket: TcpStream, port: u16, all: &Mutex<Vec<String>>) -> std::io::Result<()> {
    let (mut data, mut some) = (Vec::new(), [0; 4096]);
    let whole = |data: &[u8]| {
        let text = String::from_utf8_lossy(data).into_owned();
        let (head, body) = text.split_once("\r\n\r\n")?;
        let len = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().unwrap());
        (body.len() >= len).then_some(text)
    };
    let text = loop {
        let n = socket.read(&mut some)?;
        if n == 0 {
            return Ok(());
        }
        data.extend(&some[..n]);
        if let Some(text) = whole(&data) {
            break text;
        }
    };
    all.lock().unwrap().push(text.clone());
    let path = text.split(' ').nth(1).unwrap().to_string();
    let to = |status: &str, place: &str| format!("HTTP/1.1 {status} Elsewhere\r\nLocation: {place}\r\nContent-Length: 5\r\n\r\nmoved");
    let out = match path.as_str() {
        "/hello.txt" => b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nX-Kind: good\r\n\r\nhello\n".to_vec(),
        "/large.bin" => [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", large().len()).into_bytes(), large()].concat(),
        "/chunked" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\none\n\r\n4\r\ntwo\n\r\n0\r\n\r\n".to_vec(),
        "/open" => b"HTTP/1.0 200 OK\r\n\r\nuntil the end\n".to_vec(),
        "/none" => b"HTTP/1.1 404 Not Found\r\nContent-Length: 5\r\n\r\nnone\n".to_vec(),
        "/short" => b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort".to_vec(),
        "/silent" => vec![],
        "/rubbish" => b"\0\x01\x02\x03\x04\x05\x06".to_vec(),
        "/slow" => {
            thread::sleep(Duration::from_secs(20));
            vec![]
        }
        "/moved" => to("302", "hello.txt").into(),
        "/form" => to("303", "/hello.txt").into(),
        "/again" => to("307", "/hello.txt").into(),
        "/circle" => to("301", "/circle").into(),
        "/bad" => to("301", "https://192.168.7.60/x").into(),
        "/secure" => to("307", &format!("https://192.168.7.9:{port}/hello.txt")).into(),
        "/plain" => to("307", &format!("http://192.168.7.9:{port}/hello.txt")).into(),
        "/home" => to("302", &format!("http://192.168.7.1:{port}/hello.txt")).into(),
        "/away" => to("302", &format!("http://9.9.9.9:{port}/hello.txt")).into(),
        _ => b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n?".to_vec(),
    };
    socket.write_all(&out)
}

fn desk() -> Desk {
    let mut world = Fake::new();
    world.net = Box::new(sockets::Sockets::default());
    Desk::new(world, "/home", 80)
}

/// A server takes its time, so quiet turns say nothing.
fn run(d: &mut Desk, line: &str) -> String {
    d.shell.text(line);
    d.shell.text("\n");
    for _ in 0..400_000 {
        d.turn();
        if !d.shell.is_busy() {
            d.settle();
            return d.last();
        }
    }
    panic!("{line}: never ends");
}

#[test]
fn into_the_pipe() {
    let ((port, asked), mut d) = (server(), desk());
    let at = format!("http://192.168.7.9:{port}");
    assert_eq!(run(&mut d, &format!("curl {at}/hello.txt")), "hello");
    let said = asked.lock().unwrap().pop().unwrap();
    assert!(said.starts_with(&format!("GET /hello.txt HTTP/1.1\r\nHost: 192.168.7.9:{port}\r\nUser-Agent: luneo-beam/")) && said.ends_with("Connection: close\r\n\r\n"), "{said}");
    assert_eq!(run(&mut d, &format!("curl -s 192.168.7.9:{port}/chunked | tail 1")), "two");
    assert_eq!(run(&mut d, &format!("curl -s {at}/open {at}/hello.txt")), "until the end\nhello");
    assert_eq!(run(&mut d, &format!("curl -s {at}/large.bin | wc -c")), "3000000");
    assert_eq!(run(&mut d, &format!("curl -s {at}/large.bin | head -c 10 | wc -c")), "10");
    assert_eq!(run(&mut d, &format!("curl -sI {at}/hello.txt | grep -i kind")), "x-kind: good");
    assert!(asked.lock().unwrap().pop().unwrap().starts_with("HEAD "));
    assert!(run(&mut d, &format!("curl -i {at}/hello.txt")).ends_with("\nhello"));
    assert_eq!(run(&mut d, &format!("wget -qO- {at}/hello.txt")), "hello");
    assert_eq!(run(&mut d, &format!("printf 'hello.txt\\nopen\\n' | while read f; do curl -s {at}/$f; done")), "hello\nuntil the end");
}

#[test]
fn into_files() {
    let ((port, _), mut d) = (server(), desk());
    let at = format!("http://192.168.7.9:{port}");
    assert_eq!(run(&mut d, &format!("curl -O {at}/large.bin")), "large.bin, 2.8M");
    assert!(d.world.nodes["/home/large.bin"].data == large());
    assert_eq!(run(&mut d, &format!("mkdir in; wget -q -P in {at}/hello.txt; curl -so in/b {at}/moved; curl -sLo in/c {at}/moved; cat in/hello.txt in/b in/c")), "hello\nmovedhello");
    run(&mut d, &format!("wget '{at}/?x=1'"));
    assert_eq!(d.world.data("/home/index.html"), "?");
    // What was there stays if the new one isn't whole, or if the server says no.
    d.world.put("/home/old", Kind::File, b"old");
    for (line, said) in [
        ("curl -o old AT/short", "curl: the server has hung up, and the end is missing\n18"),
        ("curl -s -o old AT/short", "18"),
        ("curl -s AT/short > old", "curl: the server has hung up, and the end is missing\n18"),
        ("curl -fo old AT/none", "curl: the server says 404: there is no such thing\n22"),
        ("wget -O old AT/none", "wget: the server says 404: there is no such thing\n8"),
        ("curl -O AT/", "curl: AT/: there is no name for a file in it. -o says one\n23"),
        ("curl -O AT/a:b", "curl: a:b: no file here can have this name. -o says another one\n23"),
    ] {
        // Nobody is asked in a script.
        d.world.put("/home/t.sh", Kind::File, format!("{}\necho $?\n", line.replace("AT", &at)).as_bytes());
        assert_eq!(run(&mut d, "/home/t.sh"), said.replace("AT", &at), "{line}");
        assert_eq!(d.world.data("/home/old"), "old", "{line}");
    }
    assert!(!d.world.nodes.keys().any(|k| k.ends_with('~')));
    d.world.room = 1 << 20;
    assert_eq!(run(&mut d, &format!("curl -o big {at}/large.bin; echo $?")), "curl: ~/big: the card is full\n23");
    assert!(!d.world.has("/home/big"));
}

#[test]
fn what_goes_wrong() {
    let ((port, _), mut d) = (server(), desk());
    let at = format!("http://192.168.7.9:{port}");
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    for (line, said) in [
        ("curl AT/none", "none\n0"),
        ("curl -f AT/none", "curl: the server says 404: there is no such thing\n22"),
        ("curl -sf AT/none", "22"),
        ("curl -sSf AT/none", "curl: the server says 404: there is no such thing\n22"),
        ("curl AT/silent", "curl: the server has hung up without an answer\n52"),
        ("curl AT/rubbish", "curl: the server sends rubbish\n1"),
        ("curl -m 2 AT/slow", "curl: it took too long\n28"),
        ("curl https://192.168.7.60/x", "curl: 192.168.7.60: its certificate has expired\n60"),
        ("curl https://192.168.7.35:8443/x", "curl: 192.168.7.35:8443: no https: https.app is missing\n35"),
        ("wget https://192.168.7.60/x", "wget: 192.168.7.60: its certificate has expired\n5"),
        ("curl -L AT/bad", "curl: 192.168.7.60: its certificate has expired\n60"),
        ("curl gopher://far.example/x", "curl: gopher://far.example/x: only addresses with http can be reached\n3"),
        ("curl ftp://far.example/x", "curl: far.example: the network has named no server for names\n6"),
        ("wget -q ftp://far.example/x", "wget: far.example: the network has named no server for names\n4"),
        ("curl -s far.example/x", "6"),
        ("curl", "curl: which address? Use: curl [-o file | -O] [-s] [-L] [-I] [-f] [-d data] [-H line] address ...\n2"),
        ("curl -H 'a b' AT/hello.txt", "curl: -H a b: isn't like \"Name: value\"\n1"),
        ("curl -L AT/circle", "curl: the server leads in circles\n47"),
        ("curl AT/none gopher://x AT/hello.txt", "none\nhello\ncurl: gopher://x: only addresses with http can be reached\n3"),
    ] {
        assert_eq!(run(&mut d, &format!("{}; echo $?", line.replace("AT", &at))), said, "{line}");
    }
    assert_eq!(run(&mut d, &format!("curl 192.168.7.9:{closed}; echo $?")), format!("curl: 192.168.7.9:{closed}: nobody listens there\n7"));
}

#[test]
fn what_is_sent() {
    let ((port, asked), mut d) = (server(), desk());
    let at = format!("http://192.168.7.9:{port}");
    let last = || asked.lock().unwrap().pop().unwrap();
    run(&mut d, &format!("curl -d a=1 -d b=2 {at}/x"));
    let said = last();
    assert!(said.starts_with("POST /x ") && said.contains("Content-Type: application/x-www-form-urlencoded\r\nContent-Length: 7\r\n") && said.ends_with("\r\n\r\na=1&b=2"), "{said}");
    run(&mut d, &format!("echo '{{\"a\": 1}}' | curl -X PUT -H 'content-type: application/json' -H 'Accept:' -d @- {at}/x"));
    let said = last();
    assert!(said.starts_with("PUT /x ") && said.contains("content-type: application/json\r\n") && !said.contains("Accept") && !said.contains("x-www") && said.ends_with("{\"a\": 1}"), "{said}");
    d.world.put("/home/long", Kind::File, &[b'x'; 200_000]);
    run(&mut d, &format!("curl -d @long {at}/x"));
    assert_eq!(last().len() - last_head(200_000, port), 200_000);
    // A form goes only once, unless the server wants it again.
    assert_eq!(run(&mut d, &format!("curl -Ld a=1 {at}/form")), "hello");
    assert!(last().starts_with("GET /hello.txt ") && last().starts_with("POST /form "));
    run(&mut d, &format!("curl -Ld a=1 {at}/again"));
    assert!(last().ends_with("\r\n\r\na=1") && last().ends_with("\r\n\r\na=1"));
    // No line can bring another one along.
    d.world.put("/home/t.sh", Kind::File, format!("x=$(printf 'a: b\\nEvil: c')\ncurl -H \"$x\" {at}/x\n").as_bytes());
    assert!(run(&mut d, "/home/t.sh").starts_with("curl: -H "));
    assert!(asked.lock().unwrap().is_empty());
}

/// The line is another one, and all else as without: also a server that leads from the one to the other, where secrets stay behind.
#[test]
fn with_tls() {
    let (port, asked) = server();
    let (mut world, net) = (Fake::new(), sockets::Sockets::default());
    let names = net.secure.clone();
    world.net = Box::new(net);
    let mut d = Desk::new(world, "/home", 80);
    let at = format!("https://192.168.7.9:{port}");
    assert_eq!(run(&mut d, &format!("curl {at}/hello.txt")), "hello");
    assert_eq!(run(&mut d, &format!("curl -s {at}/large.bin | wc -c")), "3000000");
    assert_eq!(run(&mut d, &format!("wget -qO- {at}/open")), "until the end");
    assert_eq!(names.lock().unwrap().split_off(0), ["192.168.7.9"; 3]);
    asked.lock().unwrap().clear();
    for (from, to) in [(at.as_str(), "plain"), (&at.replace("https", "http"), "secure")] {
        assert_eq!(run(&mut d, &format!("curl -L -H 'Cookie: x' {from}/{to}")), "hello");
        assert_eq!(names.lock().unwrap().split_off(0).len(), 1, "{to}");
        let said = asked.lock().unwrap().split_off(0);
        assert!(said.len() == 2 && said[0].contains("Cookie: x") && !said[1].contains("Cookie"), "{said:?}");
    }
}

fn last_head(len: usize, port: u16) -> usize {
    format!("POST /x HTTP/1.1\r\nHost: 192.168.7.9:{port}\r\nUser-Agent: luneo-beam/{}\r\nAccept: */*\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n", env!("CARGO_PKG_VERSION")).len()
}

/// Whoever types an address at home gets it. A server out there can't lead there, and secrets stay with the one they were for.
#[test]
fn nobody_is_led_home() {
    let ((port, asked), mut d) = (server(), desk());
    let last = || asked.lock().unwrap().pop().unwrap();
    assert_eq!(run(&mut d, &format!("curl -L 192.168.7.9:{port}/home")), "hello");
    assert_eq!(run(&mut d, &format!("curl -L -H 'Cookie: x' -H 'X-Mine: y' 192.168.7.9:{port}/away")), "hello");
    assert!(!last().contains("Cookie") && last().contains("Cookie: x\r\nX-Mine: y"));
    asked.lock().unwrap().clear();
    let said = run(&mut d, &format!("curl -L 8.8.4.4:{port}/home; echo $?"));
    assert!(said.contains("leads to http://192.168.7.1") && said.ends_with("\n7") && asked.lock().unwrap().len() == 1, "{said}");
    assert_eq!(run(&mut d, &format!("curl 8.8.4.4:{port}/hello.txt")), "hello");
}
