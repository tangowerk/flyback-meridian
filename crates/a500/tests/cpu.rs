//! What the vectors don't have: interrupts, tracing, STOP, errors in errors.

use luneo_beam_a500::cpu::{Bus, Cpu};

struct Board {
    memory: Vec<u8>,
    clocks: u32,
    level: u8,
    resets: u32,
}

impl Bus for Board {
    fn read(&mut self, at: u32) -> u16 {
        self.clocks += 4;
        let at = at as usize & 0xFFFE;
        u16::from_be_bytes([self.memory[at], self.memory[at + 1]])
    }
    fn write(&mut self, at: u32, value: u16, lanes: u16) {
        self.clocks += 4;
        let at = at as usize & 0xFFFE;
        let old = u16::from_be_bytes([self.memory[at], self.memory[at + 1]]);
        self.memory[at..at + 2].copy_from_slice(&(old & !lanes | value & lanes).to_be_bytes());
    }
    fn idle(&mut self, clocks: u32) {
        self.clocks += clocks;
    }
    fn level(&mut self) -> u8 {
        self.level
    }
    fn acknowledge(&mut self, level: u8) -> u8 {
        self.clocks += 4;
        24 + level
    }
    fn reset(&mut self) {
        self.resets += 1;
    }
}

/// The program is at $1000, the stack begins at $8000, exception N goes to $2000 + 16 N, where there are only NOPs.
fn start(program: &[u16]) -> (Cpu, Board) {
    let mut memory = vec![0; 0x1_0000];
    let mut put = |at: usize, words: &[u16]| words.iter().enumerate().for_each(|(i, w)| memory[at + 2 * i..][..2].copy_from_slice(&w.to_be_bytes()));
    put(0x1000, &[0x4E71; 0x800]);
    put(0x2000, &[0x4E71; 0x1000]);
    (2..256).for_each(|n| put(4 * n, &[0, 0x2000 + 16 * n as u16]));
    put(0, &[0, 0x8000, 0, 0x1000]);
    put(0x1000, program);
    let mut board = Board { memory, clocks: 0, level: 0, resets: 0 };
    let mut cpu = Cpu::new();
    cpu.reset(&mut board);
    board.clocks = 0;
    (cpu, board)
}

fn word(board: &Board, at: u32) -> u16 {
    u16::from_be_bytes([board.memory[at as usize], board.memory[at as usize + 1]])
}

/// Of the instruction to be done next.
fn at(cpu: &Cpu) -> u32 {
    cpu.pc - 4
}

#[test]
fn begins_after_a_reset() {
    let (cpu, _) = start(&[]);
    assert_eq!((at(&cpu), cpu.a[7], cpu.sr()), (0x1000, 0x8000, 0x2700));
}

#[test]
fn an_interrupt_takes_44_clocks_and_comes_back() {
    // move #$2000,sr; nop; nop
    let (mut cpu, mut board) = start(&[0x46FC, 0x2000]);
    // rte
    board.memory[0x21B0..0x21B2].copy_from_slice(&[0x4E, 0x73]);
    cpu.step(&mut board);
    board.level = 3;
    // Seen at the end of the instruction, done before the next one.
    cpu.step(&mut board);
    assert_eq!(at(&cpu), 0x1006);
    board.clocks = 0;
    cpu.step(&mut board);
    assert_eq!((at(&cpu), board.clocks, cpu.sr()), (0x21B0, 44, 0x2300));
    assert_eq!((word(&board, 0x7FFA), word(&board, 0x7FFE)), (0x2000, 0x1006));
    // The same level doesn't interrupt itself; it does when it is allowed again.
    cpu.step(&mut board);
    assert_eq!((at(&cpu), cpu.sr(), cpu.a[7]), (0x1006, 0x2000, 0x8000));
    cpu.step(&mut board);
    assert_eq!(at(&cpu), 0x21B0);
}

#[test]
fn level_7_only_counts_once() {
    let (mut cpu, mut board) = start(&[]);
    board.level = 7;
    cpu.step(&mut board);
    cpu.step(&mut board);
    assert_eq!((at(&cpu), cpu.sr()), (0x21F0, 0x2700));
    cpu.step(&mut board);
    cpu.step(&mut board);
    assert_eq!(at(&cpu), 0x21F4);
    board.level = 0;
    cpu.step(&mut board);
    board.level = 7;
    cpu.step(&mut board);
    cpu.step(&mut board);
    assert_eq!(at(&cpu), 0x21F0);
}

