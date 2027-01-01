//! Programs of our own for a Vectrex, and a ROM of our own for the machine: free ones, for tests anywhere.

mod asm;
pub use asm::assemble;

/// Where everything is, and how the beam is driven.
pub const NAMES: &str = "
portb:  equ $D000
porta:  equ $D001
ddrb:   equ $D002
ddra:   equ $D003
t1low:  equ $D004
t1high: equ $D005
t2low:  equ $D008
t2high: equ $D009
shift:  equ $D00A
aux:    equ $D00B
lines:  equ $D00C
flags:  equ $D00D
count:  equ $C880
buttons: equ $C881
stickx: equ $C882
sticky: equ $C883
";

/// 8 KB from $E000 on. It starts a cartridge that begins with a g at $0010, or its own program.
const ROM: &str = "
        org $E000
own:    lda count
        ldb #40
        jsr place
        ldd #$1E3C      ; its own picture: a line that turns, and a dot
        jsr line
        lda #60
        ldb count
        jsr place
        jsr dot
        jsr wait
        bra own

        org $F000
begin:  orcc #$50
        lds #$CBEA
        lda #$D0
        tfr $8B
        ldd #$9FFF
        std ddrb
        ldd #$98CE
        std aux
        clr portb
        lda #1
        sta portb
        ldx #$C800      ; all memory 0
clear:  clr ,x+
        cmpx #$CBE0
        bne clear
        lda #$6F        ; how bright
        jsr light
        lda #7          ; sounds: one wave
        ldb #$3E
        jsr tell
        lda #8
        ldb #12
        jsr tell
        lda #1
        ldb #1
        jsr tell
        jsr start
        lda $0000
        cmpa #'g
        beq cart
        jmp own
cart:   jmp $0010

        org $F100
start:  lda #$30        ; 30000 cycles
        sta t2low
        lda #$75
        sta t2high
        rts
wait:   lda #$20        ; until the timer is over; then the beam goes home
        bita flags
        beq wait
        bsr start
        lda #$CC
        sta lines
        clr porta
        lda #2          ; the middle is 0
        sta portb
        nop
        nop
        nop
        inc portb
        inc count
        lda count       ; the tone goes up
        tfr $89
        clra
        jsr tell
        jsr ask
        jmp stick

light:  sta porta
        lda #4
        sta portb
        nop
        nop
        nop
        nop
        inc portb
        rts

; To Y in A and X in B, from the middle, without light.
place:  pshs $06
        lda #$CC
        sta lines
        lda #20
back:   deca
        bne back
        lda #$CE
        sta lines
        puls $06
        clr shift
        ldx #$7F
        bra ramp
; By Y in A and X in B, with light.
line:   ldx #$7F
        pshs $06
        lda #$FF
        sta light1
        puls $06
        bra go
ramp:   clr light1
go:     sta porta
        clr portb       ; Y through the switch
        nop
        nop
        inc portb
        stb porta
        lda #$7F
        sta t1low
        lda light1
        clr t1high      ; the beam moves
        sta shift
        lda #$40
moves:  bita flags
        beq moves
        clr shift
        rts
light1: equ $C890
dot:    lda #$FF
        sta shift
        nop
        nop
        nop
        nop
        nop
        nop
        clr shift
        rts
; B into the register A of the sound chip.
tell:   sta porta
        lda #$19
        sta portb
        lda #1
        sta portb
        stb porta
        lda #$11
        sta portb
        lda #1
        sta portb
        rts
; The buttons into memory.
ask:    lda #14
        sta porta
        lda #$19
        sta portb
        lda #1
        sta portb
        clr ddra
        lda #9
        sta portb
        nop
        lda porta
        sta buttons
        lda #1
        sta portb
        lda #$FF
        sta ddra
        rts
; Both ways of the first stick: 1, 0 or -1.
stick:  clra
        bsr axis
        stb stickx
        lda #2
        bsr axis
        stb sticky
        rts
axis:   clr porta
        sta portb
        ldb #100
settle: decb
        bne settle
        inc portb
        ldb #1
        lda #$40
        sta porta
        lda #$20
        nop
        bita portb
        bne found
        clrb
        lda #$C0
        sta porta
        lda #$20
        nop
        bita portb
        bne found
        ldb #$FF
found:  clr porta
        rts

        org $FFF0
        fdb begin, begin, begin, begin, begin, begin, begin, begin
";

/// Shows what is held: a square that goes with the stick, a dot for each button, and a line between that moves.
const PROBE: &str = "
        fcb 'g, $20, 'G, 'C, 'E, $20, $80, 0
        org $0010
        clr $C8A0
        clr $C8A1
main:   lda stickx
        adda $C8A0
        sta $C8A0
        lda sticky
        adda $C8A1
        sta $C8A1
        ldb $C8A0
        jsr place
        ldd #$0028
        jsr line
        ldd #$2800
        jsr line
        ldd #$00D8
        jsr line
        ldd #$D800
        jsr line
        lda buttons
        coma
        ldx #0
each:   lsra
        bcc none
        pshs $12
        tfr $10
        aslb
        aslb
        aslb
        aslb
        lda #$C0
        jsr place
        jsr dot
        puls $12
none:   leax 1,x
        cmpx #8
        bne each
        lda #$50
        ldb count
        jsr place
        ldd #$083C
        jsr line
        jsr wait
        bra main
";

