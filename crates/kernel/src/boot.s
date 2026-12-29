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
    ldr     x0, =0x30d00800
    msr     sctlr_el1, x0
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
    ldr     x0, =__stack_top
    mrs     x1, mpidr_el1
    and     x1, x1, #3
    msr     tpidrro_el0, x1             // cores.rs `who`: not with a guest
    mov     x2, #(6 << 20)              // from one stack to the next, link.ld
    madd    x0, x1, x2, x0
    mov     sp, x0
    bl      second_main

// None of them returns: an exception is reported, and the only interrupt is core 0 stopping another core (gic.rs).
.macro vector kind
    .balign 0x80
    mov     x0, #\kind
    b       fatal
.endm

.section .text.vectors, "ax"
.balign 0x800
vectors:
    .irp kind, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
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
