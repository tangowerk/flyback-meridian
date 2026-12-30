; As much as the machine can do: eight sprites in every line, an interrupt every eighth line that moves the picture and changes its colours, all
; five voices as high as they go, and samples that stop the processor all the time. An MMC3 with memory for patterns.
;   acme -f plain -o heavy.nes heavy.asm

pictures = $10
place = $11
sprites = $0200

        * = $7ff0
        !text "NES", $1a
        !byte 2, 0, $40, 0, 0, 0, 0, 0, 0, 0, 0, 0

        * = $8000, invisible
!pseudopc $8000 {
start   sei
        cld
        ldx #$ff
        txs
        inx
        stx $2000
        stx $2001
        stx $e000
        lda #$40
        sta $4017
-       bit $2002
        bpl -
-       bit $2002
        bpl -
        ; Banks: the first two for programs, all of the patterns.
        ldx #7
-       stx $8000
        lda banks,x
        sta $8001
        dex
        bpl -
        lda #$3f
        sta $2006
        lda #0
        sta $2006
        tax
-       txa
        asl
        ora #$01
        and #$3f
        sta $2007
        inx
        cpx #32
        bne -
        lda #0
        sta $2006
        sta $2006
        tay
tile    sty $00
        ldx #32
-       lda $00
        sta $2007
        asl
        adc #$35
        sta $00
        dex
        bne -
        iny
        bne tile
        lda #$20
        sta $2006
        lda #0
        sta $2006
        ldx #8
        tay
-       tya
        sta $2007
        iny
        bne -
        dex
        bne -
        ; Eight sprites beside each other, eight times.
        ldx #0
-       txa
        and #$e0
        sta sprites,x
        txa
        lsr
        lsr
        sta sprites+1,x
        and #$e3
        sta sprites+2,x
        txa
        asl
        asl
        asl
        sta sprites+3,x
        inx
        inx
        inx
        inx
        bne -
        ; Voices.
        ldx #$13
-       lda voices,x
        sta $4000,x
        dex
        bpl -
        lda #$1f
        sta $4015
        lda #$a8                ; tall sprites
        sta $2000
        lda #$1e
        sta $2001
        cli
-       bit $2002
        lda ($20),y
        inc $30,x
        jmp -

nmi     pha
        txa
        pha
        lda #>sprites
        sta $4014
        inc pictures
        lda pictures
        sta $2005
        lda #0
        sta $2005
        lda #$a8
        sta $2000
        lda pictures
        lsr
        sta $2005
        lda #0
        sta $2005
        lda pictures
        and #$3f
        ora #$0a
        sta $4002
        lda #7
        sta $c000
        sta $c001
        sta $e001
        lda #$1e
        sta $2001
        ; The sprites go down.
        ldx #0
-       inc sprites,x
        inx
        inx
        inx
        inx
        bne -
        pla
        tax
        pla
        rti

irq     pha
        sta $e000
        sta $e001
        inc place
        lda place
        sta $2005
        sta $2005
        and #$e0
        ora #$1e
        sta $2001
        lda #1
        sta $8000
        lda place
        sta $8001
        pla
        rti

banks   !byte 0,2,4,5,6,7,0,1
voices  !byte $bf,$00,$0a,$08, $bf,$00,$0b,$08, $ff,$00,$03,$08, $3f,$00,$00,$08, $4f,$40,$00,$ff
        !fill $c000 - *, $55
        !for i, 0, $1fff { !byte (i * 37 + (i >> 5) * 91) & 255 }
        !fill $fffa - *, $aa
        !word nmi, start, irq
}
