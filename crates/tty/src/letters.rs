//! Sets of letters.

use alloc::vec::Vec;

const LOW: &str = "\0☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼";
const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{A0}";
/// Of the DEC terminals, from ` on: lines and corners.
const LINES: &str = "◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·";

/// The letter of the IBM PC (code page 437).
pub fn pc(byte: u8) -> char {
    match byte {
        0 => ' ',
        1..0x20 => LOW.chars().nth(byte as usize).unwrap_or(' '),
        0x7F => '⌂',
        0x80.. => HIGH.chars().nth(byte as usize - 0x80).unwrap_or(' '),
        b => b as char,
    }
}

/// All 256, quicker to look up.
pub fn all_pc() -> Vec<char> {
    (0..=255).map(pc).collect()
}

/// `None`: the IBM PC has no such letter.
pub fn to_pc(c: char) -> Option<u8> {
    match c {
        ' '..='~' => Some(c as u8),
        _ => (1..=255).find(|b| pc(*b) == c),
    }
}

pub fn line(c: char) -> char {
    if let '`'..='~' = c { LINES.chars().nth(c as usize - '`' as usize).unwrap_or(c) } else { c }
}

/// Columns: 0 for marks that stand over the letter before, 2 for the large signs of East Asia and pictures.
pub fn width(c: char) -> usize {
    match c as u32 {
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200B..=0x200F | 0x20D0..=0x20FF | 0x2060..=0x2064 | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0xFEFF => 0,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 => 2,
        0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}
