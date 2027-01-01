//! Flyback's side of the subsystem `control`: a program on a PC sees the screen, presses keys and moves the mouse, as a person here would. Whoever
//! is at the TV set goes first. Every turn does a small piece: a picture is packed over many of them.

use alloc::{boxed::Box, string::{String, ToString}, sync::Arc, vec::Vec};
use core::task::Poll;
use flyback_control::{Answer, Ask, Game, LONGEST, Look, MOST_MS, Nonsense, Packer, Scene, State, Step, Tiles, different, take};
use flyback_home::{Fault, Layout, Picture, World};

/// Longest piece of work in one turn: the sound of a game waits for nobody.
const TURN_US: u64 = 400;
/// How often a picture is looked at for a change.
const LOOK_US: u64 = 40_000;
/// The start screen needs a moment to make room for the shell, which hears no keys before.
const WAKE_US: u64 = 30_000;
const WAKE_TURNS: u32 = 3;
/// In one turn: the keys of more would not fit where they wait.
const STEPS: usize = 8;
/// Whoever is silent for so long holds nothing any more.
const FORGOTTEN_US: u64 = 60_000_000;
/// A page that is drawn all the time is taken as it is after so many tries.
const TRIES: u32 = 4;
/// Handed over to the connection at once.
const PIECE: usize = 16 << 10;

/// Screen and keys of this device.
pub trait Stage {
    fn scene(&self) -> Scene;
    /// The menu is open.
    fn menu(&self) -> bool;
    /// Something lies over the picture that whoever looks has to see, too: the menu, or what there is to know about the picture.
    fn over(&self) -> bool {
        self.menu()
    }
    /// The shell's keyboard is a US one.
    fn keyboard(&self) -> Layout;
    /// Of the page on the screen, in pixels.
    fn size(&self) -> (usize, usize);
    /// Its number: another one as soon as something else is shown.
    fn page(&self) -> usize;
    /// A line of it with all that is over it, 0xRRGGBB.
    fn line(&mut self, y: usize, out: &mut [u32]);
    /// Does it at once; `Rest` is nothing here.
    fn act(&mut self, step: Step);
    /// Whether something is held from afar.
    fn holds(&self) -> bool;
    fn release(&mut self);
    /// So many microseconds the people here have the keys for themselves.
    fn paused(&self) -> Option<u64>;
    /// How often they have pressed something.
    fn touched(&self) -> u32 {
        0
    }
    /// What is there now is for people only: the shell, and pages where something is lost, paired or allowed.
    fn is_for_people(&self) -> bool {
        true
    }
}

/// Whoever gives him the keys does it with one of them, and lets it go.
const HANDOVER_US: u64 = 1_000_000;

/// Stan at this device. He has the same ways as a program on a PC, and less leave.
#[derive(Default)]
pub struct Inside {
    control: Control,
    /// Since when he has the keys, and how often somebody had pressed something then.
    since: Option<(u64, u32)>,
    asked: bool,
}

/// What he presses gets nowhere but into a program, or a page that is for him, too.
struct Gloves<'a>(&'a mut dyn Stage, bool);

impl Stage for Gloves<'_> {
    fn scene(&self) -> Scene {
        self.0.scene()
    }

    fn menu(&self) -> bool {
        self.0.menu()
    }

    fn over(&self) -> bool {
        self.0.over()
    }

    fn keyboard(&self) -> Layout {
        self.0.keyboard()
    }

    fn size(&self) -> (usize, usize) {
        self.0.size()
    }

    fn page(&self) -> usize {
        self.0.page()
    }

    fn line(&mut self, y: usize, out: &mut [u32]) {
        self.0.line(y, out);
    }

    fn is_for_people(&self) -> bool {
        self.0.is_for_people()
    }

    fn act(&mut self, step: Step) {
        const ESCAPE: u8 = 0x29;
        // These lead out of a program, or call the menu. With Delete a machine starts anew.
        let leads_out = matches!(step, Step::Key(0xE3 | 0xE7 | 0x65 | 0x4C, true));
        let begins = match step {
            Step::Key(_, down) | Step::Button(_, down) => down,
            Step::Pad(_, held) => held != 0,
            Step::Mouse(..) => true,
            Step::Rest(_) => false,
        };
        if leads_out || begins && self.0.is_for_people() && !(step == Step::Key(ESCAPE, true) && self.0.menu() && self.0.scene() != Scene::Shell) {
            self.1 = true;
            return;
        }
        self.0.act(step);
    }

    fn holds(&self) -> bool {
        self.0.holds()
    }

    fn release(&mut self) {
        self.0.release();
    }

    fn paused(&self) -> Option<u64> {
        self.0.paused()
    }
}

