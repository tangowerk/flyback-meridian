use luneo_beam_update::{MAX_CONFIG, config};

#[test]
fn switches_the_kernel_and_back() {
    let from = include_bytes!("../../../boot/config.txt");
    assert_eq!((config::kernel(from), config::build(from)), (Some(0), 0));
    let mut b = [0; MAX_CONFIG];
    let len = config::make(from, 1, 1_797_963_224, None, &mut b).unwrap();
    assert_eq!((config::kernel(&b[..len]), config::build(&b[..len])), (Some(1), 1_797_963_224));
    // Padding, as on the card, goes away again.
    b[len..].fill(b'\n');
    let mut a = [0; MAX_CONFIG];
    let len = config::make(&b, 0, 7, None, &mut a).unwrap();
    assert_eq!(std::str::from_utf8(&a[..len]).unwrap(), format!("{}# build 7\n", std::str::from_utf8(from).unwrap()).replace("kernel=kernel8.img\n", "kernel=kernel8.img\nkernel_watchdog_timeout=15\n"));
}

#[test]
fn refuses_what_would_not_start() {
    let mut out = [0; MAX_CONFIG];
    assert_eq!(config::make(b"arm_64bit=1\n", 0, 1, None, &mut out), None);
    assert_eq!(config::make(b"kernel=other.img\n", 0, 1, None, &mut out), None);
    let long = [b"kernel=kernel8.img\n".as_slice(), &[b'#'; MAX_CONFIG]].concat();
    assert_eq!(config::make(&long, 0, 1, None, &mut out).map(|len| &out[..len]), Some(b"kernel=kernel8.img\nkernel_watchdog_timeout=15\n# build 1\n".as_slice()));
    let long = [b"kernel=kernel8.img\n".as_slice(), &[b'x'; MAX_CONFIG]].concat();
    assert_eq!(config::make(&long, 0, 1, None, &mut out), None);
}

/// A damaged kernel that hangs at once is ended by the firmware's watchdog. Who has a line for that keeps it, and without room it goes without.
#[test]
fn somebody_watches_over_a_new_kernel() {
    let mut out = [0; MAX_CONFIG];
    let mut made = |from: &str| config::make(from.as_bytes(), 1, 5, None, &mut out).map(|len| String::from_utf8(out[..len].into()).unwrap()).unwrap();
    assert_eq!(made("kernel=kernel8.img\nkernel_watchdog_timeout=0\n"), "kernel=kernelb.img\nkernel_watchdog_timeout=0\n# build 5\n");
    let full = format!("kernel=kernel8.img\n{}\n", "x".repeat(MAX_CONFIG - 40));
    assert_eq!(made(&full), full.replace("8.img", "b.img") + "# build 5\n");
}

#[test]
fn sets_and_keeps_the_start_mode() {
    let from = include_bytes!("../../../boot/config.txt");
    assert_eq!(config::start(from), None);
    let (mut a, mut b) = ([0; MAX_CONFIG], [0; MAX_CONFIG]);
    let len = config::make(from, 1, u64::MAX, Some("576i50"), &mut a).unwrap();
    assert_eq!(config::start(&a[..len]), Some("576i50"));
    // No comments then, but every setting.
    let settings = |c: &[u8]| c.split(|&b| b == b'\n').filter(|l| !l.is_empty() && l[0] != b'#').count();
    // And the one for the watchdog.
    assert_eq!(settings(&a[..len]), settings(from) + 1);
    let len = config::make(&a[..len], 0, 2, None, &mut b).unwrap();
    assert_eq!((config::start(&b[..len]), config::build(&b[..len])), (Some("576i50"), 2));
    let len = config::make(&b[..len], 0, 3, Some("480p60"), &mut a).unwrap();
    assert_eq!(config::start(&a[..len]), Some("480p60"));
    assert_eq!(std::str::from_utf8(&a[..len]).unwrap().matches("# start").count(), 1);
}

#[test]
fn receives_only_if_asked() {
    let from = b"kernel=kernel8.img\n# A line \"# receive\" does it\n";
    assert!(!config::receive(from));
    let mut out = [0; luneo_beam_update::MAX_CONFIG];
    // It outlives an update, also one that has to leave out comments.
    let long = [b"kernel=kernel8.img\n# receive\n#".as_slice(), &[b'x'; luneo_beam_update::MAX_CONFIG - 40]].concat();
    let len = config::make(&long, 1, 9, None, &mut out).unwrap();
    assert!(config::receive(&out[..len]));
}

#[test]
fn has_a_name_of_its_own() {
    let name = |line: &str| config::name(format!("kernel=kernel8.img\n{line}\n").as_bytes()).map(String::from);
    assert_eq!(name("# name beam-2"), Some("beam-2".into()));
    let long = format!("# name {}", "x".repeat(33));
    for bad in ["", "# name", "# name ", "# name two words", "# name -a", "# name a.b", "# name \u{e4}b", "# A line \"# name x1\" does it", &long] {
        assert_eq!(name(bad), None, "{bad}");
    }
    // It outlives an update, also one that has to leave out comments.
    let mut out = [0; luneo_beam_update::MAX_CONFIG];
    let long = [b"kernel=kernel8.img\n# name beam-2\n#".as_slice(), &[b'x'; luneo_beam_update::MAX_CONFIG - 40]].concat();
    let len = config::make(&long, 1, 9, None, &mut out).unwrap();
    assert_eq!(config::name(&out[..len]), Some("beam-2"));
}

