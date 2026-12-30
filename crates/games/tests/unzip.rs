//! Games in .zips made here: what comes out is what was packed, whoever asks for it and however many .zips it is in, or it is said why not.

use luneo_beam_games::{Inside, Look, Out, System, Unzip, member, members};
use luneo_beam_zip::{Entry, Fault};
use miniz_oxide::deflate::compress_to_vec;

fn sum(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ *b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()))
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let packed = compress_to_vec(data, 6);
        let at = out.len() as u32;
        let mut head = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0];
        [sum(data), packed.len() as u32, data.len() as u32, name.len() as u32].iter().for_each(|n| head.extend(n.to_le_bytes()));
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(packed);
        list.extend(b"PK\x01\x02\x14\0");
        list.extend(head);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let at = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    (0..2).for_each(|_| out.extend((files.len() as u16).to_le_bytes()));
    [list.len() as u32, at].iter().for_each(|n| out.extend(n.to_le_bytes()));
    out.extend([0, 0]);
    out
}

fn game(n: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * i / 7 % 251) as u8 ^ n).collect()
}

/// `zips` are the disks of one game, or the only one.
fn unzip(path: &str, wanted: Option<&str>, zips: &[Vec<u8>], chosen: usize) -> Result<Out, String> {
    let mut u = Unzip::new(path.to_string(), wanted.map(str::to_string), zips.len(), chosen, |_| 4 << 20);
    for zip in zips {
        u.open(zip)?;
        while !u.step(zip)? {}
    }
    Ok(u.finish())
}

#[test]
fn one_file_and_the_others_in_it() {
    let rock = game(1, 40_976);
    let one = zip(&[("Read me.txt", b"hello"), ("NES/Blue Rock.nes", &rock)]);
    for wanted in [None, Some("blue rock.NES"), Some("nes/Blue Rock.nes")] {
        let out = unzip("/games/c64/rock.zip", wanted, std::slice::from_ref(&one), 0).unwrap();
        assert_eq!((out.system, &out.name[..], &out.disks[..], out.first, out.size), (System::Nes, "Blue Rock.nes", &[rock.clone()][..], 0, rock.len()));
        assert_eq!(out.inside, Inside { name: "NES/Blue Rock.nes".into(), only: true });
        assert!(out.inside.is(None) && out.inside.is(Some("Blue Rock.nes")) && !out.inside.is(Some("Rock.nes")));
    }
    let two = [zip(&[("a.nes", &rock), ("b.nes", &game(2, 100))])];
    let out = unzip("/two.zip", Some("b.nes"), &two, 0).unwrap();
    assert_eq!((&out.disks[..], out.inside.only, out.inside.is(None)), (&[game(2, 100)][..], false, false));
    assert!(unzip("/two.zip", None, &two, 0).unwrap_err().contains("a.nes and b.nes"));
}

#[test]
fn disks_in_one_zip_and_in_several() {
    let disks: Vec<Vec<u8>> = (1..=3).map(|n| game(n, 174_848)).collect();
    let one = [zip(&[("Rock (Disk 3).d64", &disks[2]), ("Rock (Disk 1).d64", &disks[0]), ("Rock (Disk 2).d64", &disks[1])])];
    let out = unzip("/rock.zip", None, &one, 0).unwrap();
    assert_eq!((&out.disks, out.first, &out.name[..]), (&disks, 0, "Rock (Disk 1).d64"));
    assert_eq!(unzip("/rock.zip", Some("Rock (Disk 2).d64"), &one, 0).unwrap().first, 1);
    let each: Vec<_> = (0..3).map(|i| zip(&[(["a.d64", "b.d64", "c.d64"][i], &disks[i][..]), ("shot.png", b"no")])).collect();
    for chosen in 0..3 {
        let out = unzip("/Rock.zip", None, &each, chosen).unwrap();
        assert_eq!((&out.disks, out.first, &out.name[..]), (&disks, chosen, ["a.d64", "b.d64", "c.d64"][chosen]));
        assert!(out.inside.is(None));
    }
    // A name is only one in the .zip it was chosen in.
    assert_eq!(unzip("/Rock.zip", Some("b.d64"), &each, 1).unwrap().first, 1);
    for other in [zip(&[("a.adf", &disks[0])]), zip(&[("a.prg", &disks[0])]), zip(&[("a.nes", &disks[0])])] {
        for set in [[each[0].clone(), other.clone()], [other, each[0].clone()]] {
            assert_eq!(unzip("/Rock.zip", None, &set, 0).unwrap_err(), "the .zips of this game have different things in them");
        }
    }
}

