/* The firmware loads kernel8.img at 0x80000 and jumps to its first byte. */
ENTRY(_start)
SECTIONS
{
    . = 0x80000;
    __image_start = .;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    .rodata : ALIGN(16) { *(.rodata .rodata.*) }
    .data : ALIGN(16) { *(.data .data.*) }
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
       instead of its neighbour's stack. Scripts of the shell call themselves: crates/shell/tests/scripts.rs `stack` tells how much that takes. */
    .stack (NOLOAD) : ALIGN(2M) {
        __stacks = .;
        . += 6M;
        __stack_top = .;
        . += 3 * 6M;
    }
    __image_end = .;
    /DISCARD/ : { *(.comment) *(.eh_frame*) *(.note*) }
}
