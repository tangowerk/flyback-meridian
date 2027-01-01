; The first sector of a disk in the tests: nasm -f bin high.asm -o high.bin
; A picture of 640 by 480 with 256 colours by VESA's BIOS: through the window; after a key it begins elsewhere; after another one the same mode
; with all of its memory in one row, where the processor writes at the end of it; after a third one text again.
        org 0x7C00
        bits 16
        cld
        xor ax, ax
        mov ds, ax
        mov es, ax
        mov ss, ax
        mov sp, 0x7C00
        ; What there is: 0:8000h the card, 0:8200h the mode.
        mov dword [0x8000], "VBE2"
        mov ax, 0x4F00
        mov di, 0x8000
        int 0x10
        mov ax, 0x4F01
        mov cx, 0x101
        mov di, 0x8200
        int 0x10
        mov ax, 0x4F02
        mov bx, 0x101
        int 0x10
        mov [0x8400], ax
        ; Colours of 8 bits: number 1 is 563412h.
        mov ax, 0x4F08
        mov bx, 0x0800
        int 0x10
        mov [0x8402], bx
        mov ax, 0x4F09
        xor bx, bx
        mov cx, 1
        mov dx, 1
        mov di, colour
        int 0x10
        ; The byte at B:O is B + the upper half of O.
        mov ax, 0xA000
        mov es, ax
        xor dx, dx
bank:   mov ax, 0x4F05
        xor bx, bx
        int 0x10
        xor di, di
.fill:  mov ax, di
        mov al, ah
        add al, dl
        stosb
        test di, di
        jnz .fill
        inc dx
        cmp dx, 5
        jb bank
        ; And read again.
        mov ax, 0x4F05
        xor bx, bx
        mov dx, 3
        int 0x10
        mov al, [es:0x0900]
        mov [0x8404], al
        call key

        mov ax, 0x4F07
        xor bx, bx
        mov cx, 16
        mov dx, 2
        int 0x10
        call key

        mov ax, 0x4F02
        mov bx, 0x4101
        int 0x10
        ; A segment of 4 GB, left over from protected mode.
        cli
        lgdt [table]
        mov eax, cr0
        or al, 1
        mov cr0, eax
        mov bx, 8
        mov fs, bx
        and al, 0xFE
        mov cr0, eax
        sti
        mov ebx, [0x8228]
        mov byte [fs:ebx + 640 * 480 - 1], 15
        mov byte [fs:ebx + 0xFFFFF], 77
        mov al, [fs:ebx + 0xFFFFF]
        mov [0x8405], al
        call key
        mov ax, 3
        int 0x10
        mov ax, 0x0E00 + "3"
        int 0x10
stop:   hlt
        jmp stop

key:    xor ah, ah
        int 0x16
        ret

colour: db 0x12, 0x34, 0x56, 0
gdt:    dq 0
        dw 0xFFFF, 0, 0x9200, 0x00CF
table:  dw $ - gdt - 1
        dd gdt
        times 510 - ($ - $$) db 0
        dw 0xAA55
