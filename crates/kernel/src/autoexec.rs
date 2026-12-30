//! `/home/autoexec.sh`: runs when the shell has begun, as if somebody had typed `. /home/autoexec.sh`.
//!
//! What it does may be what stops the device, and it does it with every start. So there is a note on the card while it runs (`places::BEGUN`): a start
//! that finds it leaves the file out, once. Shift held at the start leaves it out, too, and there is a switch in the menu. A kernel that an update
//! only tries has enough to prove without it.

use crate::{card::{Shelf, User}, println, restart::Origin, time, usb};
use core::task::Poll;
use luneo_beam_home::{Fault, places};
use luneo_beam_shell::Shell;

/// Keyboards are known 2 to 3 s after the start. Nobody waits longer than this for one.
const KEYBOARD_US: u64 = 6_000_000;
/// Whoever gets so far hasn't stopped the device. A game that it started may go on for hours, and is switched off with the plug.
const PROOF_US: u64 = 30_000_000;
/// A game that it started needs a moment until it has the screen.
const QUIET_US: u64 = 3_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Whether there is one.
    Look,
    /// Whether the last start got through it.
    Check,
    /// For the self test, and for keyboards.
    Wait,
    /// Notes that it begins.
    Note,
    /// Since when, and since when nothing happens any more.
    Run(u64, Option<u64>),
    Clean,
    Over,
}

pub struct Autoexec {
    step: Step,
    origin: Origin,
    began: u64,
    /// To be said when the self test is over.
    word: Option<&'static str>,
}

impl Autoexec {
    pub fn new(origin: Origin) -> Self {
        Self { step: Step::Look, origin, began: time::micros(), word: None }
    }

    /// It is going to run, or does.
    pub fn is_coming(&self) -> bool {
        matches!(self.step, Step::Wait | Step::Note | Step::Run(..))
    }

    fn skip(&mut self, then: Step, word: &'static str) {
        println!("autoexec: {word}");
        (self.step, self.word) = (then, Some(word));
    }

    /// Call in every turn. `is_on`: the switch. `ready`: the self test is over. True: the shell has to come to the screen.
    #[expect(clippy::too_many_arguments, reason = "all that decides about it")]
    pub fn poll(&mut self, now: u64, is_on: bool, ready: bool, plays: bool, shift: bool, shelf: &mut Shelf, shell: &mut Shell) -> bool {
        if ready && let Some(word) = self.word.take() {
            shell.tell(word);
        }
        match self.step {
            Step::Look => match shelf.find(User::Start, places::AUTOEXEC) {
                Poll::Pending => {}
                Poll::Ready(Ok(_)) if self.origin == Origin::Trial => self.skip(Step::Over, "autoexec.sh doesn't run while a new kernel is on trial. The next start runs it"),
                // One from the network is for trying something else.
                Poll::Ready(Ok(_)) if is_on && (self.origin == Origin::Card || cfg!(feature = "test-keys")) => self.step = Step::Check,
                Poll::Ready(_) => self.step = Step::Over,
            },
            Step::Check => match shelf.system() {
                Poll::Pending => {}
                Poll::Ready(Err(_)) => self.step = Step::Over,
                Poll::Ready(Ok(())) => match shelf.find(User::Start, places::BEGUN) {
                    Poll::Pending => {}
                    Poll::Ready(Err(Fault::NotFound)) => self.step = Step::Wait,
                    Poll::Ready(_) => self.skip(Step::Clean, "autoexec.sh is left out this time: the last start ended before it was through. . /home/autoexec.sh runs it"),
                },
            },
            // Somebody was faster.
            Step::Wait if plays => self.step = Step::Over,
            Step::Wait if shift => self.skip(Step::Over, "autoexec.sh is left out: Shift was held"),
            Step::Wait if ready && (usb::is_settled() || now > self.began + KEYBOARD_US) => self.step = Step::Note,
            Step::Wait => {}
            Step::Note => match shelf.note_begun(true) {
                Poll::Pending => {}
                Poll::Ready(Ok(())) => {
                    println!("autoexec: begins {} ms after the start", (now - self.began) / 1000);
                    shell.startup(places::AUTOEXEC);
                    self.step = Step::Run(now, None);
                }
                // Then nobody would know if it stopped the device.
                Poll::Ready(Err(why)) => {
                    println!("autoexec: {why}");
                    self.skip(Step::Over, "autoexec.sh is left out: the card can't be written");
                }
            },
            Step::Run(since, quiet) => {
                let quiet = if shell.is_in_startup() || plays { None } else { quiet.or(Some(now)) };
                self.step = Step::Run(since, quiet);
                if now > since + PROOF_US || quiet.is_some_and(|q| now > q + QUIET_US) {
                    self.step = Step::Clean;
                }
            }
            Step::Clean => {
                if let Poll::Ready(done) = shelf.note_begun(false) {
                    println!("autoexec: noted that it is over: {done:?}");
                    self.step = Step::Over;
                }
            }
            Step::Over => {}
        }
        self.step == Step::Wait
    }
}
