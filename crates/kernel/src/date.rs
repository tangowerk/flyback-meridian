//! The time of day. The Pi has no clock of its own, but the router in most homes answers questions for it (SNTP), so nobody
//! outside has to be asked. Without an answer states of games have no date, and nothing else is missing.

use crate::{println, time};
use core::sync::atomic::{AtomicI32, AtomicU64, Ordering::Relaxed};
use luneo_beam_home::Zone;
use smoltcp::socket::udp;
use smoltcp::wire::{IpAddress, Ipv4Address};

const NTP: u16 = 123;
/// Ours for the questions.
pub const PORT: u16 = 50123;
pub const LEN: usize = 48;
/// Between 1900, where this protocol begins, and 1970.
const TO_1970: u64 = 2_208_988_800;
/// 2026-12-01: an earlier answer comes from a clock that isn't set.
const EARLIEST: u64 = 1_796_083_200;
const AGAIN_US: u64 = 10_000_000;
const DAILY_US: u64 = 86_400_000_000;

/// Seconds since 1970 at the start of the counter that `time` reads, 0: unknown.
static START: AtomicU64 = AtomicU64::new(0);

/// Seconds since 1970, 0: unknown.
pub fn now() -> u64 {
    match START.load(Relaxed) {
        0 => 0,
        start => start + time::micros() / 1_000_000,
    }
}

/// For tests, whose network has no clock.
#[cfg(feature = "test-keys")]
pub fn set(seconds: u64) {
    START.store(seconds.saturating_sub(time::micros() / 1_000_000), Relaxed);
}

/// Minutes, or one of those with summer time.
static ZONE: AtomicI32 = AtomicI32::new(0);
const CENTRAL: i32 = 10_000;
const UK: i32 = 10_001;

/// As in the settings.
pub fn set_zone(zone: Zone) {
    let code = match zone {
        Zone::Utc => 0,
        Zone::Central => CENTRAL,
        Zone::Uk => UK,
        Zone::Fixed(minutes) => minutes.into(),
    };
    ZONE.store(code, Relaxed);
}

pub fn zone() -> Zone {
    match ZONE.load(Relaxed) {
        0 => Zone::Utc,
        CENTRAL => Zone::Central,
        UK => Zone::Uk,
        minutes => Zone::Fixed(minutes as i16),
    }
}

#[derive(Default)]
pub struct Asking {
    router: Option<Ipv4Address>,
    next: u64,
    /// What the answer has to repeat.
    question: u64,
    tries: u32,
}

impl Asking {
    pub fn router(&mut self, router: Option<Ipv4Address>) {
        *self = Self { router, next: time::micros(), ..Self::default() };
    }

    /// Call in every turn of the main loop.
    pub fn poll(&mut self, socket: &mut udp::Socket) {
        let Some(router) = self.router else { return };
        while let Ok((data, from)) = socket.recv() {
            if from.endpoint.addr == IpAddress::Ipv4(router) && from.endpoint.port == NTP
                && let Some(seconds) = answer(data, self.question)
            {
                let up = time::micros() / 1_000_000;
                if START.swap(seconds - up, Relaxed) == 0 {
                    println!("the router says it is {seconds} s after 1970");
                }
                (self.next, self.tries, self.question) = (time::micros() + DAILY_US, 0, 0);
            }
        }
        if time::micros() < self.next {
            return;
        }
        // A router without a clock isn't asked every few seconds for days.
        self.tries += 1;
        self.next = time::micros() + if self.tries < 6 { AGAIN_US } else { DAILY_US };
        self.question = time::micros() | 1;
        let mut packet = [0; LEN];
        packet[0] = 4 << 3 | 3; // version 4, a client
        packet[40..].copy_from_slice(&self.question.to_be_bytes());
        let _ = socket.send_slice(&packet, (router, NTP));
    }
}

/// Seconds since 1970.
fn answer(data: &[u8], question: u64) -> Option<u64> {
    let data: &[u8; LEN] = data.get(..LEN)?.try_into().ok()?;
    // From a server that knows the time itself, and to this question.
    if data[0] & 7 != 4 || !(1..16).contains(&data[1]) || question == 0 || data[24..32] != question.to_be_bytes() {
        return None;
    }
    let seconds = u32::from_be_bytes([data[40], data[41], data[42], data[43]]) as u64;
    // The count begins anew in 2036.
    let seconds = if seconds < 1 << 31 { seconds + (1 << 32) } else { seconds };
    seconds.checked_sub(TO_1970).filter(|s| *s >= EARLIEST)
}