#[test]
fn sets_the_clock_and_takes_it_back() {
    let from = include_bytes!("../../../boot/config.txt");
    let text = |c: &[u8]| String::from_utf8(c.to_vec()).unwrap();
    let (mut a, mut b) = ([0; MAX_CONFIG], [0; MAX_CONFIG]);
    let len = config::make(from, 1, 7, None, &mut a).unwrap();
    let before = text(&a[..len]);
    assert!(!config::is_fast(before.as_bytes()));
    for (i, line) in config::FASTER.iter().enumerate() {
        let len = config::with_clock(before.as_bytes(), Some(i), &mut b).unwrap();
        assert_eq!(text(&b[..len]), before.replace("kernel=kernelb.img\n", &format!("kernel=kernelb.img\n{line}\n")));
        // On the card it is as long as the longest one was.
        b[len..].fill(b'\n');
        assert!(config::is_fast(&b));
        // An update keeps it.
        let len = config::make(&b, 0, 8, Some("576i50"), &mut a).unwrap();
        assert!(config::is_fast(&a[..len]) && config::kernel(&a[..len]) == Some(0));
        // From one to the other there is never more than one, and without it all is as before.
        let len = config::with_clock(&b, Some(1 - i), &mut a).unwrap();
        assert!(!text(&a[..len]).contains(line) && config::is_fast(&a[..len]));
        let len = config::with_clock(&b, None, &mut a).unwrap();
        assert_eq!(text(&a[..len]), before);
    }
}

#[test]
fn leaves_a_clock_set_by_hand_alone() {
    let mut out = [0; MAX_CONFIG];
    for line in ["arm_freq=2000", "over_voltage=6", "over_voltage_delta=50000", "force_turbo=1", "  arm_freq = 1800", "arm_boost=0"] {
        let from = format!("kernel=kernel8.img\n{line}\n");
        assert_eq!((config::with_clock(from.as_bytes(), Some(0), &mut out), config::with_clock(from.as_bytes(), None, &mut out)), (None, None), "{line}");
        assert!(!config::is_fast(from.as_bytes()));
    }
    assert_eq!(config::with_clock(b"arm_64bit=1\n", Some(0), &mut out), None);
    let long = [b"kernel=kernel8.img\n".as_slice(), &[b'x'; MAX_CONFIG - 25]].concat();
    assert_eq!(config::with_clock(&long, Some(0), &mut out), None);
}

#[test]
fn knows_which_boards_may_run_faster() {
    // 4 B: 1.1, 1.2, 1.4, 1.5; 3 B+; Pi 400; one with the old codes.
    let codes = [0xB0_3111, 0xC0_3112, 0xD0_3114, 0xB0_3115, 0xA0_20D3, 0xC0_3130, 0x0010];
    assert_eq!(codes.map(config::faster), [Some(1), Some(1), Some(0), Some(0), None, None, None]);
}

#[test]
fn fixes_the_output_and_lets_go_of_it() {
    let before = "# my card\nkernel=kernel8.img\n# name den\n# start 576i50\n# receive\nenable_uart=1\n# build 7\n";
    let (mut a, mut b) = ([0; MAX_CONFIG], [0; MAX_CONFIG]);
    assert_eq!(config::output(before.as_bytes()), None);
    let len = config::with_output(before.as_bytes(), Some("hdmi"), &mut a).unwrap();
    // The mode to start with was one for the other output.
    assert_eq!(std::str::from_utf8(&a[..len]).unwrap(), "# my card\nkernel=kernel8.img\n# name den\n# receive\nenable_uart=1\n# output hdmi\n# build 7\n");
    assert_eq!((config::output(&a[..len]), config::start(&a[..len])), (Some("hdmi"), None));
    let len = config::with_output(&a[..len], Some("crt"), &mut b).unwrap();
    assert_eq!(std::str::from_utf8(&b[..len]).unwrap().matches("# output").count(), 1);
    // An update keeps it, unless it comes with a mode to start with.
    let kept = config::make(&b[..len], 1, 8, None, &mut a).unwrap();
    assert_eq!((config::output(&a[..kept]), config::kernel(&a[..kept]), config::build(&a[..kept])), (Some("crt"), Some(1), 8));
    let moded = config::make(&b[..len], 1, 8, Some("720p50"), &mut a).unwrap();
    assert_eq!((config::output(&a[..moded]), config::start(&a[..moded])), (None, Some("720p50")));
    let none = config::with_output(&b[..len], None, &mut a).unwrap();
    assert_eq!((config::output(&a[..none]), config::start(&a[..none]), config::name(&a[..none]), config::receive(&a[..none])), (None, None, Some("den"), true));
}

/// When comments have to go, this one stays.
#[test]
fn a_full_config_keeps_the_output() {
    let long = format!("# {}\nkernel=kernel8.img\n# output crt\n", "x".repeat(MAX_CONFIG - 40));
    let mut out = [0; MAX_CONFIG];
    let len = config::make(long.as_bytes(), 1, 1_800_000_000, None, &mut out).unwrap();
    assert_eq!(std::str::from_utf8(&out[..len]).unwrap(), "kernel=kernelb.img\nkernel_watchdog_timeout=15\n# output crt\n# build 1800000000\n");
}
