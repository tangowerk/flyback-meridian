//! Whole disks through the made-up device, and everything that goes wrong there.

use flyback_floppy::drive::{Drive, Kind, LOOKS, Pitch, Place, Written, pitch};
use flyback_floppy::format::{AMIGA, AMIGA_HD, C1541, C1541_40, FORMATS, PC_1200, PC_1440, Seen, pc_disk, recognise};
use flyback_floppy::sim::{Cable, Sim, Trouble};
use flyback_floppy::{Code, Device, Fault, Format, Reading, Sectors, Turn};
use std::{future::Future, pin::pin, task::{Context, Poll, Waker}};

/// Nothing here ever has to wait.
fn now<T>(what: impl Future<Output = T>) -> T {
    match pin!(what).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(t) => t,
        Poll::Pending => panic!("waits"),
    }
}

fn data(format: &Format, cylinder: u8, head: u8) -> Vec<u8> {
    format.place(cylinder, head).map(|i| (i as u32).wrapping_mul(2_654_435_761).to_be_bytes()[usize::from(i % 512 > 99)]).collect()
}

/// A disk as another drive made it, 300 turns in a minute.
fn disk(sim: &mut Sim, format: &Format, cylinders: impl Iterator<Item = u8>) {
    for cylinder in cylinders {
        for head in 0..format.heads {
            let laid = format.lay(cylinder, head, &data(format, cylinder, head), *b"ID");
            sim.put((cylinder * if format.wide { 2 } else { 1 }, head), &format.turn(&laid, cylinder, 14_400_000, 72_000_000));
        }
    }
}

fn begin(sim: Sim) -> (Cable, Drive<Cable>) {
    let cable = Cable::new(sim);
    let device = now(Device::begin(cable.clone())).unwrap();
    (cable, Drive::new(device, Place::A))
}

fn kinds(format: &Format) -> Vec<Kind> {
    Kind::ALL.into_iter().filter(|k| k.refuses(format).is_none()).collect()
}

fn holds(heard: &Reading, format: &Format, cylinder: u8, head: u8) -> bool {
    let mut found = Sectors::default();
    format.find(heard, (cylinder, head), &mut found);
    found.missing(format, cylinder).is_empty() && found.bytes(format, cylinder) == data(format, cylinder, head)
}

#[test]
fn the_device_says_what_it_is() {
    let (_, mut drive) = begin(Sim::new(Kind::Fine));
    assert_eq!((drive.device.info.name(), drive.device.info.firmware, drive.device.info.hz), ("V4.1".into(), (1, 6), 72_000_000));
    now(drive.seek(0)).unwrap();
    assert!(now(drive.rpm()).unwrap().abs_diff(36_000) < 10 && Kind::Fine.is_speed(36_000) && Kind::Fine.is_speed(30_000) && !Kind::Small.is_speed(36_000));
    assert_eq!(now(drive.is_protected()), Ok(false));
    now(drive.rest()).unwrap();
}

#[test]
fn every_format_is_read_by_every_drive_that_can() {
    for format in FORMATS {
        let wide_enough = |k: &Kind| *k != Kind::Small || !format.large;
        for kind in Kind::ALL.into_iter().filter(wide_enough).filter(|k| !(*k == Kind::Wide && (!format.wide || format.dense))) {
            let mut sim = Sim::new(kind);
            let cylinders = [0, 1, format.cylinders / 2, format.cylinders - 1];
            disk(&mut sim, &format, cylinders.into_iter());
            let (_, mut drive) = begin(sim);
            for cylinder in cylinders {
                for head in 0..format.heads {
                    let (found, tries) = now(drive.read(&format, (cylinder, head), kind.steps(format.wide), true, 3)).unwrap();
                    assert_eq!((found.missing(&format, cylinder), tries), (vec![], 1), "{} in {kind:?}, {cylinder}.{head}", format.name);
                    assert!(found.bytes(&format, cylinder) == data(&format, cylinder, head));
                }
            }
        }
    }
}

