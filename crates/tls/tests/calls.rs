//! What is said over a connection arrives, whole and in any pieces, and nothing that is broken does.

mod common;

use common::{BOTH, NOW, Pair, ask, engine, server};
use luneo_beam_secure::{MOST_CALLS, PIECE, Stage, What, Why};
use ring::digest::{SHA256, digest};

#[test]
fn there_and_back() {
    let data: Vec<u8> = (0..200_000u32).map(|n| (n.wrapping_mul(0x9E37_79B9) >> 24) as u8).collect();
    for version in BOTH {
        for piece in [1, 100, 1500, PIECE] {
            let (mut engine, config) = (engine(), server("good", "leaf", &[version]));
            let mut pair = Pair::new(&mut engine, &config, 7, "a.example", NOW);
            assert_eq!(pair.stage, Stage::Open);
            pair.piece = piece;
            pair.say(&mut engine, NOW, b"GET / HTTP/1.1\r\n\r\n", false);
            pair.say(&mut engine, NOW, &data[..PIECE], false);
            assert!(pair.server_heard == [b"GET / HTTP/1.1\r\n\r\n", &data[..PIECE]].concat());
            let some = if piece == 1 { &data[..20_000] } else { &data };
            pair.serve(&mut engine, NOW, some);
            assert!(pair.client_heard == some);
            // Its goodbye, and what comes behind that isn't its word.
            pair.server.send_close_notify();
            pair.settle(&mut engine, NOW);
            assert_eq!(pair.stage, Stage::Ended);
            assert_eq!(ask(&mut engine, NOW, 7, What::Go { heard: b"more", say: &[], finish: false }).stage, Stage::Ended);
            assert_eq!(ask(&mut engine, NOW, 7, What::Close).stage, Stage::Ended);
            assert!(matches!(ask(&mut engine, NOW, 7, What::Go { heard: &[], say: &[], finish: false }).stage, Stage::Failed(_)));
        }
    }
}

#[test]
fn we_say_goodbye() {
    let mut engine = engine();
    let mut pair = Pair::new(&mut engine, &server("good", "leaf", BOTH), 1, "a.example", NOW);
    pair.say(&mut engine, NOW, b"all", true);
    assert!(pair.server.process_new_packets().unwrap().peer_has_closed());
    assert_eq!(pair.server_heard, b"all");
    // After that nothing more goes out, but the other side may go on.
    pair.say(&mut engine, NOW, b"more", false);
    pair.serve(&mut engine, NOW, b"answer");
    assert_eq!((&pair.server_heard[..], &pair.client_heard[..]), (&b"all"[..], &b"answer"[..]));
}

/// The second greeting is a short one, without certificates, and only for the same name.
#[test]
fn servers_are_remembered() {
    for version in BOTH {
        let (mut engine, config) = (engine(), server("good", "leaf", &[version]));
        let first = Pair::new(&mut engine, &config, 1, "a.example", NOW).carried;
        let second = Pair::new(&mut engine, &config, 2, "a.example", NOW + 5);
        assert_eq!(second.stage, Stage::Open);
        assert!(second.carried + 700 < first, "{version:?}: {} instead of {first}", second.carried);
        // Another name of the same server.
        assert!(Pair::new(&mut engine, &config, 3, "x.w.example", NOW).carried + 100 > first);
        assert_eq!(Pair::new(&mut engine, &config, 4, "b.example", NOW).stage, Stage::Failed(Why::WrongName));
    }
}

/// A news server that hears of http in the greeting may hang up: it only hears of it if it is one of the web.
#[test]
fn http_only_for_the_web() {
    let mut strict = rustls::ServerConfig::clone(&server("good", "leaf", BOTH));
    strict.alpn_protocols = vec![b"nntp".to_vec()];
    let (mut engine, strict) = (engine(), std::sync::Arc::new(strict));
    for (what, good) in [(What::Open("a.example"), false), (What::Call("a.example"), true)] {
        let mut server = rustls::ServerConnection::new(strict.clone()).unwrap();
        let mut said = ask(&mut engine, NOW, 1, what);
        let mut wrong = None;
        for _ in 0..6 {
            let mut rest = &said.send[..];
            while !rest.is_empty() && wrong.is_none() {
                server.read_tls(&mut rest).unwrap();
                wrong = server.process_new_packets().err();
            }
            let mut out = Vec::new();
            while server.wants_write() {
                server.write_tls(&mut out).unwrap();
            }
            said = ask(&mut engine, NOW, 1, What::Go { heard: &out, say: &[], finish: false });
        }
        assert_eq!(wrong, (!good).then_some(rustls::Error::NoApplicationProtocol), "{what:?}");
        assert_eq!(said.stage == Stage::Open, good, "{what:?}: {:?}", said.stage);
    }
}

/// Nobody vouches for these, and some are for another name or too old: they are taken, but their fingerprint comes before all that is said.
#[test]
fn whoever_it_is() {
    for version in BOTH {
        for name in ["self_signed", "expired", "good", "changed"] {
            let (mut engine, config) = (engine(), server(name, "leaf", &[version]));
            for call in 0..2 {
                let mut pair = Pair::open(&mut engine, &config, call, What::Trust("b.example"), NOW);
                let print = digest(&SHA256, &common::chain(name)[0]);
                assert_eq!((pair.stage, &pair.client_heard[..]), (Stage::Open, print.as_ref()), "{name}, {version:?}");
                pair.say(&mut engine, NOW, b"gemini://b.example/\r\n", false);
                pair.serve(&mut engine, NOW, b"20 text/gemini\r\n");
                assert_eq!((&pair.server_heard[..], &pair.client_heard[32..]), (&b"gemini://b.example/\r\n"[..], &b"20 text/gemini\r\n"[..]));
            }
            // The others are as strict as before.
            assert_ne!(Pair::new(&mut engine, &config, 5, "b.example", NOW).stage, Stage::Open, "{name}");
        }
        // Somebody who shows the certificate of another one has no key for it.
        let (mut engine, config) = (engine(), server("self_signed", "other", &[version]));
        let pair = Pair::open(&mut engine, &config, 1, What::Trust("a.example"), NOW);
        assert!(matches!(pair.stage, Stage::Failed(_)) && pair.client_heard.is_empty(), "{:?}", pair.stage);
    }
}

