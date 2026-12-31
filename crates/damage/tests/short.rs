//! Every target with a few cases, always the same ones. A long search: scripts/damage.sh.

use luneo_beam_damage::{Target, check, listen, random::Random, targets};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Far more than any case needs, also beside other tests: what comes near it has no end.
const LONGEST: Duration = Duration::from_secs(20);

fn some(target: &Target) -> Vec<String> {
    let seeds = (target.seeds)();
    // Without optimisation it takes ten times as long.
    let cases = if cfg!(debug_assertions) { target.cases / 10 } else { target.cases };
    let mut random = Random(target.name.bytes().fold(7, |h, b| h * 31 + u64::from(b)));
    let mut faults = Vec::new();
    for i in 0..seeds.len() + cases {
        let data = seeds.get(i).cloned().unwrap_or_else(|| {
            let mut data = seeds[random.below(seeds.len())].clone();
            let other = random.below(seeds.len());
            for _ in 0..=random.below(3) {
                random.damage(&mut data, &seeds[other], &[], target.longest);
            }
            data
        });
        let begin = Instant::now();
        let done = check(target, &data);
        if begin.elapsed() > LONGEST {
            faults.push(format!("{} case {i}: {:?}", target.name, begin.elapsed()));
        }
        if let Err(why) = done {
            faults.push(format!("{} case {i}: {why}\n  {}", target.name, data.escape_ascii()));
            break;
        }
    }
    faults
}

#[test]
fn no_input_does_harm() {
    listen();
    let all: Vec<&Target> = targets::all().collect();
    let next = AtomicUsize::new(0);
    let processors = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let faults: Vec<String> = std::thread::scope(|s| {
        let work = || {
            let mut faults = Vec::new();
            while let Some(target) = all.get(next.fetch_add(1, Relaxed)) {
                faults.extend(some(target));
            }
            faults
        };
        // As much stack as the kernel has; without optimisation more is needed.
        let stack = if cfg!(debug_assertions) { 64 << 20 } else { 4 << 20 };
        let threads: Vec<_> = (0..processors).map(|_| std::thread::Builder::new().stack_size(stack).spawn_scoped(s, work).unwrap()).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