#[test]
fn every_format_is_written_and_comes_back() {
    for format in FORMATS {
        for kind in kinds(&format) {
            let (cable, mut drive) = begin(Sim::new(kind));
            now(drive.seek(0)).unwrap();
            now(drive.rpm()).unwrap();
            for cylinder in [0, format.cylinders - 1] {
                for head in 0..format.heads {
                    now(drive.go(cylinder * kind.steps(format.wide), head)).unwrap();
                    let laid = format.lay(cylinder, head, &data(&format, cylinder, head), *b"ID");
                    let turn = format.turn(&laid, cylinder, drive.turn.unwrap(), 72_000_000);
                    let done = now(drive.write(&turn, |heard| Some(holds(heard, &format, cylinder, head))));
                    assert_eq!(done, Ok(Written::Good(1)), "{} in {kind:?}", format.name);
                }
            }
            // And in the place where another drive looks for it.
            let last = (format.cylinders - 1) * if format.wide { 2 } else { 1 };
            assert!(cable.sim.borrow().disk.contains_key(&(last, format.heads - 1)));
        }
    }
}

#[test]
fn a_disk_is_recognised() {
    for format in FORMATS {
        let kind = if format.large { Kind::Fine } else { Kind::Small };
        let mut sim = Sim::new(kind);
        disk(&mut sim, &format, [0, 2, 4, 5, 10].into_iter());
        let (_, mut drive) = begin(sim);
        now(drive.go(0, 0)).unwrap();
        let (code, cells, _) = recognise(&now(drive.hear(2, 0)).unwrap()).unwrap();
        assert_eq!((code, cells), (format.code, format.cells(0)), "{}", format.name);
        let looks: Vec<_> = LOOKS[..2].iter().map(|at| {
            now(drive.go(*at, 0)).unwrap();
            (*at, recognise(&now(drive.hear(2, 0)).unwrap()).map(|r| r.2).unwrap_or_default())
        }).collect();
        assert_eq!(pitch(&looks), Pitch::Steps(kind.steps(format.wide)), "{}", format.name);
    }
    assert_eq!(pitch(&[]), Pitch::Unknown);
}

#[test]
fn what_goes_wrong_on_the_way_is_tried_again() {
    let mut sim = Sim::new(Kind::Small);
    disk(&mut sim, &AMIGA, [0, 3].into_iter());
    sim.trouble = Trouble { overflows: 3, lost_steps: 2, ..Trouble::default() };
    let (cable, mut drive) = begin(sim);
    let (found, tries) = now(drive.read(&AMIGA, (3, 1), 1, true, 3)).unwrap();
    // The sensor can't see that the steps were lost, but the headers say so.
    assert!(found.missing(&AMIGA, 3).len() == 11 && tries >= 2);
    now(drive.seek(0)).unwrap();
    assert!(now(drive.read(&AMIGA, (3, 1), 1, true, 3)).unwrap().0.missing(&AMIGA, 3).is_empty());

    cable.sim.borrow_mut().trouble = Trouble { underflows: 2, ..Trouble::default() };
    now(drive.rpm()).unwrap();
    let turn = AMIGA.turn(&AMIGA.lay(3, 1, &data(&AMIGA, 3, 1), [0; 2]), 3, drive.turn.unwrap(), 72_000_000);
    assert_eq!(now(drive.write(&turn, |heard| Some(holds(heard, &AMIGA, 3, 1)))), Ok(Written::Good(1)));
}

#[test]
fn steps_that_were_lost_are_noticed_at_track_0() {
    let (cable, mut drive) = begin(Sim::new(Kind::Small));
    now(drive.seek(20)).unwrap();
    cable.sim.borrow_mut().trouble.lost_steps = 2;
    now(drive.seek(0)).unwrap();
    assert_eq!(cable.sim.borrow().log.iter().filter(|c| **c == 16).count(), 2);
    now(drive.seek(5)).unwrap();
}

#[test]
fn damaged_sectors_are_put_together_from_more_attempts() {
    let mut sim = Sim::new(Kind::Small);
    disk(&mut sim, &PC_1440, [1].into_iter());
    sim.trouble = Trouble { noise: 30_011, noisy: 2, ..Trouble::default() };
    let (_, mut drive) = begin(sim);
    let (found, _) = now(drive.read(&PC_1440, (1, 0), 1, true, 5)).unwrap();
    assert!(found.missing(&PC_1440, 1).is_empty());

    let mut sim = Sim::new(Kind::Small);
    disk(&mut sim, &PC_1440, [1].into_iter());
    sim.trouble.noise = 1009;
    let (_, mut drive) = begin(sim);
    let (found, tries) = now(drive.read(&PC_1440, (1, 0), 1, true, 4)).unwrap();
    assert!(!found.missing(&PC_1440, 1).is_empty() && tries == 4);
    assert_eq!(found.bytes(&PC_1440, 1).len(), 18 * 512);
}

