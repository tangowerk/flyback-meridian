//! A colour that is written while the beam is in the picture is seen there as a dot. Whoever waits for the gap between two lines must not get any.

use flyback_megadrive::pad::Device;
use flyback_megadrive::{LEFT, MegaDrive};

/// Every 40 lines its line interrupt gives a colour, `waits`: as soon as the chip says that the beam is in the gap.
fn program(waits: bool) -> Vec<u8> {
    let mut words = vec![0u16; 0x200];
    let mut put = |at: usize, code: &[u16]| words[at / 2..][..code.len()].copy_from_slice(code);
    put(0, &[0xFF, 0xFE00, 0, 0x200]);
    put(4 * 28, &[0, 0x300]);
    // lea $C00004,a0, the registers, and interrupts are allowed.
    put(0x200, &[0x46FC, 0x2700, 0x41F9, 0xC0, 4]);
    put(0x20A, &[0x8144, 0x8014, 0x8700, 0x8A27, 0x8B00, 0x8C81, 0x8F02].map(|r| [0x30BC, r]).concat());
    // Until the picture is over: move.w (a0),d0; andi.w #8,d0; beq; and again.
    put(0x226, &[0x46FC, 0x2300, 0x3010, 0x0240, 8, 0x67F8, 0x60F6]);
    // movem.l d0-d1/a0,-(sp); lea $C00004,a0; move.l #$C0020000,(a0); moveq #4,d1
    put(0x300, &[0x48E7, 0xC080, 0x41F9, 0xC0, 4, 0x20BC, 0xC002, 0, 0x7204]);
    // move.w (a0),d0; and.w d1,d0; beq, or as many words that do nothing.
    put(0x312, if waits { &[0x3010, 0xC041, 0x67FA] } else { &[0x4E71; 3] });
    // move.w #$E,-4(a0); movem.l (sp)+,d0-d1/a0; rte
    put(0x318, &[0x317C, 0xE, 0xFFFC, 0x4CDF, 0x0103, 0x4E73]);
    let mut data: Vec<u8> = words.into_iter().flat_map(u16::to_be_bytes).collect();
    data[0x1F0] = b'U';
    data
}

/// Dots within so many pictures.
fn dots(data: &[u8], seen: bool, pictures: usize) -> usize {
    let mut machine = MegaDrive::new(data, None).unwrap();
    machine.set_dots(seen);
    machine.hold([Device::Six(0); 2]);
    (0..pictures).fold(0, |all, _| {
        machine.run_picture(&mut Vec::new());
        let (above, lines) = machine.picture();
        all + (above..above + lines).flat_map(|y| &machine.line(y).0[LEFT..][..320]).filter(|dot| **dot != 0).count()
    })
}

#[test]
fn who_waits_for_the_gap_has_hardly_any() {
    // Five in each picture. Now and then one comes just before the gap is over, and its colour just after it.
    let found = dots(&program(true), true, 400);
    assert!(found < 2000 / 50, "{found} of 2000");
}

#[test]
fn who_does_not_wait_has_them_and_they_can_be_left_out() {
    let data = program(false);
    let found = dots(&data, true, 40);
    assert!(found > 150, "{found}");
    assert_eq!(dots(&data, false, 40), 0);
}
