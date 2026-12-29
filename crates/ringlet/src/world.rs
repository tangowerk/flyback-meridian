//! The field and all that is in it. Places are in `PX` parts of a pixel.

use alloc::vec::Vec;

use crate::keep::{Io, Keep, numbers};
use crate::math::{ONE, PX, between, cos, length, near, random, sin, towards};

/// Where the border is, in pixels: a TV set hides what is further out.
pub const FIELD: [i32; 4] = [22, 36, 298, 222];
/// How near to the border the spark comes, and the others: there is always a way around them.
const EDGE: i32 = 6;
const ROOM: i32 = 24;

const SPEED: i32 = 470;
const DASH: i32 = 1020;
/// How long a dash takes and until the next one.
const DASHING: i32 = 14;
pub const CHARGE: i32 = 75;
/// Of a turn, in one picture.
const TURN: i32 = 1500;
/// Newest points of the tail that can't close a ring.
pub const FRESH: usize = 20;
const SHORT: i32 = 150;
const LONG: i32 = 260;
/// Until something that comes in is there.
pub const ARRIVE: i32 = 50;
/// How long a closed ring glows.
pub const GLOW: i32 = 32;
pub const LABEL: i32 = 70;
const SPARKS: usize = 150;
/// The first of the lives for points, then as many again each time.
const LIFE: i32 = 3000;

pub const MOTE: i32 = 0;
pub const DART: i32 = 1;
pub const THORN: i32 = 2;
pub const HOLLOW: i32 = 3;

pub const PLAY: i32 = 0;
pub const DEAD: i32 = 1;
pub const CLEAR: i32 = 2;
pub const OVER: i32 = 3;

/// What a label says instead of points.
pub const SAYS_BROKEN: i32 = -1;
pub const SAYS_LIFE: i32 = -2;
pub const SAYS_SWEEP: i32 = -3;

numbers!(Point { x, y });
numbers!(Thing { kind, x, y, vx, vy, age, /** Until it thinks of something else. */ rest, angle });
numbers!(Spark { x, y, vx, vy, life, kind });
numbers!(/** Of a shock. */ Wave { x, y, age });
numbers!(Label { x, y, age, value });
numbers!(/** What there is one of. */ Plain {
    level, lives, score, /** Points for the next life. */ next, phase, /** Since the phase began. */ ticks, /** Left until the border is burnt; then below 0. */ time,
    /** Of the level. */ whole, x, y, heading, /** Where the player wants to go, -1: straight on. */ want, dash, charge, /** Nothing hurts it. */ safe, length,
    /** Rings closed in this level, also for nothing. */ rings, /** Until a caught thorn is back. */ back, /** Most caught at once. */ best, aim_x, aim_y,
});

/// A closed ring.
#[derive(Clone, Debug, Default)]
pub struct Ring {
    pub age: i32,
    pub broken: i32,
    pub points: Vec<Point>,
}

impl Keep for Ring {
    fn keep(&mut self, io: &mut Io) -> Option<()> {
        io.number(&mut self.age)?;
        io.number(&mut self.broken)?;
        io.list(&mut self.points)
    }
}

/// What is to be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Catch(i32),
    Empty,
    Broken,
    Dash,
    Burn,
    Die,
    Clear,
    Life,
    Hurry,
}

#[derive(Clone, Debug, Default)]
pub struct World {
    pub now: Plain,
    pub things: Vec<Thing>,
    /// The oldest point first.
    pub tail: Vec<Point>,
    pub rings: Vec<Ring>,
    pub sparks: Vec<Spark>,
    pub waves: Vec<Wave>,
    pub labels: Vec<Label>,
    /// Of this picture.
    pub events: Vec<Event>,
}

impl Keep for World {
    fn keep(&mut self, io: &mut Io) -> Option<()> {
        self.now.keep(io)?;
        io.list(&mut self.things)?;
        io.list(&mut self.tail)?;
        io.list(&mut self.rings)?;
        io.list(&mut self.sparks)?;
        io.list(&mut self.waves)?;
        io.list(&mut self.labels)
    }
}