#[test]
fn stop_waits_for_an_interrupt() {
    let (mut cpu, mut board) = start(&[0x4E72, 0x2000]);
    cpu.step(&mut board);
    assert!(cpu.stopped && board.clocks == 4);
    (0..10).for_each(|_| cpu.step(&mut board));
    assert!(cpu.stopped && board.clocks == 24);
    board.level = 2;
    (0..3).for_each(|_| cpu.step(&mut board));
    // It goes on behind the STOP.
    assert!(!cpu.stopped && word(&board, 0x7FFE) == 0x1004);
    assert!(at(&cpu) >= 0x21A0 && at(&cpu) < 0x21A8);
}

#[test]
fn traces_every_instruction() {
    // move #$a700,sr; nop
    let (mut cpu, mut board) = start(&[0x46FC, 0xA700]);
    cpu.step(&mut board);
    assert_eq!((at(&cpu), cpu.sr()), (0x1004, 0xA700));
    cpu.step(&mut board);
    assert_eq!((at(&cpu), cpu.sr(), word(&board, 0x7FFA), word(&board, 0x7FFE)), (0x2090, 0x2700, 0xA700, 0x1006));
}

#[test]
fn what_is_refused_is_not_traced() {
    // Illegal, line A, line F, and eori #0,sr of a user. A copy protection of that time goes through all of them while it is traced.
    for (op, number) in [(0x4AFC, 4), (0xA000, 10), (0xF000, 11), (0x0A7C, 8)] {
        // move #$8000,sr
        let (mut cpu, mut board) = start(&[0x46FC, 0x8000, op, 0]);
        cpu.step(&mut board);
        cpu.step(&mut board);
        assert_eq!((at(&cpu), cpu.sr(), cpu.a[7]), (0x2000 + 16 * number, 0x2000, 0x7FFA), "{op:04x}");
        assert_eq!((word(&board, 0x7FFA), word(&board, 0x7FFE)), (0x8000, 0x1004), "{op:04x}");
    }
    // trap #0 is done, and traced after it.
    let (mut cpu, mut board) = start(&[0x46FC, 0xA000, 0x4E40]);
    cpu.step(&mut board);
    cpu.step(&mut board);
    assert_eq!((at(&cpu), cpu.a[7]), (0x2090, 0x7FF4));
}

#[test]
fn a_user_may_not_do_everything() {
    // move #0,sr; move #$2700,sr
    let (mut cpu, mut board) = start(&[0x46FC, 0x0000, 0x46FC, 0x2700]);
    cpu.step(&mut board);
    assert!(!cpu.supervisor && cpu.other_sp == 0x8000);
    cpu.step(&mut board);
    assert_eq!((at(&cpu), cpu.supervisor, word(&board, 0x7FFE)), (0x2080, true, 0x1004));
}

#[test]
fn an_error_in_an_error_is_the_end() {
    // movea.l #$7001,a7; tst.w (a7)
    let (mut cpu, mut board) = start(&[0x2E7C, 0, 0x7001, 0x4A57]);
    cpu.step(&mut board);
    cpu.step(&mut board);
    assert!(cpu.halted);
    cpu.step(&mut board);
    assert!(cpu.halted);
    cpu.reset(&mut board);
    assert!(!cpu.halted && at(&cpu) == 0x1000);
}

#[test]
fn the_reset_instruction_only_resets_the_others() {
    let (mut cpu, mut board) = start(&[0x4E70]);
    cpu.step(&mut board);
    assert_eq!((board.resets, board.clocks, at(&cpu)), (1, 132, 0x1002));
}

/// Every one of the 65536: an instruction, or an exception, but never a panic, and always some time.
#[test]
fn no_instruction_is_too_much() {
    for op in 0..=u16::MAX {
        let (mut cpu, mut board) = start(&[op, 0x0011, 0x2002, 0x3003]);
        cpu.d = [0x8000_0001, 0, 0xFFFF_FFFF, 0x7FFF_FFFF, 63, 0x1234_5678, 1, 0x8000];
        (0..7).for_each(|i| cpu.a[i] = 0x3001 + 0x111 * i as u32);
        for _ in 0..3 {
            cpu.step(&mut board);
        }
        assert!(board.clocks >= 8, "{op:04x}");
    }
}