impl Inside {
    pub fn steers(&self) -> bool {
        self.since.is_some()
    }

    /// In every turn. `is_taken`: a program on a PC has screen and keys.
    pub fn turn(&mut self, is_taken: bool, world: &mut dyn World, stage: &mut dyn Stage, clock: &dyn Fn() -> u64) {
        let (now, touched) = (clock(), stage.touched());
        let steer = &mut world.door().steer;
        steer.menu = stage.menu();
        if self.asked && steer.asks.is_some() {
            // Whoever has asked before is gone.
            (self.control, self.asked) = (Control::default(), false);
            stage.release();
        }
        match &mut self.since {
            None if steer.on && !is_taken => self.since = Some((now, touched)),
            Some((since, before)) if now < *since + HANDOVER_US => *before = touched,
            Some((_, before)) if *before != touched => (steer.on, steer.touched) = (false, true),
            _ => (),
        }
        if self.since.is_some() && !steer.on {
            self.since = None;
            stage.release();
            if self.asked {
                (self.control, self.asked) = (Control::default(), false);
                steer.answer = Some(Answer::Paused(0, 0).write());
            }
        }
        if !self.asked {
            let waits = self.since.is_some() && stage.paused().is_some();
            let Some(asks) = (if waits { None } else { steer.asks.take() }) else { return };
            // The kind of a message stands behind its length.
            let is_look = asks.get(4).is_some_and(|kind| matches!(kind, 1 | 2 | 4));
            if is_taken || !is_look && self.since.is_none() {
                steer.answer = Some(Answer::No(if is_taken { "a program on a PC has the screen and the keys" } else { "nobody has given him the keys" }.to_string()).write());
                return;
            }
            // Addresses, names and keys of the network are on some of them.
            if asks.get(4) == Some(&2) && stage.menu() && stage.is_for_people() {
                steer.answer = Some(Answer::No("a page of the menu is there that is for a person only".to_string()).write());
                return;
            }
            self.control = Control { gentle: true, ..Control::default() };
            self.control.feed(&asks);
            self.asked = true;
        }
        let mut gloves = Gloves(stage, false);
        let result = self.control.turn(world, &mut gloves, clock);
        let is_refused = gloves.1;
        let answer = match result {
            _ if is_refused => {
                stage.release();
                Answer::No("that key isn't for him here: this is for a person".to_string()).write()
            }
            Err(Nonsense) => Answer::No("that makes no sense".to_string()).write(),
            Ok(()) if self.control.out.is_empty() => return,
            Ok(()) => core::mem::take(&mut self.control.out),
        };
        self.asked = false;
        world.door().steer.answer = Some(answer);
    }
}

/// A picture that is being looked at.
struct Shot {
    /// The game's own; else the page of this number.
    game: Option<Arc<Picture>>,
    page: usize,
    size: (usize, usize),
    y: usize,
    look: Look,
    packer: Option<Packer>,
    tries: u32,
}

impl Shot {
    fn new(packs: bool, tries: u32, world: &dyn World, stage: &dyn Stage) -> Self {
        let game = world.guest_picture().filter(|p| stage.scene() == Scene::Game && !stage.over() && p.pixels.len() == p.width * p.height);
        let size = game.as_ref().map_or(stage.size(), |p| (p.width, p.height));
        Self { game, page: stage.page(), size, y: 0, look: Look::new(size), packer: packs.then(Packer::default), tries }
    }

    /// True: it is done.
    fn turn(&mut self, world: &dyn World, stage: &mut dyn Stage, end: u64, clock: &dyn Fn() -> u64) -> bool {
        let stale = self.game.is_none() && (stage.page() != self.page && self.tries < TRIES || stage.size() != self.size);
        if stale {
            *self = Self::new(self.packer.is_some(), self.tries + 1, world, stage);
        }
        let (width, height) = self.size;
        let mut line = Vec::new();
        while self.y < height {
            let pixels = match &self.game {
                Some(p) => &p.pixels[self.y * width..][..width],
                None => {
                    line.resize(width, 0);
                    stage.line(self.y, &mut line);
                    &line
                }
            };
            match &mut self.packer {
                Some(packer) => packer.line(pixels),
                None => self.look.line(self.y, pixels),
            }
            self.y += 1;
            if clock() >= end {
                break;
            }
        }
        self.y >= height
    }
}

