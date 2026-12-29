use luneo_beam_crew::{Calls, HANDS, Job};
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// All that is done in one visit, by so many.
fn visit(calls: &Calls, hands: usize, work: impl FnOnce(&dyn Fn(&mut [Job]))) {
    thread::scope(|s| {
        // They may be there before anything has begun.
        (1..hands).for_each(|n| _ = s.spawn(move || calls.help(n)));
        calls.begin(hands);
        // SAFETY: only here.
        work(&|jobs| unsafe { calls.work(jobs) });
        calls.end();
    });
}

#[test]
fn every_job_is_done_once() {
    let calls = Calls::new();
    // Again and again with the same one: whoever comes finds nothing of the visit before.
    for round in 0..300 {
        for hands in 1..=HANDS {
            visit(&calls, hands, |work| {
                for count in [0, 1, 2, 3, 7, 40] {
                    let done: Vec<_> = (0..count).map(|_| AtomicUsize::new(0)).collect();
                    let mut jobs: Vec<_> = done.iter().map(|n| move || _ = n.fetch_add(1, Ordering::Relaxed)).collect();
                    work(&mut jobs.iter_mut().map(|j| j as Job).collect::<Vec<_>>());
                    assert!(done.iter().all(|n| n.load(Ordering::Relaxed) == 1), "{count} jobs, {hands} hands, round {round}");
                }
            });
            assert_eq!(calls.hands(), 1);
        }
    }
}

#[test]
fn all_of_them_help() {
    let calls = Calls::new();
    visit(&calls, HANDS, |work| {
        // Each waits for the others.
        let (there, who) = (AtomicUsize::new(0), Mutex::new(HashSet::new()));
        let mut jobs = [(); HANDS].map(|()| || {
            who.lock().unwrap().insert(thread::current().id());
            there.fetch_add(1, Ordering::SeqCst);
            while there.load(Ordering::SeqCst) < HANDS {
                thread::yield_now();
            }
        });
        work(&mut jobs.iter_mut().map(|j| j as Job).collect::<Vec<_>>());
        assert_eq!(who.lock().unwrap().len(), HANDS);
    });
}
