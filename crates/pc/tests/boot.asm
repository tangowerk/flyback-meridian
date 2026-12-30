; The first sector of the disk in the tests: nasm -f bin boot.asm -o boot.bin
; Says hello, waits for a key and repeats it, writes what it read of sector 2 to sector 3 the other way round, waits nine ticks of the clock,
; and draws: 256 colours, and after another key the same without "chain 4" and split in the middle.
        org 0x7C00
        bits 16
        cld
        xor ax, ax
        mov ds, ax
        mov es, ax
        mov ss, ax
        mov sp, 0x7C00
        mov [drive], dl
        mov ax, 3
        int 0x10
        mov si, hello
print:  lodsb
        test al, al
        jz .end
        mov ah, 0x0E
        mov bx, 7
        int 0x10
        jmp print
.end:   xor ah, ah
        int 0x16
        mov ah, 0x0E
        int 0x10

        mov ax, 0x0201
        mov cx, 3
        call disk
        mov si, buffer
        mov cx, 256
turn:   not word [si]
        add si, 2
        loop turn
        mov ax, 0x0301
        mov cx, 4
        call disk

        mov bx, [0x46C]
ticks:  hlt
        mov ax, [0x46C]
        sub ax, bx
        cmp ax, 9
        jb ticks

        mov ax, 0x13
        int 0x10
        mov ax, 0xA000
        mov es, ax
        xor di, di
draw:   mov ax, di              ; every pixel its address
        stosb
        test di, di
        jnz draw
        mov dx, 0x3C8           ; colour 1 is red
        mov al, 1
        out dx, al
        inc dx
        mov al, 63
        out dx, al
        xor al, al
        out dx, al
        out dx, al
        xor ah, ah
        int 0x16

        mov dx, 0x3C4
        mov ax, 0x0604
        out dx, ax
        mov ax, 0x0202          ; plane 1 alone, all of it
        out dx, ax
        xor di, di
        mov cx, 0x8000
        mov ax, 0x0101
        rep stosw
        mov dx, 0x3D4
        mov ax, 0x0014
        out dx, ax
        mov ax, 0xE317
        out dx, ax
        mov ax, 0x0F07          ; the picture is split after line 199: bits 8 and 9 are here
        out dx, ax
        mov ax, 0x0109          ; and here, with two lines for each of the picture
        out dx, ax
        mov ax, 0xC718
        out dx, ax
        mov ax, 0x400C          ; begins at 4000h, below the split at 0
        out dx, ax
end:    hlt
        jmp end

disk:   mov bx, buffer
        mov dl, [drive]
        xor dh, dh
        int 0x13
        jnc .good
        mov byte [buffer], 0xEE
.good:  ret

hello:  db "Hello, 486", 13, 10, 0
drive:  db 0
        times 510 - ($ - $$) db 0
        dw 0xAA55
buffer equ 0x8000
