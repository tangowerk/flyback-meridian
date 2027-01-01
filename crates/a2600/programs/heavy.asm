; As much as there can be: three wide copies of both players, the missiles and the ball in all lines, which move in each of them, and a program that
; never waits while the picture is drawn. In two parts of 4 KB, between which it goes back and forth with each picture.
;   acme -f plain -o heavy.bin heavy.asm

        !source "chips.asm"

pictures = $80

        !macro part .base, .other, .first {
        !pseudopc .base {
.start  sei
        cld
        ldx #$ff
        txs
        bit .first              ; whichever it begins with
        jmp .set

.set    ldx #0
        txa
-       sta $00,x
        dex
        bne -
.again  lda #2
        sta WSYNC
        sta VBLANK
        sta VSYNC
        sta WSYNC
        sta WSYNC
        lda #43
        sta WSYNC
        sta TIM64T
        lda #0
        sta VSYNC
        inc pictures
        lda #3
        sta NUSIZ0
        sta NUSIZ1
        lda #$35
        sta CTRLPF
        lda #$1e
        sta COLUP0
        lda #$46
        sta COLUP1
        lda #2
        sta ENAM0
        sta ENAM1
        sta ENABL
        lda #$10
        sta HMP0
        sta HMM0
        lda #$f0
        sta HMP1
        sta HMM1
        lda #$20
        sta HMBL
        lda #8
        sta AUDV0
        sta AUDV1
        sta AUDC0
        lda #4
        sta AUDC1
        lda pictures
        sta AUDF0
        lsr
        sta AUDF1
-       lda INTIM
        bne -
        sta WSYNC
        sta VBLANK
        ldx #192
.line   sta WSYNC               ; 76 cycles, of which this takes the last few
        sta HMOVE
        txa
        eor pictures
        sta GRP0
        stx GRP1
        sta PF0
        stx PF1
        sta PF2
        sta COLUPF
        lda .table,x
        sta COLUBK
        sta GRP0
        stx COLUP0
        sta COLUP1
        sta PF1
        stx PF2
        sta REFP0
        stx GRP1
        sta PF0
        dex
        bne .line
        lda #2
        sta WSYNC
        sta VBLANK
        ldx #29
-       sta WSYNC
        dex
        bne -
        jmp .go
.table
        !for .i, 0, 255 {
        !byte (.i * 7) & $ff
        }
        !align $fff, $fe0, $ff
.go     bit .other
        jmp .again
        !align $fff, $ffc, $ff
        !word .start, .start
        }
        }

        * = $0000
        +part $d000, $fff9, $fff8
        +part $f000, $fff8, $fff8