struct Watch {
    still: Option<u64>,
    end: u64,
    spare: usize,
    begun: u64,
    /// What later ones are compared with, and since when it is there.
    first: Option<(Tiles, u64)>,
    /// The one that is being looked at, and when that began.
    shot: Option<(Shot, u64)>,
}

enum Job {
    Picture(Box<Shot>),
    Act { steps: Vec<Step>, done: usize, due: u64, turns: u32 },
    Wait(Box<Watch>),
    Bring(u32),
}

/// What pictures cost the main loop.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
    pub pictures: u32,
    /// Of all of them, in microseconds, and of the longest turn.
    pub took: u64,
    pub longest: u64,
    /// Of the largest one.
    pub bytes: usize,
}

#[derive(Default)]
pub struct Control {
    input: Vec<u8>,
    job: Option<Job>,
    out: Vec<u8>,
    /// When it asked last.
    heard: u64,
    holds: bool,
    /// What it held was let go, and it doesn't know.
    lost: bool,
    /// One step in each turn: what the one before has changed is known then.
    gentle: bool,
    pub cost: Cost,
    /// It wants to press something: the shell has to be there.
    pub used: bool,
    /// Or it looks at the screen, or waits for something there.
    pub looked: bool,
}

fn ms(us: u64) -> u32 {
    us.div_ceil(1000) as u32
}

impl Control {
    pub fn wants_more(&self) -> bool {
        self.input.len() < LONGEST && self.job.is_none()
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.input.extend(bytes);
    }

    /// Nothing is on its way in either direction.
    pub fn is_idle(&self) -> bool {
        self.job.is_none() && self.out.is_empty()
    }

    /// The next piece of an answer.
    pub fn say(&mut self) -> Vec<u8> {
        let rest = self.out.split_off(self.out.len().min(PIECE));
        core::mem::replace(&mut self.out, rest)
    }

    /// Goes on for a short time; `Err`: it said something that makes no sense.
    pub fn turn(&mut self, world: &mut dyn World, stage: &mut dyn Stage, clock: &dyn Fn() -> u64) -> Result<(), Nonsense> {
        let now = clock();
        if self.holds && !stage.holds() {
            (self.holds, self.lost) = (false, true);
        }
        if self.job.is_none() && self.out.is_empty() {
            match take(&mut self.input, LONGEST)? {
                Some(message) => {
                    self.heard = now;
                    let ask = Ask::read(&message).ok_or(Nonsense)?;
                    if let Some(answer) = self.begin(ask, world, stage, now) {
                        self.out = answer.write();
                    }
                }
                None if self.holds && now > self.heard + FORGOTTEN_US => stage.release(),
                None => {}
            }
        }
        let Some(job) = &mut self.job else { return Ok(()) };
        self.looked = true;
        let answer = match job {
            Job::Picture(shot) => shot.turn(world, stage, now + TURN_US, clock).then(|| {
                let (width, height) = shot.size;
                Answer::Picture(width as u16, height as u16, shot.packer.take().map_or(Vec::new(), Packer::done))
            }),
            Job::Act { steps, done, due, turns } => {
                *turns += 1;
                let answer = act(if self.gentle { 1 } else { STEPS }, steps, done, due, *turns, world, stage, now);
                // What its own steps let go no person did.
                self.holds = stage.holds();
                answer
            }
            Job::Wait(watch) => watch.turn(world, stage, now, clock),
            Job::Bring(id) => match world.bring(*id) {
                Poll::Pending => None,
                Poll::Ready(result) => Some(done(result)),
            },
        };
        let took = clock() - now;
        self.cost.longest = self.cost.longest.max(took);
        if let Job::Picture(_) = job {
            self.cost.took += took;
        }
        if let Some(answer) = answer {
            if let Answer::Picture(.., data) = &answer {
                (self.cost.pictures, self.cost.bytes) = (self.cost.pictures + 1, self.cost.bytes.max(data.len()));
            }
            // Said once is enough.
            self.lost &= !matches!(answer, Answer::Paused(..));
            self.heard = now;
            (self.job, self.out) = (None, answer.write());
        }
        Ok(())
    }

