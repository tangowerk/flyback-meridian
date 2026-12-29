//! How fast files and media are, for kernels with test-keys: asked like the other questions of `world::Test`, one at a time.
//!
//! `raw|/usb/NAME|KB|MB` reads the medium without its files, `drink|PATH|KB|MB` a file in pieces of so many KB, `pour|PATH|KB|MB` writes one until
//! it is stored, `hop|PATH|KB|TIMES` reads pieces all over a file, `dab|PATH|KB|TIMES` writes them, each stored before the next one.

use crate::{card::{Shelf, User}, sticks, time};
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_home::{Answer, Fault};

#[derive(Default)]
pub struct Bench {
    began: u64,
    done: u64,
    data: Rc<[u8]>,
    buffer: Vec<u8>,
    sum: u64,
    written: bool,
    size: u64,
    turns: u32,
    longest: u64,
    last: u64,
}

/// Of what was read, to compare: it tells also when pieces have changed places.
pub fn sum(sum: u64, data: &[u8]) -> u64 {
    data.as_chunks().0.iter().fold(sum, |sum, word| (sum ^ u64::from_le_bytes(*word)).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29))
}

impl Bench {
    /// No block of a file is like another one: each begins with its number.
    fn stamp(&mut self) {
        let mut data = self.data.to_vec();
        for (block, n) in data.as_chunks_mut::<512>().0.iter_mut().zip(self.done / 512..) {
            block[..8].copy_from_slice(&n.to_le_bytes());
        }
        self.data = data.into();
    }

    pub fn poll(&mut self, verb: &str, path: &str, kb: u64, much: u64, shelf: &mut Shelf) -> Answer<String> {
        let now = time::micros();
        let piece = (kb.clamp(1, 4096) * 1024) as usize;
        if self.began == 0 {
            let data: Vec<u8> = (0..piece as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
            *self = Self { began: now, data: data.into(), buffer: vec![0; piece], last: now, ..Self::default() };
            self.stamp();
        }
        self.turns += 1;
        self.longest = self.longest.max(now - self.last);
        self.last = now;
        let hops = matches!(verb, "hop" | "dab");
        let all = if hops { much } else { much << 20 };
        while self.done < all {
            // A stick takes many small pieces at once.
            if time::micros() > now + 1000 {
                return Poll::Pending;
            }
            // Anywhere in the first 64 MB, or in a smaller file at its beginning.
            let far = |size: u64| self.done.wrapping_mul(2_654_435_761) % (size / piece as u64).max(1) * piece as u64;
            match verb {
                "raw" => {
                    let mounts = shelf.sticks.mounts.borrow();
                    let Some(m) = sticks::split(path).and_then(|(name, _)| mounts.iter().find(|m| m.name.eq_ignore_ascii_case(name))) else { return Poll::Ready(Err(Fault::NotFound)) };
                    let (at, n) = (self.done / 512, piece / 512);
                    for i in 0..n as u64 {
                        match m.disk.is_there(at + i) {
                            Ok(true) => {}
                            Ok(false) => return Poll::Pending,
                            Err(e) => return Poll::Ready(Err(Fault::Other(format!("{e}")))),
                        }
                    }
                    self.done += piece as u64;
                }
                "drink" => {
                    let (at, buffer) = (self.done, &mut self.buffer);
                    let n = ready!(shelf.at(User::Test, path, |t, p| t.read(p, at, buffer)))?;
                    self.sum = sum(self.sum, &self.buffer[..n]);
                    self.done += n as u64;
                    if n < piece {
                        break;
                    }
                }
                "hop" => {
                    if self.size == 0 {
                        self.size = ready!(shelf.at(User::Test, path, |t, p| t.find(p)))?.entry.size.clamp(1, 64 << 20);
                    }
                    let (at, buffer) = (far(self.size), &mut self.buffer);
                    ready!(shelf.at(User::Test, path, |t, p| t.read(p, at, buffer)))?;
                    self.done += 1;
                }
                "dab" => {
                    if !self.written {
                        // The file has been made by `pour`, with 4 MB.
                        let (at, data) = (far(4 << 20), &self.data);
                        ready!(shelf.at(User::Test, path, |t, p| t.patch(p, at, data)))?;
                        self.written = true;
                    }
                    ready!(shelf.settled(User::Test, path))?;
                    self.written = false;
                    self.done += 1;
                }
                "pour" => {
                    let (at, data) = (self.done, &self.data);
                    ready!(shelf.at(User::Test, path, |t, p| t.write(p, at, data)))?;
                    self.done += piece as u64;
                    self.stamp();
                }
                _ => return Poll::Ready(Err(Fault::BadName)),
            }
        }
        if verb == "pour" {
            ready!(shelf.settled(User::Test, path))?;
        }
        shelf.changed(path);
        let (us, bytes) = ((time::micros() - self.began).max(1), if hops { self.done * piece as u64 } else { self.done });
        let line = format!("{} KB in {} ms, {} KB/s, {} us each, sum {:016x}, {} turns, longest {} us", bytes >> 10, us / 1000, bytes * 1000 / us, us * piece as u64 / bytes.max(1), self.sum, self.turns, self.longest);
        *self = Self::default();
        Poll::Ready(Ok(line))
    }
}
