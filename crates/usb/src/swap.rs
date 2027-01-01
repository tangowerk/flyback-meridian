//! Apple's keyboards in the ISO form, with a key between the left shift and the first letter, name two keys the wrong way round: that one, and the one left of 1.
//! Which ones do: as in Linux, drivers/hid/hid-apple.c.

use crate::Key;

/// The maker's number for USB, and that for Bluetooth.
const APPLE: [u16; 2] = [0x05AC, 0x004C];
/// The first Magic Keyboard. All since then do it.
const FIRST_MAGIC: u16 = 0x0267;
/// And three by radio from before. Those by cable from that time have it right.
const BEFORE: [u16; 3] = [0x022D, 0x023A, 0x0256];
/// What a device says of its form.
const SAYS_NOTHING: u8 = 0;
const ISO: u8 = 13;

const LEFT_OF_1: Key = Key::Keyboard(0x35);
const BESIDE_SHIFT: Key = Key::Keyboard(0x64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Swap {
    #[default]
    No,
    Yes,
    /// It doesn't say which form it has. A European one is ISO; one that is used as a US keyboard most likely has no such key.
    IfEuropean,
}

impl Swap {
    /// `country`: as the HID descriptor has it, or the record of a classic device by radio.
    pub fn of((vendor, product): (u16, u16), country: u8) -> Self {
        let does = APPLE.contains(&vendor) && (product >= FIRST_MAGIC || BEFORE.contains(&product));
        match country {
            ISO if does => Self::Yes,
            SAYS_NOTHING if does => Self::IfEuropean,
            _ => Self::No,
        }
    }

    /// The key that was meant.
    pub fn turn(self, key: Key, european: bool) -> Key {
        match key {
            _ if self == Self::No || self == Self::IfEuropean && !european => key,
            LEFT_OF_1 => BESIDE_SHIFT,
            BESIDE_SHIFT => LEFT_OF_1,
            _ => key,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAGIC: u16 = 0x0321;
    const ANSI: u8 = 33;

    #[test]
    fn only_apples_iso_form() {
        let turned = |swap: Swap, german| [0x35, 0x64, 0x04].map(|k| if let Key::Keyboard(k) = swap.turn(Key::Keyboard(k), german) { k } else { 0 });
        for vendor in APPLE {
            for german in [true, false] {
                assert_eq!(turned(Swap::of((vendor, MAGIC), ISO), german), [0x64, 0x35, 0x04]);
                // It has no such key: the one left of 1 stays what it is. The Japanese form has none, either.
                for other in [ANSI, 15] {
                    assert_eq!(turned(Swap::of((vendor, MAGIC), other), german), [0x35, 0x64, 0x04]);
                }
            }
            // It says nothing.
            assert_eq!(turned(Swap::of((vendor, MAGIC), 0), true), [0x64, 0x35, 0x04]);
            assert_eq!(turned(Swap::of((vendor, MAGIC), 0), false), [0x35, 0x64, 0x04]);
            // The old aluminium ones by cable have it right, the one by radio from then hasn't.
            assert_eq!([0x0221, 0x0250, 0x022D].map(|p| Swap::of((vendor, p), ISO)), [Swap::No, Swap::No, Swap::Yes]);
        }
        // Other makers name them as everybody does.
        for country in [0, ISO, ANSI] {
            assert_eq!(Swap::of((0x046D, MAGIC), country), Swap::No);
        }
        assert_eq!(Swap::Yes.turn(Key::Consumer(0x35), true), Key::Consumer(0x35));
    }
}
