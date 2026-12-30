//! Who made an SD card and what they call it: its CID register, whose serial number is nobody's business.

use alloc::{format, string::{String, ToString}};

/// Those that are surely known; nobody publishes the list.
const MAKERS: [(u8, &str); 12] = [
    (0x01, "Panasonic"), (0x02, "Toshiba"), (0x03, "SanDisk"), (0x1B, "Samsung"), (0x1D, "ADATA"), (0x27, "Phison"), (0x28, "Lexar"), (0x41, "Kingston"), (0x74, "Transcend"), (0x76, "Patriot"), (0x82, "Sony"), (0x9F, "Kingston"),
];

/// From the register as the controller gives it: the lowest word first, without the last 8 bits.
pub fn card_name(cid: [u32; 4]) -> String {
    let cid = cid.iter().rev().fold(0u128, |all, part| all << 32 | *part as u128) << 8;
    let maker = (cid >> 120) as u8;
    let model: String = (0..5).rev().map(|i| (cid >> (64 + i * 8)) as u8 as char).filter(|c| matches!(c, ' '..='~')).collect();
    let model = model.trim();
    match MAKERS.iter().find(|m| m.0 == maker) {
        Some((_, name)) => format!("{name} {model}").trim().to_string(),
        None if model.is_empty() => format!("(maker {maker:#04x})"),
        None => model.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the controller has it, from the 16 bytes of the register.
    fn cid(bytes: [u8; 16]) -> [u32; 4] {
        let all = u128::from_be_bytes(bytes) >> 8;
        core::array::from_fn(|i| (all >> (32 * i)) as u32)
    }

    #[test]
    fn names() {
        let of = |maker, model: &[u8; 5]| {
            let mut bytes = [0xA5; 16];
            bytes[0] = maker;
            bytes[3..8].copy_from_slice(model);
            card_name(cid(bytes))
        };
        assert_eq!(of(3, b"SC64G"), "SanDisk SC64G");
        assert_eq!(of(0x1B, b"EB1QT"), "Samsung EB1QT");
        assert_eq!(of(0xAA, b"QEMU!"), "QEMU!");
        assert_eq!(of(0x41, b"SD  \0"), "Kingston SD");
        assert_eq!(of(3, &[0; 5]), "SanDisk");
        assert_eq!(of(0xEE, &[0xFF; 5]), "(maker 0xee)");
    }
}