#[test]
fn without_a_disk_or_a_hole_it_says_so() {
    for trouble in [Trouble { empty: true, ..Trouble::default() }, Trouble { no_hole: true, ..Trouble::default() }] {
        let mut sim = Sim::new(Kind::Wide);
        disk(&mut sim, &C1541, 0..3);
        sim.trouble = trouble;
        let (_, mut drive) = begin(sim);
        now(drive.seek(0)).unwrap();
        assert_eq!(now(drive.rpm()), Err(Fault::NoIndex));
        let turn = Turn { ticks: 14_400_000, gaps: vec![288; 50_000] };
        assert_eq!(now(drive.write(&turn, |_| None)), Err(Fault::NoIndex));
        // A disk that is turned over can be read all the same.
        let (found, _) = now(drive.read(&C1541, (2, 0), 1, false, 3)).unwrap();
        assert_eq!(found.missing(&C1541, 2).is_empty(), trouble.no_hole);
    }
}

#[test]
fn a_protected_disk_is_never_written() {
    let mut sim = Sim::new(Kind::Small);
    disk(&mut sim, &AMIGA, 0..1);
    sim.trouble.protected = true;
    let before = sim.disk.clone();
    let (cable, mut drive) = begin(sim);
    now(drive.seek(0)).unwrap();
    now(drive.rpm()).unwrap();
    assert_eq!(now(drive.is_protected()), Ok(true));
    assert_eq!(now(drive.write(&Turn { ticks: 14_400_000, gaps: vec![300; 9] }, |_| None)), Err(Fault::Protected));
    assert_eq!(now(drive.erase()), Err(Fault::Protected));
    assert!(cable.sim.borrow().disk == before && cable.sim.borrow().writes == 0);
}

#[test]
fn a_head_that_writes_nothing_is_noticed() {
    let mut sim = Sim::new(Kind::Small);
    disk(&mut sim, &AMIGA, 0..1);
    sim.trouble.deaf = true;
    let (_, mut drive) = begin(sim);
    now(drive.go(0, 0)).unwrap();
    now(drive.rpm()).unwrap();
    let other: Vec<u8> = data(&AMIGA, 0, 0).iter().map(|b| !b).collect();
    let turn = AMIGA.turn(&AMIGA.lay(0, 0, &other, [0; 2]), 0, drive.turn.unwrap(), 72_000_000);
    let is_good = |heard: &Reading| {
        let mut found = Sectors::default();
        AMIGA.find(heard, (0, 0), &mut found);
        Some(found.bytes(&AMIGA, 0) == other)
    };
    assert_eq!(now(drive.write(&turn, is_good)), Ok(Written::Bad));
    // Something that holds no sectors is only counted.
    assert_eq!(now(drive.write(&Turn { ticks: 14_400_000, gaps: vec![500; 28_800] }, |_| None)), Ok(Written::Bad));
}

#[test]
fn erasing_leaves_nothing() {
    let mut sim = Sim::new(Kind::Fine);
    disk(&mut sim, &PC_1200, 0..1);
    let (cable, mut drive) = begin(sim);
    now(drive.go(0, 1)).unwrap();
    now(drive.rpm()).unwrap();
    now(drive.erase()).unwrap();
    assert!(cable.sim.borrow().disk[&(0, 1)].is_empty() && !cable.sim.borrow().disk[&(0, 0)].is_empty());
    assert_eq!(now(drive.hear(2, 0)).unwrap().changes(), 0);
}

#[test]
fn pulled_out_or_silent_at_any_moment_is_an_end_and_no_panic() {
    let whole = |trouble: Trouble, piece: usize| {
        let mut sim = Sim::new(Kind::Small);
        disk(&mut sim, &AMIGA, 0..1);
        sim.trouble = trouble;
        let mut cable = Cable::new(sim);
        cable.piece = piece;
        now(async {
            let mut drive = Drive::new(Device::begin(cable.clone()).await?, Place::A);
            drive.go(0, 0).await?;
            drive.rpm().await?;
            let turn = AMIGA.turn(&AMIGA.lay(0, 0, &data(&AMIGA, 0, 0), [0; 2]), 0, drive.turn.unwrap_or(1), 72_000_000);
            drive.write(&turn, |heard| Some(holds(heard, &AMIGA, 0, 0))).await?;
            drive.erase().await?;
            drive.rest().await
        })
    };
    assert_eq!(whole(Trouble::default(), 4096), Ok(()));
    assert_eq!(whole(Trouble::default(), 16), Ok(()));
    // A line that is too slow for what the disk has: the device runs full, every time.
    assert_eq!(whole(Trouble::default(), 1), Err(Fault::Overflow));
    for n in (0..120).chain((120..400_000).step_by(9973)) {
        assert_eq!(whole(Trouble { gone_after: Some(n), ..Trouble::default() }, 64), Err(Fault::Gone), "gone after {n}");
        let silent = whole(Trouble { silent_after: Some(n), ..Trouble::default() }, 64);
        assert!(matches!(silent, Err(Fault::Silent | Fault::Nonsense)), "silent after {n}: {silent:?}");
    }
    assert_eq!(whole(Trouble { no_drive: true, ..Trouble::default() }, 64), Err(Fault::NoTrack0));
    assert_eq!(whole(Trouble { old_loader: true, ..Trouble::default() }, 64), Err(Fault::Update));
}

