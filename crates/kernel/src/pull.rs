//! A trial of pictures that are pulled down, for a kernel with test-keys: "LB-PULL " and `measure`, `demo` or a number of lines.

use crate::{display::Display, picture::Picture, println, restart, scart, time};
use alloc::{boxed::Box, vec::Vec};
use luneo_beam_home::Transcript;
use luneo_beam_proto::dither;
use luneo_beam_term::Screen;

#[derive(Clone, Copy)]
pub enum Asked {
    Measure,
    Demo,
    Lines(usize),
}

impl Asked {
    pub fn from(what: &[u8]) -> Option<Self> {
        match what {
            b"measure" => Some(Self::Measure),
            b"demo" => Some(Self::Demo),
            n => core::str::from_utf8(n).ok()?.parse().ok().map(Self::Lines),
        }
    }
}

/// Where it goes, in 1/16 of the height, how long that takes, and how long it stays there, in ms.
const WAY: [(usize, u64, u64); 6] = [(3, 500, 1500), (11, 900, 3000), (6, 600, 1500), (15, 700, 1500), (8, 500, 3000), (0, 800, 0)];

#[derive(Default)]
pub struct Trial {
    /// The still that is being drawn, and its next line.
    still: Option<(Box<Screen>, usize)>,
    then: Option<Asked>,
    /// Since when, and in which leg.
    going: Option<(u64, usize)>,
    from: usize,
    at: usize,
    /// The vsync of the last step, steps, vsyncs without one, and the longest step.
    seq: u32,
    steps: u32,
    late: u32,
    longest: u64,
}

impl Trial {
    /// Call in every turn of the main loop. True: the pages were drawn on.
    pub fn poll(&mut self, asked: Option<Asked>, screen: impl FnOnce() -> Screen, t: &Transcript, display: &mut Display, picture: &mut Picture) -> bool {
        let now = time::micros();
        match asked {
            Some(Asked::Measure) => {
                measure(display, picture);
                return true;
            }
            Some(asked) => {
                let mut screen = Box::new(screen());
                screen.show(t, None, now);
                (self.still, self.then, self.going) = (Some((screen, 0)), Some(asked), None);
            }
            None => (),
        }
        let height = display.fb.height;
        if let Some((screen, y)) = &mut self.still {
            let interlaced = display.mode().timing().interlaced;
            for y in *y..(*y + 4).min(height) {
                let line = display.still_line(y);
                screen.draw(y, line);
                dither(line, y, interlaced);
            }
            *y += 4;
            if *y < height {
                return false;
            }
            display.show_still();
            self.still = None;
            match self.then.take() {
                Some(Asked::Lines(lines)) => println!("pull: {:?} of {height} lines", display.pull(lines)),
                _ => {
                    (self.going, self.from, self.at) = (Some((now, 0)), 0, 0);
                    (self.seq, self.steps, self.late, self.longest) = (display.count(), 0, 0, 0);
                }
            }
        }
        let Some((since, leg)) = self.going else { return false };
        let passed = display.count().wrapping_sub(self.seq);
        if passed == 0 {
            return false;
        }
        self.seq = display.count();
        let Some(&(to, takes, stays)) = WAY.get(leg) else {
            println!("pull: demo over, {} steps, {} vsyncs without one, longest step {} us", self.steps, self.late, self.longest);
            self.going = None;
            return false;
        };
        let (to, ms) = (height * to / 16, (now - since) / 1000);
        // Slowly at both ends.
        let part = (ms.min(takes) * 1024 / takes) as i64;
        let part = part * part * (3 * 1024 - 2 * part) / (1024 * 1024);
        let lines = (self.from as i64 + (to as i64 - self.from as i64) * part / 1024) as usize;
        if lines != self.at {
            let start = time::micros();
            self.at = lines;
            display.pull(lines);
            self.longest = self.longest.max(time::micros() - start);
            (self.steps, self.late) = (self.steps + 1, self.late + passed - 1);
        }
        if ms >= takes + stays {
            (self.going, self.from) = (Some((now, leg + 1)), to);
        }
        false
    }
}

