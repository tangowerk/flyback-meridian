//! `finger`, `whois` and `tftp` against made-up servers.
#![allow(dead_code)]
mod common;
#[path = "common/classics.rs"]
mod classics;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, desk, run, until};

#[test]
fn one_line_one_answer() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let port = servers.port("finger");
    let e = run(&mut d, &format!("finger kim@192.168.7.9:{port}"));
    assert!(e.contains("Login: kim\nName: Kim Example\nPlan:   none"), "{e}");
    assert!(run(&mut d, &format!("finger -l @192.168.7.9:{port} | cat")).contains("Login: /W\n"));
    assert!(run(&mut d, &format!("finger ever@192.168.7.9:{port} | tail -n 1")).contains("this is enough"));
    assert!(run(&mut d, "finger kim").contains("at which computer?"));
    let e = run(&mut d, &format!("whois -h 192.168.7.9:{} example.org", servers.port("whois")));
    assert!(e.contains("domain: example.org") && !e.contains("% 192"), "{e}");
    assert!(run(&mut d, "whois").contains("which name?"));
}

#[test]
fn files_in_packets() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let there = format!("192.168.7.9:{}", servers.port("tftp"));
    for (name, size) in [("boot.bin", 200_000), ("even.bin", 4096), ("empty", 0), ("old/boot.bin", 200_000), ("lossy/even.bin", 4096)] {
        let e = run(&mut d, &format!("tftp {there} get {name} here"));
        assert_eq!(d.world.nodes["/home/here"].data.len(), size, "{name}: {e}");
        assert!((0..size).all(|i| d.world.nodes["/home/here"].data[i] == ((i * i) >> 9) as u8), "{name}");
        d.run("rm -f here");
    }
    // There and back, with a size that ends with a packet.
    run(&mut d, &format!("tftp {there} get even.bin"));
    for kind in ["", "old/", "lossy/"] {
        run(&mut d, &format!("tftp {there} put even.bin {kind}mine"));
        run(&mut d, &format!("tftp {there} get mine back"));
        assert!(d.world.nodes["/home/back"].data == d.world.nodes["/home/even.bin"].data, "{kind}");
        d.run("rm -f back");
    }
    // Asks before it replaces one, and leaves it if nothing came.
    d.shell.text(&format!("tftp {there} get boot.bin even.bin\n"));
    until(&mut d, "question", |d| d.last().contains("Replace it?"));
    d.shell.text("k");
    until(&mut d, "the end", |d| !d.shell.is_busy());
    let e = run(&mut d, &format!("tftp {there} get nothing"));
    assert!(e.contains("not here") && !d.world.has("/home/nothing"), "{e}");
    assert_eq!(d.world.nodes["/home/even.bin"].data.len(), 4096);
    let e = run(&mut d, "tftp 192.168.7.9:9 get nothing");
    assert!(e.contains("no answer"), "{e}");
    assert!(run(&mut d, "tftp nas").contains("get|put"));
}