#[test]
fn a_pause_is_survived() {
    let mut sim = Sim::new(Kind::Wide);
    disk(&mut sim, &C1541_40, 0..40);
    let (cable, mut drive) = begin(sim);
    now(drive.go(3, 0)).unwrap();
    cable.sim.borrow_mut().now += 60_000_000;
    // Somebody was asked something meanwhile.
    now(drive.wake()).unwrap();
    assert!(now(drive.read(&C1541_40, (39, 0), 1, true, 2)).unwrap().0.missing(&C1541_40, 39).is_empty());
}

#[test]
fn sizes_are_those_of_the_files_that_people_have() {
    let sizes: Vec<usize> = FORMATS.iter().map(Format::bytes).collect();
    assert_eq!(sizes, [163_840, 184_320, 327_680, 368_640, 737_280, 1_228_800, 1_474_560, 901_120, 1_802_240, 174_848, 196_608]);
    assert_eq!(AMIGA_HD.place(79, 1).end, AMIGA_HD.bytes());
    assert_eq!(C1541.place(17, 0).start, 0x16500);
}

#[test]
fn a_sector_across_the_hole_is_moved_away_from_it() {
    for format in [AMIGA, PC_1440, C1541] {
        let cylinder = 2;
        let laid = format.lay(cylinder, 0, &data(&format, cylinder, 0), *b"ID");
        let good = Turn::of(&laid, 14_400_000, 0);
        let heard = |turn: &Turn| Reading { hz: 72_000_000, turns: vec![turn.clone()], index: true };
        assert_eq!(flyback_floppy::format::seam(&heard(&good), format.code, format.cells(cylinder)), None, "{}", format.name);
        for by in [3_000_000, 7_777_777, 11_000_000] {
            let bad = good.turned(by);
            assert_eq!((bad.gaps.len(), bad.ticks), (good.gaps.len(), good.ticks));
            let by = flyback_floppy::format::seam(&heard(&bad), format.code, format.cells(cylinder));
            let mended = by.map_or(bad.clone(), |by| bad.turned(by));
            // Alone, without going round: all of it is in one turn.
            let alone = Reading { index: false, ..heard(&mended) };
            assert!(holds(&alone, &format, cylinder, 0), "{} by {by:?}", format.name);
        }
    }
}

/// A drive that somebody has called by the wrong name is found out by any disk with sectors on it.
#[test]
fn a_wrong_type_is_denied() {
    use flyback_floppy::drive::Pitch::*;
    for (kind, pitch, wide, is_right) in [
        (Kind::Small, Steps(1), false, true), (Kind::Small, Steps(2), true, false), (Kind::Small, Odd, false, false),
        (Kind::Fine, Steps(2), true, true), (Kind::Fine, Steps(1), false, true), (Kind::Fine, Steps(1), true, false),
        (Kind::Wide, Steps(1), true, true), (Kind::Wide, Steps(2), true, false), (Kind::Wide, Steps(1), false, false), (Kind::Wide, Odd, true, false), (Kind::Wide, Unknown, false, true),
    ] {
        assert_eq!(kind.denies(pitch, wide).is_none(), is_right, "{kind:?} {pitch:?} {wide}");
    }
    for f in flyback_floppy::FORMATS {
        assert_eq!(Format::of_word(&f.word()), Some(f));
    }
}