    /// The answer, if there is one at once.
    fn begin(&mut self, ask: Ask, world: &mut dyn World, stage: &mut dyn Stage, now: u64) -> Option<Answer> {
        if matches!(ask, Ask::Act(_) | Ask::Bring(_) | Ask::Insert { .. }) {
            if let Some(answer) = refused(0, world, stage) {
                self.lost = false;
                return Some(answer);
            }
            if core::mem::take(&mut self.lost) {
                return Some(Answer::Paused(0, 0));
            }
        }
        self.job = Some(match ask {
            Ask::State => return Some(Answer::State(state(world, stage))),
            Ask::Picture => Job::Picture(Box::new(Shot::new(true, 0, world, stage))),
            Ask::Act(steps) => {
                let rests: u32 = steps.iter().map(|s| if let Step::Rest(ms) = s { *ms as u32 } else { 0 }).sum();
                if rests > MOST_MS {
                    return Some(Answer::No("that takes longer than a minute".to_string()));
                }
                self.used = true;
                Job::Act { steps, done: 0, due: now + WAKE_US, turns: 0 }
            }
            Ask::Wait { still, most, spare } => Job::Wait(Box::new(Watch { still: still.map(|ms| ms as u64 * 1000), end: now + most.min(MOST_MS) as u64 * 1000, spare: spare.into(), begun: now, first: None, shot: None })),
            Ask::Bring(0) => return Some(done(world.freeze())),
            Ask::Bring(id) => Job::Bring(id),
            Ask::Insert { drive, disk } => return Some(done(world.insert_disk(drive.into(), disk.map(usize::from)))),
        });
        None
    }
}

fn done(result: Result<(), Fault>) -> Answer {
    match result {
        Ok(()) => Answer::Done,
        Err(why) => Answer::No(why.to_string()),
    }
}

/// Why nobody from afar may press anything now.
fn refused(done: usize, world: &mut dyn World, stage: &mut dyn Stage) -> Option<Answer> {
    if world.door().asks.is_some() {
        stage.release();
        return Some(Answer::No("the TV set asks whether another PC may come in: only a person there can answer".to_string()));
    }
    stage.paused().map(|us| Answer::Paused(ms(us), done as u16))
}

#[expect(clippy::too_many_arguments, reason = "a job in its parts")]
fn act(most: usize, steps: &[Step], done: &mut usize, due: &mut u64, turns: u32, world: &mut dyn World, stage: &mut dyn Stage, now: u64) -> Option<Answer> {
    if let Some(answer) = refused(*done, world, stage) {
        return Some(answer);
    }
    if turns <= WAKE_TURNS {
        return None;
    }
    for _ in 0..most {
        if now < *due {
            return None;
        }
        let Some(step) = steps.get(*done) else { return Some(Answer::Done) };
        match step {
            // From now on, however late it is: a game has to see what comes between two of them.
            Step::Rest(ms) => *due = now + *ms as u64 * 1000,
            step => stage.act(*step),
        }
        *done += 1;
    }
    None
}

impl Watch {
    fn turn(&mut self, world: &dyn World, stage: &mut dyn Stage, now: u64, clock: &dyn Fn() -> u64) -> Option<Answer> {
        let next = self.shot.as_ref().map_or(0, |(_, begun)| begun + LOOK_US);
        let over = |happened| Some(Answer::Waited(happened, ms(now - self.begun)));
        // One that is done stays, for its time.
        let is_done = self.shot.as_ref().is_none_or(|(shot, _)| shot.y >= shot.size.1);
        if is_done {
            if now >= self.end {
                return over(false);
            }
            if now < next {
                return None;
            }
            self.shot = Some((Shot::new(false, 0, world, stage), now));
        }
        let (shot, begun) = self.shot.as_mut()?;
        if !shot.turn(world, stage, now + TURN_US, clock) {
            return None;
        }
        let tiles = core::mem::replace(&mut shot.look, Look::new((0, 0))).done();
        let Some((first, since)) = &mut self.first else {
            self.first = Some((tiles, *begun));
            return None;
        };
        let changed = different(first, &tiles) > self.spare;
        match self.still {
            None => changed.then(|| over(true))?,
            Some(still) => {
                if changed {
                    (*first, *since) = (tiles, *begun);
                }
                (*begun >= *since + still).then(|| over(true))?
            }
        }
    }
}

fn state(world: &mut dyn World, stage: &dyn Stage) -> State {
    let small = |n: usize| n.min(254) as u8;
    let disks = world.disks();
    let guest = world.guest();
    let games = world.opened().into_iter().map(|o| Game { id: o.id, title: o.title, folder: o.folder, front: o.front, whole: o.whole });
    State {
        scene: stage.scene(), menu: stage.menu(), keyboard: stage.keyboard() as u8, paused: stage.paused().map_or(0, ms), frozen: guest.as_ref().is_some_and(|g| g.frozen),
        disks: disks.as_ref().map_or(0, |d| small(d.count)), drives: disks.map_or(Vec::new(), |d| d.drives.into_iter().map(|d| d.map(small)).collect()), games: games.collect(), system: guest.map_or(String::new(), |g| g.folder),
    }
}
