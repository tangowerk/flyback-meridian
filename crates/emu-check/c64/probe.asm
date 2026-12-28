; Shows and sounds what the machine gets: both joysticks, the keyboard, the number of pictures. W writes to the disk.
;   acme -f cbm -o probe.prg probe.asm

pictures = $fb

        * = $0801
        !word end, 10
        !byte $9e
        !text "2061", 0
end     !word 0

        lda #$0f
        sta $d418
        lda #$22
        sta $d405
        lda #$f8
        sta $d406
        lda #$21
        sta $d404
        lda #$c0
        sta $07f8
        ldx #62
        lda #$ff
-       sta $3000,x
        dex
        bpl -
        lda #1
        sta $d015
        lda #160
        sta $d000
        sta $d001
        lda #0
        sta pictures
        sta pictures+1

picture lda #251
-       cmp $d012
        bne -
-       cmp $d012
        beq -
        inc pictures
        bne +
        inc pictures+1
+       lda pictures
        sta $0608
        sta $d401
        lda #$ff
        sta $dc00
        lda $dc00       ; joystick 2
        sta $0600
        lsr
        bcs +
        dec $d001
+       lsr
        bcs +
        inc $d001
+       lsr
        bcs +
        dec $d000
+       lsr
        bcs +
        inc $d000
+       and #1
        sta $d020
        lda $dc01       ; joystick 1
        sta $0601
        ldx #0
        ldy #$fe
-       sty $dc00
        lda $dc01
        sta $0610,x
        tya
        sec
        rol
        tay
        inx
        cpx #8
        bne -
        lda $0611       ; W: column 1, row 1
        cmp #$fd
        bne picture
        lda $0610       ; joystick 1 is in every column
        cmp #$ff
        bne picture
        lda #'W'
        jsr $e003
        jsr $e006
        inc $0609
        jmp picture