/// The beam is always on, and its light changes every 2 cycles: more strokes than any game has.
const HEAVY: &str = "
        fcb 'g, $20, 'G, 'C, 'E, $20, $80, 0
        org $0010
        lda #$CE
        sta lines
main:   lda count
        inc count
        ldb count
        clr portb
        sta porta
        inc portb
        stb porta
        clr t1low
        clr t1high
        lda #$AA
        ldx #15
fill:   sta shift
        nop
        nop
        nop
        nop
        nop
        leax 1,x
        cmpx #30
        bne fill
        lda flags
        bita #$20
        beq main
        lda #$CC
        sta lines
        jsr start
        lda #$CE
        sta lines
        bra main
";

/// Plays a wave through the converter, from a table in the other half of a cartridge of 64 KB.
const BANKED: &str = "
        fcb 'g, $20, 'G, 'C, 'E, $20, $80, 0
        org $0010
        jmp code
        org $0100
code:   lda #$DF        ; PB6 is an output from now on
        sta ddrb
        ldx #$4000
wave:   lda #$47
        sta portb
        lda ,x+         ; from the upper half
        sta porta
        lda #$06        ; the lower half, and the converter is heard
        sta portb
        nop
        cmpx #$4040
        bne wave
        lda #7
        sta portb
        lda flags
        bita #$20
        beq again
        ldd #$2010
        jsr place
        ldd #$2010
        jsr line
        jsr wait
again:  ldx #$4000
        bra wave
";

/// Shows a film (crates/vectrex/src/film.rs), a piece a picture. Ours have the number of lines in a piece, its own number, and for each line where it begins
/// and where it goes to from there: up and to the right.
const FILM: &str = "
        fcb 'g, $20, 'G, 'C, 'E, $20, $80, 0
        org $0010
main:   lda #2
        sta $7FFF
        lda $4000
        sta $C8A0
        ldu #$4003
each:   ldd ,u++
        jsr place
        ldd ,u++
        jsr line
        dec $C8A0
        bne each
        jsr wait
        bra main
";

/// Has memory of its own, as programs need that keep what their player has drawn. It counts its pictures there, those in which a light pen sees its two lines,
/// and where these begin is there, too.
const MEMORY: &str = "
        fcb 'g, $20, 'G, 'C, 'E, $20, $80, 0
        org $0010
        ldx #$2000      ; what is in it is chance
clear:  clr ,x+
        cmpx #$2800
        bne clear
        ldd #$1414
        std $2400
main:   lda #2          ; nothing seen yet
        sta flags
        ldd $2400
        jsr place
        ldd #$0028
        jsr line
        lda flags       ; before port A is used again: that forgets it
        bita #2
        beq none
        inc $2000
none:   inc $27FF
        ldd #$2800
        jsr line
        jsr wait
        bra main
";

/// So many pieces: a square that grows and shrinks, and a line through it that turns.
pub fn film(pieces: usize) -> Vec<u8> {
    (0..pieces).flat_map(|i| {
        let size = (i % 64).abs_diff(32) as u8 + 8;
        let turn = i as f32 / 20.0;
        let (up, right) = ((turn.sin() * 50.0) as i8, (turn.cos() * 50.0) as i8);
        let mut piece = vec![5, i as u8, (i >> 8) as u8];
        let less = size.wrapping_neg();
        for line in [[less, less, 2 * size, 0], [size, less, 0, 2 * size], [size, size, less.wrapping_mul(2), 0], [less, size, 0, less.wrapping_mul(2)], [0, 0, up as u8, right as u8]] {
            piece.extend(line);
        }
        piece.resize(flyback_vectrex::film::PIECE, 0);
        piece
    }).collect()
}

fn with_names(text: &str, from: u16, size: usize, more: &[(&str, u16)]) -> Vec<u8> {
    let names: String = more.iter().map(|(name, at)| format!("{name}: equ {at}\n")).collect();
    assemble(&format!("{NAMES}{names}{text}"), from, size, 0xD0)
}

/// Where a label of the ROM is: found by the assembler itself, as the table at its end would have it.
fn place(label: &str) -> u16 {
    let out = with_names(&format!("{ROM}\n org $E800\n fdb {label}\n"), 0xE000, 0x2000, &[]);
    u16::from_be_bytes([out[0x800], out[0x801]])
}

pub fn rom() -> Vec<u8> {
    with_names(ROM, 0xE000, 0x2000, &[])
}

fn cart(text: &str, size: usize) -> Vec<u8> {
    let labels = ["place", "line", "dot", "wait", "start"].map(|l| (l, place(l)));
    with_names(text, 0, size, &labels)
}

pub fn probe() -> Vec<u8> {
    cart(PROBE, 0x100)
}

pub fn film_player() -> Vec<u8> {
    cart(FILM, 0x80)
}

pub fn memory() -> Vec<u8> {
    cart(MEMORY, 0x80)
}

pub fn heavy() -> Vec<u8> {
    cart(HEAVY, 0x80)
}

/// 64 KB: the program is in both halves, the wave only in the upper one.
pub fn banked() -> Vec<u8> {
    let mut out = short_banked();
    out.resize(0x8000, 0xFF);
    out = out.repeat(2);
    (0..0x40).for_each(|i| {
        out[0x4000 + i] = 0;
        out[0xC000 + i] = if i < 0x20 { 0x60 } else { 0xA0 };
    });
    out
}

/// Without the wave, and without what is empty behind the program.
pub fn short_banked() -> Vec<u8> {
    cart(BANKED, 0x180)
}
