//! An assembler for the tests' own programs, no larger than they need: a line has a label with a colon, or an instruction, or both; behind `;` is
//! for people. Numbers are `$12`, `12` or `'c`, names are labels, and `name+1` works. `org`, `fcb`, `fdb`, `equ`.

use std::collections::HashMap;

/// Opcodes with an operand: immediate, direct, indexed, extended; 0 is none. Those above $FF have a prefix.
const MANY: &[(&str, [u16; 4])] = &[
    ("lda", [0x86, 0x96, 0xA6, 0xB6]), ("ldb", [0xC6, 0xD6, 0xE6, 0xF6]), ("ldd", [0xCC, 0xDC, 0xEC, 0xFC]), ("ldx", [0x8E, 0x9E, 0xAE, 0xBE]), ("ldy", [0x108E, 0x109E, 0x10AE, 0x10BE]),
    ("ldu", [0xCE, 0xDE, 0xEE, 0xFE]), ("lds", [0x10CE, 0x10DE, 0x10EE, 0x10FE]), ("sta", [0, 0x97, 0xA7, 0xB7]), ("stb", [0, 0xD7, 0xE7, 0xF7]), ("std", [0, 0xDD, 0xED, 0xFD]), ("stx", [0, 0x9F, 0xAF, 0xBF]),
    ("cmpa", [0x81, 0x91, 0xA1, 0xB1]), ("cmpb", [0xC1, 0xD1, 0xE1, 0xF1]), ("cmpx", [0x8C, 0x9C, 0xAC, 0xBC]), ("adda", [0x8B, 0x9B, 0xAB, 0xBB]), ("addb", [0xCB, 0xDB, 0xEB, 0xFB]), ("addd", [0xC3, 0xD3, 0xE3, 0xF3]),
    ("suba", [0x80, 0x90, 0xA0, 0xB0]), ("anda", [0x84, 0x94, 0xA4, 0xB4]), ("andb", [0xC4, 0xD4, 0xE4, 0xF4]), ("ora", [0x8A, 0x9A, 0xAA, 0xBA]), ("orb", [0xCA, 0xDA, 0xEA, 0xFA]), ("eora", [0x88, 0x98, 0xA8, 0xB8]),
    ("bita", [0x85, 0x95, 0xA5, 0xB5]), ("bitb", [0xC5, 0xD5, 0xE5, 0xF5]), ("jsr", [0, 0x9D, 0xAD, 0xBD]), ("jmp", [0, 0x0E, 0x6E, 0x7E]), ("clr", [0, 0x0F, 0x6F, 0x7F]), ("inc", [0, 0x0C, 0x6C, 0x7C]), ("dec", [0, 0x0A, 0x6A, 0x7A]),
    ("tst", [0, 0x0D, 0x6D, 0x7D]), ("neg", [0, 0x00, 0x60, 0x70]), ("leax", [0, 0, 0x30, 0]), ("leau", [0, 0, 0x33, 0]), ("leay", [0, 0, 0x31, 0]),
];
const ALONE: &[(&str, u8)] = &[
    ("nop", 0x12), ("rts", 0x39), ("rti", 0x3B), ("mul", 0x3D), ("inca", 0x4C), ("incb", 0x5C), ("deca", 0x4A), ("decb", 0x5A), ("clra", 0x4F), ("clrb", 0x5F), ("asla", 0x48), ("aslb", 0x58), ("asra", 0x47), ("lsra", 0x44),
    ("nega", 0x40), ("negb", 0x50), ("coma", 0x43), ("abx", 0x3A), ("tsta", 0x4D),
];
const BRANCHES: &[(&str, u8)] = &[("bra", 0x20), ("bsr", 0x8D), ("bhi", 0x22), ("bls", 0x23), ("bcc", 0x24), ("bcs", 0x25), ("bne", 0x26), ("beq", 0x27), ("bpl", 0x2A), ("bmi", 0x2B), ("bge", 0x2C), ("blt", 0x2D)];
const BYTES: &[(&str, u8)] = &[("andcc", 0x1C), ("orcc", 0x1A), ("pshs", 0x34), ("puls", 0x35), ("tfr", 0x1F), ("exg", 0x1E)];

