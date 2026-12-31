//! Against the assembler of the compiler, and by running it: only on ARM (`scripts/arm-test.sh` does that on other computers).
#![cfg(target_arch = "aarch64")]

use core::arch::global_asm;
use luneo_beam_jit::{Asm, Cond, Reg, Shift, Size::*, ZR};

macro_rules! same {
    ($(($text:literal, $a:ident => $make:expr))*) => {
        global_asm!(".pushsection .rodata", ".balign 4", ".global luneo_beam_jit_right", "luneo_beam_jit_right:", $($text,)* ".popsection");
        const TEXTS: &[&str] = &[$($text),*];

        #[test]
        fn as_the_assembler() {
            unsafe extern "C" {
                static luneo_beam_jit_right: u32;
            }
            // SAFETY: one word for each of the texts.
            let right = unsafe { core::slice::from_raw_parts(&raw const luneo_beam_jit_right, TEXTS.len()) };
            let mut asm = Asm::default();
            $({ let $a = &mut asm; $make; })*
            assert_eq!(asm.words().len(), TEXTS.len());
            for (i, (ours, right)) in asm.words().iter().zip(right).enumerate() {
                assert_eq!(ours, right, "{}: {ours:08x}, not {right:08x}", TEXTS[i]);
            }
        }
    };
}

const fn r(n: u8) -> Reg {
    Reg(n)
}

