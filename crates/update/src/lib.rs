//! Update packages: a kernel and optionally a config.txt, or an app that is a file, signed with Ed25519.
//!
//! Little endian: "LBUP", format 0, action, start mode + 1 (0: keep the one on the card), zero byte, build (u64, seconds since 1970), length of the kernel and
//! of the config (u32 each), eight zero bytes, kernel, config, signature over all bytes before it. Over TCP the length
//! of the package (u32) comes first; the receiver answers with one line of text, "OK ..." or "ERROR ...".
//! Length 0 asks for the state instead: "OK STATE build N", with the state ram, card, trial or confirmed (a trial that
//! has just become permanent). LOG_REQUEST as the length asks for the log.
//!
//! An app has a package of its own, with the file in place of the kernel and its name in place of the config. It comes before the kernel it is for;
//! APPS_REQUEST as the length asks which ones are there: "OK apps free BYTES most=BYTES NAME NAME ...", where `most` is the longest
//! package that it takes; up to 0.3.0 that isn't said, and it is `MAX_BEFORE`. Receivers from before that answer "ERROR too large" to
//! it, and they get the kernel alone.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod config;

pub use ed25519_dalek::{SigningKey, VerifyingKey};
use ed25519_dalek::{Signature, Signer};

const MAGIC: &[u8; 4] = b"LBUP";
const FORMAT: u8 = 0;
/// A multiple of 16: the kernel can be copied from its place with the MMU off.
pub const HEADER: usize = 32;
const SIGNATURE: usize = 64;
pub const MAX_KERNEL: usize = 8 << 20;
/// The browser flash has 12 MB. All of a package has to fit into the 16 MB that a receiver has for one (crates/kernel, load.rs).
pub const MAX_APP: usize = 15 << 20;
/// One sector, so that it can be replaced in a single write.
pub const MAX_CONFIG: usize = 512;
pub const MAX_PACKAGE: usize = HEADER + MAX_APP + MAX_CONFIG + SIGNATURE;
/// Receivers up to 0.3.0 had one limit for both.
pub const MAX_BEFORE: usize = HEADER + MAX_KERNEL + MAX_CONFIG + SIGNATURE;

/// A public key as `flyback update keygen` writes it: 64 hexadecimal digits, space around them doesn't matter.
pub fn public_key(text: &[u8]) -> Option<[u8; 32]> {
    let digits: &[u8; 64] = text.trim_ascii().try_into().ok()?;
    let mut key = [0; 32];
    for (byte, pair) in key.iter_mut().zip(digits.as_chunks::<2>().0) {
        let digit = |c: u8| (c as char).to_digit(16);
        *byte = (digit(pair[0])? << 4 | digit(pair[1])?) as u8;
    }
    Some(key)
}

/// The build in a package, unchecked. `None`: not a package.
pub fn build(package: &[u8]) -> Option<u64> {
    if package.len() < HEADER + SIGNATURE || package[..4] != *MAGIC || package[4] != FORMAT {
        return None;
    }
    package[8..16].try_into().ok().map(u64::from_le_bytes)
}

/// Whether a package, unchecked, has an app in it, and which.
pub fn app(package: &[u8]) -> Option<&str> {
    build(package)?;
    let len = u32::from_le_bytes(package[20..24].try_into().ok()?) as usize;
    let end = package.len() - SIGNATURE;
    let name = package.get(end.checked_sub(len)?..end).filter(|n| package[5] == Action::App as u8 && is_app(n))?;
    core::str::from_utf8(name).ok()
}

/// Whether a kernel looks for the card where QEMU has it (feature `qemu-card`): boot.s puts a mark behind its first instruction.
pub fn is_for_qemu(kernel: &[u8]) -> bool {
    kernel.get(4..8) == Some(b"QEMU")
}

pub const LOG_REQUEST: u32 = u32::MAX;
pub const APPS_REQUEST: u32 = u32::MAX - 1;

