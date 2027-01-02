//! A line to a device that only carries bytes, for one program at a time: the Greaseweazle, which has floppy drives. What the bytes mean nobody knows here.
//!
//! The driver has one side of it and the network's lines the other. Neither waits for the other.
//!
//! Whoever opens or closes it wants the device to forget what it was at. That is said with a request (CDC, a speed that no line has), and only when all
//! that was on its way to the device is there: it would take the rest of a stream for commands.

use alloc::{collections::VecDeque, vec::Vec};
use core::cell::RefCell;

/// Vendor and product, and the class of the interface that has the bytes.
pub const GREASEWEAZLE: (u16, u16) = (0x1209, 0x4D69);
pub const SERIAL: u8 = 10;
/// Speeds that are said one after the other: only a change counts.
pub const CLEAR: [u32; 2] = [10_000, 9600];

/// Bytes that wait for the program. What the device can't get rid of it loses, and says so: a second of a disk fits.
const UNREAD: usize = 1 << 20;
/// A track on its way out.
const UNSENT: usize = 256 << 10;
/// Handed over at a time.
const PIECE: usize = 256 << 10;
/// So long the device may take for what is under way to it, before it gets a new start.
const STUCK_US: u64 = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    Opening,
    Open,
    /// Pulled out, or it doesn't react any more.
    Failed,
}

#[derive(Default)]
struct State {
    here: bool,
    open: bool,
    failed: bool,
    /// The device is to forget everything, since then.
    clears: Option<u64>,
    /// Somebody is telling it.
    told: bool,
    came: VecDeque<u8>,
    out: VecDeque<u8>,
    /// With the controller, on its way to the device.
    sending: bool,
}

#[derive(Default)]
pub struct Serial(RefCell<State>);

// The program's side.
impl Serial {
    /// Why not, if not.
    pub fn open(&self, now: u64) -> Result<(), &'static str> {
        let s = &mut *self.0.borrow_mut();
        if !s.here {
            return Err("no Greaseweazle is plugged in");
        }
        if s.open {
            return Err("somebody else is at the Greaseweazle");
        }
        (s.open, s.failed, s.clears) = (true, false, Some(now));
        s.came.clear();
        s.out.clear();
        Ok(())
    }

    pub fn close(&self, now: u64) {
        let s = &mut *self.0.borrow_mut();
        if core::mem::take(&mut s.open) {
            s.came = VecDeque::new();
            s.out = VecDeque::new();
            s.clears = s.here.then_some(now);
        }
    }

    pub fn stands(&self) -> Stands {
        let s = self.0.borrow();
        match () {
            () if !s.open || s.failed => Stands::Failed,
            () if s.clears.is_some() => Stands::Opening,
            () => Stands::Open,
        }
    }

    /// How many of them were taken.
    pub fn send(&self, data: &[u8]) -> usize {
        let s = &mut *self.0.borrow_mut();
        if !s.open || s.failed || s.clears.is_some() {
            return 0;
        }
        let n = data.len().min(UNSENT.saturating_sub(s.out.len()));
        s.out.extend(&data[..n]);
        n
    }

    pub fn news(&self) -> Option<Vec<u8>> {
        let came = &mut self.0.borrow_mut().came;
        let n = came.len().min(PIECE);
        (n > 0).then(|| came.drain(..n).collect())
    }
}

// The driver's.
impl Serial {
    /// `false`: there is one already, and this one is of no use.
    pub fn plug(&self) -> bool {
        let s = &mut *self.0.borrow_mut();
        let first = !s.here;
        if first {
            // Whoever had the last one has to hear that it is gone.
            (s.here, s.clears, s.told, s.sending) = (true, None, false, false);
        }
        first
    }

    /// Pulled out, or it has failed and begins again from its reset: until `plug` nobody waits for it.
    pub fn unplug(&self) {
        let s = &mut *self.0.borrow_mut();
        (s.here, s.clears, s.told, s.sending, s.failed) = (false, None, false, false, s.open);
        s.out.clear();
    }

    /// Whether anybody cares what comes, at once.
    pub fn is_busy(&self) -> bool {
        let s = self.0.borrow();
        s.open && !s.failed || s.clears.is_some()
    }

    /// Whether the device is to be told something.
    pub fn is_clearing(&self) -> bool {
        let s = self.0.borrow();
        s.clears.is_some() && !s.told && !s.sending
    }

    /// Whether there is room for so many bytes more from the device.
    pub fn has_room(&self, more: usize) -> bool {
        let s = self.0.borrow();
        s.open && !s.failed && s.came.len() + more <= UNREAD
    }