/// How many of each kind a level has: motes, darts, thorns, hollows.
pub fn crowd(level: i32) -> [i32; 4] {
    [(4 + level).min(9), (level / 2).min(5), (level / 2 + level % 2).min(6), if level < 3 { 0 } else { (level / 3).min(3) }]
}

fn thorn_speed(level: i32) -> i32 {
    (98 + 11 * level).min(250)
}

/// Whether the ring goes around it.
pub fn within(ring: &[Point], x: i32, y: i32) -> bool {
    let mut inside = false;
    let mut b = ring[ring.len() - 1];
    for &a in ring {
        if (a.y > y) != (b.y > y) && (x - a.x) as i64 * ((b.y - a.y) as i64).abs() < (b.x - a.x) as i64 * (y - a.y) as i64 * (b.y - a.y).signum() as i64 {
            inside = !inside;
        }
        b = a;
    }
    inside
}

impl World {
    pub fn begin(level: i32, seed: &mut u32) -> World {
        let now = Plain { lives: 3, next: LIFE, length: SHORT, ..Plain::default() };
        let mut world = World { now, ..World::default() };
        world.centre();
        world.enter(level, seed);
        world
    }

    fn centre(&mut self) {
        let [left, top, right, bottom] = FIELD;
        let n = &mut self.now;
        (n.x, n.y) = ((left + right) / 2 * PX, (top + bottom) / 2 * PX);
        (n.want, n.dash, n.charge, n.safe) = (-1, 0, 0, 130);
        self.tail.clear();
    }

    fn enter(&mut self, level: i32, seed: &mut u32) {
        let n = &mut self.now;
        n.level = level;
        n.whole = (2400 - 60 * level).max(1500);
        (n.time, n.phase, n.ticks, n.rings, n.back) = (n.whole, PLAY, 0, 0, 0);
        n.safe = n.safe.max(90);
        self.things.clear();
        for (kind, count) in (0..).zip(crowd(level)) {
            (0..count).for_each(|i| self.arrive(kind, -4 * i, seed));
        }
    }

    /// Somewhere away from the spark and, if there is room, from the others.
    fn arrive(&mut self, kind: i32, age: i32, seed: &mut u32) {
        let [left, top, right, bottom] = FIELD;
        let (mut best, mut most) = ((0, 0), -1);
        for _ in 0..8 {
            let (x, y) = (between(seed, left + ROOM, right - ROOM) * PX, between(seed, top + ROOM, bottom - ROOM) * PX);
            let far = |o: (i32, i32), weight| length(x - o.0, y - o.1) * weight / 4;
            let hero = far((self.now.x, self.now.y), if kind == THORN { 2 } else { 4 });
            let room = self.things.iter().map(|t| far((t.x, t.y), 5)).fold(hero, i32::min);
            // A thorn never comes in where the spark is.
            if room > most {
                (best, most) = ((x, y), room);
            }
        }
        let angle = between(seed, 0, 0x1_0000);
        let speed = if kind == HOLLOW { 60 } else { 85 };
        let (vx, vy) = (cos(angle) * speed / ONE, sin(angle) * speed / ONE);
        self.things.push(Thing { kind, x: best.0, y: best.1, vx, vy, age, rest: between(seed, 20, 120), angle });
    }

    fn burst(&mut self, x: i32, y: i32, kind: i32, count: i32, speed: i32, seed: &mut u32) {
        for _ in 0..count {
            if self.sparks.len() >= SPARKS {
                self.sparks.remove(0);
            }
            let (angle, v) = (between(seed, 0, 0x1_0000), between(seed, speed / 4, speed));
            self.sparks.push(Spark { x, y, vx: cos(angle) * v / ONE, vy: sin(angle) * v / ONE, life: between(seed, 20, 50), kind });
        }
    }

    fn shock(&mut self, x: i32, y: i32) {
        if self.waves.len() >= 4 {
            self.waves.remove(0);
        }
        self.waves.push(Wave { x, y, age: 0 });
    }

    fn say(&mut self, x: i32, y: i32, value: i32) {
        if self.labels.len() >= 6 {
            self.labels.remove(0);
        }
        self.labels.push(Label { x, y, age: 0, value });
    }

