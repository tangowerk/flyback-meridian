//! Keys as text, the way OpenSSH writes them.

use alloc::{format, string::{String, ToString}, vec::Vec};
use luneo_beam_home::Known;
use sha2::{Digest, Sha256};

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const KIND: &str = "ssh-ed25519";
/// A line of the file, instead of a key.
const OFF: &str = "# off";

fn encode(bytes: &[u8], pad: bool) -> String {
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0, |n, b| n << 8 | *b as u32) << (8 * (3 - three.len()));
        for i in 0..4 {
            match i <= three.len() {
                true => out.push(LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char),
                false if pad => out.push('='),
                false => (),
            }
        }
    }
    out
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for four in text.trim_end_matches('=').as_bytes().chunks(4) {
        let mut n = 0;
        for c in four {
            n = n << 6 | LETTERS.iter().position(|l| l == c)? as u32;
        }
        let bytes = (n << (6 * (4 - four.len()))).to_be_bytes();
        out.extend(&bytes[1..four.len().max(1)]);
    }
    Some(out)
}

/// As it goes over the wire: kind and key, each with its length.
fn blob(key: &[u8; 32]) -> Vec<u8> {
    [&(KIND.len() as u32).to_be_bytes(), KIND.as_bytes(), &32u32.to_be_bytes(), key].concat()
}

/// What people compare: `SHA256:...`.
pub fn print(key: &[u8; 32]) -> String {
    format!("SHA256:{}", encode(&Sha256::digest(blob(key)), false))
}

/// Names come from the network, and go into a line of a file and to the screen.
pub fn name(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_graphic()).take(60).collect()
}

/// The file `authorized_keys`: keys, and whether nobody is let in for now. Lines that nobody understands are left out.
pub fn read(text: &str) -> (Vec<Known>, bool) {
    let mut known: Vec<Known> = Vec::new();
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some(KIND) {
            continue;
        }
        let Some(bytes) = words.next().and_then(decode) else { continue };
        let Some(key) = bytes.strip_prefix(&blob(&[0; 32])[..19]).and_then(|k| <[u8; 32]>::try_from(k).ok()) else { continue };
        if known.iter().all(|k| k.key != key) {
            let name = name(words.next().unwrap_or("somebody"));
            known.push(Known { key, print: print(&key), name });
        }
    }
    (known, text.lines().any(|l| l.trim() == OFF))
}

pub fn write(known: &[Known], off: bool) -> String {
    let mut out = "# Who may come in over SSH.\n".to_string();
    if off {
        out += OFF;
        out += "\n";
    }
    for k in known {
        out += &format!("{KIND} {} {}\n", encode(&blob(&k.key), true), k.name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_openssh_writes_them() {
        // Made with ssh-keygen; its print by `ssh-keygen -l`.
        let line = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f me@pc";
        let (known, off) = read(line);
        assert_eq!((known.len(), off, known[0].key), (1, false, core::array::from_fn(|i| i as u8)));
        assert_eq!(known[0].print, "SHA256:ZkAslGjFiUHdGf/WUL8rQvkib4PTvQatUV0OUQSncCA");
        let text = write(&known, true);
        assert!(text.contains(line) && read(&text) == (known, true));
        for broken in ["", "ssh-ed25519", "ssh-ed25519 AAAA x", "ssh-ed25519 ???? x", "ssh-rsa AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f a", "ssh-ed25519 A"] {
            assert_eq!(read(broken).0, [], "{broken}");
        }
        for n in 0..9 {
            let bytes: Vec<u8> = (0..n).map(|i: u8| i.wrapping_mul(37).wrapping_add(200)).collect();
            assert_eq!(decode(&encode(&bytes, true)).unwrap(), bytes);
        }
        assert_eq!(name("a b\u{1b}[2J\nc@ü"), "ab[2Jc@");
    }
}
