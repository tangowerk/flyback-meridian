//! What waits for the network, in a large piece of memory: the first seconds after a start, and whatever the PC is too slow for.

pub struct Ring<'a> {
    data: &'a mut [u8],
    /// Of all bytes ever put in, and taken out.
    head: u64,
    tail: u64,
}

impl<'a> Ring<'a> {
    pub fn new(data: &'a mut [u8]) -> Self {
        assert!(!data.is_empty());
        Self { data, head: 0, tail: 0 }
    }

    /// Bytes that wait.
    pub fn len(&self) -> usize {
        (self.head - self.tail) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.head == self.tail
    }

    pub fn room(&self) -> usize {
        self.data.len() - self.len()
    }

    /// All ever put in.
    pub fn total(&self) -> u64 {
        self.head
    }

    /// All of it, or nothing and false.
    #[must_use]
    pub fn push(&mut self, bytes: &[u8]) -> bool {
        if bytes.len() > self.room() {
            return false;
        }
        let at = (self.head % self.data.len() as u64) as usize;
        let (first, rest) = bytes.split_at(bytes.len().min(self.data.len() - at));
        self.data[at..at + first.len()].copy_from_slice(first);
        self.data[..rest.len()].copy_from_slice(rest);
        self.head += bytes.len() as u64;
        true
    }

    /// The oldest ones, as many as lie in a row and at most `most`.
    pub fn front(&self, most: usize) -> &[u8] {
        let at = (self.tail % self.data.len() as u64) as usize;
        &self.data[at..at + self.len().min(most).min(self.data.len() - at)]
    }

    pub fn drop_front(&mut self, n: usize) {
        self.tail += n.min(self.len()) as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};

    #[test]
    fn everything_comes_out_in_its_order() {
        let mut memory = vec![0; 1000];
        let mut ring = Ring::new(&mut memory);
        let (mut next, mut out) = (0u32, Vec::<u8>::new());
        for round in 0..5000 {
            let part: Vec<u8> = (0..round * 7 % 97).map(|i| ((next + i) % 251) as u8).collect();
            if ring.push(&part) {
                next += part.len() as u32;
            } else {
                assert!(ring.room() < part.len());
            }
            if round % 3 > 0 {
                let n = ring.front(80).len();
                out.extend(ring.front(80));
                ring.drop_front(n);
            }
        }
        while !ring.is_empty() {
            let n = ring.front(80).len();
            out.extend(ring.front(80));
            ring.drop_front(n);
        }
        assert_eq!(out.len() as u64, ring.total());
        assert!(out.iter().enumerate().all(|(i, b)| *b as usize == i % 251) && out.len() > 100_000);
        assert!(!ring.push(&[0; 1001]) && ring.push(&[0; 1000]) && !ring.push(&[0]));
    }
}
