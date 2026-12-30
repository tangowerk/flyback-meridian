//! Tries the film (`luneo_beam_scene::film`), for kernels with test-keys: reads its data file from a card or a disk, in pieces between the other work, and then draws.
//! File and room lie in the guests' last four rooms, so only while no game is open; afterwards they are wiped.

use crate::card::{Shelf, User};
use crate::scene::{PICTURE, Spread, finish};
use crate::v3d::{Gpu, Work};
use crate::{heap, mmu, println, restart, time};
use alloc::{string::String, vec, vec::Vec};
use core::{sync::atomic::Ordering::Relaxed, task::Poll};
use luneo_beam_scene::film::{Film, Land, Moment, Mood, Script, Surface};
use luneo_beam_scene::{Camera, Place, v3};

const FIRST: usize = heap::GUESTS / 2;
/// The file may have so much of the memory, the rest is the room.
const FILE: usize = 88 << 20;
/// At a time from the card.
const PIECE: usize = 64 << 10;
const SIZE: [usize; 2] = [720, 288];
const LONGEST_US: u64 = 6_000_000;

#[derive(Default)]
pub struct Show {
    /// Path, bytes read, picture to draw, how many times, and when it began.
    loading: Option<(String, usize, usize, usize, u64)>,
    /// Percent: air, exposure, contrast, saturation, bloom. 0: as it is.
    look: [usize; 5],
    line: String,
}

fn memory(from: usize, len: usize) -> &'static mut [u8] {
    let start = heap::start(FIRST);
    assert!(from + len <= heap::GUEST.end - start);
    // SAFETY: RAM of guests that aren't there (`poll` has looked), and the callers let go of it before the next call for the same part.
    unsafe { core::slice::from_raw_parts_mut((start + from) as *mut u8, len) }
}

impl Show {
    /// VIEW from 1000 on: what the scene file shows at a hundredth of so many seconds.
    /// `film|PATH|VIEW|COUNT|AIR|EXPOSURE|CONTRAST|SATURATION|BLOOM`: loads the file and draws that view so many times, for `scene::part`. True if it was this.
    pub fn ask(&mut self, line: &str) -> bool {
        let Some(rest) = line.strip_prefix("film|") else { return false };
        let mut parts = rest.split('|');
        let path = parts.next().unwrap_or("").into();
        let [view, count] = core::array::from_fn(|_| parts.next().and_then(|n| n.parse().ok()).unwrap_or(0));
        self.look = core::array::from_fn(|_| parts.next().and_then(|n| n.parse().ok()).unwrap_or(0));
        self.line = line.into();
        self.loading = Some((path, 0, view, count, time::micros()));
        true
    }

    pub fn poll(&mut self, games: bool, shelf: &mut Shelf, gpu: &mut Gpu) {
        let Some((path, done, view, count, began)) = &mut self.loading else { return };
        let answer = if games || heap::guests() < heap::GUESTS {
            "a game is open, or there is too little memory"
        } else {
            let mut piece = vec![0; PIECE];
            let from = *done;
            match shelf.at(User::Test, path, |t, p| t.read(p, from as u64, &mut piece)) {
                Poll::Pending => return,
                Poll::Ready(Err(why)) => {
                    println!("SCENE film: {why:?}");
                    "no such file"
                }
                Poll::Ready(Ok(got)) if from + got <= FILE => {
                    memory(from, got).copy_from_slice(&piece[..got]);
                    *done += got;
                    if got > 0 {
                        return;
                    }
                    let us = time::micros() - *began;
                    println!("SCENE film: {} KB in {} ms", *done >> 10, us / 1000);
                    draw(*done, *view, *count, self.look, gpu).unwrap_or("not drawn")
                }
                Poll::Ready(Ok(_)) => "the file is too large",
            }
        };
        if *done > 0 {
            // SAFETY: nobody runs there, and all that was in it is over.
            (FIRST..heap::GUESTS).for_each(|n| unsafe { heap::wipe(n) });
        }
        println!("SCENE {} = {answer}", self.line);
        self.loading = None;
    }
}

/// Places to try it from: eye, what it looks at, the ship.
const VIEWS: [[f32; 9]; 4] = [
    [2600.0, 330.0, 4300.0, -900.0, 260.0, 0.0, 2535.0, 335.0, 4240.0],
    [3000.0, 420.0, 2500.0, -2000.0, 100.0, -1500.0, 2900.0, 415.0, 2440.0],
    [1200.0, 120.0, 3800.0, -1500.0, 200.0, 500.0, 1130.0, 122.0, 3760.0],
    // Back towards the sun.
    [-500.0, 260.0, 1000.0, -4000.0, 700.0, -1400.0, -590.0, 270.0, 950.0],
];

