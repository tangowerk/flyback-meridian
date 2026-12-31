//! Files of any kind that somebody may have put on a stick or fetched from the network.

use super::{KB, MB, pieces};
use crate::Target;
use luneo_beam_games::{Unzip, member, members};
use luneo_beam_menu::{PART, Settings};
use luneo_beam_home::dns;
use luneo_beam_saves as saves;
use luneo_beam_storage::home;
use ed25519_dalek::Signer;
use luneo_beam_update::{Action, SigningKey, Update};
use luneo_beam_web::{Icy, Item, Json, Reader, Url, encode, plain, read_list, write_list};
use luneo_beam_zip::{Look, Stream, Unpack, cpio, gzip, tar, write::Zip};

pub const ALL: &[Target] = &[
    Target { name: "zip", seeds: zips, run: zip, longest: 8 * KB, memory: 24 * MB, cases: 4000 },
    Target { name: "tar", seeds: tars, run: untar, longest: 8 * KB, memory: 2 * MB, cases: 6000 },
    Target { name: "cpio", seeds: cpios, run: uncpio, longest: 8 * KB, memory: 2 * MB, cases: 6000 },
    Target { name: "gzip", seeds: gzips, run: gunzip, longest: 8 * KB, memory: 2 * MB, cases: 6000 },
    Target { name: "state", seeds: states, run: state, longest: 40 * KB, memory: 70 * MB, cases: 3000 },
    Target { name: "app-file", seeds: apps, run: app, longest: 16 * KB, memory: MB, cases: 6000 },
    Target { name: "settings", seeds: settings, run: setting, longest: 4 * KB, memory: MB, cases: 6000 },
    Target { name: "update", seeds: updates, run: update, longest: 2 * KB, memory: MB, cases: 200 },
    Target { name: "texts", seeds: texts, run: text, longest: 8 * KB, memory: 4 * MB, cases: 10_000 },
    Target { name: "json", seeds: jsons, run: json, longest: 8 * KB, memory: 4 * MB, cases: 10_000 },
    Target { name: "http", seeds: answers, run: http, longest: 40 * KB, memory: MB, cases: 6000 },
    Target { name: "dns", seeds: names, run: name, longest: 4 * KB, memory: 8 * MB, cases: 10_000 },
];

fn zips() -> Vec<Vec<u8>> {
    let mut z = Zip::new();
    let mut out = Vec::new();
    for (name, text) in [("games", None), ("games/a.d64", Some(&b"abc"[..])), ("games/b.prg", Some(&[7; 3000][..])), ("read me.txt", Some(b"text, text, text, text"))] {
        out.extend(z.begin(name, text.is_none(), [0x5C21, 0x6000]).unwrap());
        out.extend(z.add(text.unwrap_or_default()));
        out.extend(z.end().unwrap());
    }
    out.extend(z.finish().unwrap());
    vec![out, b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec()]
}

fn zip(data: &[u8]) {
    let mut look = Look::new(data.len() as u64);
    let found = loop {
        while !look.rest().1.is_empty() {
            let (at, to) = look.rest();
            let n = to.len().min(1000);
            to[..n].copy_from_slice(&data[at as usize..][..n]);
            look.add(n);
        }
        match look.poll() {
            Ok(None) => {}
            Ok(Some(all)) => break all,
            Err(why) => {
                _ = why.to_string();
                break Vec::new();
            }
        }
    };
    _ = members(&found, "/a.zip", "");
    _ = members(&found, "/a.zip", "games");
    for e in found.iter().take(20) {
        _ = member(&found, "/a.zip", &e.name);
        if let Ok(mut u) = Unpack::new(e, 16 * MB) {
            while let Ok(false) = u.step(data) {}
            u.finish();
        }
        // In pieces, as they come from a disk.
        if let Ok(mut s) = Stream::new(e) {
            loop {
                let want = s.wants();
                assert!(want.start <= want.end && want.end - want.start <= 1 << 20, "{want:?}");
                let Some(part) = data.get(want.start as usize..want.end as usize) else { break };
                if !matches!(s.step(part, want.start), Ok(Some(_))) {
                    break;
                }
            }
        }
    }
    let mut u = Unzip::new("/games/x.zip".into(), None, 1, 0, |_| 8 << 20);
    if u.open(data).is_ok() {
        while let Ok(false) = u.step(data) {}
        u.finish();
    }
}

