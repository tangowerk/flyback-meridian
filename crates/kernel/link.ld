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
    .stack (NOLOAD) : ALIGN(16) {
        /* Scripts of the shell call themselves: crates/shell/tests/scripts.rs `stack` tells how much that takes. */
        . += 4M;
        __stack_top = .;
        . += 4M;
        __second_stack_top = .;
        /* Of cores 2 and 3; boot.s counts on 4 MB for each. */
        . += 8M;
    }
    __image_end = .;
    /DISCARD/ : { *(.comment) *(.eh_frame*) *(.note*) }
}
