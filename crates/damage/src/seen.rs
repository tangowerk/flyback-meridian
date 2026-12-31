//! Which branches a case has gone through, and what was compared with what. Only in a program built by scripts/damage.sh: the compiler then
//! counts in tables that it tells us of, and calls these functions. Without that nothing calls them, and all cases look alike.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const TABLES: usize = 1 << 16;
static FROM: [AtomicUsize; TABLES] = [const { AtomicUsize::new(0) }; TABLES];
static TO: [AtomicUsize; TABLES] = [const { AtomicUsize::new(0) }; TABLES];
static COUNT: AtomicUsize = AtomicUsize::new(0);

const PAIRS: usize = 1 << 12;
static mut SEEN: [(u64, u64, u8); PAIRS] = [(0, 0, 0); PAIRS];
static mut NEXT: usize = 0;

#[unsafe(no_mangle)]
extern "C" fn __sanitizer_cov_8bit_counters_init(from: *mut u8, to: *mut u8) {
    if from != to && !FROM[..COUNT.load(Relaxed)].iter().any(|f| f.load(Relaxed) == from as usize) {
        let n = COUNT.fetch_add(1, Relaxed);
        FROM[n].store(from as usize, Relaxed);
        TO[n].store(to as usize, Relaxed);
    }
}

#[unsafe(no_mangle)]
extern "C" fn __sanitizer_cov_pcs_init(_: *const usize, _: *const usize) {}

/// Without any comparison, or it would call itself. One thread runs the cases; if others write here, too, a pair is wrong and does no harm.
macro_rules! compared {
    ($($name:ident $kind:ty),*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name(a: $kind, b: $kind) {
            unsafe {
                let n = NEXT;
                NEXT = n.wrapping_add(1);
                (&raw mut SEEN).cast::<(u64, u64, u8)>().add(n & (PAIRS - 1)).write((a as u64, b as u64, size_of::<$kind>() as u8));
            }
        }
    )*};
}

compared!(__sanitizer_cov_trace_cmp1 u8, __sanitizer_cov_trace_cmp2 u16, __sanitizer_cov_trace_cmp4 u32, __sanitizer_cov_trace_cmp8 u64,
    __sanitizer_cov_trace_const_cmp1 u8, __sanitizer_cov_trace_const_cmp2 u16, __sanitizer_cov_trace_const_cmp4 u32, __sanitizer_cov_trace_const_cmp8 u64);

/// The value, then a table: how many cases, how many bits, the cases.
#[unsafe(no_mangle)]
extern "C" fn __sanitizer_cov_trace_switch(value: u64, cases: *const u64) {
    unsafe {
        let n = NEXT;
        NEXT = n.wrapping_add(1);
        // Any of them, without a comparison.
        let which = ((n as u32).wrapping_mul(0x9E37_79B9) as u64).wrapping_mul(cases.read()) >> 32;
        let one = cases.add(2 + which as usize).read();
        let size = (cases.add(1).read() >> 3) as u8;
        (&raw mut SEEN).cast::<(u64, u64, u8)>().add(n & (PAIRS - 1)).write((value, one, size));
    }
}

fn tables() -> impl Iterator<Item = &'static mut [u8]> {
    (0..COUNT.load(Relaxed)).map(|i| {
        let (from, to) = (FROM[i].load(Relaxed), TO[i].load(Relaxed));
        // Counters that only the compiled code changes, by single bytes.
        unsafe { std::slice::from_raw_parts_mut(from as *mut u8, to - from) }
    })
}

pub fn places() -> usize {
    tables().map(|t| t.len()).sum()
}

pub fn clear() {
    tables().for_each(|t| t.fill(0));
}

/// What this case has done that none before has: a place, or a place much more often. `known` has a bit for each of eight ranges of how often.
pub fn news(known: &mut Vec<u8>) -> usize {
    known.resize(places(), 0);
    let (mut news, mut at) = (0, 0);
    for t in tables() {
        // Most of them are zero.
        let some = t.chunks(64).zip(known[at..].chunks_mut(64)).filter(|(t, _)| t.iter().fold(0, |all, n| all | n) != 0);
        for (n, known) in some.flat_map(|(t, known)| t.iter().zip(known)) {
            if *n != 0 {
                let bit = match *n {
                    1 => 1,
                    2 => 2,
                    3 => 4,
                    4..=7 => 8,
                    8..=15 => 16,
                    16..=31 => 32,
                    32..=127 => 64,
                    _ => 128,
                };
                news += (*known & bit == 0) as usize;
                *known |= bit;
            }
        }
        at += t.len();
    }
    news
}

pub fn pairs() -> Vec<(u64, u64, u8)> {
    let from = &raw const SEEN;
    let all = unsafe { &*from };
    all.iter().filter(|(a, b, size)| a != b && matches!(size, 1 | 2 | 4 | 8)).copied().collect()
}