/// What a look at these tracks of a disk finds.
fn seen(f: &Format, data: impl Fn(u8, u8) -> Vec<u8>, harm: impl Fn(u8, u8, &mut Turn), cylinders: &[u8]) -> Vec<Seen> {
    cylinders.iter().flat_map(|c| (0..f.heads).map(move |h| (*c, h))).filter_map(|(cylinder, head)| {
        let mut turn = f.turn(&f.lay(cylinder, head, &data(cylinder, head), [0; 2]), cylinder, 14_400_000, 72_000_000);
        harm(cylinder, head, &mut turn);
        let (_, cells, all) = recognise(&Reading { hz: 72_000_000, turns: vec![turn], index: true })?;
        Some(Seen { cylinder, head, cells, all })
    }).collect()
}

/// No change any more in this part of the turn, in hundredths.
fn silence(turn: &mut Turn, from: u32, to: u32) {
    let (mut now, mut gaps, mut more) = (0u64, Vec::new(), 0);
    for gap in &turn.gaps {
        now += u64::from(*gap);
        more += gap;
        if !(u64::from(from)..u64::from(to)).contains(&(now * 100 / u64::from(turn.ticks))) {
            gaps.push(core::mem::take(&mut more));
        }
    }
    turn.gaps = gaps;
}

/// With a first sector as DOS writes it.
fn with_boot(f: &Format, tracks: u16) -> impl Fn(u8, u8) -> Vec<u8> {
    move |cylinder, head| {
        let mut all = data(f, cylinder, head);
        if (cylinder, head) == (0, 0) {
            let (heads, sectors) = (u16::from(f.heads), u16::from(f.sectors));
            for (at, n) in [(11, 512), (19, tracks * heads * sectors), (24, sectors), (26, heads)] {
                all[at..at + 2].copy_from_slice(&n.to_le_bytes());
            }
        }
        all
    }
}

#[test]
fn every_file_says_what_disk_it_was() {
    for f in FORMATS.iter().filter(|f| f.code == Code::Ibm) {
        let none = |_: u8, _: u8, _: &mut Turn| ();
        assert_eq!(pc_disk(&seen(f, |c, h| data(f, c, h), none, &[0, 4]), Some(f.wide)).as_ref(), Ok(f), "{}", f.name);
        assert_eq!(pc_disk(&seen(f, with_boot(f, f.cylinders.into()), none, &[0, 4]), None).as_ref(), Ok(f), "{}", f.name);
    }
}

/// The last sector of the first track is damaged, or gone with its header: 320 KB are only a part of such a disk.
#[test]
fn a_damaged_first_track_makes_no_smaller_disk() {
    let [small, large] = ["360k", "720k"].map(|w| Format::of_word(w).unwrap());
    for f in [small, large] {
        // The ninth sector is the last one: its data, or all of it.
        for from in [90, 86] {
            let harm = |c: u8, h: u8, turn: &mut Turn| if (c, h) == (0, 0) { silence(turn, from, 97) };
            let all = seen(&f, |c, h| data(&f, c, h), harm, &[0, 4]);
            let first = &all[0].all;
            assert_eq!(first.missing(&f, 0), [9]);
            assert_eq!(pc_disk(&all, Some(f.wide)).as_ref(), Ok(&f), "{} from {from}", f.name);
        }
        // All that is known says nothing of the tracks, and the first sector decides.
        let none = |_: u8, _: u8, _: &mut Turn| ();
        assert!(pc_disk(&seen(&f, |c, h| data(&f, c, h), none, &[0, 4]), None).unwrap_err().contains("40 or 80"));
        assert!(pc_disk(&seen(&f, with_boot(&f, 120 - u16::from(f.cylinders)), none, &[0, 4]), Some(f.wide)).unwrap_err().contains("its first sector says"));
        // The ninth is gone everywhere, and only the first sector knows of it.
        let harm = |_: u8, _: u8, turn: &mut Turn| silence(turn, 86, 97);
        assert!(pc_disk(&seen(&f, with_boot(&f, f.cylinders.into()), harm, &[0, 4]), Some(f.wide)).unwrap_err().contains("9 sectors, but found were"));
    }
    // One side that can't be read is no disk with one side.
    let one = seen(&small, with_boot(&small, 40), |_, h, turn| if h == 1 { turn.gaps.clear() }, &[0, 4]);
    assert!(pc_disk(&one, Some(true)).unwrap_err().contains("2 sides"));
}

