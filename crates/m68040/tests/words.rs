//! Which of the 65536 first words are instructions, by the pages of the manual, and with which places. QEMU takes many that aren't.

mod machine;

use machine::*;

/// The places in the tables of the manual. 0 to 6 are the modes, the others the registers of mode 7.
fn places(kind: &str) -> Vec<u16> {
    let all = |modes: &[u16], sevens: &[u16]| modes.iter().flat_map(|m| (0..8).map(move |r| m << 3 | r)).chain(sevens.iter().map(|r| 0x38 | r)).collect();
    match kind {
        "all" => all(&[0, 1, 2, 3, 4, 5, 6], &[0, 1, 2, 3, 4]),
        "data" => all(&[0, 2, 3, 4, 5, 6], &[0, 1, 2, 3, 4]),
        "data without numbers" => all(&[0, 2, 3, 4, 5, 6], &[0, 1, 2, 3]),
        "control" => all(&[2, 5, 6], &[0, 1, 2, 3]),
        "changeable" => all(&[0, 1, 2, 3, 4, 5, 6], &[0, 1]),
        "data changeable" => all(&[0, 2, 3, 4, 5, 6], &[0, 1]),
        "memory changeable" => all(&[2, 3, 4, 5, 6], &[0, 1]),
        "down" => all(&[2, 4, 5, 6], &[0, 1]),
        "up" => all(&[2, 3, 5, 6], &[0, 1, 2, 3]),
        "field" => all(&[0, 2, 5, 6], &[0, 1, 2, 3]),
        "field changeable" => all(&[0, 2, 5, 6], &[0, 1]),
        _ => panic!("{kind}"),
    }
}

/// Those with a place in the lower six bits.
fn with_places(is: &mut [bool]) {
    let mut some = |base: u16, kind: &str| places(kind).into_iter().for_each(|p| is[(base | p) as usize] = true);
    for size in 0..3u16 {
        let s = size << 6;
        // Bytes never come from or go to an address register.
        let (from, to) = if size == 0 { ("data", "data changeable") } else { ("all", "changeable") };
        // ORI, ANDI, SUBI, ADDI, EORI, CMPI; NEGX, CLR, NEG, NOT, TST; MOVES, CAS, CMP2 and CHK2.
        [0x0000, 0x0200, 0x0400, 0x0600, 0x0A00].into_iter().for_each(|c| some(c | s, "data changeable"));
        some(0x0C00 | s, "data without numbers");
        [0x4000, 0x4200, 0x4400, 0x4600].into_iter().for_each(|c| some(c | s, "data changeable"));
        some(0x4A00 | s, from);
        some(0x0E00 | s, "memory changeable");
        some(0x08C0 | (size + 1) << 9, "memory changeable");
        some(0x00C0 | size << 9, "control");
        for r in (0..8u16).map(|n| n << 9) {
            // ADDQ, SUBQ; OR, AND; SUB, ADD; CMP, EOR.
            [0x5000, 0x5100].into_iter().for_each(|c| some(c | r | s, to));
            [0x8000, 0xC000].into_iter().for_each(|c| some(c | r | s, "data"));
            [0x9000, 0xD000, 0xB000].into_iter().for_each(|c| some(c | r | s, from));
            [0x8100, 0xC100, 0x9100, 0xD100].into_iter().for_each(|c| some(c | r | s, "memory changeable"));
            some(0xB100 | r | s, "data changeable");
        }
    }
    for n in 0..8u16 {
        let r = n << 9;
        // BTST, BCHG, BCLR, BSET; CHK, LEA; DIVU, DIVS, MULU, MULS; SUBA, ADDA, CMPA; MOVE.
        some(0x0100 | r, "data");
        [0x0140, 0x0180, 0x01C0].into_iter().for_each(|c| some(c | r, "data changeable"));
        [0x4100, 0x4180].into_iter().for_each(|c| some(c | r, "data"));
        some(0x41C0 | r, "control");
        [0x80C0, 0x81C0, 0xC0C0, 0xC1C0].into_iter().for_each(|c| some(c | r, "data"));
        [0x90C0, 0x91C0, 0xD0C0, 0xD1C0, 0xB0C0, 0xB1C0].into_iter().for_each(|c| some(c | r, "all"));
        for mode in 0..8u16 {
            for line in [0x1000, 0x2000, 0x3000] {
                if if mode == 7 { n < 2 } else { mode != 1 || line != 0x1000 } {
                    some(line | r | mode << 6, if line == 0x1000 { "data" } else { "all" });
                }
            }
        }
    }
    // The same with a number; MOVE from SR and CCR, NBCD, TAS; MOVE to CCR and SR; PEA, MOVEM, MUL.L, DIV.L, JSR, JMP.
    some(0x0800, "data without numbers");
    [0x0840, 0x0880, 0x08C0, 0x40C0, 0x42C0, 0x4800, 0x4AC0].into_iter().for_each(|c| some(c, "data changeable"));
    [0x44C0, 0x46C0, 0x4C00, 0x4C40].into_iter().for_each(|c| some(c, "data"));
    [0x4840, 0x4E80, 0x4EC0].into_iter().for_each(|c| some(c, "control"));
    [0x4880, 0x48C0].into_iter().for_each(|c| some(c, "down"));
    [0x4C80, 0x4CC0].into_iter().for_each(|c| some(c, "up"));
    // Scc; shifts by one, bit fields; FScc, FSAVE, FRESTORE.
    (0..16u16).for_each(|c| some(0x50C0 | c << 8, "data changeable"));
    for kind in 0..8u16 {
        some(0xE0C0 | kind << 8, "memory changeable");
        some(0xE8C0 | kind << 8, if matches!(kind, 0 | 1 | 3 | 5) { "field" } else { "field changeable" });
    }
    some(0xF240, "data changeable");
    some(0xF300, "down");
    some(0xF340, "up");
}