    pub fn earn(&mut self, points: i32) {
        self.now.score = (self.now.score + points).min(9_999_999);
        if self.now.score >= self.now.next {
            self.now.next += LIFE;
            self.now.lives = (self.now.lives + 1).min(9);
            self.say(self.now.x, self.now.y - 14 * PX, SAYS_LIFE);
            self.events.push(Event::Life);
        }
    }

    /// One picture. `want`: a direction as an angle; `fire`: pressed just now.
    pub fn step(&mut self, want: Option<i32>, fire: bool, seed: &mut u32) {
        self.events.clear();
        self.now.ticks += 1;
        let alive = matches!(self.now.phase, PLAY | CLEAR);
        if alive {
            self.steer(want, fire);
        }
        self.move_things(seed);
        if self.now.phase == PLAY {
            self.touch(seed);
        }
        if alive && matches!(self.now.phase, PLAY | CLEAR) {
            self.close(seed);
        }
        self.fade();
        self.go_on(seed);
    }

    fn steer(&mut self, want: Option<i32>, fire: bool) {
        let n = &mut self.now;
        if let Some(want) = want {
            n.want = want;
        }
        if n.want >= 0 {
            // The shorter way around.
            let off = (n.want - n.heading) as i16 as i32;
            n.heading = (n.heading + off.clamp(-TURN, TURN)) & 0xFFFF;
        }
        n.charge = (n.charge + 1).min(CHARGE);
        if fire && n.charge == CHARGE {
            (n.dash, n.charge) = (DASHING, 0);
            self.events.push(Event::Dash);
        }
        let speed = if n.dash > 0 { SPEED + (DASH - SPEED) * n.dash.min(8) / 8 } else { SPEED };
        n.dash = (n.dash - 1).max(0);
        n.safe = (n.safe - 1).max(0);
        let [left, top, right, bottom] = FIELD;
        n.x = (n.x + (cos(n.heading) * speed) / ONE).clamp((left + EDGE) * PX, (right - EDGE) * PX);
        n.y = (n.y + (sin(n.heading) * speed) / ONE).clamp((top + EDGE) * PX, (bottom - EDGE) * PX);
        self.tail.push(Point { x: n.x, y: n.y });
        let over = self.tail.len().saturating_sub(n.length as usize);
        // At a wall it stands still, and a tail that got shorter goes away step by step.
        self.tail.drain(..over.min(3));
    }

    fn move_things(&mut self, seed: &mut u32) {
        let n = self.now;
        let hunted = n.phase == PLAY && n.safe < 40;
        // Too late they get faster and faster: no night lasts forever.
        let speed = thorn_speed(n.level) + (-n.time / 12).clamp(0, 260);
        let [left, top, right, bottom] = FIELD;
        for i in 0..self.things.len() {
            let mut t = self.things[i];
            t.age += 1;
            t.rest -= 1;
            let (dx, dy) = (n.x - t.x, n.y - t.y);
            t.angle = (t.angle + [300, 500, 900, 380][(t.kind & 3) as usize]) & 0xFFFF;
            if t.age < ARRIVE {
                self.things[i] = t;
                continue;
            }
            match t.kind {
                THORN => {
                    // Each at its own pace and not quite straight, so that they come from more than one side.
                    let speed = speed * (216 + i as i32 * 37 % 80) / 256;
                    let aside = length(dx, dy) / 2 * sin(t.angle / 2 + i as i32 * 21000) / ONE;
                    let (ax, ay) = towards(-dy, dx, aside);
                    let (wx, wy) = if hunted { towards(dx + ax, dy + ay, speed) } else { towards(-dx, -dy, speed / 2) };
                    t.vx += (wx - t.vx) / 14;
                    t.vy += (wy - t.vy) / 14;
                    // Two in one place would look like one.
                    for o in self.things.iter().enumerate().filter(|(j, o)| *j != i && o.kind == THORN && near(o.x, o.y, t.x, t.y, 26)) {
                        let (px, py) = towards(t.x - o.1.x, t.y - o.1.y, 16);
                        t.vx += px;
                        t.vy += py;
                    }
                }
                // Stands, looks, and runs away.
                DART if t.rest <= 0 => {
                    if t.vx.abs() + t.vy.abs() > 60 {
                        (t.vx, t.vy, t.rest) = (t.vx / 16, t.vy / 16, between(seed, 25, 60));
                    } else {
                        let (ax, ay) = towards(-dx, -dy, 200);
                        let angle = between(seed, 0, 0x1_0000);
                        let (rx, ry) = (cos(angle) * 230 / ONE, sin(angle) * 230 / ONE);
                        (t.vx, t.vy) = towards(ax + rx, ay + ry, (250 + 8 * n.level).min(330));
                        t.rest = between(seed, 25, 45);
                    }
                }
                MOTE => {
                    let (s, c) = (sin(t.angle * 2) * 7 / ONE, cos(t.angle * 2) * 7 / ONE);
                    (t.vx, t.vy) = (t.vx + c, t.vy + s);
                    if t.rest <= 0 {
                        (t.vx, t.vy) = towards(t.vx, t.vy, (80 + 5 * n.level).min(150));
                        t.rest = 40;
                    }
                }
                _ => {}
            }
            let room = if t.kind == THORN { EDGE + 2 } else { ROOM };
            t.x += t.vx;
            t.y += t.vy;
            for (p, v, from, to) in [(&mut t.x, &mut t.vx, left, right), (&mut t.y, &mut t.vy, top, bottom)] {
                let (from, to) = ((from + room) * PX, (to - room) * PX);
                if *p < from || *p > to {
                    *p = (*p).clamp(from, to);
                    *v = if *p == from { v.abs() } else { -v.abs() };
                }
            }
            self.things[i] = t;
        }
    }

