; In place of DOS in the tests: nasm -f bin dos.asm -o dos.bin
; Sector 0 starts the active partition by its cylinder, head and sector. Sector 1 is that one's first: it takes the first file of the root folder,
; by the numbers that stand in it. The rest is this file, which shows what is in AUTOEXEC.BAT and starts nothing.
        bits 16
section start vstart=0x600
        cli
        xor ax, ax
        mov ds, ax
        mov es, ax
        mov ss, ax
        mov sp, 0x7C00
        sti
        cld
        mov si, 0x7C00
        mov di, 0x600
        mov cx, 256
        rep movsw
        jmp 0:begin
begin:  mov si, 0x7BE
        mov cx, 4
next:   cmp byte [si], 0x80
        je found
        add si, 16
        loop next
stop:   jmp stop
found:  mov dh, [si + 1]
        mov cx, [si + 2]
        mov ax, 0x0201
        mov bx, 0x7C00
        push dx
        int 0x13
        pop dx
        jc stop
        jmp 0:0x7C00
        times 510 - ($ - $$) db 0
        dw 0xAA55

section boot vstart=0x7C00 follows=start
        jmp short code
        nop
        db "OWN TEST"
        dw 512
per:    db 1
kept:   dw 1
tables: db 2
root:   dw 512
        dw 0
        db 0xF8
table:  dw 32
track:  dw 63
heads:  dw 16
hidden: dd 63
        times 62 - ($ - $$) db 0
code:   mov [drive], dl
        mov al, [tables]
        cbw
        mul word [table]
        add ax, [kept]
        add ax, [hidden]
        mov [rootat], ax
        mov bx, 0x8000
        mov cx, 1
        call read
        ; Its first file, all in a row from the first cluster on.
        mov ax, [root]
        mov cl, 4
        shr ax, cl
        add ax, [rootat]
        mov [data], ax
        mov cx, [0x8000 + 28]
        add cx, 511
        shr cx, 9
        mov bx, 0x9000
        mov si, 0x8000
        call read
        jmp 0:0x9000
; CX sectors from AX on to BX.
read:   push ax
        push cx
        xor dx, dx
        div word [track]
        inc dx
        mov cl, dl
        xor dx, dx
        div word [heads]
        mov ch, al
        ror ah, 2
        or cl, ah
        mov dh, dl
        mov dl, [drive]
        mov ax, 0x0201
        int 0x13
        jc $
        pop cx
        pop ax
        inc ax
        add bx, 512
        loop read
        ret
drive:  db 0
        times 500 - ($ - $$) db 0
; For the file: where the root folder and the clusters begin.
rootat: dw 0
data:   dw 0
        dw read
        times 510 - ($ - $$) db 0
        dw 0xAA55

section system vstart=0x9000 follows=boot
        mov ax, [0x7C00 + 500]
        mov cx, 32
        mov bx, 0xA000
        call [0x7C00 + 504]
        mov si, 0xA000
look:   mov di, name
        mov cx, 11
        push si
        repe cmpsb
        pop si
        je there
        add si, 32
        cmp byte [si], 0
        jne look
        jmp $
there:  mov ax, [si + 26]
        sub ax, 2
        mov cl, [0x7C00 + 13]
        xor ch, ch
        mul cx
        add ax, [0x7C00 + 502]
        mov di, [si + 28]
        mov bx, 0xA000
        push di
        call [0x7C00 + 504]
        pop di
        mov byte [0xA000 + di], 0
        mov ax, 3
        int 0x10
        mov si, 0xA000
print:  lodsb
        test al, al
        jz $
        mov ah, 0x0E
        mov bx, 7
        int 0x10
        jmp print
name:   db "AUTOEXECBAT"