fn tars() -> Vec<Vec<u8>> {
    let mut all = tar::head("folder", true, 0, 1_700_000_000);
    for (name, text) in [("folder/file.txt", &b"some text"[..]), (&"long/".repeat(40), &[1; 600]), ("empty", b"")] {
        all.extend(tar::head(name, false, text.len() as u64, 0));
        all.extend(text);
        all.resize(all.len() + tar::pad(text.len() as u64), 0);
    }
    all.resize(all.len() + 1024, 0);
    // With remarks before a file, as pax writes them.
    let words = b"30 path=another/name of a file\n12 size=3000\n";
    let mut pax = tar::head("PaxHeader", false, words.len() as u64, 0);
    pax[156] = b'x';
    mend_tar(&mut pax);
    pax.extend(words);
    pax.resize(1024, 0);
    pax.extend_from_slice(&all);
    vec![[&[0][..], &all].concat(), [&[1][..], &pax].concat()]
}

fn cpios() -> Vec<Vec<u8>> {
    let of = |format, how: u8| {
        let (mut packs, mut all) = (cpio::Cpio::new(format), vec![how]);
        for (name, data) in [("folder", &b""[..]), ("folder/file.txt", b"some text"), (&"long/".repeat(40), &[1; 600])] {
            all.extend(packs.begin(name, name == "folder", data.len() as u64, 1_700_000_000).unwrap());
            all.extend(data);
            all.extend(packs.end(data.len() as u64));
        }
        all.extend(packs.finish());
        all
    };
    let (new, old) = (of(cpio::Format::Newc, 0), of(cpio::Format::Odc, 1));
    // Two names for one file, and sums.
    let mut sums = new.clone();
    for at in (0..sums.len() - 6).filter(|i| new[*i..].starts_with(b"070701")) {
        sums[at + 5] = b'2';
        sums[at + 45] = b'2';
    }
    vec![new, old, sums]
}

fn uncpio(data: &[u8]) {
    let Some((how, data)) = data.split_first() else { return };
    let mut from = cpio::Uncpio::new();
    let mut pieces = data.chunks([1, 100, 512, 5000][*how as usize % 4]);
    let (mut steps, mut all) = (0, 0);
    loop {
        steps += 1;
        assert!(steps < 100_000, "it doesn't end");
        match from.step() {
            Ok(cpio::Next::More) => match pieces.next() {
                Some(p) => from.add(p),
                None => from.end(),
            },
            Ok(cpio::Next::Member { member, .. }) => {
                let path = member.path().unwrap_or_default();
                assert!(!path.split('/').any(|p| p == "..") && !path.starts_with('/'));
            }
            Ok(cpio::Next::Data(some)) => {
                all += some.len();
                assert!(!some.is_empty() && all <= data.len());
            }
            Ok(cpio::Next::End) => {}
            Ok(cpio::Next::Over) | Err(_) => break,
        }
    }
}