    pub fn came(&self, data: &[u8]) {
        let s = &mut *self.0.borrow_mut();
        if s.open && s.clears.is_none() {
            s.came.extend(data);
        }
    }

    /// The next bytes for the device, when the last ones are there.
    pub fn next(&self, most: usize) -> Option<Vec<u8>> {
        let s = &mut *self.0.borrow_mut();
        if s.sending || s.clears.is_some() || s.out.is_empty() {
            return None;
        }
        s.sending = true;
        let n = s.out.len().min(most);
        Some(s.out.drain(..n).collect())
    }

    pub fn sent(&self) {
        self.0.borrow_mut().sending = false;
    }

    /// Whether it is to be told now to forget everything; then `cleared` has to follow. `Some(false)`: it takes nothing any more, and needs a new start.
    pub fn clears(&self, now: u64) -> Option<bool> {
        let s = &mut *self.0.borrow_mut();
        let since = s.clears.filter(|_| !s.told)?;
        if s.sending {
            return (now.saturating_sub(since) > STUCK_US).then_some(false);
        }
        s.told = true;
        Some(true)
    }

    pub fn cleared(&self, ok: bool) {
        let s = &mut *self.0.borrow_mut();
        // Opened or closed meanwhile: what was said goes for that, too, as nothing was sent since.
        (s.clears, s.told) = (None, false);
        s.failed |= !ok && s.open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn opened() -> Serial {
        let line = Serial::default();
        assert!(line.open(0).is_err() && line.plug() && !line.plug());
        line.open(0).unwrap();
        assert_eq!((line.stands(), line.clears(0), line.clears(0)), (Stands::Opening, Some(true), None));
        line.came(&[9; 3]);
        line.cleared(true);
        assert_eq!((line.stands(), line.news()), (Stands::Open, None));
        line
    }

    #[test]
    fn carries_bytes_both_ways_for_one() {
        let line = opened();
        assert!(line.open(0).is_err());
        assert_eq!((line.send(&[1, 2, 3]), line.next(2), line.next(2)), (3, Some(vec![1, 2]), None));
        line.sent();
        assert_eq!(line.next(2), Some(vec![3]));
        line.came(&[4, 5]);
        line.came(&[6]);
        assert_eq!((line.news(), line.news()), (Some(vec![4, 5, 6]), None));
        assert_eq!(line.send(&vec![0; 1 << 20]), UNSENT);
        line.came(&vec![1; UNREAD - 100]);
        assert!(line.has_room(100) && !line.has_room(101));
    }

    #[test]
    fn nothing_of_a_stream_is_left_when_it_is_closed_in_the_middle() {
        let line = opened();
        line.send(&[7; 1000]);
        assert!(line.next(64).is_some());
        line.close(10);
        // What is under way has to be there first.
        assert!(line.clears(10).is_none() && line.is_busy());
        line.open(20).unwrap();
        line.sent();
        assert_eq!((line.clears(20), line.next(64), line.send(&[1])), (Some(true), None, 0));
        line.cleared(true);
        assert_eq!((line.stands(), line.next(64)), (Stands::Open, None));
        line.close(30);
        assert!(line.clears(30) == Some(true));
        line.cleared(true);
        assert!(!line.is_busy() && !line.has_room(1));
    }

    #[test]
    fn pulled_out_or_stuck_is_a_failure() {
        let line = opened();
        line.unplug();
        // Another one may be there before anybody has noticed.
        assert!(line.stands() == Stands::Failed && line.plug() && line.stands() == Stands::Failed && line.send(&[1]) == 0 && line.next(1).is_none());
        line.close(0);
        line.clears(0);
        line.cleared(true);
        line.open(0).unwrap();
        line.clears(0);
        line.cleared(false);
        assert_eq!(line.stands(), Stands::Failed);

        let line = opened();
        line.send(&[1]);
        line.next(1);
        line.close(1000);
        assert_eq!((line.clears(1000 + STUCK_US), line.clears(1001 + STUCK_US)), (None, Some(false)));
        line.unplug();
        assert!(!line.is_busy());

        // In the middle of writing: the driver has nothing to do for it, whatever whoever has the line does then.
        let line = opened();
        line.send(&[1; 100]);
        line.next(64);
        line.unplug();
        assert!(line.stands() == Stands::Failed && !line.is_clearing() && line.next(64).is_none() && !line.has_room(1));
        line.close(10);
        assert!(!line.is_clearing() && !line.is_busy() && line.clears(10).is_none() && line.open(20).is_err());
        // It is there again, and nothing of that is left.
        assert!(line.plug() && line.open(30).is_ok() && line.is_clearing() && line.next(64).is_none());
    }
}
