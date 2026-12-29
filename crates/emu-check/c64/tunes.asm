; Three tunes of our own for the SID files of the tests (src/songs.rs): acme -f plain -o tunes.bin tunes.asm
; +0 init, A = tune; +3 play, once in a picture or by the timer; +6 init that makes its own interrupt; +9 the same, and samples
; through the volume by the other timer.
; 0: a round of four chords, goes on for ever. 1: five notes, then silence. 2: as 0, but twice as often called.
; Everything is first written to a copy of the registers. The last byte says how many chips more there are: the one at $D420 gets the same a
; bit higher, the one at $D440 with the lead an octave lower.
!cpu 6510
* = $1000
regs = $40          ; 25
tune = $60
ticks = $61
row = $62
sweep = $66
pulse = $67
speed = $68
temp = $6a
digi = $6b
chord = $6c

        jmp init
        jmp play
        jmp own
        ; own interrupt, and the samples
        jsr own
        sei
        lda #<sample
        sta $0318
        lda #>sample
        sta $0319
        lda #200            ; 4.9 kHz
        sta $dd04
        lda #0
        sta $dd05
        lda #$81
        sta $dd0d
        lda #$11
        sta $dd0e
        cli
        rts

init    ldx #$2f
        ldy #0
-       sty regs,x
        dex
        bpl -
        sta tune
        lda #5
        sta speed
        lda #$1f            ; low pass
        sta regs+24
        lda #$f1            ; voice 1 through the filter
        sta regs+23
        lda tune
        cmp #2
        bne +
        lda #11
        sta speed
        lda #$12            ; twice as fast
        ldx #$20
        sta $dc04
        stx $dc05
+       lda speed
        sta ticks
        lda #$ff
        sta row
        rts

own     jsr init
        sei
        lda #<frame
        sta $0314
        lda #>frame
        sta $0315
        lda #$7f
        sta $dc0d
        lda $dc0d
        lda #$1b
        sta $d011
        lda #100
        sta $d012
        lda #1
        sta $d01a
        cli
        rts
frame   lda #1
        sta $d019
        jsr play
        jmp $ea81

sample  pha
        txa
        pha
        lda $dd0d
        inc digi
        lda digi
        and #15
        tax
        lda wave,x
        sta $d418
        pla
        tax
        pla
        rti
wave    !byte 8,11,13,15,15,15,13,11,8,5,3,1,0,1,3,5

play    inc ticks
        lda speed
        cmp ticks
        bcs sound
        lda #0
        sta ticks
        inc row
        lda tune
        cmp #1
        bne +
        ; the short one
        ldy row
        cpy #16
        bcs quiet
        lda short,y
        beq quiet
        ldx #0
        jsr start
quiet   jmp sound
+       lda row
        lsr
        lsr
        lsr
        lsr
        and #3
        sta chord
        lda row
        and #31
        tay
        lda lead,y
        beq +
        ldx #0
        jsr start
+       lda row
        and #1
        bne +
        ldy chord
        lda bass,y
        ldx #7
        pha
        lda row
        and #2
        beq ++
        pla
        clc
        adc #12
        pha
++      pla
        jsr start
+       lda row
        and #3
        bne sound
        ldy chord
        lda bass,y
        clc
        adc #24
        ldx #14
        jsr start

sound   ; pulse width, filter, drums and the arpeggio
        inc pulse
        lda pulse
        asl
        sta regs+2
        sta regs+9
        lda pulse
        bpl +
        eor #$ff
+       lsr
        lsr
        lsr
        lsr
        clc
        adc #2
        sta regs+3
        sta regs+10
        inc sweep
        lda sweep
        bpl +
        eor #$ff
+       clc
        adc #20
        sta regs+22
        lda tune
        cmp #1
        beq gate
        ; voice 3: a chord, each picture another note
        lda ticks
        ldy #0
-       cmp #3
        bcc +
        sbc #3
        jmp -
+       tay
        lda row
        and #7
        cmp #4
        bne tone
        lda ticks
        cmp #3
        bcs tone
        lda #$81            ; a drum in between
        sta regs+18
        lda #$30
        sta regs+15
        jmp gate
tone    lda chord
        asl
        asl
        sty temp
        clc
        adc temp
        tay
        lda chords,y
        ldx #14
        jsr pitch
        lda #$11
        sta regs+18
gate    ; the key of the lead is let go
        lda ticks
        cmp #4
        bne +
        lda regs+11
        and #$fe
        sta regs+11
        lda tune
        cmp #1
        bne +
        lda regs+4
        and #$fe
        sta regs+4
+       ldx #0
-       lda regs,x
        sta $d400,x
        ldy more
        beq +
        sta $d420,x
        dey
        beq +
        sta $d440,x
+       inx
        cpx #25
        bne -
        ; the other chip a bit higher
        lda more
        beq +
        lda regs
        clc
        adc #18
        sta $d420
        lda regs+7
        clc
        adc #7
        sta $d427
        lda more
        cmp #2
        bne +
        lda regs+8
        lsr
        sta $d448
        lda regs+7
        ror
        sta $d447
+       rts

; note A for the voice whose registers begin at X
start   jsr pitch
        lda #0
        sta regs+4,x
        sta $d404,x         ; so that the next gate is a new one
        txa
        clc
        adc #2
        lsr
        lsr
        lsr
        tay
        lda ad,y
        sta regs+5,x
        lda sr,y
        sta regs+6,x
        lda form,y
        sta regs+4,x
        rts
pitch   tay
        lda low,y
        sta regs,x
        lda high,y
        sta regs+1,x
        rts

ad      !byte $29,$08,$07
sr      !byte $88,$88,$78
form    !byte $21,$41,$11
bass    !byte 33,29,24,31
chords  !byte 57,60,64,0, 53,57,60,0, 48,52,55,0, 55,59,62,0
lead    !byte 76,0,0,79, 0,0,81,0, 79,0,76,0, 72,0,0,0, 71,0,0,72, 0,0,76,0, 74,0,0,0, 71,0,67,0
short   !byte 60,64,67,0, 72,0,0,0, 79,0,0,0, 0,0,0,0
low     !for i, 0, 95 { !byte <int(16.3516 * 2 ^ (float(i) / 12) * 16777216 / 985248 + 0.5) }
high    !for i, 0, 95 { !byte >int(16.3516 * 2 ^ (float(i) / 12) * 16777216 / 985248 + 0.5) }
more    !byte 0
