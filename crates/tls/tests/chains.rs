//! Who is believed: a whole greeting with each of the chains of chains/make.sh.

mod common;

use common::{BOTH, NOW, Pair, engine, server};
use luneo_beam_secure::{Stage, Why};

fn greets(chain: &str, key: &str, host: &str, now: u64) -> Stage {
    let mut stages = BOTH.iter().map(|version| Pair::new(&mut engine(), &server(chain, key, &[version]), 1, host, now).stage);
    let (new, old) = (stages.next().unwrap(), stages.next().unwrap());
    assert_eq!(new, old, "{chain}: TLS 1.3 and 1.2");
    new
}

#[test]
fn good_ones() {
    for chain in ["good", "good_p384", "more_than_needed"] {
        assert_eq!(greets(chain, "leaf", "a.example", NOW), Stage::Open, "{chain}");
    }
    assert_eq!(greets("good_rsa", "rsaleaf", "a.example", NOW), Stage::Open);
}

#[test]
fn names() {
    for host in ["A.EXAMPLE", "a.example.", "x.w.example", "192.0.2.7"] {
        assert_eq!(greets("good", "leaf", host, NOW), Stage::Open, "{host}");
    }
    for host in ["b.example", "example", "x.a.example", "w.example", "x.y.w.example", "192.0.2.8", "a.example.evil.example"] {
        assert_eq!(greets("good", "leaf", host, NOW), Stage::Failed(Why::WrongName), "{host}");
    }
    // What older browsers took for a name.
    assert_eq!(greets("only_common_name", "leaf", "a.example", NOW), Stage::Failed(Why::WrongName));
}

#[test]
fn bad_ones() {
    let wrong: Vec<_> = [
        ("self_signed", Why::Unknown), ("stranger", Why::Unknown), ("no_middle", Why::Unknown), ("expired", Why::Expired), ("future", Why::NotYet), ("expired_middle", Why::Expired),
        ("for_clients", Why::Certificate), ("ca_for_clients", Why::Certificate), ("not_a_ca", Why::Certificate), ("says_nothing_of_ca", Why::Certificate), ("too_deep", Why::Certificate),
        ("name_not_allowed", Why::Certificate), ("name_forbidden", Why::Certificate), ("strange_demand", Why::Certificate), ("ca_as_server", Why::Certificate), ("changed", Why::Certificate),
        ("sha1", Why::Weak), ("rsa1024_ca", Why::Certificate), ("too_long", Why::Certificate),
    ].into_iter().filter_map(|(chain, why)| {
        let stage = greets(chain, "leaf", "a.example", NOW);
        (stage != Stage::Failed(why)).then(|| format!("{chain}: {stage:?}, not {why:?}"))
    }).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The certificate is right, but whoever shows it has no key for it.
#[test]
fn a_copy_is_not_enough() {
    assert_eq!(greets("good", "other", "a.example", NOW), Stage::Failed(Why::Certificate));
    // A key that is too short to believe it.
    assert_eq!(greets("rsa1024", "rsaleaf", "a.example", NOW), Stage::Failed(Why::Certificate));
}

#[test]
fn another_clock() {
    let year = 365 * 24 * 3600;
    assert_eq!(greets("good", "leaf", "a.example", 1), Stage::Failed(Why::NotYet));
    assert_eq!(greets("good", "leaf", "a.example", NOW - 2 * year), Stage::Failed(Why::NotYet));
    assert_eq!(greets("good", "leaf", "a.example", NOW + 10 * year), Stage::Failed(Why::Expired));
}

/// Nobody of Mozilla's list vouches for them.
#[test]
fn the_real_list() {
    let mut engine = luneo_beam_tls::Engine::default();
    assert_eq!(Pair::new(&mut engine, &server("good", "leaf", BOTH), 1, "a.example", NOW).stage, Stage::Failed(Why::Unknown));
}
