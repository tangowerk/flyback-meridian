//! Our copy of badline gives what the original gives (expected.txt).

use luneo_beam_emu_check::{EXPECTED, SCENARIOS, expected};

#[test]
fn same_as_the_original() {
    assert_eq!(EXPECTED.lines().count(), SCENARIOS.len());
    let runs = SCENARIOS.map(|(name, run)| (name, std::thread::spawn(run)));
    let wrong: Vec<_> = runs.into_iter().filter_map(|(name, run)| (Some(run.join().expect(name)) != expected(name)).then_some(name)).collect();
    assert!(wrong.is_empty(), "other pictures, sound or memory than the original: {wrong:?}");
}
