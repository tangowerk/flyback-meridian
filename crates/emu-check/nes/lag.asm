; The picture is red as long as B of the first controller is down, otherwise black. It is as late as most games are: they look at the controller
; once in a picture, work out the next one, and show that when it begins. Made to see how long a button takes to be seen.
;   acme -f plain -o lag.nes lag.asm

next    = $10

        * = $7ff0
        !text "NES", $1a
        !byte 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0

        * = $8000
!pseudopc $c000 {
start   sei
        cld
        ldx #$ff
        txs
        inx
        stx $2000
        stx $2001
        lda #$40
        sta $4017
        lda #$0f
        sta next
-       bit $2002
        bpl -
-       bit $2002
        bpl -
        lda #$80
        sta $2000
-       jmp -

; What was worked out in the picture before is seen from now on.
picture bit $2002
        lda #$3f
        sta $2006
        ldx #0
        stx $2006
        lda next
        sta $2007
        stx $2006
        stx $2006
        inx
        stx $4016
        dex
        stx $4016
        ; A, then B.
        lda $4016
        lda $4016
        and #1
        tax
        lda colours,x
        sta next
nothing rti

colours !byte $0f, $16

        !fill $fffa - *, $ff
        !word picture, start, nothing
}
        ; Patterns: none is used.
        !fill $2000, 0