#[test]
fn only_the_headers_are_enough_to_know_a_track() {
    for f in [C1541, PC_1440, Format::of_word("720k").unwrap()] {
        let mut bits = f.lay(1, 0, &data(&f, 1, 0), *b"ID");
        let heard = |bits: &flyback_floppy::Bits| Reading { hz: 72_000_000, turns: vec![Turn::of(bits, 14_400_000, 0)], index: true };
        // Some cells in the data of each.
        for at in recognise(&heard(&bits)).unwrap().2.0.iter().map(|s| (s.span.end - 900) % bits.len / 8).collect::<Vec<_>>() {
            bits.bytes[at] ^= 0x24;
        }
        let (code, _, all) = recognise(&heard(&bits)).unwrap();
        assert!(code == f.code && all.0.iter().all(|s| !s.good && s.cylinder == 1) && all.lost(Some(&f), 1, 0) == usize::from(f.sectors(1)), "{}", f.name);
    }
}

/// Without an index hole the turns have to be found, or a file has two in one.
#[test]
fn turns_are_found_without_a_hole() {
    for (kind, rpm100) in [(Kind::Wide, 30_000), (Kind::Wide, 30_400), (Kind::Fine, 36_000)] {
        let mut sim = Sim::new(kind);
        sim.rpm100 = rpm100;
        disk(&mut sim, &C1541, 0..3);
        sim.trouble.no_hole = true;
        let (_, mut drive) = begin(sim);
        now(drive.go(2 * kind.steps(true), 0)).unwrap();
        let heard = now(drive.hear(0, 500)).unwrap().round(&kind.usual(72_000_000));
        let turn = u64::from(72_000_000u32) * 6000 / rpm100 as u64;
        assert!(heard.turns.len() >= 2 && heard.turns.iter().all(|t| u64::from(t.ticks).abs_diff(turn) < 200), "{:?}", heard.turns.iter().map(|t| t.ticks).collect::<Vec<_>>());
        assert!(holds(&heard, &C1541, 2, 0));
        let (bits, speed) = flyback_floppy::g64::turn(&heard, 2).unwrap();
        let file = flyback_floppy::g64::write(&[(2, bits, speed)]);
        let bits = flyback_floppy::g64::File::read(&file).unwrap().track(2).unwrap().0;
        assert!(holds(&Reading { hz: 72_000_000, turns: vec![Turn::of(&bits, 14_400_000, 0)], index: true }, &C1541, 2, 0));
    }
    let nothing = Reading { hz: 72_000_000, turns: vec![Turn { ticks: 36_000_000, gaps: vec![] }], index: false }.round(&[14_400_000]);
    assert_eq!((nothing.turns.len(), nothing.turns[0].ticks, nothing.changes()), (1, 14_400_000, 0));
}

#[test]
fn a_side_written_with_the_disk_turned_over_is_heard_backwards() {
    let turn = C1541.turn(&C1541.lay(3, 0, &data(&C1541, 3, 0), *b"ID"), 3, 14_400_000, 72_000_000);
    let other = Reading { hz: 72_000_000, turns: vec![turn], index: true }.backwards();
    assert!(recognise(&other).is_none() && holds(&other.backwards(), &C1541, 3, 0));
}

/// A drive that doesn't change sides gives the first one twice: that isn't the second.
#[test]
fn the_other_side_is_no_answer() {
    for f in [AMIGA, PC_1440] {
        let heard = Reading { hz: 72_000_000, turns: vec![Turn::of(&f.lay(7, 0, &data(&f, 7, 0), [0; 2]), 14_400_000, 0)], index: true };
        let mut found = Sectors::default();
        f.find(&heard, (7, 1), &mut found);
        assert_eq!(found.missing(&f, 7).len(), usize::from(f.sectors));
    }
}

/// An Amiga's header with a wrong sum: the sector is missing, and nothing else.
#[test]
fn one_bad_header_of_an_amiga() {
    let mut bits = AMIGA.lay(3, 1, &data(&AMIGA, 3, 1), [0; 2]);
    // In the label of the fourth sector: one bit that isn't as its sum says.
    let at = 960 + 3 * 1088 * 8 + 128 + 101;
    bits.bytes[at / 8] ^= 0x80 >> (at % 8);
    let mut found = Sectors::default();
    AMIGA.find(&Reading { hz: 72_000_000, turns: vec![Turn::of(&bits, 14_400_000, 0)], index: true }, (3, 1), &mut found);
    assert_eq!((found.missing(&AMIGA, 3).len(), found.lost(Some(&AMIGA), 3, 1)), (1, 1));
}
