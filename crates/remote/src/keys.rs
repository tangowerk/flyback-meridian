//! Keys as text, the way OpenSSH writes them.

use alloc::{format, string::{String, ToString}, vec::Vec};
use flyback_home::{Host, Known};
use sha2::{Digest, Sha256};

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const KIND: &str = "ssh-ed25519";
/// As kitty wants it, too.
pub fn base64(bytes: &[u8]) -> String {
    encode(bytes, true)
}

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

fn unblob(text: &str) -> Option<[u8; 32]> {
    decode(text)?.strip_prefix(&blob(&[0; 32])[..19])?.try_into().ok()
}

/// A line for somebody's `authorized_keys`.
pub fn line(key: &[u8; 32], name: &str) -> String {
    format!("{KIND} {} {name}", encode(&blob(key), true))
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
        let Some(key) = words.next().and_then(unblob) else { continue };
        if known.iter().all(|k| k.key != key) {
            let name = Some(name(words.next().unwrap_or_default())).filter(|n| !n.is_empty()).unwrap_or("somebody".into());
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
        out += &line(&k.key, &k.name);
        out += "\n";
    }
    out
}

/// The file `known_hosts`.
pub fn read_hosts(text: &str) -> Vec<Host> {
    let mut hosts: Vec<Host> = Vec::new();
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        let (Some(name), Some(KIND), Some(key)) = (words.next(), words.next(), words.next().and_then(unblob)) else { continue };
        if hosts.iter().all(|h| h.name != name) {
            hosts.push(Host { name: name.to_string(), key, print: print(&key) });
        }
    }
    hosts
}

pub fn write_hosts(hosts: &[Host]) -> String {
    hosts.iter().map(|h| format!("{} {KIND} {}\n", h.name, encode(&blob(&h.key), true))).collect()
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
        assert!(text.contains(line) && read(&text) == (known.clone(), true));
        for nameless in [line.replace("me@pc", ""), line.replace("me@pc", "\u{1}ü")] {
            assert_eq!(read(&nameless).0[0].name, "somebody");
        }
        for broken in ["", "ssh-ed25519", "ssh-ed25519 AAAA x", "ssh-ed25519 ???? x", "ssh-rsa AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f a", "ssh-ed25519 A"] {
            assert_eq!(read(broken).0, [], "{broken}");
        }
        let hosts = read_hosts("# a\nold ssh-rsa AAAA\n[pc]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f x\n");
        assert_eq!((hosts.len(), &hosts[0].name[..], hosts[0].key), (1, "[pc]:2222", known[0].key));
        assert_eq!(read_hosts(&write_hosts(&hosts)), hosts);
        for n in 0..9 {
            let bytes: Vec<u8> = (0..n).map(|i: u8| i.wrapping_mul(37).wrapping_add(200)).collect();
            assert_eq!(decode(&encode(&bytes, true)).unwrap(), bytes);
        }
        assert_eq!(name("a b\u{1b}[2J\nc@ü"), "ab[2Jc@");
    }
}