#[test]
fn too_much_is_said_before_there_is_memory_for_it() {
    let large = vec![0; 3 << 20];
    assert_eq!(unzip("/a.zip", None, &[zip(&[("a.d64", &large)])], 0).unwrap_err(), "a.d64 would have 3072 KB, more than any game for the Commodore 64");
    let two = zip(&[("a.adf", &large), ("b.adf", &large)]);
    assert_eq!(unzip("/a.zip", None, &[two], 0).unwrap_err(), "6 MB are too much, at most 4 MB: all disks of a game count");
    assert_eq!(unzip("/a.zip", None, &[zip(&[("a.zip", b"x"), ("a.txt", b"x")])], 0).unwrap_err(), "only other .zips are in it: unzip takes them out");
    assert_eq!(unzip("/a.zip", None, &[zip(&[])], 0).unwrap_err(), "no game is in it");
    assert_eq!(unzip("/a.zip", None, &[game(1, 5000)], 0).unwrap_err(), Fault::NotAZip.to_string());
}

/// As a slow card has it: a few bytes at a time. Also how many were read.
fn look(zip: &[u8]) -> Result<(Vec<Entry>, usize), Fault> {
    let (mut look, mut read) = (Look::new(zip.len() as u64), 0);
    loop {
        let (from, rest) = look.rest();
        if rest.is_empty() {
            match look.poll()? {
                Some(all) => return Ok((all, read)),
                None => continue,
            }
        }
        let n = rest.len().min(700);
        rest[..n].copy_from_slice(&zip[from as usize..][..n]);
        look.add(n);
        read += n;
    }
}

#[test]
fn a_look_reads_only_the_end() {
    let rock = game(1, 300_000);
    let small = zip(&[("Rock.nes", &rock), ("Roll/b.txt", b"no"), ("roll/A.nes", &rock), ("Best/of/all.d64", &rock), ("aha.nes", b"x")]);
    let (all, read) = look(&small).unwrap();
    assert!(read <= 4096);
    let list = |folder: &str| members(&all, "/a.zip", folder).map(|l| l.into_iter().map(|m| format!("{}{}", m.name, if m.is_folder { "/" } else if m.is_game { "*" } else { "" })).collect::<Vec<_>>());
    assert_eq!(list(""), Some(["Best/", "Roll/", "aha.nes*", "Rock.nes*"].map(String::from).into()));
    assert_eq!((list("ROLL/"), list("best"), list("Best/of"), list("Ro"), list("Rock.nes")), (Some(vec!["A.nes*".into(), "b.txt".into()]), Some(vec!["of/".into()]), Some(vec!["all.d64*".into()]), None, None));
    let one = |name| member(&all, "/a.zip", name).map(|m| (m.name, m.is_folder, m.is_game, m.size));
    assert_eq!((one("roll/a.NES"), one("Best/of"), one("a.nes"), one("Roll/b.txt")), (Some(("A.nes".into(), false, true, 300_000)), Some(("of".into(), true, false, 0)), None, Some(("b.txt".into(), false, false, 2))));
    // A long list begins before that, and something long may be written behind it.
    let names: Vec<_> = (0..1000).map(|i| format!("Game {i:04} with a name of some length.nes")).collect();
    let mut many = zip(&names.iter().map(|n| (&n[..], &b"x"[..])).collect::<Vec<_>>());
    assert_eq!(look(&many).unwrap().0.len(), 1000);
    let listed = members(&look(&many).unwrap().0, "/a.zip", "").unwrap();
    assert!(listed.iter().map(|m| &m.name).eq(names.iter()));
    let end = many.len();
    many[end - 2..].copy_from_slice(&60_000u16.to_le_bytes());
    many.extend(vec![b'-'; 60_000]);
    assert_eq!(look(&many).unwrap().0.len(), 1000);
    assert_eq!((look(&zip(&[])).unwrap().0, look(b""), look(&rock)), (vec![], Err(Fault::NotAZip), Err(Fault::NotAZip)));
    assert!(members(&[], "/a.zip", "").is_some_and(|l| l.is_empty()));
    // Cut off anywhere.
    for len in 0..small.len().min(3000) {
        assert!(look(&small[small.len() - len..]).is_err() || len > 300);
        assert!(look(&small[..small.len() - 1 - len]).is_err());
    }
}
