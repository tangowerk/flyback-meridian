use luneo_beam_sftp::*;
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
};

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32 + 1).to_be_bytes()[..], &[kind], body].concat()
}

fn greeted() -> Client {
    let mut c = Client::default();
    let n = c.output().len();
    assert_eq!(c.output(), packet(1, &[0, 0, 0, 3]));
    c.sent(n);
    c.feed(&packet(2, &[0, 0, 0, 3]));
    assert_eq!(c.answer(), Ok(None));
    assert!(c.is_ready());
    c
}

#[test]
fn rubbish_is_an_error() {
    for bad in [&b"Welcome to this computer!\n"[..], &[0; 8], &[255; 8], &packet(2, &[0, 0, 0, 2]), &packet(101, &[0; 12]), &packet(2, &[])] {
        let mut c = Client::default();
        c.feed(bad);
        assert!(c.answer().is_err(), "{bad:?}");
    }
    // An answer that nobody asked for, one that comes twice, kinds that aren't there.
    let mut c = greeted();
    c.feed(&packet(101, &[0, 0, 0, 9, 0, 0, 0, 0]));
    assert!(c.answer().is_err());
    let mut c = greeted();
    let id = c.ask(Ask::Look("/x")).unwrap().to_be_bytes();
    let status = packet(101, &[&id[..], &[0; 4]].concat());
    c.feed(&[&status[..], &status].concat());
    assert_eq!(c.answer(), Ok(Some((1, Answer::Status(0, String::new())))));
    assert!(c.answer().is_err());
    let mut c = greeted();
    c.ask(Ask::Look("/x"));
    c.feed(&packet(77, &id));
    assert!(c.answer().is_err());
}

#[test]
fn numbers_that_lie() {
    let id = 1u32.to_be_bytes();
    let huge = [255u8; 4];
    for (kind, body) in [
        (104, [&id[..], &huge].concat()),
        (104, [&id[..], &[0, 0, 0, 1], &huge, b"x"].concat()),
        (103, [&id[..], &huge, b"x"].concat()),
        (102, [&id[..], &[0, 0, 1, 1], &[7; 257]].concat()),
        (105, [&id[..], &huge].concat()),
        (105, [&id[..], &[128, 0, 0, 0], &huge].concat()),
    ] {
        let mut c = greeted();
        c.ask(Ask::Look("/x"));
        c.feed(&packet(kind, &body));
        assert!(c.answer().is_err(), "{kind} {body:?}");
    }
}

/// Cut off or damaged anywhere: an error or silence, never a panic.
#[test]
fn damaged_ones() {
    let name = [&[0, 0, 0, 3][..], b"a.b", &[0, 0, 0, 1], b"l", &[0, 0, 0, 13], &[0; 8], &[0, 0, 0x81, 0xa4], &[0; 8]].concat();
    let good = packet(104, &[&1u32.to_be_bytes()[..], &2u32.to_be_bytes(), &name, &name].concat());
    for at in 0..good.len() {
        let mut c = greeted();
        c.ask(Ask::List(b"h"));
        c.feed(&good[..at]);
        assert_eq!(c.answer(), Ok(None));
        for bit in 0..8 {
            let mut bad = good.clone();
            bad[at] ^= 1 << bit;
            let mut c = greeted();
            c.ask(Ask::List(b"h"));
            c.feed(&bad);
            let _ = c.answer();
        }
    }
    let mut c = greeted();
    c.ask(Ask::List(b"h"));
    for b in good {
        assert_eq!(c.answer(), Ok(None));
        c.feed(&[b]);
    }
    let Ok(Some((1, Answer::Names(names)))) = c.answer() else { panic!() };
    assert!(names.len() == 2 && names[0].0 == b"a.b" && names[0].1.is_file() && !names[0].1.is_folder());
}

#[test]
fn not_too_many_at_once() {
    let mut c = greeted();
    assert!((0..MOST_ASKED).all(|_| c.ask(Ask::Look("/x")).is_some()));
    assert_eq!((c.ask(Ask::Look("/x")), c.open()), (None, MOST_ASKED));
}

/// OpenSSH's own server, which speaks through a pipe.
struct Real(Child, Client);

impl Real {
    fn ask(&mut self, ask: Ask) -> Answer {
        let id = self.1.ask(ask).unwrap();
        let out = self.1.output().to_vec();
        self.0.stdin.as_mut().unwrap().write_all(&out).unwrap();
        self.1.sent(out.len());
        loop {
            if let Some((n, answer)) = self.1.answer().unwrap() {
                assert_eq!(n, id);
                return answer;
            }
            let mut data = [0; 5000];
            let n = self.0.stdout.as_mut().unwrap().read(&mut data).unwrap();
            assert!(n > 0);
            self.1.feed(&data[..n]);
        }
    }

    fn handle(&mut self, ask: Ask) -> Vec<u8> {
        match self.ask(ask) {
            Answer::Handle(h) => h,
            other => panic!("{other:?}"),
        }
    }

    fn good(&mut self, ask: Ask) {
        let answer = self.ask(ask);
        assert!(matches!(answer, Answer::Status(0, _)), "{answer:?}");
    }
}

#[test]
fn with_the_real_one() {
    let Some(program) = ["/usr/lib/ssh/sftp-server", "/usr/lib/openssh/sftp-server"].into_iter().find(|p| std::path::Path::new(p).exists()) else { return };
    let folder = std::env::temp_dir().join(format!("sftp-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let at = |name: &str| folder.join(name).to_str().unwrap().to_string();
    let child = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut real = Real(child, Client::default());

    let data: Vec<u8> = (0..70_000u32).map(|i| ((i * 7) >> 3) as u8).collect();
    let h = real.handle(Ask::Create(&at("a")));
    for (i, piece) in data.chunks(PIECE).enumerate() {
        real.good(Ask::Write(&h, (i * PIECE) as u64, piece));
    }
    real.good(Ask::Close(&h));
    assert!(std::fs::read(at("a")).unwrap() == data);
    let Answer::About(about) = real.ask(Ask::Look(&at("a"))) else { panic!() };
    assert!(about.is_file() && about.size == Some(70_000) && about.time.is_some());

    let h = real.handle(Ask::Open(&at("a")));
    let mut all = Vec::new();
    loop {
        match real.ask(Ask::Read(&h, all.len() as u64, PIECE as u32)) {
            Answer::Data(data) => all.extend(data),
            Answer::Status(END, _) => break,
            other => panic!("{other:?}"),
        }
    }
    assert!(all == data);
    real.good(Ask::Close(&h));

    real.good(Ask::MakeFolder(&at("sub")));
    real.good(Ask::Rename(&at("a"), &at("sub/b")));
    let h = real.handle(Ask::OpenFolder(&at("sub")));
    let Answer::Names(mut names) = real.ask(Ask::List(&h)) else { panic!() };
    names.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(names.iter().map(|n| &n.0[..]).collect::<Vec<_>>(), [&b"."[..], b"..", b"b"]);
    assert!(names[0].1.is_folder() && names[2].1.is_file());
    assert!(matches!(real.ask(Ask::List(&h)), Answer::Status(END, _)));
    assert!(matches!(real.ask(Ask::Open(&at("none"))), Answer::Status(NOT_FOUND, _)));
    real.good(Ask::Remove(&at("sub/b")));
    let Answer::Names(names) = real.ask(Ask::Whole(".")) else { panic!() };
    assert!(names.len() == 1 && names[0].0.starts_with(b"/"));
    drop(real.0.stdin.take());
    real.0.wait().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}
