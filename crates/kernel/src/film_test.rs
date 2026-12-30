//! Asks for the film (film.rs) and for single pictures of it from the network, for kernels with film-test. tools/scene/pi.py fetches the pictures.

use crate::card::Shelf;
use crate::film::{FILE, FIRST, Loader, NEAR, Part, SIZE, Show, Spread, half_line, memory, wipe};
use crate::trial::{LARGEST, PICTURE};
use crate::v3d::{Gpu, Work, finish};
use crate::{heap, mmu, println, restart, time};
use alloc::{string::String, vec, vec::Vec};
use core::{sync::atomic::Ordering::Relaxed, task::Poll};
use luneo_beam_scene::film::{Film, Land, Moment, Mood, Script, Surface};
use luneo_beam_scene::{Camera, Place, V3, v3};

/// Where a trial of the film as an app has it, until apps bring data of their own.
pub const FOLDER: &str = "/demo";

const LONGEST_US: u64 = 6_000_000;
const PAGE: usize = 4096;

#[derive(Default)]
pub struct Stills {
    loading: Option<Loader>,
    view: usize,
    /// How many times.
    count: usize,
    /// Percent: air, exposure, contrast, saturation, bloom. 0: as it is.
    look: [usize; 5],
    /// `weave|PATH|VIEW`: both fields of the same moment, each in its own lines of one picture with twice as many.
    weave: bool,
    /// `reel|PATH|VIEW|COUNT`: so many of them, 1/50 s from one to the next, behind each other in the rooms of the other guests, for a recording.
    reel: bool,
    line: String,
}

impl Stills {
    /// `play|PATH|FROM|LENGTH|LOUD|MAP`, in 1/100 s: plays that part; MAP 1: with the chip's MMU on.
    /// `film|PATH|VIEW|COUNT|AIR|EXPOSURE|CONTRAST|SATURATION|BLOOM`: loads the file and draws that view so many times, for `trial::part`. True if it was one
    /// of these. VIEW from 1000 on: what the scene file shows at a hundredth of so many seconds.
    pub fn ask(&mut self, line: &str, show: &mut Show) -> bool {
        let Some((what @ ("film" | "play" | "weave" | "reel"), rest)) = line.split_once('|') else { return false };
        let mut parts = rest.split('|');
        let path = parts.next().unwrap_or("");
        let [view, count, look @ ..]: [usize; 7] = core::array::from_fn(|_| parts.next().and_then(|n| n.parse().ok()).unwrap_or(0));
        if what == "play" {
            show.start(path, Part { from: view, length: count, loud: look[0] == 1, map: look[1] == 1 }, line);
        } else {
            *self = Self { loading: Some(Loader::new(path)), view, count, look, weave: what != "film", reel: what == "reel", line: line.into() };
        }
        true
    }

