; The first sector of the disk in the tests: nasm -f bin modem.asm -o modem.bin
; Finds COM1 as the BIOS does, dials with it, and shows what comes: that is fetched by interrupts. What is typed goes to the modem.
        org 0x7C00
        bits 16
        cld
        xor ax, ax
        mov ds, ax
        mov es, ax
        mov ss, ax
        mov sp, 0x7C00
        mov ax, 3
        int 0x10
        mov ax, 0x00E3          ; 9600 bits, 8N1
        xor dx, dx
        int 0x14
        mov dx, [0x400]         ; where the BIOS has found it
        mov si, none
        test dx, dx
        jz  tell
        mov word [0x0C * 4], came
        mov [0x0C * 4 + 2], cs
        add dx, 2               ; the FIFOs, 8 bytes
        mov al, 0x87
        out dx, al
        add dx, 2               ; DTR, RTS, OUT2
        mov al, 11
        out dx, al
        sub dx, 3               ; what is received
        mov al, 1
        out dx, al
        in  al, 0x21            ; IRQ 4
        and al, 0xEF
        out 0x21, al
        mov si, dial
.next:  lodsb
        test al, al
        jz  show
        call send
        jmp .next

show:   sti
        hlt
.more:  mov bx, [taken]
        cmp bx, [put]
        je  .key
        mov al, [buffer + bx]
        inc bl
        mov [taken], bx
        mov ah, 0x0E
        mov bx, 7
        int 0x10
        jmp .more
.key:   mov ah, 1
        int 0x16
        jz  show
        xor ah, ah
        int 0x16
        call send
        jmp show

send:   push dx
        mov ah, 1
        xor dx, dx
        int 0x14
        pop dx
        ret

tell:   lodsb
        test al, al
        jz  .end
        mov ah, 0x0E
        mov bx, 7
        int 0x10
        jmp tell
.end:   hlt
        jmp .end

came:   push ax
        push bx
        push dx
        mov dx, 0x3FA
.why:   in  al, dx
        test al, 1
        jnz .done
.all:   mov dx, 0x3FD
        in  al, dx
        test al, 1
        mov dx, 0x3FA
        jz  .why
        mov dx, 0x3F8
        in  al, dx
        mov bx, [put]
        mov [buffer + bx], al
        inc bl
        mov [put], bx
        jmp .all
.done:  mov al, 0x20
        out 0x20, al
        pop dx
        pop bx
        pop ax
        iret

none:   db "No COM1", 0
dial:   db "ATM0DTbbs.example", 13, 0
put:    dw 0
taken:  dw 0
        times 510 - ($ - $$) db 0
        dw 0xAA55
buffer  equ 0x8000
