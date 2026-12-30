//! What a device calls itself.

use crate::Link;
use alloc::{format, string::{String, ToString}};

/// The text in a string descriptor, as far as it can be shown on a line. Empty: there is none.
pub fn text(descriptor: &[u8]) -> String {
    let &[len, 3, ..] = descriptor else { return String::new() };
    let letters = descriptor.get(2..(len as usize).min(descriptor.len())).unwrap_or_default().as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
    let text: String = char::decode_utf16(letters).filter_map(Result::ok).filter(|c| matches!(c, ' '..='~' | '\u{a1}'..='\u{ff}')).take(40).collect();
    text.trim().to_string()
}

/// Many products repeat their maker.
pub fn full_name(maker: &str, product: &str) -> String {
    if maker.is_empty() || product.to_lowercase().starts_with(&maker.to_lowercase()) {
        product.to_string()
    } else if product.is_empty() {
        maker.to_string()
    } else {
        format!("{maker} {product}")
    }
}

/// How a device at a socket is connected in the end. Few say that they are only the receiver of one, and nothing else tells.
pub fn link(name: &str) -> Link {
    for word in ["receiver", "dongle", "2.4g"] {
        if name.as_bytes().windows(word.len()).any(|part| part.eq_ignore_ascii_case(word.as_bytes())) {
            return Link::Receiver;
        }
    }
    Link::Usb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names() {
        assert_eq!(text(&[12, 3, b'F', 0, b'l', 0, b'i', 0, 0xFC, 0, b' ', 0, 9, 9]), "Fli\u{fc}");
        // Longer than what came, cut in a letter, a control character, half a pair, another kind, nothing.
        assert_eq!(text(&[200, 3, b'a', 0, b'b']), "a");
        assert_eq!(text(&[8, 3, 10, 0, 0, 0xD8, b'x', 0]), "x");
        for none in [&[4, 2, b'a', 0][..], &[0, 3], &[1, 3, 5], &[0; 255], &[]] {
            assert_eq!(text(none), "");
        }
    }

    #[test]
    fn joins_names() {
        assert_eq!(full_name("Logitech", "USB Receiver"), "Logitech USB Receiver");
        assert_eq!(full_name("Dell", "DELL Keyboard"), "DELL Keyboard");
        assert_eq!(full_name("", "Keyboard"), "Keyboard");
        assert_eq!(full_name("Acme", ""), "Acme");
        assert_eq!(full_name("", ""), "");
    }
}
