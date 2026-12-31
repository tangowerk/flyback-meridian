//! The MMU by hand, as section 3 of the 68040's manual has it: how tables are marked, who may do what, what PTEST and the frames say. QEMU
//! doesn't do all of that.

mod machine;

use machine::*;

const ROOT: u32 = 0x1_0000;
const POINTERS: u32 = 0x1_0200;
const PAGES: u32 = 0x1_0400;
/// The page that the tests are about: root entry 1, pointer entry 2, page entry 3.
const AT: u32 = 1 << 25 | 2 << 18 | 3 << 12;
const REAL: u32 = 0x3_0000;
const ROOT_AT: u32 = ROOT + 4;
const POINTER_AT: u32 = POINTERS + 8;
const PAGE_AT: u32 = PAGES + 12;

/// MOVEC of D0 to D2 to SRP, URP and TC, then `code`. The first 16 MB are what they are, for everybody.
fn mapped(code: &[u16], page: u32, tc: u32) -> Machine {
    let mut all = vec![0x4E7B, 0x3006, 0x4E7B, 0x3004, 0x4E7B, 0x0807, 0x4E7B, 0x0806, 0x4E7B, 0x2003];
    let head = all.len() / 2;
    all.extend(code);
    let mut cpu = machine(&all);
    set(&mut cpu, ROOT_AT, POINTERS | 2);
    set(&mut cpu, POINTER_AT, PAGES | 2);
    set(&mut cpu, PAGE_AT, page);
    for (i, v) in [ROOT, 0, tc, 0x0000_C000].into_iter().enumerate() {
        cpu.set_d(i, v);
    }
    steps(&mut cpu, head);
    cpu.set_a(0, AT + 0x10);
    cpu
}

const ON: u32 = 0x8000;
const U: u32 = 8;
const M: u32 = 0x10;
const W: u32 = 4;
const S: u32 = 0x80;

#[test]
fn marks() {
    // Table 3-1: used and modified before, protected; reading and writing: afterwards.
    for before in 0..8u32 {
        let (used, modified, protected) = (before & 1 != 0, before & 2 != 0, before & 4 != 0);
        for write in [false, true] {
            for where_ in 0..3 {
                let bit = |on: bool, bit: u32| if on { bit } else { 0 };
                let page = REAL | bit(used, U) | bit(modified, M) | bit(protected && where_ == 0, W) | 1;
                let mut cpu = mapped(&[if write { 0x2080 } else { 0x2010 }], page, ON);
                // The protection may as well come from above.
                if protected && where_ > 0 {
                    let at = [ROOT_AT, POINTER_AT][where_ - 1];
                    let v = long(&cpu, at) | W;
                    set(&mut cpu, at, v);
                }
                cpu.step();
                let fails = write && protected;
                assert_eq!(exception(&cpu), fails.then_some(2));
                let after = page | U | bit(write && !protected, M);
                assert_eq!(long(&cpu, PAGE_AT), after, "{before} {write}");
                assert_eq!((long(&cpu, ROOT_AT) & U, long(&cpu, POINTER_AT) & U), (U, U));
            }
        }
    }
}

#[test]
fn a_page_that_was_read_and_then_written() {
    let mut cpu = mapped(&[0x2210, 0x20FC, 0x1234, 0x5678, 0x2210], REAL | 1, ON);
    set(&mut cpu, REAL + 0x10, 77);
    cpu.step();
    assert_eq!((cpu.d(1), long(&cpu, PAGE_AT)), (77, REAL | U | 1));
    cpu.step();
    assert_eq!((long(&cpu, REAL + 0x10), long(&cpu, PAGE_AT)), (0x1234_5678, REAL | U | M | 1));
}

#[test]
fn a_descriptor_in_another_place() {
    let other = 0x1_0800;
    let mut cpu = mapped(&[0x2080], other | 2, ON);
    set(&mut cpu, other, REAL | 3);
    cpu.set_d(0, 5);
    cpu.step();
    assert_eq!((long(&cpu, REAL + 0x10), long(&cpu, PAGE_AT), long(&cpu, other)), (5, other | 2, REAL | U | M | 3));
    // There it may not be a reference again, nor nothing.
    for v in [REAL | 2, REAL] {
        let mut cpu = mapped(&[0x2080], other | 2, ON);
        set(&mut cpu, other, v);
        cpu.step();
        assert_eq!((exception(&cpu), long(&cpu, other)), (Some(2), v));
    }
}