fn mend_tar(data: &mut [u8]) {
    let (blocks, _) = data.as_chunks_mut::<512>();
    for b in blocks.iter_mut().filter(|b| b[257..262] == *b"ustar") {
        b[148..156].fill(b' ');
        let sum: u32 = b.iter().map(|b| *b as u32).sum();
        b[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    }
}

/// The first byte says in what pieces it comes.
fn untar(data: &[u8]) {
    let Some((how, data)) = data.split_first() else { return };
    let mut data = data.to_vec();
    if how & 1 == 0 {
        mend_tar(&mut data);
    }
    let mut u = tar::Untar::new();
    let mut pieces = data.chunks([1, 100, 512, 5000][(*how as usize >> 1) % 4]);
    let mut steps = 0;
    loop {
        steps += 1;
        assert!(steps < 100_000, "it doesn't end");
        match u.step() {
            Ok(tar::Next::More) => match pieces.next() {
                Some(p) => u.add(p),
                None => u.end(),
            },
            Ok(tar::Next::Member(m)) => {
                let path = m.path().unwrap_or_default();
                assert!(!path.split('/').any(|p| p == "..") && !path.starts_with('/'));
            }
            Ok(tar::Next::Data(some)) => assert!(!some.is_empty()),
            Ok(tar::Next::End) => {}
            Ok(tar::Next::Over) | Err(_) => break,
        }
    }
}

fn gzips() -> Vec<Vec<u8>> {
    let pack = |data: &[u8]| {
        let mut g = gzip::Gzip::new("name", 1_700_000_000);
        let mut out = g.add(data);
        out.extend(g.finish());
        out
    };
    let text: Vec<u8> = (0..3000u32).map(|i| ((i * i) >> 7) as u8).collect();
    vec![[&[0][..], &pack(b"some text, some text")].concat(), [&[1][..], &pack(&text), &pack(&[0; 5000])].concat()]
}

fn gunzip(data: &[u8]) {
    let Some((how, data)) = data.split_first() else { return };
    let mut u = gzip::Gunzip::new();
    let mut pieces = data.chunks([5000, 1, 100, 700][*how as usize % 4]);
    let (mut made, mut steps) = (0, 0);
    loop {
        steps += 1;
        assert!(steps < 200_000, "it doesn't end");
        match u.step() {
            Ok(gzip::Next::More) => match pieces.next() {
                Some(p) => u.add(p),
                None => u.end(),
            },
            Ok(gzip::Next::Some(some)) => made += some.len(),
            Ok(gzip::Next::Over) | Err(_) => break,
        }
    }
    assert!(made <= data.len() * 1100);
}

fn states() -> Vec<Vec<u8>> {
    let head = |state| saves::Head { game: 7, time: 1_700_000_000, number: 3, state, title: "A game".into() };
    let picture: Vec<u32> = (0..320 * 200).map(|i| i * 77).collect();
    let state: Vec<u8> = (0..9000u32).map(|i| (i / 50) as u8).collect();
    vec![saves::pack(&head(0), &picture, 320, &state), saves::pack(&head(0), &picture, 320, &[1; 40])]
}

const APP_SUM: usize = 48;

/// The sum as the state's file has it.
fn sum(before: u64, data: &[u8]) -> u64 {
    let step = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let (words, rest) = data.as_chunks::<8>();
    let h = words.iter().fold(before, |h, w| step(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, b| step(h, *b as u64))
}

fn state(data: &[u8]) {
    let mut data = data.to_vec();
    let start = saves::HEAD * 512;
    if data.len() > start {
        let len = (u32::from_le_bytes(data[28..32].try_into().unwrap()) as usize).min(data.len() - start);
        let small = sum((start - 512) as u64, &data[512..start]).to_le_bytes();
        data[32..40].copy_from_slice(&small);
        let whole = sum(len as u64, &data[start..start + len]).to_le_bytes();
        data[40..48].copy_from_slice(&whole);
        let first = sum(504, &data[..504]).to_le_bytes();
        data[504..512].copy_from_slice(&first);
    }
    _ = saves::head(&data).map(|h| h.blocks());
    _ = saves::thumb(&data);
    if let Some(mut c) = saves::Check::new(&data) {
        data.get(start..).unwrap_or_default().chunks(1024).for_each(|b| c.add(b));
        c.is_whole();
    }
    _ = saves::unpack(&data);
}

fn apps() -> Vec<Vec<u8>> {
    let parts = |makes_code| luneo_beam_app::Parts {
        name: "EXAMPLE", title: "An example", version: "1.0", build: 77, picture: &[9; 48], picture_size: (4, 4), licence: "None", entry: 4, code: &[1; 400], constants: &[2; 300], data: &[3; 100], zeros: 5000, makes_code, ..Default::default()
    };
    vec![luneo_beam_app::write(&parts(false)).unwrap(), luneo_beam_app::write(&parts(true)).unwrap()]
}

fn app(data: &[u8]) {
    use luneo_beam_app::{App, Head, choice, contract, elf};
    _ = contract(data);
    if let Ok(h) = Head::read(data) {
        _ = (h.own_at(), h.whole());
    }
    let mut data = data.to_vec();
    if data.len() >= luneo_beam_app::HEAD {
        // The sum is of all that belongs to the program.
        let end = Head::read(&data).map_or(data.len(), |h| (h.whole() as usize).min(data.len()));
        let part = |h: u64, d: &[u8]| sum((h ^ d.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29), d);
        let all = part(part(0, &data[..APP_SUM]), &data[APP_SUM + 8..end]).to_le_bytes();
        data[APP_SUM..APP_SUM + 8].copy_from_slice(&all);
    }
    _ = contract(&data);
    match App::read(&data) {
        Ok(a) => _ = a,
        Err(why) => _ = why.to_string(),
    }
    _ = elf::parts(&data, Default::default());
    _ = choice::File::new("example.app", choice::Place::Card, data.len() as u64, &data, None);
    _ = choice::left_out(&data);
}

fn settings() -> Vec<Vec<u8>> {
    let file = Settings::default().write();
    vec![file.to_vec(), pieces(&[&file[..], &file[..]])]
}

/// Its last line has the sum of the others.
fn mend_settings(part: &mut [u8]) {
    let Some(end) = part.windows(4).rposition(|w| w == b"sum ") else { return };
    let sum = !part[..end].iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ *b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()));
    part[end + 4..].iter_mut().zip(format!("{sum:08x}\n").bytes()).for_each(|(to, b)| *to = b);
}