    pub fn poll(&mut self, games: bool, shelf: &mut Shelf, gpu: &mut Gpu) {
        let Some(Poll::Ready(answer)) = self.loading.as_mut().map(|l| l.poll(games, shelf)) else { return };
        self.loading = None;
        let answer = answer.map(|file| {
            let answer = draw(file, self.view, self.count, self.look, (self.weave, self.reel), gpu);
            wipe();
            answer.unwrap_or("not drawn")
        });
        println!("SCENE {} = {}", self.line, answer.unwrap_or_else(|why| why));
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

/// Views from here on are times.
const TIMES: usize = 1000;

fn moment(land: Land, light: (V3, [f32; 3], [f32; 3]), view: usize, seconds: f32, look: [usize; 5]) -> Moment {
    let [ex, ey, ez, tx, ty, tz, sx, sy, sz] = VIEWS[view % VIEWS.len()];
    let (eye, to) = (v3(ex, ey, ez), v3(tx, ty, tz));
    let or = |i: usize, usual: f32| if look[i] == 0 { usual } else { look[i] as f32 / 100.0 };
    let usual = Moment::usual(land, light);
    let [exposure, contrast, saturation, bloom] = usual.mood.grade;
    let mood = Mood { air: or(0, usual.mood.air), grade: [or(1, exposure), or(2, contrast), or(3, saturation), or(4, bloom)], ..usual.mood };
    let ship = Place::along(v3(sx, sy, sz), to - eye, 0.12);
    Moment { camera: Camera::looking(eye, to, 0.75, 0.5), seconds, mood, ship: Some(ship), ..usual }
}

fn draw(file: usize, view: usize, count: usize, look: [usize; 5], (weave, reel): (bool, bool), gpu: &mut Gpu) -> Option<&'static str> {
    if !gpu.take() {
        return Some("no graphics chip");
    }
    let start = heap::start(FIRST);
    let (data, room) = (&*memory(0, file), memory(FILE, heap::GUEST.end - start - FILE));
    let begin = time::micros();
    let Some(mut film) = Film::new(data, start as u32, room, (start + FILE) as u32, SIZE) else { return Some("a damaged file") };
    mmu::clean_invalidate(start, heap::GUEST.end - start);
    println!("SCENE film: made in {} ms", (time::micros() - begin) / 1000);
    let (count, fields) = if reel { (count.max(1) * 2, 2) } else if weave { (2, 2) } else { (count.max(1), 1) };
    let bytes = SIZE[0] * SIZE[1] * 4 * fields;
    let all = if reel { bytes * (count / 2) } else { bytes };
    if reel {
        // Those rooms are empty: no game is open.
        if all > start - heap::GUEST.start {
            return Some("too many pictures");
        }
        mmu::clean_invalidate(heap::GUEST.start, all);
        PICTURE[0].store(heap::GUEST.start, Relaxed);
    } else if PICTURE[0].load(Relaxed) < PAGE || heap::GUEST.contains(&PICTURE[0].load(Relaxed)) {
        let pixels: &'static mut [u32] = Vec::leak(vec![0; LARGEST / 4 + 1024]);
        PICTURE[0].store((pixels.as_ptr() as usize).next_multiple_of(4096), Relaxed);
    }
    PICTURE[1].store(all, Relaxed);
    let page = |field: usize| Surface::page((PICTURE[0].load(Relaxed) + field / fields * bytes + field % fields * SIZE[0] * 4) as u32, SIZE[0], SIZE[1], SIZE[0] * 4 * fields);
    let land = film.land(NEAR);
    let Some(light) = film.light() else { return Some("the file has no light") };
    let moon = film.moon();
    let script = Script::read(&data[film.data().scene.clone()]).filter(|_| view >= TIMES || reel);
    let (mut cpu, mut all, mut done, begin) = (Spread::NONE, Spread::NONE, 0u64, time::micros());
    let mut each: Vec<[u64; 2]> = Vec::new();
    while done < count as u64 && time::micros() < begin + LONGEST_US {
        let now = time::micros();
        let (passed, field) = if weave { ((done / 2) as f32 * 0.02, done as usize) } else { (done as f32 * 0.02, 0) };
        let usual = moment(land, light, view, passed, look);
        let mut what = script.as_ref().map_or(usual, |s| s.at(view as f32 / 100.0 + passed, &usual.mood, &land, moon.as_ref()));
        if weave {
            what.camera.down = half_line(field % 2 == 1);
        }
        let page = page(field);
        let (tasks, written, counts) = film.write(&data[film.heights()], room, &what, page)?;
        // Nothing of the old picture may go from the cache over the new one, and nothing of the old one may be read from there.
        let whole = (PICTURE[0].load(Relaxed) + field / fields * bytes, bytes);
        mmu::clean_invalidate(whole.0, whole.1);
        for (from, len) in written {
            mmu::clean(start + FILE + from, len);
        }
        cpu.add(time::micros() - now);
        each.resize(tasks.len(), [0; 2]);
        let mut us = 0;
        for (task, sum) in tasks.iter().zip(&mut each) {
            gpu.begin(Work { bin: task.commands.bin, render: task.commands.render, lists: task.lists, more: task.more, state: task.state });
            if !finish(gpu) {
                return Some("the graphics chip gave up");
            }
            let binned = gpu.binned().0;
            *sum = [sum[0] + binned, sum[1] + gpu.took() - binned];
            us += gpu.took();
        }
        mmu::clean_invalidate(whole.0, whole.1);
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