#[test]
fn who_may() {
    // A page of the supervisor: the user may not, and leaves no mark of writing.
    for user in [false, true] {
        let mut cpu = mapped(&[0x4E7B, 0x3806, 0x2080], REAL | S | 1, ON);
        cpu.set_d(3, ROOT);
        cpu.step();
        if user {
            cpu.set_sr(0);
        }
        cpu.step();
        let status = user.then(|| frame(&cpu, 7)[6]);
        assert_eq!((exception(&cpu), status), if user { (Some(2), Some(0x401)) } else { (None, None) });
        assert_eq!(long(&cpu, PAGE_AT) & (U | M), if user { U } else { U | M });
    }
    // Locked accesses begin with a read, but need to write: TAS.
    let mut cpu = mapped(&[0x4AD0], REAL | W | 1, ON);
    cpu.step();
    assert_eq!((exception(&cpu), frame(&cpu, 7)[6] & 0x600), (Some(2), 0x600));
}

#[test]
fn over_the_end_of_a_page() {
    // The second half isn't there: nothing is written, the frame has the address of the first byte.
    let mut cpu = mapped(&[0x2080], REAL | 1, ON);
    cpu.set_a(0, AT + 0xFFE);
    cpu.set_d(0, 0x1122_3344);
    cpu.step();
    let words = frame(&cpu, 12);
    assert_eq!((exception(&cpu), words[6], (words[10] as u32) << 16 | words[11] as u32), (Some(2), 0x0C05, AT + 0xFFE));
    assert_eq!(long(&cpu, REAL + 0xFFC), 0);
    // It comes from another place, and the instruction is done again.
    set(&mut cpu, PAGE_AT + 4, (REAL + 0x5000) | 1);
    steps(&mut cpu, 2);
    assert_eq!((word(&cpu, REAL + 0xFFE), word(&cpu, REAL + 0x5000)), (0x1122, 0x3344));
}

#[test]
fn large_pages() {
    // 8 KB: bit 12 belongs to the place in the page, and tables are half as long.
    let at = 1 << 25 | 2 << 18 | 3 << 13;
    let mut cpu = mapped(&[0x2210, 0xF548], REAL | 1, ON | 0x4000);
    set(&mut cpu, REAL + 0x1010, 99);
    cpu.set_a(0, at + 0x1010);
    steps(&mut cpu, 2);
    assert_eq!((cpu.d(1), long(&cpu, PAGE_AT)), (99, REAL | U | M | 1));
}

/// PTESTR or PTESTW at A0, then MOVEC MMUSR,D1.
fn test_page(page: u32, write: bool, prepare: impl Fn(&mut Machine)) -> (u32, Machine) {
    let mut cpu = mapped(&[0x4E7B, 0x4001, if write { 0xF548 } else { 0xF568 }, 0x4E7A, 0x1805], page, ON);
    cpu.set_d(4, 5);
    prepare(&mut cpu);
    steps(&mut cpu, 3);
    (cpu.d(1), cpu)
}

#[test]
fn what_ptest_says() {
    let bits = 0x400 | 0x300 | S | 0x60;
    assert_eq!(test_page(REAL | bits | 1, false, |_| ()).0, REAL | bits | 1);
    // What is protected above is so here.
    let above = |c: &mut Machine| set(c, POINTER_AT, PAGES | W | 2);
    assert_eq!(test_page(REAL | 1, false, above).0, REAL | W | 1);
    let (status, cpu) = test_page(REAL | 1, true, |_| ());
    assert_eq!((status, long(&cpu, PAGE_AT)), (REAL | M | 1, REAL | M | U | 1));
    assert_eq!(test_page(0, false, |_| ()).0, 0);
    assert_eq!(test_page(REAL | 1, false, |c| c.set_a(0, 0x1234)).0, 3);
    // Tables where nothing is.
    assert_eq!(test_page(REAL | 1, false, |c| set(c, ROOT_AT, NOTHING | 2)).0, 0x800);
}

