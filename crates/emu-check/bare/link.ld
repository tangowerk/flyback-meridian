/* QEMU's "virt": memory from 0x40000000, the device tree first. */
ENTRY(_start)
SECTIONS {
    . = 0x40200000;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    .rodata : ALIGN(16) { *(.rodata .rodata.*) }
    .data : ALIGN(16) { *(.data .data.*) }
    .bss (NOLOAD) : ALIGN(4096) { __bss = .; *(.bss .bss.*) *(COMMON) . = ALIGN(16); __bss_end = .; }
    /* Copies of a machine pass through the stack. */
    . = ALIGN(4096) + 16M;
    __stack = .;
    /DISCARD/ : { *(.comment) *(.eh_frame*) }
}