/// And those without.
fn plain(is: &mut [bool]) {
    let mut range = |from: u16, to: u16| (from..=to).for_each(|c| is[c as usize] = true);
    // To CCR and SR, CAS2, ILLEGAL, MOVEC; RESET to RTR.
    [0x003C, 0x007C, 0x023C, 0x027C, 0x0A3C, 0x0A7C, 0x0CFC, 0x0EFC, 0x4AFC, 0x4E7A, 0x4E7B].into_iter().for_each(|c| range(c, c));
    range(0x4E70, 0x4E77);
    // SWAP and BKPT, EXT, LINK.L, TRAP, LINK, UNLK, MOVE USP, Bcc.
    [(0x4840, 0x484F), (0x4880, 0x4887), (0x48C0, 0x48C7), (0x49C0, 0x49C7), (0x4808, 0x480F), (0x4E40, 0x4E6F), (0x6000, 0x6FFF)].into_iter().for_each(|(a, b)| range(a, b));
    for r in (0..8u16).map(|n| n << 9) {
        range(0x7000 | r, 0x70FF | r);
        // MOVEP; SBCD, PACK, UNPK, ABCD, EXG, SUBX, ADDX, CMPM.
        [0x0108, 0x0148, 0x0188, 0x01C8].into_iter().for_each(|c| range(c | r, c | r | 7));
        [0x8100, 0x8140, 0x8180, 0xC100, 0xC140, 0x9100, 0x9140, 0x9180, 0xD100, 0xD140, 0xD180].into_iter().for_each(|c| range(c | r, c | r | 15));
        [0xC188, 0xB108, 0xB148, 0xB188].into_iter().for_each(|c| range(c | r, c | r | 7));
        for size in 0..3u16 {
            [0xE000, 0xE100].into_iter().for_each(|c| range(c | r | size << 6, c | r | size << 6 | 0x3F));
        }
    }
    // DBcc and TRAPcc; FDBcc, FTRAPcc, FBcc.
    (0..16u16).for_each(|c| range(0x50C8 | c << 8, 0x50CF | c << 8));
    (0..16u16).for_each(|c| range(0x50FA | c << 8, 0x50FC | c << 8));
    [(0xF248, 0xF24F), (0xF27A, 0xF27C), (0xF280, 0xF2FF)].into_iter().for_each(|(a, b)| range(a, b));
    // CINV and CPUSH for a line, a page or all; PFLUSH, PTESTW, PTESTR, MOVE16.
    for c in (0xF400..0xF500u16).filter(|c| c >> 3 & 3 != 0) {
        range(c, c);
    }
    [(0xF500, 0xF51F), (0xF548, 0xF54F), (0xF568, 0xF56F), (0xF600, 0xF627)].into_iter().for_each(|(a, b)| range(a, b));
}

#[test]
fn all_first_words() {
    let mut known = vec![false; 0x1_0000];
    with_places(&mut known);
    plain(&mut known);
    let mut wrong = Vec::new();
    let fresh = machine(&[]);
    for code in 0..=0xFFFFu16 {
        // Which places the FPU can have depends on the second word. ILLEGAL, and BKPT, which nobody answers, are refused as well.
        if code & 0xFFC0 == 0xF200 || code == 0x4AFC || code & 0xFFF8 == 0x4848 {
            continue;
        }
        let second = match code {
            _ if code & 0xFFF8 == 0xF620 => 0x8000,
            0x4E7A | 0x4E7B => 0x0801,
            _ => 0,
        };
        let mut cpu = fresh.clone();
        words(&mut cpu, CODE, &[code, second, 0, 0, 0, 0]);
        (0..7).for_each(|i| cpu.set_a(i, 0x4000));
        cpu.step();
        let refused = matches!(exception(&cpu), Some(4 | 10 | 11)) && word(&cpu, cpu.a(7) + 4) == CODE as u16;
        if refused == known[code as usize] {
            wrong.push(format!("{code:04x} {}", if refused { "refused" } else { "taken" }));
        }
    }
    let some: Vec<_> = wrong.iter().step_by(wrong.len().div_ceil(60).max(1)).collect();
    assert!(wrong.is_empty(), "{} are wrong: {some:?}", wrong.len());
}
