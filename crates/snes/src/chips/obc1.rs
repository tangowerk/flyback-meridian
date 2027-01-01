//! OBC1: helps to sort objects in the cartridge's memory. Written from fullsnes.
//!
//! Its registers are the last bytes of that memory, so all that it knows is kept there.

use alloc::boxed::Box;

use super::Partner;
use crate::cart::{Cart, Kind, Page};
use crate::state::{Keep, Keeper};

#[derive(Clone)]
pub struct Obc1;

impl Keep for Obc1 {
    fn keep(&mut self, _: &mut Keeper) {}
}

/// Where a byte of its 8 KB is, and for the two bits of an object how far up they are.
fn place(at: u32, ram: &[u8]) -> (usize, Option<u32>) {
    let at = at as usize & 0x1FFF;
    let known = |n: usize| ram.get(0x1FF0 + n).copied().unwrap_or(0) as usize;
    let (base, number) = (if known(5) & 1 != 0 { 0x1800 } else { 0x1C00 }, known(6) & 0x7F);
    match at {
        0x1FF0..=0x1FF3 => (base + number * 4 + (at & 3), None),
        0x1FF4 => (base + 0x200 + number / 4, Some(number as u32 % 4 * 2)),
        _ => (at, None),
    }
}

impl Partner for Obc1 {
    fn copy(&self) -> Box<dyn Partner> {
        Box::new(Obc1)
    }

    fn reset(&mut self, _: &Cart) {}

    fn page(&self, cart: &Cart, number: usize) -> Page {
        if number >> 3 & 0x7F < 0x40 && number & 7 == 3 { Page { at: 0, kind: Kind::Shared, clocks: 8 } } else { cart.page(number) }
    }

    fn look(&mut self, at: u32, _: bool, cart: &Cart) -> Option<u8> {
        cart.ram.get(place(at, &cart.ram).0).copied()
    }

    fn put(&mut self, at: u32, value: u8, cart: &mut Cart) {
        let (at, bits) = place(at, &cart.ram);
        if let Some(byte) = cart.ram.get_mut(at) {
            let new = bits.map_or(value, |up| *byte & !(3 << up) | (value & 3) << up);
            cart.written |= *byte != new;
            *byte = new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::tests::with_header;

    #[test]
    fn sorts_objects() {
        let mut cart = Cart::new(&with_header(0x8_0000, 0x7FC0, 0x20, 0x25, 3)).unwrap();
        let mut chip = Obc1;
        for (at, value) in [(0x1FF5, 1), (0x1FF6, 6), (0x1FF1, 0x55), (0x1FF4, 0xFF), (0x1FF6, 5), (0x1FF4, 2), (0x1FF5, 0), (0x1FF3, 0x66)] {
            chip.put(at, value, &mut cart);
        }
        assert_eq!((cart.ram[0x1800 + 25], cart.ram[0x1A01], cart.ram[0x1C00 + 23]), (0x55, 0x38, 0x66));
        assert_eq!(chip.look(0x1FF3, false, &cart), Some(0x66));
    }
}
