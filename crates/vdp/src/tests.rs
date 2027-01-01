use super::*;

const WIDE: [(u16, u16); 9] = [(0, 4), (1, 0x44), (2, 0x30), (4, 7), (11, 0), (12, 0x81), (13, 0x3C), (15, 2), (16, 1)];

/// A chip at the start of a picture, with these registers after the usual ones.
fn chip(more: &[(u16, u16)]) -> (Vdp, u64) {
    let mut vdp = Vdp::new(false);
    for (i, v) in WIDE.iter().chain(more) {
        vdp.control(0, 0x8000 | i << 8 | v);
    }
    let mut now = 0;
    while vdp.line != 0 || now < 300 * LINE as u64 {
        now += 100;
        vdp.run(now);
    }
    let began = vdp.began;
    (vdp, began)
}

/// What the counter down shows when each line interrupt comes, for one picture.
fn calls(count: u16) -> Vec<u8> {
    let (mut vdp, start) = chip(&[(0, 0x14), (10, count)]);
    let (mut out, mut now) = (vec![], start + 250 * LINE as u64);
    vdp.run(now);
    vdp.line_called = false;
    while now < start + (250 + 262) * LINE as u64 {
        now += 20;
        vdp.run(now);
        if vdp.level(now) == 4 {
            vdp.acknowledge();
            out.push((vdp.counters(now + 100) >> 8) as u8);
        }
    }
    out
}

#[test]
fn the_step_to_the_first_line_counts() {
    assert_eq!(calls(0), (0..=224).collect::<Vec<_>>());
    assert_eq!(calls(1), (1..224).step_by(2).collect::<Vec<_>>());
    assert_eq!(calls(7), (7..224).step_by(8).collect::<Vec<_>>());
    assert_eq!(calls(223), [223]);
    assert_eq!(calls(224), [224]);
    assert_eq!(calls(225), []);
}

#[test]
fn the_highest_one_that_is_allowed_is_forgotten() {
    let (mut vdp, _) = chip(&[(0, 0x14), (1, 0x64)]);
    (vdp.called, vdp.line_called, vdp.late) = (true, true, 0);
    assert_eq!(vdp.level(1), 6);
    vdp.acknowledge();
    assert_eq!(vdp.level(1), 4);
    vdp.acknowledge();
    assert_eq!(vdp.level(1), 0);
    // That of the picture waits, but isn't allowed: it is the other one.
    (vdp.called, vdp.line_called, vdp.regs[1]) = (true, true, 0x44);
    vdp.acknowledge();
    assert!(vdp.called && !vdp.line_called);
}

#[test]
fn a_newly_allowed_one_comes_an_instruction_later() {
    let (mut vdp, now) = chip(&[]);
    vdp.called = true;
    vdp.control(now + 10, 0x8164);
    assert_eq!((vdp.level(now + 10), vdp.level(now + 10 + LATE)), (0, 6));
}

#[test]
fn counters_stand_still_if_told_to() {
    let (mut vdp, now) = chip(&[]);
    let at = now + 20 * LINE as u64 + 500;
    let was = vdp.counters(at);
    vdp.control(at, 0x8006);
    assert_eq!(vdp.counters(at + 50_000), was);
    vdp.control(at + 50_000, 0x8004);
    assert_ne!(vdp.counters(at + 50_000), was);
}

#[test]
fn a_plane_is_scrolled_down_by_whole_lines_of_the_picture() {
    let (mut vdp, start) = chip(&[]);
    // The first row of cells has colour 1, the rest nothing.
    vdp.vram[0x20..0x40].fill(0x11);
    vdp.vram[0xE000..0xE080].as_chunks_mut::<2>().0.iter_mut().for_each(|e| *e = [0, 1]);
    vdp.set_cram(1, 0xEEE);
    let middle = start + 3 * LINE as u64 + LINE as u64 / 2;
    vdp.control(middle, 0x4002);
    vdp.control(middle, 0x0010);
    vdp.write(middle, 8);
    vdp.run(start + 10 * LINE as u64);
    let (on, off) = (vdp.colours[1], vdp.colours[0]);
    assert_ne!(on, off);
    for line in 0..8 {
        let row = &vdp.frame[(line + 8) * WIDTH + LEFT..][..320];
        assert!(row.iter().all(|dot| *dot == if line < 4 { on } else { off }), "line {line}");
    }
}

#[test]
fn a_new_address_isnt_counted_up_by_what_was_to_be_read_ahead() {
    let (vdp, start) = chip(&[]);
    // In the picture, where slots are rare: three words are read, then another address comes in two halves, sooner or later after them.
    for pause in 0..60 {
        let mut vdp = vdp.clone();
        for (i, b) in vdp.vram.iter_mut().enumerate() {
            *b = if i & 1 == 0 { 0 } else { i as u8 / 2 };
        }
        let mut now = start + 50 * LINE as u64;
        for from in [0u16, 64] {
            vdp.control(now, from);
            vdp.control(now + 28, 0);
            now += 56;
            for i in 0..3 {
                let (v, then) = vdp.read(now);
                assert_eq!(v, from / 2 + i, "{pause}");
                now = then.max(now) + 28;
            }
            now += pause * 7;
        }
    }
}
