//! What a call sounds like: the tones of the telephone and of two modems (`crates/modem`), while the network makes the connection. The sound follows the
//! call: it rings until somebody is there, and whoever waits for its end waits no longer than it takes.

use crate::{table, work::{Ctx, Port, pause}};
use alloc::{boxed::Box, format, rc::Rc, string::String};
use core::cell::RefCell;
use luneo_beam_home::{NO_ANSWER, REFUSED, Voice};
use luneo_beam_modem::{Course, Met, Playing};

/// For all calls; for those with a telephone in the old days; for none.
pub const SETTING: &str = "modem-sound";
/// Next to an event of Beam itself.
const LOUD: f32 = 0.6;
/// The sound didn't go on for so long: nothing plays it.
const STUCK: u64 = 300_000;
/// Usual speeds of the time when such calls were made.
pub const SPEED: u32 = 33_600;

/// One call that is to be heard. It ends with the last of these.
pub struct Phone {
    playing: Rc<RefCell<Playing>>,
    /// The command is over, but not its busy tone.
    rings_on: bool,
}

struct Heard(Rc<RefCell<Playing>>);

impl Voice for Heard {
    fn next(&mut self) -> Option<f32> {
        self.0.borrow_mut().next()
    }
}

impl Phone {
    /// Silence.
    pub fn cut(&self) {
        let mut playing = self.playing.borrow_mut();
        let now = playing.now();
        playing.course.cut(now);
        playing.changed();
    }

    pub fn rings_on(&self) -> bool {
        self.rings_on
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.cut();
    }
}

/// Somebody presses a key while a call is heard. True: it was only for that.
pub fn skip(port: &mut Port) -> bool {
    port.phone.take().is_some_and(|phone| !phone.rings_on)
}

/// The side of the command. Without a sound all of it takes no time.
pub struct Sound {
    ctx: Ctx,
    playing: Option<Rc<RefCell<Playing>>>,
    /// How far it was, and when that was.
    last: (u64, u64),
}

impl Sound {
    pub fn none(ctx: &Ctx) -> Self {
        Self { ctx: ctx.clone(), playing: None, last: (0, 0) }
    }

    pub fn is_heard(&self) -> bool {
        self.playing.is_some()
    }

    /// Picks up the receiver and dials. `usual`: a call that sounds if nobody has said anything about it.
    pub async fn dial(ctx: &Ctx, number: &str, speed: u32, usual: bool) -> Self {
        let mut sound = Self { last: (0, ctx.port.borrow().now), ..Self::none(ctx) };
        // Who only runs a script, and who sits elsewhere, has no use for it.
        if !ctx.screen || ctx.sure || ctx.elsewhere || ctx.port.borrow().far {
            return sound;
        }
        let playing = Rc::new(RefCell::new(Playing::new(Course::new(number, false, speed), LOUD)));
        let voice = playing.clone();
        let is_heard = ctx.now(move |w| {
            let wanted = w.setting(SETTING).map_or(0, |s| s.value);
            wanted > if usual { 0 } else { 1 } && w.play(Box::new(Heard(voice.clone())))
        });
        if is_heard.await {
            ctx.port.borrow_mut().phone = Some(Phone { playing: playing.clone(), rings_on: false });
            sound.playing = Some(playing);
        }
        sound
    }

    /// What came of the call. Only the first word counts.
    pub fn tell(&self, met: Met) {
        if let Some(playing) = &self.playing {
            let mut playing = playing.borrow_mut();
            let now = playing.now();
            playing.course.tell(met, now);
            playing.changed();
        }
    }

    /// Whether as much of it was heard as has to be before something is said: all of the handshake, or the beginning of a tone.
    pub fn is_through(&mut self) -> bool {
        let Some(playing) = &self.playing else { return true };
        let (heard, now) = (playing.borrow().now(), self.ctx.port.borrow().now);
        if heard != self.last.0 {
            self.last = (heard, now);
        }
        // Cut short it may still wait for the course of the call.
        let is_known = playing.borrow().course.is_known_at().is_some_and(|at| heard >= at);
        let is_through = is_known || self.ctx.port.borrow().phone.is_none() || now > self.last.1 + STUCK;
        if is_through {
            self.playing = None;
        }
        is_through
    }

    /// The same for a call that works: then the keys are no longer the sound's.
    pub fn is_over(&mut self) -> bool {
        let is_through = self.is_through();
        if is_through {
            self.ctx.port.borrow_mut().phone = None;
        }
        is_through
    }

    /// Somebody is there. Waits until they have come to terms.
    pub async fn connected(&mut self) {
        self.tell(Met::Up);
        while !self.is_over() {
            pause().await;
        }
    }

    /// It didn't work: what there is to say about that comes with the tone, which goes on for a moment.
    pub async fn failed(&mut self, why: &str) {
        self.tell(match why {
            REFUSED => Met::Busy,
            NO_ANSWER => Met::Nobody,
            _ if why.contains("there is no such name") => Met::Wrong,
            _ => Met::Not,
        });
        while !self.is_through() {
            pause().await;
        }
        if let Some(phone) = &mut self.ctx.port.borrow_mut().phone {
            phone.rings_on = true;
        }
    }
}

/// The value of `-b`.
pub fn speed(command: &str, value: &str) -> Result<u32, String> {
    value.parse().ok().filter(|s| (300..=115_200).contains(s)).ok_or_else(|| format!("{command}: -b takes 300 to 115200 bits a second. {}", table::how_to(command)))
}
