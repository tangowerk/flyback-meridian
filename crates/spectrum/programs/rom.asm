; A ROM of our own for tests, in place of the one that isn't here. It shows all colours, waits for Enter, and loads a program from tape: a header of 17
; bytes as the real one has it, where the third word is how long a turbo block's bit takes (0: a usual block), and then the program, which it
; jumps to. Its routine for a block begins and ends where the real one does, with the same first bytes: by them the quick way is found.
        .module rom
        .area CODE (ABS)
pictures = 0x5c00
limit   = 0x5c02
header  = 0x5b00
        .org 0x0000
        di
        ld sp, #0x7f00
        jp start
        .org 0x0038
        push af
        push hl
        ld hl, (pictures)
        inc hl
        ld (pictures), hl
        pop hl
        pop af
        ei
        ret

start:  im 1
        ld a, #1
        out (0xfe), a
; Stripes, and a row of colours below the other.
        ld hl, #0x4000
        ld bc, #0x1800
dots:   ld a, h
        and #1
        ld a, #0xf0
        jr z, even
        ld a, #0xcc
even:   ld (hl), a
        inc hl
        dec bc
        ld a, b
        or c
        jr nz, dots
        ld bc, #0x0300
        xor a
inks:   ld (hl), a
        inc a
        inc hl
        dec c
        jr nz, inks
        djnz inks
        ei
wait:   halt
        xor a                   ; any key: the first colour is another one
        in a, (0xfe)
        ld (0x5800), a
        ld a, #0xbf             ; the half row with Enter
        in a, (0xfe)
        rra
        jr c, wait

        ld ix, #header
        ld de, #17
        ld a, #50
        ld (limit), a
        xor a
        scf
        call 0x0556
        jr nc, failed
        ld ix, (header + 13)
        ld de, (header + 11)
        ld a, (header + 15)
        or a
        jr nz, turbo
        ld a, #0xff
        scf
        call 0x0556
        jr go
turbo:  ld (limit), a
        ld a, #0xff
        scf
        call faster
go:     jr nc, failed
        ld hl, (header + 13)
        jp (hl)
failed: ld a, #2
        out (0xfe), a
        ei
        jr wait

; The end of it: carry as it was.
        .org 0x053f
        push af
        ld a, #0
        out (0xfe), a
        pop af
        ei
        ret

; A is the first byte that is wanted, IX where the others go, DE how many. Good if carry is set then.
        .org 0x0556
        inc d
        ex af, af'
        dec d
        di
        jr begin
; The same where nobody looks for it.
faster: ex af, af'
        di
begin:  in a, (0xfe)
        and #0x40
        or #2
        ld c, a                 ; the line as it was last, and the colour of the border
pilot:  ld l, #0
tone:   call edge
        jr z, pilot
        ld a, b
        cp #18
        jr c, pilot             ; too short for it
        inc l
        jr nz, tone
sync:   call edge
        jr z, pilot
        ld a, b
        cp #18
        jr nc, sync
        call edge
        ld h, #0
        call byte
        ld b, a
        ex af, af'
        cp b
        jr nz, bad
next:   ld a, d
        or e
        jr z, last
        call byte
        ld 0 (ix), a
        inc ix
        dec de
        jr next
last:   call byte
        ld a, h
        or a
        jr nz, bad
        scf
        jp 0x053f
bad:    or a
        jp 0x053f

; Eight bits, both halves of each.
byte:   ld l, #1
bit:    ld b, #0
        call more
        call more
        ld a, (limit)
        cp b
        rl l
        jr nc, bit
        ld a, h
        xor l
        ld h, a
        ld a, l
        ret

; Until the line turns. Zero: too long.
edge:   ld b, #0
more:   inc b
        ret z
        ld a, #0x7f
        in a, (0xfe)
        xor c
        and #0x40
        jr z, more
        ld a, c
        xor #0x47
        ld c, a
        and #7
        or #8
        out (0xfe), a
        or #1
        ret
