; A European one with 312 lines, and two paddles: each moves a bar, and its button changes the colour.
;   acme -f plain -o paddles.bin paddles.asm

        !source "chips.asm"

at0 = $80
at1 = $81
line = $82

        * = $f800
start   sei
        cld
        ldx #0
        txa
-       sta $00,x
        dex
        bne -
        dex
        txs
        lda #$c6
        sta COLUPF
        lda #1
        sta CTRLPF

picture lda #$82                ; the paddles are emptied
        sta WSYNC
        sta VBLANK
        sta VSYNC
        sta WSYNC
        sta WSYNC
        sta WSYNC
        lda #0
        sta VSYNC
        ldx #$60
        lda SWCHA
        bmi +
        ldx #$a4
+       stx COLUBK
        ldx #43
-       sta WSYNC
        dex
        bne -
        stx VBLANK              ; and fill from here on

        ldy #0
        sty at0
        sty at1
shows   sta WSYNC
        lda INPT0
        bmi +
        sty at0
+       lda INPT1
        bmi +
        sty at1
+       tya
        eor at0
        and #$f8
        bne +
        lda #$ff
        !byte $2c
+       lda #0
        sta PF1
        tya
        eor at1
        and #$f8
        bne +
        lda #$ff
        !byte $2c
+       lda #0
        sta PF2
        iny
        cpy #228
        bne shows
        lda at0
        lsr
        lsr
        lsr
        sta AUDF0
        lda #4
        sta AUDC0
        sta AUDV0
        lda #$02
        sta WSYNC
        sta VBLANK
        ldx #35
-       sta WSYNC
        dex
        bne -
        jmp picture

        !align $ffff, $fffc, $ff
        !word start, start
