/* link.ld for a program that needs nearly all of a small room (SMALL in crates/app): its constants are in the blocks of its code, which leaves the
   heap up to 2 MB more. So they could be executed, too, which hurts nobody but the app. */
ENTRY(_start)
PHDRS { code PT_LOAD FLAGS(5); data PT_LOAD FLAGS(6); }
SECTIONS {
    . = 0x200000000;
    .text : { KEEP(*(.text.start)) *(.text .text.*) } :code
    .rodata : ALIGN(64) { *(.rodata .rodata.*) *(.data.rel.ro .data.rel.ro.*) *(.got .got.*) } :code
    .data : ALIGN(2M) { *(.data .data.*) } :data
    .bss (NOLOAD) : ALIGN(16) { *(.bss .bss.*) *(COMMON) . = ALIGN(16); } :data
    __heap = .;
    /DISCARD/ : { *(.comment) *(.eh_frame*) *(.note*) }
}
