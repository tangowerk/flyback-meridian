; Shows and sounds what the console gets: a player that the first joystick moves, and as rows of blocks both joysticks, the switches and the number of
; pictures. 262 lines.
;   acme -f plain -o probe.bin probe.asm

        !source "chips.asm"

pictures = $80
x0 = $81
y0 = $82
row = $83
shown = $84             ; four rows

        * = $f000
start   sei
        cld
        ldx #0
        txa
-       sta $00,x
        dex
        bne -
        dex
        txs
        lda #80
        sta x0
        lda #90
        sta y0
        lda #$84
        sta COLUBK
        lda #$1e
        sta COLUP0
        lda #$c8
        sta COLUPF
        lda #$46
        sta COLUP1
        lda #4
        sta AUDC0
        lda #12
        sta AUDC1

picture lda #2
        sta WSYNC
        sta VBLANK
        sta VSYNC
        sta WSYNC
        sta WSYNC
        lda #43                 ; 37 lines without a picture
        sta WSYNC
        sta TIM64T
        lda #0
        sta VSYNC

        inc pictures
        lda SWCHA
        sta shown
        lda SWCHB
        sta shown+1
        lda INPT4
        sta shown+2
        lda pictures
        sta shown+3
; The joystick.
        lda SWCHA
        asl
        bcs +
        inc x0
+       asl
        bcs +
        dec x0
+       asl
        bcs +
        inc y0
+       asl
        bcs +
        dec y0
+       lda x0
        cmp #150
        bcc +
        lda #1
        sta x0
+       lda y0
        cmp #150
        bcc +
        lda #1
        sta y0
+
; Two notes: one goes up with the pictures, the other belongs to the place.
        lda pictures
        lsr
        lsr
        lsr
        sta AUDF0
        lda x0
        lsr
        lsr
        sta AUDF1
        ldx #4
        bit INPT4
        bmi +
        ldx #12
+       stx AUDV0
        stx AUDV1
; Where the player is: fifteen dots for each turn, the rest by a move.
        sta WSYNC
        sec
        lda x0
-       sbc #15
        bcs -
        eor #7
        asl
        asl
        asl
        asl
        sta HMP0
        sta RESP0
        sta WSYNC
        sta HMOVE
-       lda INTIM
        bne -
        sta WSYNC
        sta VBLANK

; 32 lines with the rows, 160 with the player.
        ldx #0
rows    ldy #7
        lda shown,x
        sta row
-       sta WSYNC
        lda row
        sta PF1
        lda colours,x
        sta COLUPF
        dey
        bne -
        sta WSYNC
        sty PF1
        inx
        cpx #4
        bne rows
        ldx #160
-       sta WSYNC
        txa
        sec
        sbc y0
        cmp #8
        bcs +
        tay
        lda figure,y
        !byte $2c               ; leaves out the next one
+       lda #0
        sta GRP0
        dex
        bne -
        stx GRP0

        lda #2
        sta WSYNC
        sta VBLANK
        ldx #29
-       sta WSYNC
        dex
        bne -
        jmp picture

colours !byte $c8, $38, $68, $0c
figure  !byte $3c, $7e, $db, $ff, $ff, $bd, $66, $3c

        !align $ffff, $fffc, $ff
        !word start, start
