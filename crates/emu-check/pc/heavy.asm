; Never waits, for scripts/bench.py: nasm -f bin heavy.asm -o heavy.bin
; A moving pattern in 256 colours, drawn in memory with a table, multiplications, calls and words at odd addresses, and copied to the screen.
        org 0x7C00
        bits 16
        cld
        xor ax, ax
        mov ds, ax
        mov ss, ax
        mov sp, 0x7C00
        mov ax, 0x13
        int 0x10
        mov ax, 0x2000
        mov es, ax
        mov di, table           ; 256 bytes: 0, 1, 4, 9 ...
        xor cx, cx
fill:   mov al, cl
        mul al
        shr ax, 3
        mov [di], al
        inc di
        inc cl
        jnz fill
again:  inc word [time]
        xor di, di
        mov dx, 200
line:   mov cx, 160
        mov bp, dx
        add bp, [time]
        and bp, 255
        mov al, [table + bp]
        mov [row], al
pixel:  mov bx, cx
        add bx, [time]
        and bx, 255
        mov al, [table + bx]
        add al, [row]
        call mix
        mov [es:di], ax
        add di, 2
        dec cx
        jnz pixel
        dec dx
        jnz line
        push ds                 ; to the screen, from an odd address
        mov ax, 0x2000
        mov ds, ax
        mov ax, 0xA000
        mov es, ax
        mov si, 1
        xor di, di
        mov cx, 15999
        rep movsd
        pop ds
        mov ax, 0x2000
        mov es, ax
        jmp again
mix:    movzx eax, al
        imul eax, eax, 0x0101
        ror ax, 3
        xor ax, [time]
        ret
time:   dw 0
row:    db 0
        times 510 - ($ - $$) db 0
        dw 0xAA55
table   equ 0x7E00