/// The program as `size` bytes from `from` on, what is not used $FF. `dp`: the page that direct ones mean.
pub fn assemble(text: &str, from: u16, size: usize, dp: u8) -> Vec<u8> {
    let mut names = HashMap::new();
    // Twice: names behind their use are known then.
    pass(text, from, size, dp, &mut names, false);
    pass(text, from, size, dp, &mut names, true)
}

fn pass(text: &str, from: u16, size: usize, dp: u8, names: &mut HashMap<String, i32>, last: bool) -> Vec<u8> {
    let mut out = vec![0xFF; size];
    let mut at = from as i32;
    for line in text.lines() {
        let line = line.split(';').next().unwrap().trim();
        let (label, line) = line.split_once(':').map_or((None, line), |(l, r)| (Some(l.trim()), r.trim()));
        let (op, rest) = line.split_once(' ').map_or((line, ""), |(o, r)| (o, r.trim()));
        let value = |s: &str| -> i32 {
            let s = s.trim();
            let one = |s: &str| match s.as_bytes() {
                [b'$', ..] => i32::from_str_radix(&s[1..], 16).unwrap_or_else(|_| panic!("{line}")),
                [b'\'', c, ..] => *c as i32,
                [b'0'..=b'9' | b'-', ..] => s.parse().unwrap_or_else(|_| panic!("{line}")),
                _ => names.get(s).copied().unwrap_or_else(|| if last { panic!("what is {s}? {line}") } else { 0x7FFF }),
            };
            match s.split_once('+') {
                Some((a, b)) => one(a) + one(b),
                None => one(s),
            }
        };
        let mut code: Vec<u8> = Vec::new();
        match op {
            "" => {}
            "org" => at = value(rest),
            "equ" => {
                let v = value(rest);
                names.insert(label.unwrap().into(), v);
                continue;
            }
            "fcb" => rest.split(',').for_each(|v| code.push(value(v) as u8)),
            "fdb" => rest.split(',').for_each(|v| code.extend((value(v) as u16).to_be_bytes())),
            _ => {
                if let Some((_, code_of)) = ALONE.iter().find(|(n, _)| *n == op) {
                    code.push(*code_of);
                } else if let Some((_, b)) = BRANCHES.iter().find(|(n, _)| *n == op) {
                    let by = value(rest) - at - 2;
                    assert!(!last || (-128..128).contains(&by), "too far: {line}");
                    code.extend([*b, by as u8]);
                } else if let Some((_, b)) = BYTES.iter().find(|(n, _)| *n == op) {
                    code.extend([*b, value(rest.trim_start_matches('#')) as u8]);
                } else {
                    let (_, ways) = MANY.iter().find(|(n, _)| *n == op).unwrap_or_else(|| panic!("{line}"));
                    let mut opcode = |way: usize| {
                        let o = ways[way];
                        assert!(o != 0 || op == "neg", "{line}");
                        if o > 0xFF {
                            code.push((o >> 8) as u8);
                        }
                        code.push(o as u8);
                    };
                    if let Some(v) = rest.strip_prefix('#') {
                        opcode(0);
                        let wide = matches!(op, "ldd" | "ldx" | "ldy" | "ldu" | "lds" | "cmpx" | "addd");
                        if wide { code.extend((value(v) as u16).to_be_bytes()) } else { code.push(value(v) as u8) }
                    } else if let Some((by, reg)) = rest.split_once(',') {
                        opcode(2);
                        let (reg, step) = (reg.trim_matches(['+', '-']), reg.matches('+').count() as u8);
                        let post = ["x", "y", "u", "s"].iter().position(|r| *r == reg).unwrap_or_else(|| panic!("{line}")) as u8 * 0x20;
                        match by {
                            "a" => code.push(0x86 | post),
                            "b" => code.push(0x85 | post),
                            "" if step > 0 => code.push((0x7F + step) | post),
                            "" => code.push(0x84 | post),
                            by => code.extend([0x88 | post, value(by) as u8]),
                        }
                    } else {
                        let v = value(rest);
                        if v >> 8 == dp as i32 && ways[1] != 0 {
                            opcode(1);
                            code.push(v as u8);
                        } else {
                            opcode(3);
                            code.extend((v as u16).to_be_bytes());
                        }
                    }
                }
            }
        }
        if let Some(label) = label {
            names.insert(label.into(), at);
        }
        for b in code {
            if let Some(place) = out.get_mut((at - from as i32) as usize) {
                *place = b;
            }
            at += 1;
        }
    }
    out
}
