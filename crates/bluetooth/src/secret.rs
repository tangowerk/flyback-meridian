//! What two devices compute while they pair, all of it from AES (Security Manager, Core Specification, volume 3, part H, 2.2). Everything has its lowest byte
//! first, as the radio sends it; AES wants it the other way round.

use aes::{Aes128Enc, cipher::{BlockCipherEncrypt, KeyInit}};

pub type Block = [u8; 16];
/// Whether an address is a random one, behind the address.
pub type Address = [u8; 7];

fn aes(key: Block, block: u128) -> u128 {
    let mut block = block.to_be_bytes().into();
    Aes128Enc::new(&key.into()).encrypt_block(&mut block);
    u128::from_be_bytes(block.into())
}

/// "e". The chip has it, too, but its first firmware breaks down over it.
pub fn cipher(mut key: Block, block: Block) -> Block {
    key.reverse();
    aes(key, u128::from_le_bytes(block)).to_le_bytes()
}

/// AES-CMAC (RFC 4493) of the parts one behind the other.
fn sum(mut key: Block, parts: &[&[u8]]) -> Block {
    key.reverse();
    let mut message = parts.concat();
    message.reverse();
    let double = |v: u128| (v << 1) ^ ((v >> 127) * 0x87);
    let whole = double(aes(key, 0));
    let last = message.len().saturating_sub(1) / 16 * 16;
    let state = message[..last].as_chunks().0.iter().fold(0, |state, b| aes(key, state ^ u128::from_be_bytes(*b)));
    let (mut block, rest) = ([0; 16], &message[last..]);
    block[..rest.len()].copy_from_slice(rest);
    let mask = if let Some(end) = block.get_mut(rest.len()) {
        *end = 0x80;
        double(whole)
    } else {
        whole
    };
    aes(key, state ^ u128::from_be_bytes(block) ^ mask).to_le_bytes()
}

/// "f4": a promise of a random number. `u`, `v`: the first halves of the points of the one who promises, and of the other.
pub fn promise(u: &[u8], v: &[u8], random: Block, bit: u8) -> Block {
    sum(random, &[&[bit], v, u])
}

/// "f5": the key for the proofs, and the one that is kept. First those of the device that began.
pub fn keys(shared: &[u8], randoms: [Block; 2], who: [Address; 2]) -> [Block; 2] {
    const SALT: Block = [0xBE, 0x83, 0x60, 0x5A, 0xDB, 0x0B, 0x37, 0x60, 0x38, 0xA5, 0xF5, 0xAA, 0x91, 0x83, 0x88, 0x6C];
    let key = sum(SALT, &[shared]);
    [0, 1].map(|counter| sum(key, &[&[0, 1], &who[1], &who[0], &randoms[1], &randoms[0], b"eltb", &[counter]]))
}

/// "f6": that both have the same key and have heard the same. First those of the device that proves.
pub fn proof(key: Block, randoms: [Block; 2], code: Block, how: [u8; 3], who: [Address; 2]) -> Block {
    sum(key, &[&who[1], &who[0], &how, &code, &randoms[1], &randoms[0]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len() / 2).rev().map(|i| u8::from_str_radix(&text[2 * i..][..2], 16).unwrap()).collect()
    }

    fn block(text: &str) -> Block {
        hex(text).try_into().unwrap()
    }

    const U: &str = "20b003d2f297be2c5e2c83a7e9f9a5b9eff49111acf4fddbcc0301480e359de6";
    const V: &str = "55188b3d32f6bb9a900afcfbeed4e72a59cb9ac2f19d7cfb6b4fdd49f47fc5fd";
    const N1: &str = "d5cb8454d177733effffb2ec712baeab";
    const N2: &str = "a6e8e7cc25a75f6e216583f7ff3dc4cf";
    const WHO: [Address; 2] = [[0xCE, 0xBF, 0x37, 0x37, 0x12, 0x56, 0], [0xC1, 0xCF, 0x2D, 0x70, 0x13, 0xA7, 0]];

    /// The examples of RFC 4493.
    #[test]
    fn sums() {
        let key = block("2b7e151628aed2a6abf7158809cf4f3c");
        let text = "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710";
        for (len, wanted) in [(0, "bb1d6929e95937287fa37d129b756746"), (16, "070a16b46b4d4144f79bdd9dd04a287c"), (40, "dfa66747de9ae63030ca32611497c827"), (64, "51f0bebf7e3b9d92fc49741779363cfe")] {
            assert_eq!(sum(key, &[&hex(&text[..2 * len])]), block(wanted), "{len}");
        }
    }

    /// Those of the specification (part H, appendix D), as Linux has them in net/bluetooth/smp.c.
    #[test]
    fn as_the_specification_does() {
        assert_eq!(promise(&hex(U), &hex(V), block(N1), 0), block("f2c916f107a9bd1cf1eda1bea974872d"));
        let shared = hex("ec0234a357c8ad05341010a60a397d9b99796b13b4f866f1868d34f373bfa698");
        let keys = keys(&shared, [block(N1), block(N2)], WHO);
        assert_eq!(keys, [block("2965f176a1084a02fd3f6a20ce636e20"), block("6986791169d7cd23980522b594750a38")]);
        let how = [2, 1, 1];
        assert_eq!(proof(keys[0], [block(N1), block(N2)], block("12a3343bb453bb5408da42d20c2d0fc8"), how, WHO), block("e3c473989cd0e8c5d26c0b09da958f61"));
    }
}