#[test]
fn transparent() {
    // DTT0 for one address space at a time: who is let through, and who has to go through the tables, where nothing is.
    for (mode, supervisor, user) in [(0u32, false, true), (1, true, false), (2, true, true), (3, true, true)] {
        for asks in [false, true] {
            let mut cpu = mapped(&[0x4E7B, 0x4007, 0x1210], REAL | 1, ON);
            cpu.set_d(4, 0x0500_8000 | mode << 13);
            cpu.set_a(0, 0x0500_0000);
            cpu.step();
            cpu.set_sr(if asks { 0 } else { 0x2000 });
            cpu.step();
            // Nothing is there, too: but a bus error is one without the bit for the tables.
            let through = frame(&cpu, 7)[6] & 0x400 == 0;
            assert_eq!((exception(&cpu), through), (Some(2), if asks { user } else { supervisor }));
        }
    }
    // The mask, and protection.
    for (register, at, status) in [(0x0003_C004, 0x0300_0000, 0x425), (0x0003_C004, 0x0400_0000, 0x425), (0x0003_C000, 0x0300_0000, 0x25), (0x0007_C000, 0x0700_0000, 0x25)] {
        let mut cpu = mapped(&[0x4E7B, 0x4007, 0x1080], REAL | 1, ON);
        cpu.set_d(4, register);
        cpu.set_a(0, at);
        steps(&mut cpu, 2);
        assert_eq!((exception(&cpu), frame(&cpu, 7)[6]), (Some(2), status), "{register:x} {at:x}");
    }
}

#[test]
fn programs_behind_tables() {
    // From the end of one page into the next one, which lies elsewhere, and then isn't there.
    let mut cpu = mapped(&[0x4ED0], REAL | 1, ON);
    set(&mut cpu, PAGE_AT + 4, (REAL + 0x3000) | 1);
    words(&mut cpu, REAL + 0xFFA, &[0x7205, 0x7406, 0x263C]);
    words(&mut cpu, REAL + 0x3000, &[0x1234, 0x5678, 0x4EF8, 0x0000]);
    cpu.set_a(0, AT + 0xFFA);
    steps(&mut cpu, 4);
    assert_eq!((cpu.d(1), cpu.d(2), cpu.d(3), cpu.pc()), (5, 6, 0x1234_5678, AT + 0x1004));
    let mut cpu = mapped(&[0x4ED0], REAL | 1, ON);
    words(&mut cpu, REAL + 0xFFA, &[0x7205, 0x7406, 0x263C]);
    cpu.set_a(0, AT + 0xFFA);
    cpu.run(cpu.count + 4);
    let words = frame(&cpu, 12);
    assert_eq!((exception(&cpu), words[2], words[6] & 0x507, cpu.d(2)), (Some(2), (AT + 0xFFE) as u16, 0x506, 6));
    assert_eq!((words[10] as u32) << 16 | words[11] as u32, AT + 0x1000);
}

#[test]
fn another_task() {
    // The same address in other tables: MOVEC to URP is enough here, as if PFLUSH had come with it.
    let mut cpu = mapped(&[0x4E7B, 0x3806, 0x1210, 0x4E7B, 0x4806, 0x1210], REAL | 1, ON);
    let second = 0x1_1000;
    set(&mut cpu, second + 4, (second + 0x200) | 2);
    set(&mut cpu, second + 0x208, (second + 0x400) | 2);
    set(&mut cpu, second + 0x40C, (REAL + 0x1000) | 1);
    (cpu.mem[REAL as usize + 0x10], cpu.mem[REAL as usize + 0x1010]) = (1, 2);
    cpu.set_d(3, ROOT);
    cpu.set_d(4, second);
    cpu.step();
    cpu.set_sr(0);
    cpu.step();
    assert_eq!(cpu.d(1) & 0xFF, 1);
    cpu.set_sr(0x2000);
    cpu.step();
    cpu.set_sr(0);
    cpu.step();
    assert_eq!(cpu.d(1) & 0xFF, 2);
}

#[test]
fn ptest_looks_where_the_function_code_says() {
    // MOVEC D3,DFC; MOVEC D5,URP; PTESTR (A0); MOVEC MMUSR,D1. Users have a table of their own here, without the page.
    for (dfc, there) in [(1, false), (2, false), (5, true), (6, true)] {
        let mut cpu = mapped(&[0x4E7B, 0x3001, 0x4E7B, 0x5806, 0xF568, 0x4E7A, 0x1805], REAL | 1, ON);
        cpu.set_d(3, dfc);
        cpu.set_d(5, 0x1_8000);
        steps(&mut cpu, 4);
        assert_eq!(cpu.d(1) & 1 != 0, there, "{dfc}");
    }
}