#[test]
fn some_at_a_time() {
    let (mut engine, config) = (engine(), server("good", "leaf", BOTH));
    let mut all: Vec<_> = (0..MOST_CALLS as u32).map(|n| Pair::new(&mut engine, &config, n, "a.example", NOW)).collect();
    assert_eq!(ask(&mut engine, NOW, 99, What::Open("a.example")).stage, Stage::Failed(Why::Full));
    for pair in &mut all {
        let text = format!("this is {}", pair.call);
        pair.serve(&mut engine, NOW, text.as_bytes());
        assert_eq!(pair.client_heard, text.as_bytes());
    }
    ask(&mut engine, NOW, 3, What::Close);
    assert_eq!(Pair::new(&mut engine, &config, 99, "a.example", NOW).stage, Stage::Open);
}

#[test]
fn strange_names() {
    for name in ["", " ", "a b", "-", "a..b", "ä.example", "a.example/", &"x".repeat(253)] {
        assert_eq!(ask(&mut engine(), NOW, 1, What::Open(name)).stage, Stage::Failed(Why::NoName), "{name}");
    }
}

#[test]
fn what_is_no_https() {
    for (words, why) in [(&b"HTTP/1.1 400 Bad Request\r\n\r\n"[..], Why::Garbled), (&[0; 500], Why::Garbled), (&[21, 3, 3, 0, 2, 2, 40], Why::NothingInCommon), (&[21, 3, 3, 0, 2, 2, 80], Why::Refused)] {
        let mut engine = engine();
        ask(&mut engine, NOW, 1, What::Open("a.example"));
        assert_eq!(ask(&mut engine, NOW, 1, What::Go { heard: words, say: &[], finish: false }).stage, Stage::Failed(why), "{words:?}");
    }
}

/// The kind of the record that byte `at` is in, and which byte of the record it is.
fn in_record(bytes: &[u8], at: usize) -> Option<(u8, usize)> {
    let mut start = 0;
    while let Some(head) = bytes.get(start..start + 5) {
        let end = start + 5 + u16::from_be_bytes([head[3], head[4]]) as usize;
        if at < end {
            return Some((head[0], at - start));
        }
        start = end;
    }
    None
}

/// Any byte of the other side that is another one: never a panic, never a word that it didn't say, never the end of it all.
#[test]
fn damaged_on_the_way() {
    for version in BOTH {
        let config = server("good", "leaf", &[version]);
        // With a made-up processor each takes a tenth of a second.
        for at in (0..2600usize).step_by(if cfg!(feature = "as-on-the-pi") { 61 } else { 7 }) {
            let mut engine = engine();
            let mut server = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut said = ask(&mut engine, NOW, 1, What::Open("a.example"));
            let (mut seen, mut plain, mut stage) = (0, Vec::<u8>::new(), said.stage);
            let mut place = None;
            for round in 0..6 {
                let mut rest = &said.send[..];
                while !rest.is_empty() && server.read_tls(&mut rest).is_ok() {
                    let _ = server.process_new_packets();
                }
                if round == 2 && !server.is_handshaking() {
                    std::io::Write::write_all(&mut server.writer(), b"hello").unwrap();
                }
                let mut out = Vec::new();
                while server.wants_write() {
                    server.write_tls(&mut out).unwrap();
                }
                place = place.or(at.checked_sub(seen).and_then(|i| in_record(&out, i)));
                if let Some(byte) = at.checked_sub(seen).and_then(|i| out.get_mut(i)) {
                    *byte ^= 0x10;
                }
                seen += out.len();
                said = ask(&mut engine, NOW, 1, What::Go { heard: &out, say: &[], finish: false });
                plain.extend(&said.plain);
                stage = said.stage;
                if matches!(stage, Stage::Failed(_)) {
                    break;
                }
            }
            assert!(plain.is_empty() || plain == b"hello", "{at}: {plain:?}");
            assert_ne!(stage, Stage::Ended, "{at}");
            // The version in front of a record that isn't encrypted is the one thing that nobody vouches for, and nobody uses.
            let idle = matches!(place, Some((20 | 22, 1 | 2)));
            assert!(at >= seen || plain.is_empty() || idle, "{version:?} {at} of {seen}, {place:?}: nobody has noticed, {stage:?}");
        }
    }
}

/// A record without an end, and questions that are none.
#[test]
fn too_much_and_nonsense() {
    let mut engine = engine();
    ask(&mut engine, NOW, 1, What::Open("a.example"));
    let endless = [&[22, 3, 3, 0x40, 0][..], &[2, 0xFF, 0xFF, 0xFF], &vec![0; PIECE - 4]].concat();
    let failed = (0..20).any(|_| endless.chunks(PIECE).any(|p| matches!(ask(&mut engine, NOW, 1, What::Go { heard: p, say: &[], finish: false }).stage, Stage::Failed(_))));
    assert!(failed);
    for bytes in [&[][..], &[1], &[1; 64], &[0xFF; 200]] {
        let mut out = Vec::new();
        assert!(engine.answer(bytes, &mut out).is_none() && out.is_empty());
    }
}