fn setting(data: &[u8]) {
    let mut data = data.to_vec();
    data.chunks_mut(PART).for_each(mend_settings);
    _ = Settings::read(&data).map(|s| s.write());
    let (a, b) = data.split_at(data.len() / 2);
    _ = Settings::newer([a, b]);
}

fn updates() -> Vec<Vec<u8>> {
    let package = |action, kernel, config| {
        let u = Update { action, build: 1_700_000_000, start: Some(2), kernel, config };
        let mut out = vec![0; u.package_len()];
        u.write(&SigningKey::from_bytes(&[7; 32]), &mut out);
        out
    };
    vec![package(Action::Install, &[5; 300], b"kernel=kernel8.img\n"), package(Action::App, &[5; 300], b"neogeo")]
}

/// With a signature that is right again: what has none ends there.
fn update(data: &[u8]) {
    use luneo_beam_update as u;
    let key = SigningKey::from_bytes(&[7; 32]);
    _ = (u::build(data), u::app(data), u::is_for_qemu(data));
    let mut data = data.to_vec();
    _ = Update::open(&data, &key.verifying_key());
    let end = data.len().saturating_sub(64);
    let signature = key.sign(&data[..end]).to_bytes();
    data.truncate(end);
    data.extend(signature);
    if let Ok(u) = Update::open(&data, &key.verifying_key()) {
        assert!(u.config.len() <= u::MAX_CONFIG);
    }
}

fn texts() -> Vec<Vec<u8>> {
    let all: [&str; 10] = [
        "address 192.168.7.9/255.255.255.0\ngateway 192.168.7.1\nnames 192.168.7.1 9.9.9.9\nname beam-9\n",
        "# receive\n# name pi\nkernel=kernel8.img\narm_freq=1800\n[pi4]\nkernel=kernel_b.img # build 77\n",
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f me@pc\noff\n",
        "[pc]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f x\n",
        "music\t//nas:4450/My Music\nx\t//nas/x\tkim\ta5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5\n",
        "Beam's home is on a USB disk.\nid: 0123456789abcdef0123456789abcdef\ndisk: STICK\n",
        "#EXTM3U\n#EXTINF:-1 logo=\"a,b\",One, two\nhttp://one.example/live\nhttp://b.example:8000\n",
        "[playlist]\nNumberOfEntries=2\nTitle2=Zwei\nFile1=http://one.example/\nFile2=https://two.example/x\nLength1=-1\n",
        "http://user@www.example.com:8080/a/b/../c?x=y#z\n//other/x\n../up\n",
        "0123456789abcdef fedcba9876543210 /games/a.d64\nexample.app 1234\n",
    ];
    all.iter().map(|t| t.as_bytes().to_vec()).collect()
}

fn text(data: &[u8]) {
    use luneo_beam_update::config;
    _ = (config::kernel(data), config::build(data), config::start(data), config::output(data), config::receive(data), config::name(data), config::is_fast(data), config::is_by_hand(data));
    let mut out = [0; luneo_beam_update::MAX_CONFIG];
    _ = config::with_clock(data, Some(1), &mut out);
    _ = config::with_clock(data, None, &mut out);
    _ = config::with_output(data, Some("hdmi"), &mut out);
    _ = config::make(data, 1, 77, Some("a start"), &mut out);
    luneo_beam_update::public_key(data);
    _ = home::Mark::read(data).map(|m| m.text());
    home::Moved::read(data).number(5);
    let list = read_list(data);
    assert!(list.len() <= 1000);
    write_list(&list);
    let Ok(text) = str::from_utf8(data) else { return };
    let kept = luneo_beam_home::Kept::read(text);
    assert_eq!(luneo_beam_home::Kept::read(&kept.text()), kept);
    assert!(kept.fixed.is_none_or(|f| f.check().is_ok()));
    let (known, off) = luneo_beam_remote::keys::read(text);
    assert_eq!(luneo_beam_remote::keys::read(&luneo_beam_remote::keys::write(&known, off)).0, known);
    luneo_beam_remote::keys::write_hosts(&luneo_beam_remote::keys::read_hosts(text));
    let shares = luneo_beam_remote::shares::read(text);
    luneo_beam_remote::shares::write(&shares);
    encode(text);
    plain(text, 40);
    _ = luneo_beam_update::apps(text).map(|(_, a)| a.count());
    let mut lines = text.lines();
    if let Ok(url) = Url::parse(lines.next().unwrap_or("")) {
        assert_eq!(Url::parse(&url.to_string()).as_ref().map(ToString::to_string), Ok(url.to_string()));
        _ = (url.place(), url.without_tls());
        for l in lines {
            _ = url.follow(l);
        }
    }
}

