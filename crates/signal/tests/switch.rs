//! Changes with made-up hardware: a slow firmware, a main loop with other things to do, and a TV set that must not get a signal that nobody measured.

use luneo_beam_proto::{Mode, Place, Signal};
use luneo_beam_signal::{Chip, End, Measure, Switch, Verdict};
use std::cell::Cell;
use std::task::Poll;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Asked {
    Timing(Mode),
    Buffer(usize, usize),
}

struct Pi {
    now: Cell<u64>,
    scart: bool,
    hardware: bool,
    /// The firmware needs so long for everything.
    slow: u64,
    asked: Option<(Asked, u64)>,
    hdmi: Mode,
    /// The firmware's output is on: without it nobody gets memory.
    hdmi_on: bool,
    /// It comes on so long after the answer to a timing, and when it does.
    wakes_after: u64,
    wakes: Option<u64>,
    given: bool,
    ignores: Option<Mode>,
    buffer: (usize, usize),
    left_to_clear: u32,
    left_to_flush: u32,
    /// The signal that runs, since when, and when a field was last looked for.
    runs: Option<(Signal, u64)>,
    looked: u64,
    /// The first of these fractions is what the clock is off by, for signals of this period or none.
    wrong: Option<(u64, u64)>,
    pins: Option<Signal>,
    /// Since the signal runs.
    fields: u32,
}

impl Pi {
    fn new(hardware: bool) -> Self {
        Self {
            now: Cell::new(5_000_000), scart: hardware, hardware, slow: 30_000, asked: None, hdmi: Mode::Hdmi480p60, hdmi_on: true, wakes_after: 12_000, wakes: None, given: true, ignores: None, buffer: (0, 0), left_to_clear: 0, left_to_flush: 3, runs: None, looked: 0, wrong: None,
            pins: None, fields: 0,
        }
    }

    fn period(&self) -> f64 {
        let Some((signal, _)) = self.runs else { return self.hdmi.period_ns() as f64 / 1000.0 };
        let off = self.wrong.map_or(1.0, |(period, percent)| if period == signal.period_ns() { percent as f64 / 100.0 } else { 1.0 });
        signal.period_ns() as f64 / 1000.0 * off
    }

    fn pass(&self, us: u64) {
        self.now.set(self.now.get() + us);
    }
}

impl Chip for Pi {
    fn now(&self) -> u64 {
        // Looking at the time takes time.
        self.pass(1);
        self.now.get()
    }

    fn has_scart(&self) -> bool {
        self.scart
    }

    fn ask_timing(&mut self, mode: Mode, anew: bool) -> bool {
        assert!(self.asked.is_none(), "one question at a time");
        if !self.hardware || !anew && self.hdmi == mode {
            return false;
        }
        self.asked = Some((Asked::Timing(mode), self.now.get() + self.slow));
        true
    }

    fn has_timing(&self, mode: Mode) -> bool {
        // As on the real one: the registers don't say whether it is on.
        self.hdmi == mode
    }

    fn flush(&mut self) -> bool {
        self.pass(300);
        self.left_to_flush = self.left_to_flush.saturating_sub(1);
        self.left_to_flush == 0
    }

    fn ask_buffer(&mut self, width: usize, height: usize) {
        assert!(self.asked.is_none(), "one question at a time");
        assert!(self.left_to_flush == 0, "memory in the cache goes back to the firmware");
        self.asked = Some((Asked::Buffer(width, height), self.now.get() + self.slow));
    }

    fn is_answered(&mut self) -> bool {
        let Some((asked, at)) = self.asked else { panic!("nothing was asked") };
        if self.now.get() < at {
            return false;
        }
        self.asked = None;
        if self.wakes.is_some_and(|at| at <= self.now.get()) {
            (self.hdmi_on, self.wakes) = (true, None);
        }
        match asked {
            Asked::Timing(mode) if self.ignores != Some(mode) => (self.hdmi, self.wakes) = (mode, Some(self.now.get() + self.wakes_after)),
            Asked::Timing(_) => {}
            Asked::Buffer(w, h) => {
                self.given = self.hdmi_on;
                if self.given {
                    self.buffer = (w, h);
                }
            }
        }
        true
    }

    fn take_buffer(&mut self) -> bool {
        if self.given {
            self.left_to_flush = 3;
        }
        self.given
    }

    fn shows_buffer(&self) -> bool {
        true
    }

    fn clear(&mut self) -> bool {
        assert!(self.asked.is_none(), "the memory is the firmware's");
        if self.left_to_clear > 0 {
            self.pass(400);
            self.left_to_clear -= 1;
        }
        self.left_to_clear == 0
    }

