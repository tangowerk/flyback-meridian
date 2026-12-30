; The first sector of a disk that sounds: nasm -f bin sound.asm -o sound.bin
; A note of the chip, a saw by DMA round and round, and the speaker, which gets another pitch with each block that the card has played.
        org 0x7C00
        bits 16
        cli
        cld
        xor ax, ax
        mov ds, ax
        mov es, ax
        mov ss, ax
        mov sp, 0x7C00
        mov si, notes
.next:  lodsw
        test al, al
        jz .ring
        mov dx, 0x388
        out dx, al
        inc dx
        mov al, ah
        out dx, al
        jmp .next

.ring:  mov di, 0x8000
        mov cx, 2048
.saw:   mov al, cl
        stosb
        loop .saw
        mov word [0x0F * 4], block
        mov [0x0F * 4 + 2], cs
        mov si, ports
.port:  lodsb
        test al, al
        jz .card
        mov dl, al
        xor dh, dh
        lodsb
        out dx, al
        jmp .port
.card:  in al, 0x21
        and al, 0x7F
        out 0x21, al
        in al, 0x61
        or al, 3
        out 0x61, al
        mov si, commands
        mov cx, commands.end - commands
        mov dx, 0x22C
.wait:  in al, dx
        test al, al
        js .wait
        lodsb
        out dx, al
        loop .wait
        sti
.idle:  hlt
        jmp .idle

block:  push ax
        push dx
        mov dx, 0x22E
        in al, dx
        add byte [pitch], 16
        mov al, [pitch]
        out 0x42, al
        mov al, 4
        out 0x42, al
        mov al, 0x20
        out 0x20, al
        pop dx
        pop ax
        iret

pitch:  db 0
notes:  db 0x20, 0x21, 0x40, 0x10, 0x60, 0xF0, 0x80, 0x0F, 0x23, 0x21, 0x43, 1, 0x63, 0xF0, 0x83, 0x0F, 0xC0, 0x36, 0xA0, 0x44, 0xB0, 0x32, 0
; DMA 1: 2048 bytes at 8000h, again and again; the third counter makes a square wave.
ports:  db 0x0A, 5, 0x0C, 5, 0x0B, 0x59, 2, 0, 2, 0x80, 0x83, 0, 3, 0xFF, 3, 7, 0x0A, 1, 0x43, 0xB6, 0
; 11025 Hz, blocks of 1024 bytes.
commands:
        db 0xD1, 0x41, 0x2B, 0x11, 0x48, 0xFF, 3, 0x1C
.end:
        times 510 - ($ - $$) db 0
        db 0x55, 0xAA