/// Behind it all is red, the picture is black: how much red there is at the pins tells where each picture began. Takes some seconds, in which
/// nothing else happens.
fn measure(display: &mut Display, picture: &mut Picture) {
    let height = display.fb.height;
    for y in 0..height {
        display.still_line(y).fill(0xFC_0000);
    }
    display.show_still();
    let mut pages = [0; 2];
    for p in &mut pages {
        let end = time::micros() + 200_000;
        while display.vsync().is_none() && time::micros() < end {}
        let Some(page) = display.free_page() else { return println!("pull: no free page") };
        picture.forget(page);
        for y in 0..height {
            display.fb.line(page, y).fill(0);
        }
        display.fb.show_lines(page, 0, height);
        display.present(page);
        *p = page;
    }
    // One field after the other: where it was put after the vsync, and how much red came until the next one.
    let run = |display: &mut Display, fields: usize, flips: bool, place: &mut dyn FnMut(usize) -> usize| -> (Vec<(usize, u32)>, u64) {
        let (mut all, mut longest) = (Vec::with_capacity(fields), 0);
        while display.vsync().is_none() {}
        for i in 0..fields {
            let start = time::micros();
            let at = display.pull(place(i)).unwrap_or(0);
            if flips {
                display.present(pages[i % 2]);
            }
            longest = longest.max(time::micros() - start);
            let (mut n, mut on) = (0u32, 0u32);
            while display.vsync().is_none() {
                for _ in 0..8 {
                    n += 1;
                    on += scart::is_red() as u32;
                }
            }
            all.push((at, on * 10_000 / n.max(1)));
        }
        restart::watchdog();
        (all, longest)
    };
    let mean = |all: &[(usize, u32)]| all.iter().skip(4).map(|a| a.1).sum::<u32>() / (all.len() as u32 - 4);
    let half = height / 2 & !1;
    let none = mean(&run(display, 40, false, &mut |_| 0).0);
    let full = mean(&run(display, 40, false, &mut |_| half).0);
    println!("pull: {} lines of {height}: red {full} of 10000, without {none}", half);
    let mut random = 1u32;
    let mut roll = move |_: usize| {
        random = random.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (random >> 16) as usize % (half + 1)
    };
    let mut slow = |i: usize| if i < 200 { i * half / 200 } else { (400 - i) * half / 200 };
    let mut check = |name: &str, flips: bool, place: &mut dyn FnMut(usize) -> usize| {
        let (all, longest) = run(display, 400, flips, place);
        let want = |at: usize| none as i64 + (full as i64 - none as i64) * at as i64 / half as i64;
        // Whether it counts for the field that begins or for the next one.
        for lag in 0..2 {
            let off = |i: &usize| (all[*i].1 as i64 - want(all[*i - lag].0)).unsigned_abs();
            let worst = (4..all.len()).max_by_key(off).unwrap_or(4);
            let bad = (4..all.len()).filter(|i| off(i) > 100).count();
            println!("pull: {name}, {lag} later: {bad} of {} fields wrong, at most {} of 10000 at {} lines; longest call {longest} us", all.len() - 4, off(&worst), all[worst - lag].0);
        }
    };
    check("slowly", false, &mut slow);
    check("anywhere", false, &mut roll);
    check("anywhere, with new pages", true, &mut roll);
    // Every other line of the picture is red: interlaced only the fields that have those lines may have red, wherever the picture is.
    for y in 0..height {
        display.still_line(y).fill(0);
        for page in pages {
            display.fb.line(page, y).fill(if y % 2 == 0 { 0xFC_0000 } else { 0 });
        }
    }
    display.show_still();
    pages.iter().for_each(|p| display.fb.show_lines(*p, 0, height));
    for at in [0, 2, 4, 6, 100, 102] {
        let mut red = [0u32; 2];
        for i in 0..24 {
            let vsync = loop {
                if let Some(v) = display.vsync() {
                    break v;
                }
            };
            display.pull(at);
            let (mut n, mut on) = (0u32, 0u32);
            // Not up to the vsync, which would take it from the loop above.
            let end = time::micros() + display.period_ns() * 9 / 10_000;
            while time::micros() < end {
                n += 1;
                on += scart::is_red() as u32;
            }
            if i >= 4 {
                red[vsync.lower_field as usize] += on * 10_000 / n.max(1) / 10;
            }
        }
        println!("pull: even lines red, {at} down: {red:?} of 10000 in the upper and lower fields");
    }
    restart::watchdog();
    display.pull(0);
}