    fn clear_anew(&mut self) {
        self.left_to_clear = 4;
    }

    fn dark(&mut self) {
        (self.pins, self.runs, self.hdmi_on, self.wakes) = (None, None, false, None);
    }

    fn take_over(&mut self) {
        assert!(self.pins.is_none());
    }

    fn clock_stands(&self) -> bool {
        true
    }

    fn run(&mut self, signal: &Signal) -> bool {
        assert!(self.pins.is_none() && self.left_to_clear == 0);
        (self.runs, self.looked, self.fields) = (Some((*signal, self.now.get())), self.now.get(), 0);
        true
    }

    fn field(&mut self) -> bool {
        let now = self.now.get();
        let begin = self.runs.map_or(0, |(_, begin)| begin);
        // The first field is shorter.
        let count = |at: u64| ((at.saturating_sub(begin)) as f64 / self.period() + 0.6) as u64;
        let seen = count(now) > count(self.looked);
        self.looked = now;
        self.fields += seen as u32;
        seen
    }

    fn halt(&mut self) {
        self.runs = None;
    }

    fn pins(&mut self, _: bool) -> bool {
        let (signal, _) = self.runs.expect("a signal");
        assert!(self.fields >= 3, "nobody has measured it");
        assert!((self.period() * 1000.0 / signal.period_ns() as f64 - 1.0).abs() < 0.006, "a wrong signal on the pins");
        self.pins = Some(signal);
        true
    }

    fn give_back(&mut self) {
        self.dark();
    }

    fn finds_page(&mut self) -> Option<bool> {
        self.hardware.then_some(self.hdmi_on)
    }
}

fn mode(name: &str) -> Mode {
    Mode::from_name(name).unwrap()
}

fn set(switch: &mut Switch, name: &str) {
    switch.set(mode(name), mode(name).placed(Place::default()));
}

/// Runs the main loop, whose turns take so long, until the change is over: what came of it, how long it took, and the longest time in it.
fn finish(switch: &mut Switch, pi: &mut Pi, turn: impl Fn(u64) -> u64) -> (End, u64, u64) {
    let (begin, mut longest) = (pi.now.get(), 0);
    for n in 0..1_000_000 {
        let before = pi.now.get();
        let end = switch.poll(pi);
        longest = longest.max(pi.now.get() - before);
        if let Poll::Ready(end) = end {
            assert!(!switch.is_busy());
            return (end, pi.now.get() - begin, longest);
        }
        pi.pass(turn(n));
    }
    panic!("it never ends");
}

/// 30 to 1400 us, as with a game.
fn busy(n: u64) -> u64 {
    30 + n.wrapping_mul(0x9E37_79B9_7F4A_7C15) % 1370
}

#[test]
fn every_mode_after_every_other() {
    for turn in [|_| 40, busy] {
        let (mut switch, mut pi) = (Switch::default(), Pi::new(true));
        let names: Vec<_> = Mode::PRESETS.iter().map(|(name, _)| *name).collect();
        for a in &names {
            for b in &names {
                for name in [a, b] {
                    let from_scart = pi.pins.is_some();
                    set(&mut switch, name);
                    let (end, took, longest) = finish(&mut switch, &mut pi, turn);
                    assert!(matches!(end, End::Shown { at } if at <= pi.now.get() && pi.now.get() - at < 2000), "{a} {b}: {end:?}");
                    assert!(longest < 2300, "{a} {b}: {longest} us in one turn");
                    let is_scart = mode(name).is_scart();
                    assert_eq!((pi.pins.is_some(), pi.hdmi_on), (is_scart, !is_scart));
                    if is_scart && from_scart {
                        assert!(took < 105_000, "{a} {b}: {took} us");
                    }
                }
            }
        }
    }
}

#[test]
fn without_the_hardware_a_timer_has_to_do() {
    let (mut switch, mut pi) = (Switch::default(), Pi::new(false));
    for name in ["576i50", "720p50", "240p60"] {
        set(&mut switch, name);
        assert_eq!(finish(&mut switch, &mut pi, busy).0, End::Blind);
        assert_eq!(pi.buffer, (mode(name).width(), mode(name).height()));
    }
}

