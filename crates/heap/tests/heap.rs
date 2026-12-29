//! Blocks don't overlap, all of them come back, and many small holes cost nothing.
use luneo_beam_heap::Heap;
use std::{alloc::Layout, ptr::NonNull, time::{Duration, Instant}};

fn heap(size: usize) -> Heap {
    let memory = Vec::leak(vec![0u128; size / 16]);
    let mut heap = Heap::empty();
    // SAFETY: memory of its own, never given back.
    unsafe { heap.init(memory.as_mut_ptr().cast(), size) };
    heap
}

struct Dice(u64);
impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
}

#[test]
fn nobody_gets_what_another_one_has() {
    let (mut heap, mut dice) = (heap(4 << 20), Dice(7));
    let mut have: Vec<(NonNull<u8>, Layout, u8)> = Vec::new();
    let mut refused = 0;
    for n in 0..200_000usize {
        // It fills up and gets empty in turn.
        if dice.below(100) < if n / 20_000 % 2 == 0 { 70 } else { 30 } {
            let size = 1 + match dice.below(10) { 0 => dice.below(40_000), 1 => dice.below(2_000), _ => dice.below(530) };
            let layout = Layout::from_size_align(size, 1 << dice.below(8)).unwrap();
            let Some(block) = heap.allocate(layout) else { refused += 1; continue };
            assert_eq!(block.as_ptr() as usize % layout.align(), 0);
            // SAFETY: ours, and so long.
            unsafe { block.write_bytes(n as u8, size) };
            have.push((block, layout, n as u8));
        } else if !have.is_empty() {
            let (block, layout, mark) = have.swap_remove(dice.below(have.len()));
            // SAFETY: from `allocate`, with this layout.
            unsafe {
                assert!(std::slice::from_raw_parts(block.as_ptr(), layout.size()).iter().all(|b| *b == mark), "{layout:?} was written to");
                heap.deallocate(block, layout);
            }
        }
        assert!(heap.used() >= have.iter().take(1).map(|h| h.1.size()).sum::<usize>());
    }
    assert!(refused > 0, "it was never full");
    for (block, layout, _) in have {
        // SAFETY: as above.
        unsafe { heap.deallocate(block, layout) };
    }
    assert_eq!(heap.used(), 0);
}

#[test]
fn many_small_holes_cost_nothing() {
    let mut heap = heap(64 << 20);
    let small = |n: usize| Layout::from_size_align(24 + n % 90, 8).unwrap();
    let all: Vec<_> = (0..200_000).map(|n| heap.allocate(small(n)).unwrap()).collect();
    let mut longest = Duration::MAX;
    // Others work on this computer, too: the best of some.
    for round in 0..5 {
        let begin = Instant::now();
        for n in (round..all.len()).step_by(10) {
            // SAFETY: from `allocate`, each one once.
            unsafe { heap.deallocate(all[n], small(n)) };
            let block = heap.allocate(Layout::from_size_align(3000, 8).unwrap()).unwrap();
            // SAFETY: the same.
            unsafe { heap.deallocate(block, Layout::from_size_align(3000, 8).unwrap()) };
        }
        longest = longest.min(begin.elapsed());
    }
    // 20,000 of each. With one list for all it takes seconds.
    assert!(longest < Duration::from_millis(200), "{longest:?}");
}
