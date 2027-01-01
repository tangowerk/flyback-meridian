; What takes an emulator longest: short instructions, colours of the border and bytes of the picture that change all the time while it is drawn, and a new word for the
; sound chip in each round. Where it runs nobody waits, so that as much as possible happens.
        .module heavy
        .area CODE (ABS)
        .org 0x8000
        di
        ld hl, #0x4000
        ld d, #0
        ld ix, #0xfffd
again:  ld c, #0xfd
        ld b, #0xff
        ld a, d
        and #0x0f
        out (c), a
        ld b, #0xbf
        out (c), d
        .rept 6
        ld a, d
        and #0x17
        out (0xfe), a
        ld (hl), d
        inc l
        ld (hl), a
        inc l
        inc d
        ld (hl), e
        inc l
        add a, e
        ld e, a
        .endm
        ld a, l
        cp #240
        jp c, again
        ld l, #0
        inc h
        ld a, h
        cp #0x5b
        jp c, again
        ld h, #0x40
        jp again