fn jsons() -> Vec<Vec<u8>> {
    [&br#"[{"name": "One \u00e4\ud83d\ude00", "list": [1, -2.5e3, true, false, null], "x": {}}, {"name": "\"\\\/\b\f\n\r\t"}]"#[..], b"[[[[[[[[]]]]]]]]", b"{\"a\":1}"].map(<[u8]>::to_vec).to_vec()
}

fn json(data: &[u8]) {
    if let Some(j) = Json::parse(data) {
        _ = (j.get("name").and_then(Json::text), j.list().len(), j.number());
    }
    let mut at = 0;
    while let Item::One(_) = Json::item(data, &mut at) {
        assert!(at <= data.len());
    }
}

fn answers() -> Vec<Vec<u8>> {
    vec![
        b"\x05HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\nX: a:b\r\n\r\n5;x=y\r\nhello\r\n00c\r\n, with\r\nline\r\n0\r\nMore: x\r\n\r\nnot this".to_vec(),
        b"\x81HTTP/1.0 404 Not Found\nContent-Length: 3\n\nabcdef".to_vec(),
        [&b"\x30ICY 200 OK\r\nicy-metaint:10\r\n\r\n0123456789\x02StreamTitle='a - b';StreamUrl='';"[..], &[0; 40]].concat(),
    ]
}

fn http(data: &[u8]) {
    let Some((how, data)) = data.split_first() else { return };
    let (mut r, mut body, mut icy, mut sound) = (Reader::default(), Vec::new(), None, Vec::new());
    for piece in data.chunks(*how as usize + 1) {
        if r.feed(piece, &mut body).is_err() {
            return;
        }
        if let Some(h) = &r.head
            && icy.is_none()
        {
            icy = Some(Icy::new(h.get("icy-metaint")));
        }
        if let Some(Some(icy)) = &mut icy {
            _ = icy.feed(&body, &mut sound);
            body.clear();
        }
    }
    _ = (r.end(), r.is_done());
}

fn names() -> Vec<Vec<u8>> {
    let head = |counts: [u8; 4]| [&[0, 7, 0x81, 0x80][..], &counts.map(|c| [0, c]).concat()].concat();
    let asked = b"\x03www\x07example\x03com\0\0\x01\0\x01";
    let record = |kind: u8, data: &[u8]| [&[0xC0, 12, 0, kind, 0, 1, 0, 0, 1, 0, 0, data.len() as u8][..], data].concat();
    let one = [&head([1, 3, 1, 1])[..], asked, &record(5, b"\x01x\xC0\x10"), &record(1, &[192, 0, 2, 1]), &record(28, &[1; 16]), &record(6, &[b"\x02ns\xC0\x10\x01m\xC0\x10".as_slice(), &[0; 20]].concat()), &record(41, b"")];
    let two = [&head([1, 4, 0, 0])[..], asked, &record(15, b"\0\x0A\x02mx\xC0\x10"), &record(16, b"\x03abc\x02de"), &record(33, b"\0\x01\0\x02\0\x50\xC0\x0C"), &record(1, &[192, 0, 2, 1])];
    // The CAA has a kind of two bytes.
    let caa = [&head([0, 1, 0, 0])[..], &[0, 1, 1, 0, 1, 0, 0, 0, 1, 0, 8], b"\0\x05issue\""];
    vec![one.concat(), two.concat(), caa.concat()]
}

fn name(data: &[u8]) {
    if let Some(m) = dns::Message::read(data) {
        _ = (m.answers(7, "www.example.com", 1), m.is_cut(), m.fault(), m.is_unknown(), m.is_good());
        for r in m.answers.iter().chain(&m.authority).chain(&m.more) {
            dns::kind_name(r.kind);
            assert!(r.name.len() < 5000);
        }
    }
    if let Ok(text) = str::from_utf8(data) {
        _ = dns::ask(1, text, 1);
    }
}