/// Metres the near materials reach.
const NEAR: f32 = 250.0;
/// Views from here on are times.
const TIMES: usize = 1000;

type Light = (luneo_beam_scene::V3, [f32; 3], [f32; 3]);

fn moment(land: Land, (to_sun, sun, sky): Light, view: usize, seconds: f32, look: [usize; 5]) -> Moment {
    let [ex, ey, ez, tx, ty, tz, sx, sy, sz] = VIEWS[view % VIEWS.len()];
    let (eye, to) = (v3(ex, ey, ez), v3(tx, ty, tz));
    let or = |i: usize, usual: f32| if look[i] == 0 { usual } else { look[i] as f32 / 100.0 };
    let mood = Mood {
        to_sun, sun, night: 0.0, sky, air: or(0, 0.5), zenith: [0.07, 0.15, 0.36], cloud: 0.9,
        sea: [0.006, 0.022, 0.03], calm: 5.0, glow: [4.0, 10.0, 0.0, 0.0], lamps: 0.0, stars: 0.0, grade: [or(1, 0.48), or(2, 0.45), or(3, 1.12), or(4, 0.18)], tint: [1.0; 3], streaks: 0.12,
        shadows: [0.0, 0.004, 0.012], shown: 1.0,
    };
    let ship = Place::along(v3(sx, sy, sz), to - eye, 0.12);
    Moment { camera: Camera::looking(eye, to, 0.75, 0.5), seconds, mood, land, ship: Some(ship) }
}

fn draw(file: usize, view: usize, count: usize, look: [usize; 5], gpu: &mut Gpu) -> Option<&'static str> {
    if !gpu.take() {
        return Some("no graphics chip");
    }
    let start = heap::start(FIRST);
    let (data, room) = (&*memory(0, file), memory(FILE, heap::GUEST.end - start - FILE));
    let begin = time::micros();
    let Some(mut film) = Film::new(data, start as u32, room, (start + FILE) as u32, SIZE) else { return Some("a damaged file") };
    mmu::clean_invalidate(start, heap::GUEST.end - start);
    println!("SCENE film: made in {} ms", (time::micros() - begin) / 1000);
    let bytes = SIZE[0] * SIZE[1] * 4;
    if PICTURE[0].load(Relaxed) == 0 {
        let pixels: &'static mut [u32] = Vec::leak(vec![0; crate::scene::LARGEST / 4 + 1024]);
        PICTURE[0].store((pixels.as_ptr() as usize).next_multiple_of(4096), Relaxed);
    }
    PICTURE[1].store(bytes, Relaxed);
    let page = Surface::page(PICTURE[0].load(Relaxed) as u32, SIZE[0], SIZE[1], SIZE[0] * 4);
    let land = film.land(NEAR);
    let Some(light) = film.light() else { return Some("the file has no light") };
    let script = Script::read(&data[film.data().scene.clone()]).filter(|_| view >= TIMES);
    let (mut cpu, mut all, mut done, begin) = (Spread::NONE, Spread::NONE, 0u64, time::micros());
    let mut each: Vec<[u64; 2]> = Vec::new();
    while done < count.max(1) as u64 && time::micros() < begin + LONGEST_US {
        let now = time::micros();
        let usual = moment(land, light, view, done as f32 * 0.02, look);
        let now_ = script.as_ref().map_or(usual, |s| s.at(view as f32 / 100.0 + done as f32 * 0.02, &usual.mood, &land));
        let (tasks, written, counts) = film.write(data, room, &now_, page)?;
        for (from, len) in written {
            mmu::clean(start + FILE + from, len);
        }
        cpu.add(time::micros() - now);
        each.resize(tasks.len(), [0; 2]);
        let mut us = 0;
        for (task, sum) in tasks.iter().zip(&mut each) {
            let target = if Some(task) == tasks.last() { (page.address as usize, bytes) } else { (0, 0) };
            gpu.begin(Work { bin: task.commands.bin, render: task.commands.render, lists: task.lists, more: task.more, state: task.state, target });
            if !finish(gpu) {
                return Some("the graphics chip gave up");
            }
            let binned = gpu.binned().0;
            *sum = [sum[0] + binned, sum[1] + gpu.took() - binned];
            us += gpu.took();
        }
        all.add(us);
        if done == 0 {
            println!("SCENE film: {counts:?}, {} KB written, first picture {} us of the CPU", written[0].1 >> 10, cpu.0);
        }
        done += 1;
        restart::watchdog();
    }
    for (i, [bin, render]) in each.iter().enumerate() {
        println!("SCENE film pass {i}: bin {} render {}", bin / done, render / done);
    }
    println!("SCENE film: {done} pictures, us least/middle/most: cpu {}/{}/{} chip {}/{}/{}", cpu.0, cpu.1 / done, cpu.2, all.0, all.1 / done, all.2);
    Some("done")
}