/// What a receiver has said to `APPS_REQUEST`: free bytes on its card, and the apps that are there as files.
pub fn apps(answer: &str) -> Option<(u64, impl Iterator<Item = &str>)> {
    let mut words = answer.strip_prefix("OK apps free ")?.split_ascii_whitespace();
    Some((words.next()?.parse().ok()?, words.filter(|w| is_app(w.as_bytes()))))
}

/// The longest package that whoever gave this answer takes.
pub fn most(answer: &str) -> usize {
    answer.split_ascii_whitespace().find_map(|w| w.strip_prefix("most=")?.parse().ok()).unwrap_or(MAX_BEFORE)
}

/// Whether an app can have this name: it becomes that of a file.
pub fn is_app(name: &[u8]) -> bool {
    (1..=8).contains(&name.len()) && name.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Action {
    /// Start the kernel; the next boot has the old one again.
    Run = 0,
    /// Write to the card and restart from there; permanent once the new kernel has a network address.
    Install = 1,
    /// Not a kernel but an app: into the folder with the apps. `config` is its name, "neogeo" for example.
    App = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a package, or cut off.
    Layout,
    Format(u8),
    Signature,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update<'a> {
    pub action: Action,
    pub build: u64,
    /// Number of the preset mode that the receiver shows after power on from now on; `None` leaves it.
    pub start: Option<u8>,
    pub kernel: &'a [u8],
    pub config: &'a [u8],
}

impl<'a> Update<'a> {
    /// Checks the signature first: nothing else in the package is trusted before.
    pub fn open(package: &'a [u8], key: &VerifyingKey) -> Result<Self, Error> {
        if package.len() < HEADER + SIGNATURE || package.len() > MAX_PACKAGE || package[..4] != *MAGIC {
            return Err(Error::Layout);
        }
        let (signed, signature) = package.split_last_chunk::<SIGNATURE>().ok_or(Error::Layout)?;
        key.verify_strict(signed, &Signature::from_bytes(signature)).map_err(|_| Error::Signature)?;
        if signed[4] != FORMAT {
            return Err(Error::Format(signed[4]));
        }
        let action = match signed[5] {
            0 => Action::Run,
            1 => Action::Install,
            2 => Action::App,
            _ => return Err(Error::Layout),
        };
        let (header, content) = signed.split_first_chunk::<HEADER>().ok_or(Error::Layout)?;
        let number = |at| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
        let (kernel_len, config_len) = (number(16) as usize, number(20) as usize);
        if kernel_len == 0
            || kernel_len > if action == Action::App { MAX_APP } else { MAX_KERNEL }
            || config_len > MAX_CONFIG
            || content.len() != kernel_len + config_len
        {
            return Err(Error::Layout);
        }
        let (kernel, config) = content.split_at(kernel_len);
        if action == Action::App && (!is_app(config) || header[6] != 0) {
            return Err(Error::Layout);
        }
        Ok(Self { action, build: number(8) as u64 | (number(12) as u64) << 32, start: header[6].checked_sub(1), kernel, config })
    }

    /// Length of the package that `write` makes.
    pub fn package_len(&self) -> usize {
        HEADER + self.kernel.len() + self.config.len() + SIGNATURE
    }

    /// Writes the signed package into `out`, which must have `package_len` bytes.
    pub fn write(&self, key: &SigningKey, out: &mut [u8]) {
        out[..HEADER].fill(0);
        out[..4].copy_from_slice(MAGIC);
        out[4] = FORMAT;
        out[5] = self.action as u8;
        out[6] = self.start.map_or(0, |s| s + 1);
        out[8..16].copy_from_slice(&self.build.to_le_bytes());
        out[16..20].copy_from_slice(&(self.kernel.len() as u32).to_le_bytes());
        out[20..24].copy_from_slice(&(self.config.len() as u32).to_le_bytes());
        let (kernel_end, end) = (HEADER + self.kernel.len(), self.package_len() - SIGNATURE);
        out[HEADER..kernel_end].copy_from_slice(self.kernel);
        out[kernel_end..end].copy_from_slice(self.config);
        let signature = key.sign(&out[..end]);
        out[end..].copy_from_slice(&signature.to_bytes());
    }
}
