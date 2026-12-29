/* The firmware loads kernel8.img at 0x80000 and jumps to its first byte. */
ENTRY(_start)
SECTIONS
{
    . = 0x80000;
    __image_start = .;
    /* Guests may read up to __constants_end and run up to __text_end, nothing behind it (mmu.rs): pages of their own. */
    /* The vectors jump to code of the start, and such a jump goes no further than 1 MB. */
    .text : { KEEP(*(.text.boot)) *(.text.vectors) *(.text .text.*) }
    __text_end = ALIGN(4K);
    .rodata : ALIGN(4K) { *(.rodata .rodata.*) }
    __constants_end = ALIGN(4K);
    .data : ALIGN(4K) { *(.data .data.*) }
    .bss (NOLOAD) : ALIGN(16) {
        __bss_start = .;
        *(.bss .bss.*) *(COMMON)
        . = ALIGN(16);
        __bss_end = .;
    }
    /* For the report when something went wrong: the core's own stack may be the reason. */
    .trouble (NOLOAD) : ALIGN(16) {
        . += 4 * 64K;
        __trouble_top = .;
    }
    /* One for each core, 4 MB, and below each 2 MB that the memory map leaves out (mmu.rs): who needs more than it has gets an exception
       instead of its neighbour's stack. The lower half of those of cores 1 to 3 is for the kernel, the upper one for guests: a guest that uses
       up its own ends in memory that it may not touch. Scripts of the shell call themselves: crates/shell/tests/scripts.rs `stack` tells how much that takes. */
    .stack (NOLOAD) : ALIGN(2M) {
        __stacks = .;
        . += 6M;
        __stack_top = .;
        . += 3 * 6M;
    }
    __image_end = .;
    /DISCARD/ : { *(.comment) *(.eh_frame*) *(.note*) }
}
