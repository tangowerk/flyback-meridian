; A KERNAL of our own for the tests, since Commodore's isn't free: enough of a system to start a program from memory or
; from disk as a person would. It has nothing of the original but the places that the emulator looks at: the keyboard
; buffer ($0277, $c6, $0289), the screen at $0400 and the words READY., LOAD, RUN and SYS.
;   acme -f plain -o kernal.bin kernal.asm

keys    = $0277
count   = $c6
line    = $d1           ; where the cursor's line begins
column  = $d3
text    = $fb
number  = $fd
byte    = $f7
target  = $f8
left    = $f6
input   = $0200

        * = $e000
        jmp reset
        jmp send        ; $e003: A to the drive
        jmp receive     ; $e006: A from the drive

reset   sei
        cld
        ldx #$ff
        txs
        lda #$37        ; first what the lines are, then that they are: or this ROM is gone
        sta $01
        lda #$2f
        sta $00
        ldx #0
        txa
-       sta $02,x
        sta $0200,x
        sta $0300,x
        inx
        cpx #$fe
        bne -
        lda #10
        sta $0289
        ldx #vicend-vic-1
-       lda vic,x
        sta $d000,x
        dex
        bpl -
        ldx #0
-       lda #$20
        sta $0400,x
        sta $0500,x
        sta $0600,x
        sta $0700,x
        lda #14
        sta $d800,x
        sta $d900,x
        sta $da00,x
        sta $db00,x
        inx
        bne -
        lda #$07        ; all lines to the drive released
        sta $dd00
        lda #$3f
        sta $dd02
        lda #$ff
        sta $dc02
        lda #0
        sta $dc03
        lda #<service
        sta $0314
        lda #>service
        sta $0315
        lda #$25        ; 60 times a second
        sta $dc04
        lda #$40
        sta $dc05
        lda #$81
        sta $dc0d
        lda #$11
        sta $dc0e
        lda #$04
        sta line+1
        cli

ready   ldx #<says
        ldy #>says
        jsr print
        jsr newline
        ldy #0
        sty left        ; letters in the line
typed   lda count
        beq typed
        sei
        lda keys
        pha
        ldx #0
-       lda keys+1,x
        sta keys,x
        inx
        cpx #9
        bne -
        dec count
        cli
        pla
        ldx left
        sta input,x
        cmp #13
        beq return
        inc left
        jsr put
        jmp typed

return  jsr newline
        lda input
        cmp #'L'
        beq load
        ldx #<(input+3) ; SYS number
        ldy #>(input+3)
        cmp #'S'
        beq +
        ldx #$06        ; RUN: the number after SYS in the first line at $0801
        ldy #$08
+       stx text
        sty text+1
        jsr parse
        lda #>(ready-1)
        pha
        lda #<(ready-1)
        pha
        jmp (number)

; Decimal digits at (text)
parse   ldy #0
        sty number
        sty number+1
--      lda (text),y
        sec
        sbc #'0'
        cmp #10
        bcs +
        pha
        lda number      ; times ten: 2 * (4 * n + n)
        ldx number+1
        asl number
        rol number+1
        asl number
        rol number+1
        clc
        adc number
        sta number
        txa
        adc number+1
        sta number+1
        asl number
        rol number+1
        pla
        clc
        adc number
        sta number
        bcc ++
        inc number+1
++      iny
        bne --
+       rts

; The drive sends blocks: a count, then so many bytes; count 0 is the end, 255 no such file. The first two bytes are the address.
load    lda #'L'
        jsr send
        jsr receive
        cmp #$ff
        beq missing
        sec
        sbc #2
        sta left
        jsr receive
        sta target
        jsr receive
        sta target+1
        lda left
        jmp +
block   jsr receive
        sta left
+       cmp #0
        beq loaded
-       jsr receive
        ldy #0
        sta (target),y
        inc target
        bne +
        inc target+1
+       dec left
        bne -
        beq block
loaded  jmp ready
missing ldx #<nofile
        ldy #>nofile
        jsr print
        jsr newline
        jmp ready

; The C64 beats time on CLK, the drive answers on DATA. Bits come with every change of CLK, the lowest first.
send    sta byte
        php
        sei
        ldx #8
-       lda #$07
        lsr byte
        bcs +
        ora #$20        ; 0: DATA low
+       sta $dd00
        ora #$10        ; CLK low: valid
        sta $dd00
        jsr wait
        and #$ef
        sta $dd00
        jsr wait
        dex
        bne -
        lda #$07
        sta $dd00
        jsr wait
        jsr wait
        plp
        rts

receive php
        sei
-       bit $dd00       ; DATA low: the drive is ready
        bmi -
        ldx #8
        lda #$07
-       eor #$10
        sta $dd00
        jsr wait
        pha
        lda $dd00
        asl             ; high: 1
        ror byte
        pla
        dex
        bne -
        jsr wait
        jsr wait
        jsr wait
        plp
        lda byte
        rts

wait    ldy #30
-       dey
        bne -
        rts

print   stx text
        sty text+1
        ldy #0
-       lda (text),y
        beq +
        jsr put
        iny
        bne -
+       rts

; A at the cursor; letters are 1 to 26 on the screen
put     sty number
        cmp #$40
        bcc +
        sbc #$40
+       ldy column
        sta (line),y
        inc column
        ldy number
        rts

newline lda #0
        sta column
        lda line
        clc
        adc #40
        sta line
        bcc +
        inc line+1
+       rts

says    !pet "ready.",0
nofile  !pet "?file not found  error",0

vic     !byte 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,$1b,0,0,0,0,$c8,0,$14,$ff,0,0,0,0,0,0,14,6
vicend

irq     pha
        txa
        pha
        tya
        pha
        jmp ($0314)
service lda $dc0d
        pla
        tay
        pla
        tax
        pla
nmi     rti

        !fill $fffa-*, 0
        !word nmi, reset, irq