#[test]
fn a_change_in_the_middle_of_another() {
    // After every number of turns, to and from all kinds.
    let kinds = ["576i50", "240p60-256", "720p60", "480p60"];
    for first in kinds {
        for second in kinds {
            for third in kinds {
                for turns in (0..400).step_by(3) {
                    let (mut switch, mut pi) = (Switch::default(), Pi::new(true));
                    set(&mut switch, first);
                    finish(&mut switch, &mut pi, busy);
                    set(&mut switch, second);
                    for n in 0..turns {
                        if switch.poll(&mut pi).is_ready() {
                            break;
                        }
                        pi.pass(busy(n));
                    }
                    set(&mut switch, third);
                    let (end, ..) = finish(&mut switch, &mut pi, busy);
                    assert!(matches!(end, End::Shown { .. }), "{first} {second} {third} {turns}: {end:?}");
                    let signal = mode(third).placed(Place::default());
                    assert_eq!((pi.pins, pi.hdmi_on), (signal, signal.is_none()), "{first} {second} {third} {turns}");
                    if signal.is_none() {
                        assert_eq!((pi.hdmi, pi.buffer), (mode(third), (mode(third).width(), mode(third).height())));
                    }
                }
            }
        }
    }
}

#[test]
fn a_wrong_clock_never_gets_out() {
    let Mode::Scart(standard) = mode("576i50") else { panic!() };
    for percent in [50, 90, 99, 101, 110, 200, 100_000] {
        for turn in [|_| 40, busy] {
            // Another signal than the standard's, which has another period.
            let own = Signal { divider: standard.plain().divider + 1, ..standard.plain() };
            let (mut switch, mut pi) = (Switch::default(), Pi::new(true));
            pi.wrong = Some((own.period_ns(), percent));
            switch.set(mode("576i50"), Some(own));
            let (end, ..) = finish(&mut switch, &mut pi, turn);
            assert!(matches!(end, End::Refused { .. }), "{percent}: {end:?}");
            assert_eq!(pi.pins, Some(standard.plain()));
            // The standard's is wrong, too: better no picture.
            let (mut switch, mut pi) = (Switch::default(), Pi::new(true));
            pi.wrong = Some((standard.plain().period_ns(), percent));
            switch.set(mode("576i50"), Some(standard.plain()));
            assert_eq!(finish(&mut switch, &mut pi, turn).0, End::Blind);
            assert_eq!(pi.pins, None);
        }
    }
}

#[test]
fn a_firmware_that_does_nothing() {
    let (mut switch, mut pi) = (Switch::default(), Pi::new(true));
    pi.ignores = Some(mode("720p60"));
    set(&mut switch, "720p60");
    assert_eq!(finish(&mut switch, &mut pi, busy).0, End::Failed);
    set(&mut switch, "480p60");
    assert!(matches!(finish(&mut switch, &mut pi, busy).0, End::Shown { .. }));
}

#[test]
fn hdmi_that_never_comes_on_again() {
    let (mut switch, mut pi) = (Switch::default(), Pi::new(true));
    set(&mut switch, "576i50");
    finish(&mut switch, &mut pi, busy);
    pi.wakes_after = 60_000_000;
    set(&mut switch, "480p60");
    let (end, took, longest) = finish(&mut switch, &mut pi, busy);
    assert_eq!((end, pi.pins), (End::Failed, None));
    assert!(took < 700_000 && longest < 2300, "{took} us, {longest} us in one turn");
    // It does so late: the next change finds it.
    pi.wakes = Some(pi.now.get() + 100_000);
    set(&mut switch, "576i50");
    assert!(matches!(finish(&mut switch, &mut pi, busy).0, End::Shown { .. }));
    assert_eq!(pi.pins, mode("576i50").placed(Place::default()));
}

#[test]
fn a_loop_that_is_always_late_still_measures() {
    for turn in [3000, 9000, 25_000] {
        let (mut switch, mut pi) = (Switch::default(), Pi::new(true));
        set(&mut switch, "576i50");
        assert!(matches!(finish(&mut switch, &mut pi, |_| turn).0, End::Shown { .. }), "{turn}");
    }
}

#[test]
fn a_field_is_measured_within_half_a_percent() {
    for (us, right) in [(19_850, false), (19_920, true), (20_000, true), (20_080, true), (20_150, false)] {
        for turn in [20, 90, 700, 1300] {
            let mut m = Measure::new(20_000_000, 0);
            // The last look and the fields before it.
            let (mut now, mut before) = (0, 0);
            let verdict = loop {
                let from = now;
                let count = now / us;
                now += 1;
                match m.look(from, core::mem::replace(&mut before, count) != count, now) {
                    Verdict::Later => now += turn,
                    Verdict::Stay => {}
                    verdict => break verdict,
                }
                assert!(now < 1_000_000);
            };
            assert_eq!(matches!(verdict, Verdict::Right { .. }), right, "{us} us, turns of {turn} us: {verdict:?}");
        }
    }
    let mut m = Measure::new(20_000_000, 0);
    assert!((0..200u64).any(|n| m.look(n * 1000, false, n * 1000 + 1) == Verdict::Wrong), "no fields at all");
}
