; A DOS of our own for the 1541 in the tests: gives the first file of a disk to our KERNAL (kernal.asm) and writes a
; piece of a track. It works the drive's hardware as the original does: motor, stepper, density, SYNC, byte ready.
;   acme -f plain -o dos.bin dos.asm

serial  = $1800         ; bit 0 DATA in, 1 DATA out, 2 CLK in (1: low)
disk    = $1c00         ; bits 0-1 stepper, 2 motor, 3 LED, 5-6 density, 7 SYNC (0: there)
head    = $1c01
raw     = $0300         ; a block as on the disk, 325 bytes
plain   = $0500         ; its mark, 256 bytes, sum

byte    = $10
half    = $11           ; where the head is, in half tracks
track   = $12
sector  = $13
source  = $14
bits    = $16           ; left in shift
shift   = $17
nibble  = $18
goal    = $19
to      = $1a
number  = $1c
want    = $1d           ; 3 bytes

        * = $c000
reset   sei
        cld
        ldx #$ff
        txs
        lda #0
        sta serial
        sta disk
        sta $1c03
        lda #$1a
        sta $1802
        lda #$6f
        sta $1c02
        lda #$ee        ; read, byte ready sets V
        sta $1c0c
        lda #1          ; byte ready keeps the byte, the next bits don't push it on
        sta $1c0b
        lda #36
        sta half
released
        lda serial      ; the C64 holds the lines until it has started
        and #$04
        bne released

next    jsr listen
        cmp #'L'
        beq load
        cmp #'W'
        beq scribble
        bne next

load    jsr spin
        lda #18
        ldx #1
        jsr read
        lda plain+3     ; type of the first file
        bne +
        lda #$ff
        jsr talk
        jmp done
+       lda plain+4
        ldx plain+5
-       jsr read
        ldy #254        ; bytes in this block
        lda plain+1
        bne +
        ldy plain+2
        dey
+       sty number
        tya
        jsr talk
        ldy #0
--      lda plain+3,y
        jsr talk
        iny
        cpy number
        bne --
        ldx plain+2
        lda plain+1
        bne -
        lda #0
        jsr talk
done    lda disk
        and #$f3
        sta disk
        jmp next

; 1500 bytes over whatever is on track 20
scribble
        jsr spin
        lda #20
        jsr seek
        lda #$ff
        sta $1c03
        lda #$ce
        sta $1c0c
        ldx #6
        ldy #0
        clv
-       bvc -
        clv
        tya
        ora #$52
        sta head
        iny
        cpy #250
        bne -
        ldy #0
        dex
        bne -
        lda #$ee
        sta $1c0c
        lda #0
        sta $1c03
        jsr talk
        jmp done

spin    lda disk
        ora #$0c
        sta disk
        ldx #60         ; 0.3 s
-       jsr settle
        dex
        bne -
        rts

settle  ldy #0          ; 5 ms
        lda #4
        sta number
-       dey
        bne -
        dec number
        bne -
        rts

; The head to track A
seek    sta track
        asl
        sta goal
-       lda goal
        cmp half
        beq arrived
        ldx #1
        bcs +
        ldx #$ff
+       txa
        clc
        adc half
        sta half
        txa
        clc
        adc disk
        and #3
        sta number
        lda disk
        and #$fc
        ora number
        sta disk
        jsr settle
        jmp -
arrived ldx #$60
        lda track
        cmp #18
        bcc +
        ldx #$40
        cmp #25
        bcc +
        ldx #$20
        cmp #31
        bcc +
        ldx #0
+       stx number
        lda disk
        and #$9f
        ora number
        sta disk
        jmp settle

; Track A, sector X to plain
read    stx sector
        jsr seek
        lda sector      ; what the header must have: the time to its data is too short to decode it
        jsr encode
        lda track
        jsr encode
again   jsr sync
        ldy #0
-       bvc -
        clv
        lda head
        sta raw,y
        iny
        cpy #5
        bne -
        lda raw
        cmp #$52
        bne again
        lda raw+2
        eor want
        and #$0f
        bne again
        lda raw+3
        cmp want+1
        bne again
        lda raw+4
        cmp want+2
        bne again
        jsr sync
        ldy #0
-       bvc -
        clv
        lda head
        sta raw,y
        iny
        bne -
-       bvc -
        clv
        lda head
        sta raw+$100,y
        iny
        cpy #69
        bne -
        lda #0
        jsr decode
        lda #2          ; the last ones
        jsr more
        lda plain
        cmp #$07
        bne again
        ; Mark first: the block's bytes 0, 1, 2 are at plain+1, +2, +3.
        ldy #0
        tya
-       eor plain+1,y
        iny
        bne -
        cmp plain+$101
        bne again
        rts

sync    bit disk
        bmi sync
        lda head
        clv
        rts

; A bytes (0: 256) from raw to plain; more goes on
decode  ldx #<raw
        stx source
        ldx #>raw
        stx source+1
        ldx #<plain
        stx to
        ldx #>plain
        stx to+1
        ldx #0
        stx bits
more    sta number
-       jsr five
        asl
        asl
        asl
        asl
        sta byte
        jsr five
        ora byte
        ldy #0
        sta (to),y
        inc to
        bne +
        inc to+1
+       dec number
        bne -
        rts

; Five bits from the disk are four
five    lda #0
        sta nibble
        ldx #5
-       lda bits
        bne +
        ldy #0
        lda (source),y
        sta shift
        inc source
        bne ++
        inc source+1
++      lda #8
        sta bits
+       asl shift
        rol nibble
        dec bits
        dex
        bne -
        ldx nibble
        lda table,x
        rts

; A to ten bits more in want
encode  pha
        lsr
        lsr
        lsr
        lsr
        jsr +
        pla
        and #$0f
+       tax
        lda codes,x
        ldx #5
-       lsr             ; the codes are written backwards
        rol want+2
        rol want+1
        rol want
        dex
        bne -
        rts

codes   !byte $0a,$1a,$09,$19,$0e,$1e,$0d,$1d,$12,$13,$0b,$1b,$16,$17,$0f,$15
table   !byte 0,0,0,0,0,0,0,0,0,8,0,1,0,12,4,5,0,0,2,3,0,15,6,7,0,9,10,11,0,13,14,0

; A byte from the C64: DATA (low: 0) while CLK is low
listen  ldx #8
--      lda serial
        and #$04
        beq --
        nop
        nop
        lda serial
        lsr             ; 1: low
        ror byte
-       lda serial
        and #$04
        bne -
        dex
        bne --
        lda byte
        eor #$ff
        rts

; A to the C64
talk    sty goal
        sta byte
        lda #$02        ; ready
        sta serial
        ldx #4
--      lda serial      ; CLK low: next bit
        and #$04
        beq --
        jsr answer
-       lda serial      ; CLK high: next bit
        and #$04
        bne -
        jsr answer
        dex
        bne --
        ldy #40         ; until the C64 has the last one
-       dey
        bne -
        lda #0
        sta serial
        ldy goal
        rts

answer  lda #0
        lsr byte
        bcs +
        lda #$02
+       sta serial
        rts

        !fill $fffa-*, 0
        !word reset, reset, reset
