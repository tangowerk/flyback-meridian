; The border is red as long as the fire button of joystick 2 is down, otherwise black. It is as late as most games are: they look at the
; joystick once in a picture, work out the next one, and show that when it begins. Made to see how long a button takes to be seen.
;   acme -f cbm -o lag.prg lag.asm

next    = $fb

        * = $0801
        !word end, 10
        !byte $9e
        !text "2061", 0
end     !word 0

        ; The interrupt of the system takes long enough to miss the line now and then.
        sei
        lda #0
        sta next
; Line 300, below everything that is seen.
picture lda $d011
        bpl picture
        lda #300 - 256
-       cmp $d012
        bne -
; What was worked out in the picture before is seen from now on.
        lda next
        sta $d020
        sta $d021
        lda #$ff
        sta $dc00
        lda $dc00
        ldx #2
        and #$10
        beq +
        ldx #0
+       stx next
-       lda $d011
        bmi -
        jmp picture
