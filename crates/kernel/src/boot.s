// Entered by the firmware on core 0 at EL2, MMU and caches off. Goes to EL1 and calls main.

// From EL2 to EL1, to \to.
.macro to_el1 to
    mov     x0, #3                      // EL1 may use the counter and the physical timer
    msr     cnthctl_el2, x0
    msr     cntvoff_el2, xzr
    mov     x0, #0x33ff                 // no FP/SIMD traps
    msr     cptr_el2, x0
    mov     x0, #(1 << 31)              // EL1 is AArch64
    msr     hcr_el2, x0
    ldr     x0, =0x30d00800             // MMU and caches off, reserved bits as required
    msr     sctlr_el1, x0
    mov     x0, #0x3c5                  // EL1 with SP_EL1, interrupts masked
    msr     spsr_el2, x0
    adr     x0, \to
    msr     elr_el2, x0
    eret
.endm

.section .text.boot, "ax"
.global _start
_start:
.if FOR_QEMU
    b       1f
    .ascii  "QEMU"                      // luneo_beam_update::is_for_qemu
1:
.endif
    mov     x19, x0                     // device tree
    mrs     x0, mpidr_el1
    tst     x0, #3
    b.ne    park
    mrs     x0, CurrentEL
    lsr     x0, x0, #2
    cmp     x0, #1
    b.eq    el1
    cmp     x0, #2
    b.ne    park

    to_el1  el1

el1:
    mov     x0, #(3 << 20)              // FP/SIMD: the compiler uses it
    msr     cpacr_el1, x0
    ldr     x0, =vectors
    msr     vbar_el1, x0
    isb
    msr     tpidrro_el0, xzr            // cores.rs `who`
    ldr     x0, =__stack_top
    mov     sp, x0
    ldr     x0, =__bss_start
    ldr     x1, =__bss_end
1:  cmp     x0, x1
    b.hs    2f
    stp     xzr, xzr, [x0], #16
    b       1b
2:  mov     x0, x19
    bl      main

park:
    wfe
    b       park

// Cores 1 to 3 start here (cores.rs), at EL2 from the firmware or at EL1 from a kernel before, MMU and caches off. Its stack may only be used
// with the caches on: core 0's may hold old lines of it.
.global second_start
second_start:
    mrs     x0, CurrentEL
    lsr     x0, x0, #2
    cmp     x0, #2
    b.ne    second_el1
    to_el1  second_el1

