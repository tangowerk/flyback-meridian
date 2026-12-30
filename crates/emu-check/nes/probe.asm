; Shows and sounds what the machine gets: a sprite for each controller, their buttons as tiles, the number of pictures, and two notes.
; It counts its starts and pictures in the memory with the battery. A plain board with memory for patterns.
;   acme -f plain -o probe.nes probe.asm

pictures = $10
buttons = $11
x1 = $13
y1 = $15
sprites = $0200

        * = $7ff0
        !text "NES", $1a
        !byte 1, 0, $03, 0, 0, 0, 0, 0, 0, 0, 0, 0

        * = $8000, invisible
!pseudopc $c000 {
start   sei
        cld
        ldx #$ff
        txs
        inx
        stx $2000
        stx $2001
        stx $4010
        lda #$40
        sta $4017
-       bit $2002
        bpl -
        lda #0
-       sta $00,x
        sta $0200,x
        inx
        bne -
-       bit $2002
        bpl -
        inc $6000               ; one start more
        lda #$3f
        sta $2006
        stx $2006
-       lda colours,x
        sta $2007
        inx
        cpx #32
        bne -
        ; Tiles 0 to 255: the number as a pattern, turned with every line.
        lda #0
        sta $2006
        sta $2006
        tay
tile    sty $00
        ldx #16
-       lda $00
        sta $2007
        asl
        adc #0
        eor #$11
        sta $00
        dex
        bne -
        iny
        bne tile
        ; The first page of names: each place its own tile, with four palettes.
        lda #$20
        sta $2006
        lda #0
        sta $2006
        ldx #4
        ldy #0
-       tya
        sta $2007
        iny
        bne -
        dex
        bne -
        lda #60
        sta x1
        sta y1
        lda #160
        sta x1+1
        sta y1+1
        lda #$0f
        sta $4015
        lda #$88
        sta $2000
        lda #$1e
        sta $2001
-       jmp -

nmi     pha
        txa
        pha
        lda #0
        sta $2003
        lda #>sprites
        sta $4014
        inc pictures
        inc $6001               ; in the memory that stays
        ; The buttons and the number of pictures, as tiles.
        lda #$21
        sta $2006
        lda #$08
        sta $2006
        lda buttons
        sta $2007
        lda buttons+1
        sta $2007
        lda pictures
        sta $2007
        lda $6000
        sta $2007
        lda pictures
        lsr
        sta $2005
        lda #0
        sta $2005
        lda #$88
        sta $2000
        ; Controllers.
        ldx #1
        stx $4016
        dex
        stx $4016
-       lda $4016
        lsr
        rol buttons
        lda $4017
        lsr
        rol buttons+1
        inx
        cpx #8
        bne -
        ldx #1
hand    lda buttons,x
        lsr
        bcc +
        inc x1,x
+       lsr
        bcc +
        dec x1,x
+       lsr
        bcc +
        inc y1,x
+       lsr
        bcc +
        dec y1,x
+       dex
        bpl hand
        lda y1
        sta sprites
        lda y1+1
        sta sprites+4
        lda x1
        sta sprites+3
        lda x1+1
        sta sprites+7
        lda buttons
        ora #1
        sta sprites+1
        lda buttons+1
        ora #2
        sta sprites+5
        ; Two notes that follow the sprites, and a noise with every button.
        lda #$b8
        sta $4000
        lda x1
        sta $4002
        lda #$81
        sta $4008
        lda y1
        sta $400a
        lda pictures
        and #15
        bne +
        lda #1
        sta $4003
        sta $400b
+       lda buttons
        beq +
        and #15
        sta $400e
        lda #$02
        sta $400c
        sta $400f
+       pla
        tax
        pla
irq     rti

colours !byte $0f,$11,$21,$31, $0f,$16,$26,$36, $0f,$1a,$2a,$3a, $0f,$18,$28,$38
        !byte $0f,$14,$24,$34, $0f,$17,$27,$37, $0f,$1c,$2c,$3c, $0f,$00,$10,$30
        !align $ffff, $fff9
        !byte 0
        !word nmi, start, irq
}