    /// Thorns, at the spark and at its tail.
    fn touch(&mut self, seed: &mut u32) {
        let n = self.now;
        for i in 0..self.things.len() {
            let t = self.things[i];
            if t.kind != THORN || t.age < ARRIVE {
                continue;
            }
            if n.safe == 0 && n.dash == 0 && near(t.x, t.y, n.x, n.y, 9) {
                self.die(seed);
                return;
            }
            let old = self.tail.len().saturating_sub(12);
            if let Some(at) = self.tail[..old].iter().rposition(|p| near(p.x, p.y, t.x, t.y, 6)) {
                // What is behind it burns.
                for p in self.tail.drain(..=at).step_by(5).collect::<Vec<_>>() {
                    self.burst(p.x, p.y, THORN, 1, 160, seed);
                }
                if at > 8 {
                    self.events.push(Event::Burn);
                }
            }
        }
    }

    fn die(&mut self, seed: &mut u32) {
        let n = self.now;
        self.burst(n.x, n.y, 4, 60, 900, seed);
        for p in self.tail.drain(..).step_by(4).collect::<Vec<_>>() {
            self.burst(p.x, p.y, 4, 1, 200, seed);
        }
        self.shock(n.x, n.y);
        self.events.push(Event::Die);
        self.now.lives -= 1;
        self.now.length = (n.length - 20).max(SHORT);
        (self.now.phase, self.now.ticks) = (if self.now.lives > 0 { DEAD } else { OVER }, 0);
    }

