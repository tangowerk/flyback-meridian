//! `/home/autoexec.sh`: runs when the shell has begun, as if somebody had typed `. /home/autoexec.sh`.
//!
//! What it does may be what stops the device, and it does it with every start. So there is a note on the card while it runs (`places::BEGUN`): a start
//! that finds it leaves the file out, once. Shift held at the start leaves it out, too, and there is a switch in the menu. A kernel that an update
//! only tries has enough to prove without it.
//!
//! One in which there is only the menu's part (`flyback_menu::part`) can't stop anything and shows nothing: it runs without a note, and the start screen
//! stays until somebody presses a key.

use crate::{card::{Shelf, User}, println, restart::Origin, time, usb};
use alloc::vec::Vec;
use core::task::Poll;
use flyback_home::{Fault, places};
use flyback_menu::part;
use flyback_shell::Shell;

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
    /// What is in it.
    Read,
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
    data: Vec<u8>,
    /// There are only the menu's settings in it.
    quiet: bool,
    /// The menu's part has lines of an older Flyback, which are written anew before it runs.
    pub renews: bool,
    /// To be said when the self test is over.
    word: Option<&'static str>,
}

impl Autoexec {
    pub fn new(origin: Origin) -> Self {
        Self { step: Step::Look, origin, began: time::micros(), data: Vec::new(), quiet: false, renews: false, word: None }
    }

    /// It is going to run, or does.
    pub fn is_coming(&self) -> bool {
        !self.quiet && matches!(self.step, Step::Wait | Step::Note | Step::Run(..))
    }

    fn skip(&mut self, then: Step, word: &'static str) {
        println!("autoexec: {word}");
        (self.step, self.word) = (then, Some(word));
    }

    /// Call in every turn. `is_on`: the switch. `ready`: the self test is over. `filed`: nothing is being written into it. True: the shell has to come to the screen.
    #[expect(clippy::too_many_arguments, reason = "all that decides about it")]
    pub fn poll(&mut self, now: u64, is_on: bool, ready: bool, filed: bool, plays: bool, shift: bool, shelf: &mut Shelf, shell: &mut Shell) -> bool {
        if ready && let Some(word) = self.word.take() {
            shell.tell(word);
        }
        match self.step {
            Step::Look => match shelf.find(User::Start, places::AUTOEXEC) {
                Poll::Pending => {}
                // One from the network is for trying something else.
                Poll::Ready(Ok(_)) if self.origin == Origin::Trial || is_on && (self.origin == Origin::Card || cfg!(feature = "test-keys")) => self.step = Step::Read,
                Poll::Ready(_) => self.step = Step::Over,
            },
            Step::Read => {
                let mut piece = [0; 4096];
                let n = match shelf.at(User::Start, places::AUTOEXEC, |t, p| t.read(p, self.data.len() as u64, &mut piece)) {
                    Poll::Pending => return false,
                    // The shell says why.
                    Poll::Ready(read) => read.unwrap_or(0),
                };
                self.data.extend_from_slice(&piece[..n]);
                if n > 0 && self.data.len() <= part::LARGEST {
                    return false;
                }
                let data = core::mem::take(&mut self.data);
                (self.quiet, self.renews) = (part::is_alone(&data), self.origin != Origin::Trial && part::is_old(&data));
                match self.origin {
                    Origin::Trial if self.quiet => self.step = Step::Over,
                    Origin::Trial => self.skip(Step::Over, "autoexec.sh doesn't run while a new kernel is on trial. The next start runs it"),
                    _ => self.step = if self.quiet { Step::Wait } else { Step::Check },
                }
            }
            Step::Check => match shelf.system() {
                Poll::Pending => {}
                Poll::Ready(Err(_)) => self.step = Step::Over,
                Poll::Ready(Ok(())) => match shelf.find(User::Start, places::BEGUN) {
                    Poll::Pending => {}
                    Poll::Ready(Err(Fault::NotFound)) => self.step = Step::Wait,
                    Poll::Ready(_) => self.skip(Step::Clean, "autoexec.sh is left out this time: the last start ended before it was through. . /home/autoexec.sh runs it"),
                },
            },
            Step::Wait if !filed => {}
            // Somebody was faster.
            Step::Wait if plays => self.step = Step::Over,
            Step::Wait if shift && self.quiet => self.step = Step::Clean,
            Step::Wait if shift => self.skip(Step::Over, "autoexec.sh is left out: Shift was held"),
            // The self test only comes with the shell, which nobody may call for hours.
            Step::Wait if (ready || self.quiet) && (usb::is_settled() || now > self.began + KEYBOARD_US) => {
                if !self.quiet {
                    self.step = Step::Note;
                } else {
                    println!("autoexec: has only the menu's settings");
                    shell.startup(places::AUTOEXEC);
                    self.step = Step::Run(now, None);
                }
            }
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
                    // The card's own note of how much is free comes after that.
                    shelf.settle_later();
                    if !self.quiet {
                        println!("autoexec: noted that it is over: {done:?}");
                    }
                    self.step = Step::Over;
                }
            }
            Step::Over => {}
        }
        self.step == Step::Wait && !self.quiet
    }
}