second_el1:
    ldr     x0, =0x34d44800             // as above; guests may use wfe, dc zva, and dc cvau and ic ivau for code that they make
    msr     sctlr_el1, x0
    mov     x0, #1                      // and read the counter
    msr     cntkctl_el1, x0
    mov     x0, #(3 << 20)
    msr     cpacr_el1, x0
    ldr     x0, =vectors
    msr     vbar_el1, x0
    ldr     x0, =second_map
    ldp     x1, x2, [x0]
    ldr     x3, [x0, #16]
    msr     mair_el1, x1
    msr     tcr_el1, x2
    msr     ttbr0_el1, x3
    dsb     sy
    isb
    tlbi    vmalle1
    ic      iallu
    dsb     sy
    isb
    mrs     x0, sctlr_el1
    mov     x1, #0x1005                 // MMU, data cache, instruction cache
    orr     x0, x0, x1
    msr     sctlr_el1, x0
    isb

// Also where a core goes that was stopped or has crashed (cores.rs): nothing of what it did is left.
.global second_again
second_again:
    ldr     x0, =second_map             // the kernel's again
    ldr     x3, [x0, #16]
    msr     ttbr0_el1, x3
    isb
    ldr     x0, =__stack_top - (2 << 20)    // the upper half is for guests
    mrs     x1, mpidr_el1
    and     x1, x1, #3
    msr     tpidrro_el0, x1             // cores.rs `who`: not with a guest
    mov     x2, #(6 << 20)              // from one stack to the next, link.ld
    madd    x0, x1, x2, x0
    mov     sp, x0
    bl      second_main

// cores.rs `enter`: goes to EL0, to x3 with x0, x1 and x2, on the stack x4; x5: who it is then (TPIDRRO_EL0). Returns the guest's x0 and x1 when it
// says that it is done, with `svc #0`; one that is built in just returns. A guest finds nothing of the kernel's in the registers.
.global enter_guest
enter_guest:
    stp     x29, x30, [sp, #-176]!
    stp     x19, x20, [sp, #16]
    stp     x21, x22, [sp, #32]
    stp     x23, x24, [sp, #48]
    stp     x25, x26, [sp, #64]
    stp     x27, x28, [sp, #80]
    stp     d8, d9, [sp, #96]
    stp     d10, d11, [sp, #112]
    stp     d12, d13, [sp, #128]
    stp     d14, d15, [sp, #144]
    mrs     x9, fpcr
    str     x9, [sp, #160]
    msr     sp_el0, x4
    msr     tpidrro_el0, x5
    msr     tpidr_el0, xzr
    msr     elr_el1, x3
    mov     x3, x6
    mov     x9, #0x340                  // EL0, only core 0's interrupt is open
    msr     spsr_el1, x9
    msr     fpcr, xzr
    msr     fpsr, xzr
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    movi    v\n\().2d, #0
    .endr
    adr     x30, at_el0                 // which an app from a file can't even read
    .irp n, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29
    mov     x\n, xzr
    .endr
    eret
at_el0:
    svc     #0

// The guest is done. SP_EL1 is where enter_guest has left it.
from_el0:
    mrs     x9, tpidrro_el0
    and     x9, x9, #3
    msr     tpidrro_el0, x9
    ldr     x9, [sp, #160]
    msr     fpcr, x9
    ldp     d14, d15, [sp, #144]
    ldp     d12, d13, [sp, #128]
    ldp     d10, d11, [sp, #112]
    ldp     d8, d9, [sp, #96]
    ldp     x27, x28, [sp, #80]
    ldp     x25, x26, [sp, #64]
    ldp     x23, x24, [sp, #48]
    ldp     x21, x22, [sp, #32]
    ldp     x19, x20, [sp, #16]
    ldp     x29, x30, [sp], #176
    msr     daifclr, #2                 // as it was before the exception
    ret

// An app from a file lets the graphics chip draw (chip.rs) and goes on behind the svc. For it that is a call like any other, and it finds nothing of
// the kernel's in the registers. Core 0 can stop this core meanwhile.
draws:
    stp     x29, x30, [sp, #-48]!
    mrs     x2, elr_el1
    mrs     x3, spsr_el1
    stp     x2, x3, [sp, #16]
    mrs     x4, tpidrro_el0
    str     x4, [sp, #32]
    and     x4, x4, #3
    msr     tpidrro_el0, x4
    msr     daifclr, #2
    bl      app_draws
    msr     daifset, #2
    ldp     x2, x3, [sp, #16]
    msr     elr_el1, x2
    msr     spsr_el1, x3
    ldr     x4, [sp, #32]
    msr     tpidrro_el0, x4
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18
    mov     x\n, xzr
    .endr
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    movi    v\n\().2d, #0
    .endr
    ldp     x29, x30, [sp], #48
    eret

// A guest comes to a part of a stack for guests that is still shut (mmu.rs `Stacks`): 64 KB of it are opened, and it goes on as if nothing had been.
// Another core may do the same at the same time. x0 and x1 are on the stack.
opens_stack:
    and     x0, x0, #0x3f
    cmp     x0, #7                      // there is a table, but no page
    b.ne    no_stack
    stp     x2, x3, [sp, #-16]!
    mrs     x0, far_el1
    ldr     x1, =__stacks
    subs    x0, x0, x1
    b.lo    1f
    mov     x2, #(6 << 20)              // from one core's to the next, link.ld
    udiv    x3, x0, x2
    sub     x1, x3, #1
    cmp     x1, #3
    b.hs    1f
    msub    x0, x3, x2, x0
    subs    x0, x0, #(4 << 20)          // the upper third is for guests
    b.lo    1f
    lsr     x0, x0, #16
    ldr     x2, =guest_stack_pages
    add     x2, x2, x1, lsl #12
    add     x2, x2, x0, lsl #7
    .rept 8
    ldp     x0, x1, [x2]
    orr     x0, x0, #1
    orr     x1, x1, #1
    stp     x0, x1, [x2], #16
    .endr
    dsb     ishst
    isb
    ldp     x2, x3, [sp], #16
    ldp     x0, x1, [sp], #16
    eret
1:  ldp     x2, x3, [sp], #16
    b       no_stack

// cores.rs `run_tool`: goes to EL0 with all the registers that x0 has (luneo_beam_process::Registers), x1: who it is then. Returns when the tool stops for any
// reason, with its registers where they were: x0 is ESR_EL1, x1 FAR_EL1; x0 is all ones after `gic::pause`. Interrupts are masked before and after.
.global enter_tool
enter_tool:
    stp     x29, x30, [sp, #-176]!
    stp     x19, x20, [sp, #16]
    stp     x21, x22, [sp, #32]
    stp     x23, x24, [sp, #48]
    stp     x25, x26, [sp, #64]
    stp     x27, x28, [sp, #80]
    stp     d8, d9, [sp, #96]
    stp     d10, d11, [sp, #112]
    stp     d12, d13, [sp, #128]
    stp     d14, d15, [sp, #144]
    mrs     x9, fpcr
    stp     x9, x0, [sp, #160]
    msr     tpidrro_el0, x1
    ldp     x9, x10, [x0, #248]
    msr     sp_el0, x9
    msr     elr_el1, x10
    ldp     x9, x10, [x0, #264]
    and     x9, x9, #0xf0000000         // the conditions are the only flags that are the tool's own
    mov     x11, #0x340                 // EL0, only core 0's interrupt is open
    orr     x9, x9, x11
    msr     spsr_el1, x9
    msr     tpidr_el0, x10
    ldp     x9, x10, [x0, #280]
    msr     fpcr, x9
    msr     fpsr, x10
    .irp n, 0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30
    ldr     q\n, [x0, #(304 + 16 * \n)]
    .endr
    .irp n, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31
    ldr     q\n, [x0, #(304 + 16 * \n)]
    .endr
    .irp n, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30
    ldr     x\n, [x0, #(8 * \n)]
    .endr
    ldp     x0, x1, [x0]
    eret

// A tool has stopped. Its x0 and x1 are on the stack, x0 says why.
tool_paused:
    mov     x0, #-1
    b       tool_stops
from_tool:
    mrs     x0, esr_el1
tool_stops:
    str     x0, [sp, #-16]!
    ldr     x0, [sp, #(32 + 168)]
    .irp n, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30
    str     x\n, [x0, #(8 * \n)]
    .endr
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    str     q\n, [x0, #(304 + 16 * \n)]
    .endr
    ldr     x4, [sp], #16
    ldp     x2, x3, [sp], #16
    stp     x2, x3, [x0]
    mrs     x2, sp_el0
    mrs     x3, elr_el1
    stp     x2, x3, [x0, #248]
    mrs     x2, spsr_el1
    mrs     x3, tpidr_el0
    stp     x2, x3, [x0, #264]
    mrs     x2, fpcr
    mrs     x3, fpsr
    stp     x2, x3, [x0, #280]
    mov     x0, x4
    mrs     x1, far_el1
    mrs     x9, tpidrro_el0
    and     x9, x9, #3
    msr     tpidrro_el0, x9
    ldr     x9, [sp, #160]
    msr     fpcr, x9
    ldp     d14, d15, [sp, #144]
    ldp     d12, d13, [sp, #128]
    ldp     d10, d11, [sp, #112]
    ldp     d8, d9, [sp, #96]
    ldp     x27, x28, [sp, #80]
    ldp     x25, x26, [sp, #64]
    ldp     x23, x24, [sp, #48]
    ldp     x21, x22, [sp, #32]
    ldp     x19, x20, [sp, #16]
    ldp     x29, x30, [sp], #176
    ret

// None of them returns, except for a guest that is done or draws, and a tool: an exception is reported, and an interrupt is core 0 stopping another core
// (gic.rs), or only a tool that is there.
.macro vector kind
    .balign 0x80
    mov     x0, #\kind
    b       fatal
.endm

// `gic::pause` only means a tool: whoever else is there goes on. In kernels that measure (bench.rs) core 0 may only want to know where the other core is.
.macro interrupt kind
    .balign 0x80
    stp     x0, x1, [sp, #-16]!
    ldr     x0, =0xff842000             // gic.rs
    ldr     w1, [x0, #0xc]
    str     w1, [x0, #0x10]
    and     w1, w1, #0x3ff
    cmp     w1, #2
    b.ne    1f
    mrs     x0, tpidrro_el0
    tbnz    x0, #9, tool_paused         // cores.rs `TOOL`
    b       2f
1:
.if samples
    cmp     w1, #1
    b.ne    3f
    ldr     x0, =sampled
    mrs     x1, elr_el1
    str     x1, [x0]
    dsb     sy
    b       2f
3:
.endif
    ldp     x0, x1, [sp], #16
    mov     x0, #\kind
    b       fatal
2:  ldp     x0, x1, [sp], #16
    eret
.endm

.section .text.vectors, "ax"
.balign 0x800
vectors:
    .irp kind, 0, 1, 2, 3, 4
    vector \kind
    .endr
    interrupt 5
    .irp kind, 6, 7
    vector \kind
    .endr
    .balign 0x80                        // 8: from a tool or a guest
    stp     x0, x1, [sp, #-16]!
    mrs     x0, tpidrro_el0
    tbnz    x0, #9, from_tool
    mrs     x0, esr_el1
    ubfx    x1, x0, #26, #6
    cmp     x1, #0x24                   // it can't get to some data
    b.eq    opens_stack
no_stack:
    ldp     x0, x1, [sp], #16
    mrs     x9, esr_el1
    mov     w10, #0x56000000            // svc #0
    cmp     x9, x10
    b.eq    from_el0
    add     w10, w10, #2                // svc #2
    cmp     x9, x10
    b.eq    draws
    mov     x4, x0                      // what it says with svc #1
    mov     x5, x1
    mov     x0, #8
    b       fatal
    interrupt 9
    .irp kind, 10, 11, 12, 13, 14, 15
    vector \kind
    .endr
fatal:
    ldr     x1, =__trouble_top          // the old stack may be the problem, and other cores may still need what is on it
    mrs     x3, mpidr_el1
    and     x3, x3, #3
    msr     tpidrro_el0, x3             // the kernel again
    sub     x1, x1, x3, lsl #16
    mov     sp, x1
    mrs     x1, esr_el1
    mrs     x2, elr_el1
    mrs     x3, far_el1
    bl      exception
