use flyback_update::{Action, Error, HEADER, MAX_APP, MAX_BEFORE, MAX_CONFIG, MAX_KERNEL, MAX_PACKAGE, SigningKey, Update, app, apps, most};

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn package(update: &Update, key: &SigningKey) -> Vec<u8> {
    let mut out = vec![0; update.package_len()];
    update.write(key, &mut out);
    out
}

const UPDATE: Update = Update { action: Action::Install, build: 0x1234_5678_9ABC, start: Some(7), kernel: &[7; 1000], config: b"a=1\n" };

#[test]
fn round_trip() {
    let p = package(&UPDATE, &key(1));
    assert_eq!(Update::open(&p, &key(1).verifying_key()), Ok(UPDATE));
    let run = Update { action: Action::Run, start: None, config: b"", ..UPDATE };
    assert_eq!(Update::open(&package(&run, &key(1)), &key(1).verifying_key()), Ok(run));
}

#[test]
fn an_app() {
    let file = Update { action: Action::App, build: 9, start: None, kernel: &[7; 1000], config: b"neogeo" };
    let good = package(&file, &key(1));
    assert_eq!(Update::open(&good, &key(1).verifying_key()), Ok(file));
    assert_eq!((app(&good), app(&package(&UPDATE, &key(1))), app(&good[..40]), app(b"")), (Some("neogeo"), None, None, None));
    // Its name becomes that of a file.
    for name in [&b""[..], b"../x", b"NEOGEO", b"a.b", b"ninechars", b"a b", b"\xFF"] {
        let bad = package(&Update { config: name, ..file }, &key(1));
        assert_eq!((Update::open(&bad, &key(1).verifying_key()), app(&bad)), (Err(Error::Layout), None), "{name:?}");
    }
    assert_eq!(Update::open(&package(&Update { start: Some(1), ..file }, &key(1)), &key(1).verifying_key()), Err(Error::Layout));
    (0..good.len()).for_each(|n| assert!(Update::open(&good[..n], &key(1).verifying_key()).is_err() && app(&good[..n]).is_none_or(|a| a != "neogeo"), "{n}"));
}

/// An app may be larger than a kernel, and all of it has to fit into the receiver's 16 MB.
#[test]
fn how_large() {
    let public = key(1).verifying_key();
    let opens = |action, len| {
        let (kernel, config): (_, &[u8]) = (vec![7; len], if action == Action::App { b"flash" } else { b"" });
        Update::open(&package(&Update { action, build: 9, start: None, kernel: &kernel, config }, &key(1)), &public).is_ok()
    };
    for (action, most) in [(Action::App, MAX_APP), (Action::Install, MAX_KERNEL), (Action::Run, MAX_KERNEL)] {
        assert!(opens(action, most) && !opens(action, most + 1), "{action:?}");
    }
    const { assert!(MAX_PACKAGE <= 16 << 20) };
}

#[test]
fn which_apps_are_there() {
    let read = |line: &str| apps(line).map(|(free, names)| (free, names.map(String::from).collect::<Vec<_>>()));
    assert_eq!(read("OK apps free 5000 neogeo pc"), Some((5000, vec!["neogeo".into(), "pc".into()])));
    assert_eq!(read("OK apps free 0"), Some((0, vec![])));
    assert_eq!(read("OK apps free 1 ../x \u{1b}[2J pc"), Some((1, vec!["pc".into()])));
    // As one from 0.4.0 on says it, and older tools see no app in it.
    let line = format!("OK apps free 5000 most={MAX_PACKAGE} neogeo pc");
    assert_eq!(read(&line), Some((5000, vec!["neogeo".into(), "pc".into()])));
    assert_eq!([&line, "OK apps free 5000 neogeo", "OK apps free 5000 most=x", "OK apps free 5000 most=-1", ""].map(most), [MAX_PACKAGE, MAX_BEFORE, MAX_BEFORE, MAX_BEFORE, MAX_BEFORE]);
    for bad in ["", "OK card build 5", "OK apps free", "OK apps free x", "ERROR too large"] {
        assert_eq!(read(bad), None, "{bad}");
    }
}

#[test]
fn refuses_changes_and_other_keys() {
    let good = package(&UPDATE, &key(1));
    let public = key(1).verifying_key();
    assert_eq!(Update::open(&good, &key(2).verifying_key()), Err(Error::Signature));
    for at in (0..HEADER).chain((HEADER..good.len()).step_by(7)) {
        let mut bad = good.clone();
        bad[at] ^= 1;
        assert!(Update::open(&bad, &public).is_err(), "change at {at}");
    }
    for len in (0..HEADER + 65).chain((HEADER..good.len()).step_by(7)) {
        assert!(Update::open(&good[..len], &public).is_err(), "cut at {len}");
    }
    let mut long = good.clone();
    long.push(0);
    assert!(Update::open(&long, &public).is_err());
}

#[test]
fn refuses_wrong_lengths_even_when_signed() {
    let public = key(1).verifying_key();
    let empty = Update { kernel: b"", ..UPDATE };
    assert_eq!(Update::open(&package(&empty, &key(1)), &public), Err(Error::Layout));
    let config = [b'x'; MAX_CONFIG + 1];
    let large = Update { config: &config, ..UPDATE };
    assert_eq!(Update::open(&package(&large, &key(1)), &public), Err(Error::Layout));
    assert_eq!(HEADER % 16, 0);
}

#[test]
fn build_of_a_package() {
    let good = package(&UPDATE, &key(1));
    assert_eq!(flyback_update::build(&good), Some(UPDATE.build));
    assert_eq!(flyback_update::build(&good[..HEADER]), None);
    assert_eq!(flyback_update::build(b"something else"), None);
}

#[test]
fn public_key_as_text() {
    let public = key(1).verifying_key().to_bytes();
    let text: String = public.iter().map(|b| format!("{b:02x}")).collect();
    for good in [text.clone(), format!("{text}\n"), format!("  {}\r\n", text.to_uppercase())] {
        assert_eq!(flyback_update::public_key(good.as_bytes()), Some(public));
    }
    for bad in ["", "\n", &text[1..], &format!("{text}0"), &text.replacen(&text[..1], "g", 1), &format!("{} {}", &text[..32], &text[32..])] {
        assert_eq!(flyback_update::public_key(bad.as_bytes()), None, "{bad:?}");
    }
}
