; The first sector of a disk that never rests, for scripts/bench.py: nasm -f bin heavy.asm -o heavy.bin
; In protected mode it does what games of that time do most: columns of a texture through a table of colours, by a call for each; a list that is
; followed and compared; then all of it goes to the screen.
        org 0x7C00
        bits 16
        cli
        cld
        xor ax, ax
        mov ds, ax
        mov es, ax
        mov ss, ax
        mov sp, 0x7C00
        mov ax, 0x13
        int 0x10
        cli
        lgdt [table]
        mov eax, cr0
        or al, 1
        mov cr0, eax
        jmp 8:begin

        bits 32
WIDTH   equ 320
HEIGHT  equ 200
SCREEN  equ 0x20000
TEXTURE equ 0x10000             ; 64 columns of 128
COLOURS equ 0x18000             ; 32 tables of 256
NODES   equ 0x1A000             ; 256 of 16 bytes: x, y, two places

begin:  mov ax, 16
        mov ds, ax
        mov es, ax
        mov ss, ax
        mov esp, 0x7C00
        mov edi, TEXTURE
        mov ecx, 0x2000
.dots:  mov eax, ecx
        shr eax, 3
        xor eax, ecx
        stosb
        loop .dots
        mov edi, COLOURS
        mov ecx, 0x2000
.shade: mov eax, ecx
        shr eax, 8
        add eax, ecx
        stosb
        loop .shade
        xor ecx, ecx
.nodes: imul eax, ecx, 0x9E3779B1
        mov [NODES + ecx * 8], eax
        ror eax, 13
        mov [NODES + ecx * 8 + 4], eax
        mov eax, ecx
        and eax, 0xFE
        lea eax, [eax * 8 + 16]
        and eax, 0xFF0
        mov [NODES + ecx * 8 + 8], eax
        xor eax, 0x5A0
        mov [NODES + ecx * 8 + 12], eax
        add ecx, 2
        cmp ecx, 512
        jb .nodes

picture:
        inc dword [turn]
        ; Down a tree, once for each column: the side of a line that a point is on.
        mov dword [column], 0
.column:
        mov esi, [column]
        add esi, [turn]
        shl esi, 16
        xor ebx, ebx
        mov ecx, 12
.node:  mov eax, [NODES + ebx]
        imul esi
        mov ebp, edx
        mov eax, [NODES + ebx + 4]
        imul dword [turn]
        cmp ebp, eax
        jl .other
        mov ebx, [NODES + ebx + 8]
        jmp .went
.other: mov ebx, [NODES + ebx + 12]
.went:  dec ecx
        jnz .node
        ; From there on a column with its texture, step and shade.
        shr ebx, 2
        add ebx, [column]
        mov eax, ebx
        and eax, 63
        shl eax, 7
        lea esi, [TEXTURE + eax]
        and ebx, 31
        shl ebx, 8
        add ebx, COLOURS
        mov edi, [column]
        add edi, SCREEN
        call draw
        inc dword [column]
        cmp dword [column], WIDTH
        jb .column
        mov esi, SCREEN
        mov edi, 0xA0000
        mov ecx, WIDTH * HEIGHT / 4
        rep movsd
        jmp picture

; ESI: a column of the texture, EBX: a table of colours, EDI: where on the screen.
draw:   mov ebp, HEIGHT / 2
        mov edx, [turn]
        shl edx, 10
        push ebx
.dots:  mov ecx, edx
        shr ecx, 16
        and ecx, 127
        movzx eax, byte [esi + ecx]
        test al, al
        jz .hole
        mov al, [ebx + eax]
        mov [edi], al
        mov [edi + WIDTH], al
.hole:  add edi, WIDTH * 2
        add edx, 0xB000
        dec ebp
        jnz .dots
        pop ebx
        ret

        align 4
turn:   dd 0
column: dd 0
gdt:    dq 0, 0x00CF9B000000FFFF, 0x00CF93000000FFFF
table:  dw $ - gdt - 1
        dd gdt

        times 510 - ($ - $$) db 0
        dw 0xAA55
