/* Where every app finds itself: BASE and BLOCK in crates/app. Code, constants and data have different rights, so each begins a block. */
ENTRY(_start)
PHDRS { code PT_LOAD FLAGS(5); constants PT_LOAD FLAGS(4); data PT_LOAD FLAGS(6); }
SECTIONS {
    . = 0x200000000;
    .text : { KEEP(*(.text.start)) *(.text .text.*) } :code
    .rodata : ALIGN(2M) { *(.rodata .rodata.*) *(.data.rel.ro .data.rel.ro.*) *(.got .got.*) } :constants
    .data : ALIGN(2M) { *(.data .data.*) } :data
    .bss (NOLOAD) : ALIGN(16) { *(.bss .bss.*) *(COMMON) . = ALIGN(16); } :data
    __heap = .;
    /DISCARD/ : { *(.comment) *(.eh_frame*) *(.note*) }
}
