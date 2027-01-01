; Says what comes in: the eight half rows at 9000, the joystick at 9008, pictures at 9009, and how often fire was pressed at 900B. The border is red as long as it is down.
; With the letters of our own it draws nothing: a frame, and a dot that the joystick moves. Space makes a tone with the 128K's chip, and any key one with the beeper.
        .module probe
        .area CODE (ABS)
rows    = 0x9000
stick   = 0x9008
count   = 0x9009
fires   = 0x900b
place   = 0x900c
        .org 0x8000
        di
        ld sp, #0x8fff
        ld hl, #rows
        ld b, #16
        xor a
none:   ld (hl), a
        inc hl
        djnz none
        ld hl, #0x4000
        ld de, #0x4001
        ld bc, #0x17ff
        ld (hl), a
        ldir
        inc hl
        inc de
        ld (hl), #0x0f
        ld bc, #0x02ff
        ldir
        ld hl, #0x5800
        ld b, #32
frame:  ld (hl), #0x70
        ld de, #0x02e0
        push hl
        add hl, de
        ld (hl), #0x68
        pop hl
        inc hl
        djnz frame
        ld hl, #0x5990
        ld (place), hl
        im 1
        ei
again:  halt
        ld hl, (count)
        inc hl
        ld (count), hl
        ld hl, #rows
        ld b, #0xfe
row:    ld c, #0xfe
        in a, (c)
        and #0x1f
        ld (hl), a
        inc hl
        rlc b
        jr c, row
        in a, (0x1f)
        ld (hl), a
        ld c, a
        ld hl, (place)
        ld (hl), #0x0f
        rr c
        jr nc, left
        inc l
left:   rr c
        jr nc, down
        dec l
down:   ld de, #32
        rr c
        jr nc, up
        add hl, de
up:     rr c
        jr nc, shown
        or a
        sbc hl, de
shown:  ld (place), hl
        ld (hl), #0x6a
        ld a, #1
        rr c
        jr nc, border
        ld hl, #fires
        inc (hl)
        ld a, #2
border: out (0xfe), a
        ld e, a
; Space: a tone of 440 Hz.
        ld a, (rows + 7)
        rra
        ld d, #0
        jr c, quiet
        ld d, #12
quiet:  ld hl, #sound
        ld b, #4
tell:   push bc
        ld bc, #0xfffd
        ld a, (hl)
        inc hl
        out (c), a
        ld b, #0xbf
        ld a, (hl)
        inc hl
        out (c), a
        pop bc
        djnz tell
        ld bc, #0xfffd
        ld a, #8
        out (c), a
        ld b, #0xbf
        out (c), d
; Any other key: a short one with the beeper.
        ld hl, #rows
        ld b, #7
        ld a, #0x1f
any:    and (hl)
        inc hl
        djnz any
        cp #0x1f
        jp z, again
        ld b, #40
wave:   ld a, e
        xor #0x10
        ld e, a
        out (0xfe), a
        ld c, #60
hold:   dec c
        jr nz, hold
        djnz wave
        jp again
sound:  .db 0, 252, 1, 0, 7, 0x3e, 8, 0
