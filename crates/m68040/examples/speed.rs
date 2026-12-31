//! How many instructions a second: four small loops, with and without the MMU. `cargo run --release -p luneo-beam-m68040 --example speed`.
//! The numbers are only good for comparing one version with another on the same computer.

#[path = "../tests/machine/mod.rs"]
mod machine;

use luneo_beam_m68040::float::Float;
use machine::*;
use std::time::Instant;

/// Sums, shifts, comparisons and branches in registers.
const INTEGER: &[u16] = &[
    0xD081, // again: add.l d1,d0
    0xB182, // eor.l d0,d2
    0xE688, // lsr.l #3,d0
    0x5E82, // addq.l #7,d2
    0xB682, // cmp.l d2,d3
    0x6402, // bcc.s over
    0x5284, // addq.l #1,d4
    0x3A02, // over: move.w d2,d5
    0x4885, // ext.w d5
    0x5381, // subq.l #1,d1
    0x66EA, // bne.s again
    0x60E8, // bra.s again
];

/// Copies 1 KB, then goes through bytes and a table.
const MEMORY: &[u16] = &[
    0x207C, 0, 0x4000, // again: movea.l #$4000,a0
    0x227C, 0, 0x5000, // movea.l #$5000,a1
    0x303C, 0x00FF, // move.w #255,d0
    0x22D8, // copy: move.l (a0)+,(a1)+
    0x51C8, 0xFFFC, // dbf d0,copy
    0x323C, 0x00FF, // move.w #255,d1
    0x7400, // moveq #0,d2
    0x1418, // look: move.b (a0)+,d2
    0x3630, 0x2200, // move.w (a0,d2.w*2),d3
    0xD769, 0x0010, // add.w d3,$10(a1)
    0x51C9, 0xFFF4, // dbf d1,look
    0x60D4, // bra.s again
];

/// Calls: a frame, registers saved, a parameter from the stack.
const CALLS: &[u16] = &[
    0x2F01, // again: move.l d1,-(a7)
    0x4EB9, 0, 0x100C, // jsr sub
    0x588F, // addq.l #4,a7
    0x60F4, // bra.s again
    0x4E56, 0xFFF8, // sub: link a6,#-8
    0x48E7, 0x3020, // movem.l d2/d3/a2,-(a7)
    0x242E, 0x0008, // move.l 8(a6),d2
    0x2D42, 0xFFFC, // move.l d2,-4(a6)
    0x2602, // move.l d2,d3
    0xE58B, // lsl.l #2,d3
    0xD682, // add.l d2,d3
    0x2003, // move.l d3,d0
    0x4CDF, 0x040C, // movem.l (a7)+,d2/d3/a2
    0x4E5E, // unlk a6
    0x4E75, // rts
];

/// Products, a sum, a comparison and copies between registers.
const FLOAT: &[u16] = &[
    0xF200, 0x0200, // again: fmove.x fp0,fp4
    0xF200, 0x1223, // fmul.x fp4,fp4
    0xF200, 0x0680, // fmove.x fp1,fp5
    0xF200, 0x16A3, // fmul.x fp5,fp5
    0xF200, 0x04A3, // fmul.x fp1,fp1
    0xF200, 0x1300, // fmove.x fp4,fp6
    0xF200, 0x1722, // fadd.x fp5,fp6
    0xF200, 0x1E38, // fcmp.x fp7,fp4
    0xF292, 0x0006, // fbgt over
    0xF200, 0x0800, // fmove.x fp2,fp0
    0xF200, 0x0C80, // over: fmove.x fp3,fp1
    0x60D2, // bra.s again
];

fn measure(name: &str, code: &[u16], with_tables: bool) {
    let mut cpu = machine(code);
    if with_tables {
        // 4 KB pages, all where they are, through real tables.
        for i in 0..64 {
            set(&mut cpu, 0x1_0400 + 4 * i, i << 12 | 1);
        }
        set(&mut cpu, 0x1_0200, 0x1_0402);
        set(&mut cpu, 0x1_0000, 0x1_0202);
        words(&mut cpu, 0x6000, &[0x4E7B, 0x0807, 0x4E7B, 0x1003]);
        cpu.set_pc(0x6000);
        cpu.set_d(0, 0x1_0000);
        cpu.set_d(1, 0x8000);
        steps(&mut cpu, 2);
        cpu.set_pc(CODE);
    }
    for (i, f) in [0.1, 0.2, -0.7, 0.3, 0.0, 0.0, 0.0, 4.0].into_iter().enumerate() {
        cpu.fpu.r[i] = Float::from_double(f64::to_bits(f));
    }
    let mut best = 0.0f64;
    for _ in 0..5 {
        let (begin, count) = (Instant::now(), cpu.count);
        cpu.run(count + 40_000_000);
        best = best.max((cpu.count - count) as f64 / begin.elapsed().as_secs_f64() / 1e6);
    }
    assert!(!cpu.is_halted() && !cpu.is_stopped() && exception(&cpu).is_none());
    println!("{name:8} {:7.0} million instructions a second{}", best, if with_tables { ", with tables" } else { "" });
}

fn main() {
    for with_tables in [false, true] {
        for (name, code) in [("integer", INTEGER), ("memory", MEMORY), ("calls", CALLS), ("float", FLOAT)] {
            measure(name, code, with_tables);
        }
    }
}