same! {
    ("br x9", a => a.br(r(9)))
    ("blr x30", a => a.blr(r(30)))
    ("ret", a => a.ret())
    ("mov w3, #0", a => a.mov_num(W, r(3), 0))
    ("mov w3, #0x1234", a => a.mov_num(W, r(3), 0x1234))
    ("mov w3, #0x12340000", a => a.mov_num(W, r(3), 0x1234_0000))
    ("mov w3, #-1", a => a.mov_num(W, r(3), 0xFFFF_FFFF))
    ("mov w3, #-6", a => a.mov_num(W, r(3), -6i32 as u64))
    ("mov x3, #-6", a => a.mov_num(X, r(3), -6i64 as u64))
    ("movz x3, #0x1234, lsl #32", a => a.mov_num(X, r(3), 0x1234_0000_0000))
    ("mov w1, w28", a => a.mov(W, r(1), r(28)))
    ("mov x1, x28", a => a.mov(X, r(1), r(28)))
    ("add w1, w2, w3", a => a.add(W, r(1), r(2), r(3)))
    ("add x1, x2, x3, lsl #3", a => a.add_by(X, r(1), r(2), r(3), Shift::Lsl(3)))
    ("sub w1, w2, w3", a => a.sub(W, r(1), r(2), r(3)))
    ("adds w1, w2, w3, asr #5", a => a.adds_by(W, r(1), r(2), r(3), Shift::Asr(5)))
    ("subs wzr, w2, w3, lsl #24", a => a.subs_by(W, ZR, r(2), r(3), Shift::Lsl(24)))
    ("cmp x2, x3", a => a.cmp(X, r(2), r(3)))
    ("and w1, w2, w3, lsr #4", a => a.and_by(W, r(1), r(2), r(3), Shift::Lsr(4)))
    ("orr w1, w2, w3", a => a.orr(W, r(1), r(2), r(3)))
    ("eor w1, w2, w3", a => a.eor(W, r(1), r(2), r(3)))
    ("bic w1, w2, w3", a => a.bic(W, r(1), r(2), r(3)))
    ("mvn w1, w3", a => a.mvn(W, r(1), r(3)))
    ("add x1, x2, w3, uxtw", a => a.add_long(r(1), r(2), r(3)))
    ("add w1, w2, #4095", a => a.add_num(W, r(1), r(2), 4095))
    ("sub sp, sp, #96", a => a.sub_num(X, ZR, ZR, 96))
    ("add w1, w2, w3, sxth #2", a => a.add_half(r(1), r(2), r(3), 2))
    ("adcs w1, w2, w3", a => a.adcs(W, r(1), r(2), r(3)))
    ("sbcs x1, x2, x3", a => a.sbcs(X, r(1), r(2), r(3)))
    ("msub w1, w2, w3, w4", a => a.msub(W, r(1), r(2), r(3), r(4)))
    ("sdiv w1, w2, w3", a => a.sdiv(W, r(1), r(2), r(3)))
    ("udiv x1, x2, x3", a => a.udiv(X, r(1), r(2), r(3)))
    ("clz w1, w2", a => a.clz(W, r(1), r(2)))
    ("adds w1, w2, #5", a => a.adds_num(W, r(1), r(2), 5))
    ("subs x1, x2, #4095", a => a.subs_num(X, r(1), r(2), 4095))
    ("bfxil w1, w2, #24, #8", a => a.bfxil(W, r(1), r(2), 24, 8))
    ("mrs x5, nzcv", a => a.flags_to(r(5)))
    ("msr nzcv, x5", a => a.flags_from(r(5)))
    ("bl . + 8", a => a.bl_far(0, 4 * a.len() + 8))
    ("cmp w1, #7", a => a.cmp_num(W, r(1), 7))
    ("sub w1, w2, #4", a => a.add_any(r(1), r(2), -4i32 as u32, r(5)))
    ("add w1, w2, #0xa0, lsl #12", a => a.add_any(r(1), r(2), 0xA0000, r(5)))
    ("and w1, w2, #0xfffff000", a => a.and_ones(r(1), r(2), 12, 20))
    ("and w1, w2, #0xff", a => a.and_ones(r(1), r(2), 0, 8))
    ("eor w1, w2, #0x80000000", a => a.eor_ones(r(1), r(2), 31, 1))
    ("orr w1, w2, #0x10", a => a.orr_ones(r(1), r(2), 4, 1))
    ("ubfx w1, w2, #12, #8", a => a.ubfx(W, r(1), r(2), 12, 8))
    ("ubfx x1, x2, #32, #1", a => a.ubfx(X, r(1), r(2), 32, 1))
    ("sbfx w1, w2, #8, #8", a => a.sbfx(W, r(1), r(2), 8, 8))
    ("sxtw x1, w2", a => a.sbfx(X, r(1), r(2), 0, 32))
    ("bfi w1, w2, #8, #8", a => a.bfi(W, r(1), r(2), 8, 8))
    ("bfxil w1, w2, #0, #16", a => a.bfi(W, r(1), r(2), 0, 16))
    ("bfi x1, x2, #32, #32", a => a.bfi(X, r(1), r(2), 32, 32))
    ("lsl w1, w2, #5", a => a.lsl_num(W, r(1), r(2), 5))
    ("lsl x1, x2, #63", a => a.lsl_num(X, r(1), r(2), 63))
    ("lsr w1, w2, #5", a => a.lsr_num(W, r(1), r(2), 5))
    ("asr x1, x2, #5", a => a.asr_num(X, r(1), r(2), 5))
    ("extr w1, w2, w3, #7", a => a.extr(W, r(1), r(2), r(3), 7))
    ("extr x1, x2, x3, #40", a => a.extr(X, r(1), r(2), r(3), 40))
    ("lsl w1, w2, w3", a => a.lsl(W, r(1), r(2), r(3)))
    ("lsr x1, x2, x3", a => a.lsr(X, r(1), r(2), r(3)))
    ("asr w1, w2, w3", a => a.asr(W, r(1), r(2), r(3)))
    ("ror w1, w2, w3", a => a.ror(W, r(1), r(2), r(3)))
    ("mul w1, w2, w3", a => a.mul(W, r(1), r(2), r(3)))
    ("smull x1, w2, w3", a => a.smull(r(1), r(2), r(3)))
    ("umull x1, w2, w3", a => a.umull(r(1), r(2), r(3)))
    ("rev w1, w2", a => a.rev(W, r(1), r(2)))
    ("rev x1, x2", a => a.rev(X, r(1), r(2)))
    ("rev16 w1, w2", a => a.rev16(r(1), r(2)))
    ("cset w1, lo", a => a.cset(r(1), Cond::Lo))
    ("csel w1, w2, w3, gt", a => a.csel(W, r(1), r(2), r(3), Cond::Gt))
    ("ldrb w1, [x2, #5]", a => a.ldr(0, r(1), r(2), 5))
    ("ldrh w1, [x2, #6]", a => a.ldr(1, r(1), r(2), 6))
    ("ldr w1, [x2, #16380]", a => a.ldr(2, r(1), r(2), 16380))
    ("ldr x1, [x2, #8]", a => a.ldr(3, r(1), r(2), 8))
    ("strb w1, [x2]", a => a.str(0, r(1), r(2), 0))
    ("str x1, [sp, #16]", a => a.str(3, r(1), ZR, 16))
    ("ldrb w1, [x2, w3, uxtw]", a => a.ldr_at(0, r(1), r(2), r(3)))
    ("ldrh w1, [x2, w3, uxtw]", a => a.ldr_at(1, r(1), r(2), r(3)))
    ("ldr w1, [x2, w3, uxtw]", a => a.ldr_at(2, r(1), r(2), r(3)))
    ("ldrsb w1, [x2, w3, uxtw]", a => a.ldrs_at(0, r(1), r(2), r(3)))
    ("ldrsh w1, [x2, w3, uxtw]", a => a.ldrs_at(1, r(1), r(2), r(3)))
    ("str w1, [x2, w3, uxtw]", a => a.str_at(2, r(1), r(2), r(3)))
    ("ldp w1, w2, [x3, #-8]", a => a.ldp(W, r(1), r(2), r(3), -8))
    ("stp x1, x2, [sp, #16]", a => a.stp(X, r(1), r(2), ZR, 16))
    ("1: b 1b", a => { let l = a.label(); a.place(l); a.b(l) })
    ("b.hs 2f", a => { let l = a.label(); a.b_if(Cond::Hs, l); a.cbz(W, r(1), l); a.cbnz(X, r(2), l); a.tbz(r(3), 5, l); a.tbnz(r(4), 33, l); a.ldr_data(X, r(5), l); a.ldr_data(W, r(6), l); a.adr(r(7), l); a.place(l) })
    ("cbz w1, 2f", _a => {})
    ("cbnz x2, 2f", _a => {})
    ("tbz w3, #5, 2f", _a => {})
    ("tbnz x4, #33, 2f", _a => {})
    ("ldr x5, 2f", _a => {})
    ("ldr w6, 2f", _a => {})
    ("adr x7, 2f", _a => {})
    ("2: nop", a => a.word(0xD503_201F))
}

#[test]
fn any_number() {
    // How many instructions it takes, and what a processor would make of them.
    for value in [0u64, 1, 0xFFFF, 0x1_0000, 0xFFFF_FFFF, 0x1234_5678, 0xFFFF_1234, u64::MAX, 0xFFFF_FFFF_0000_1234, 0x0123_4567_89AB_CDEF] {
        for size in [W, X] {
            let mut a = Asm::default();
            a.mov_num(size, r(1), value);
            let mut v = 0u64;
            for word in a.words() {
                let (part, shift) = ((word >> 5 & 0xFFFF) as u64, 16 * (word >> 21 & 3));
                v = match word >> 29 & 3 {
                    0 => !(part << shift),
                    2 => part << shift,
                    _ => v & !(0xFFFF << shift) | part << shift,
                };
            }
            let mask = if size == X { !0 } else { 0xFFFF_FFFF };
            assert_eq!(v & mask, value & mask, "{value:x}");
        }
    }
}