    fn close(&mut self, seed: &mut u32) {
        let n = self.now;
        let old = self.tail.len().saturating_sub(FRESH);
        let Some(at) = self.tail[..old].iter().rposition(|p| near(p.x, p.y, n.x, n.y, 8)) else { return };
        // Along a wall it lies on itself: that is no ring.
        let (mut min, mut max) = ((i32::MAX, i32::MAX), (0, 0));
        for p in &self.tail[at..] {
            min = (min.0.min(p.x), min.1.min(p.y));
            max = (max.0.max(p.x), max.1.max(p.y));
        }
        if (max.0 - min.0).min(max.1 - min.1) < 12 * PX {
            return;
        }
        let ring = self.tail.split_off(at);
        self.tail.clear();
        self.now.rings += 1;
        let caught: Vec<Thing> = self.things.iter().copied().filter(|t| t.age >= ARRIVE && within(&ring, t.x, t.y)).collect();
        let broken = caught.iter().any(|t| t.kind == HOLLOW);
        let (mut x, mut y) = ((min.0 + max.0) / 2, (min.1 + max.1) / 2);
        if broken {
            for p in ring.iter().step_by(4) {
                self.burst(p.x, p.y, HOLLOW, 1, 260, seed);
            }
            self.say(x, y, SAYS_BROKEN);
            self.events.push(Event::Broken);
        } else if caught.is_empty() {
            self.events.push(Event::Empty);
        } else {
            let count = caught.len() as i32;
            (x, y) = (caught.iter().map(|t| t.x).sum::<i32>() / count, caught.iter().map(|t| t.y).sum::<i32>() / count);
            let prey = |t: &&Thing| t.kind == MOTE || t.kind == DART;
            let all = self.things.iter().filter(prey).count();
            for t in &caught {
                self.burst(t.x, t.y, t.kind, 12, 420, seed);
                if t.kind == THORN {
                    self.now.back = 420;
                }
            }
            self.things.retain(|t| t.age < ARRIVE || !within(&ring, t.x, t.y));
            self.shock(x, y);
            self.say(x, y, 10 * count * count);
            self.now.best = self.now.best.max(count);
            self.now.length = (self.now.length + 3 * count).min(LONG);
            self.events.push(Event::Catch(count));
            let mut points = 10 * count * count;
            if all > 2 && self.now.rings == 1 && caught.iter().filter(prey).count() == all {
                points += 1000;
                self.say(x, y - 18 * PX, SAYS_SWEEP);
            }
            self.earn(points);
        }
        if self.rings.len() >= 3 {
            self.rings.remove(0);
        }
        self.rings.push(Ring { age: 0, broken: broken as i32, points: ring });
    }

    fn fade(&mut self) {
        for s in &mut self.sparks {
            (s.x, s.y, s.life) = (s.x + s.vx, s.y + s.vy, s.life - 1);
            (s.vx, s.vy) = (s.vx * 243 / 256, s.vy * 243 / 256);
        }
        self.sparks.retain(|s| s.life > 0);
        self.rings.iter_mut().for_each(|r| r.age += 1);
        self.rings.retain(|r| r.age < GLOW);
        self.waves.iter_mut().for_each(|w| w.age += 1);
        self.waves.retain(|w| w.age < 60);
        self.labels.iter_mut().for_each(|l| l.age += 1);
        self.labels.retain(|l| l.age < LABEL);
    }

    fn go_on(&mut self, seed: &mut u32) {
        let count = |w: &World, thorn: bool| w.things.iter().filter(|t| t.kind != HOLLOW && (t.kind == THORN) == thorn).count() as i32;
        let n = self.now;
        match n.phase {
            PLAY if count(self, false) == 0 => {
                for t in core::mem::take(&mut self.things) {
                    self.burst(t.x, t.y, t.kind, 8, 300, seed);
                }
                self.earn(n.time.max(0) / 6);
                (self.now.phase, self.now.ticks) = (CLEAR, 0);
                self.events.push(Event::Clear);
            }
            PLAY => {
                self.now.time -= 1;
                if n.time == 0 {
                    self.events.push(Event::Hurry);
                }
                self.now.back = (n.back - 1).max(0);
                let usual = crowd(n.level)[THORN as usize];
                let late = if n.time < 0 { (1 - n.time / 360).min(4) } else { 0 };
                if n.back == 0 && count(self, true) < (usual + late).min(10) {
                    self.arrive(THORN, 0, seed);
                }
            }
            DEAD if n.ticks >= 80 => {
                self.centre();
                self.now.phase = PLAY;
                self.now.ticks = 0;
                // Whoever waits in the middle is sent away.
                let (x, y) = (self.now.x, self.now.y);
                for t in self.things.iter_mut().filter(|t| t.kind == THORN && near(t.x, t.y, x, y, 70)) {
                    let (dx, dy) = towards(t.x - x, t.y - y + 1, 80 * PX);
                    (t.x, t.y, t.age) = (x + dx, y + dy, 0);
                }
            }
            CLEAR if n.ticks >= 110 => self.enter((n.level + 1).min(99), seed),
            _ => {}
        }
        // For the next one, whatever was drawn.
        random(seed);
    }
}
