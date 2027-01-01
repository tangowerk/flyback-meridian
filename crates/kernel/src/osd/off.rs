//! Switches the device off: everything is stored, whoever is connected is told, and the firmware halts the Pi. What can't be stored is said before
//! anything has ended, as far as that can be known, and else before the power goes: then somebody has to decide.

use super::{Osd, SAID_US, STICKS_US};
use crate::{audio::{self, Audio}, bluetooth, card::Shelf, display::{self, Display, Pulled}, grow, led, println, restart, scart, sd, seat, time, uart, usb, wifi};
use alloc::{format, string::String};
use core::task::Poll;
use flyback_menu::View;
use flyback_storage::home::Home;
use flyback_synth::Event;

/// The shell has to fetch a refusal by then.
const REFUSED_US: u64 = 3_000_000;
/// So long the states of the games get when all else is stored.
const STATES_US: u64 = 10_000_000;
/// How much is free on each disk is noted by then.
const TIDY_US: u64 = 2_000_000;
/// Connections say goodbye.
const GOODBYE_US: u64 = 1_500_000;
const CLOSING_US: u64 = 300_000;
/// The sound that says so ends first.
const SOUND_US: u64 = 1_500_000;
/// That the plug may be pulled can be read for so long. It is as true afterwards.
const READ_US: u64 = 6_000_000;
/// Two pictures in the slowest mode.
const PICTURES_US: u64 = 100_000;
/// Asks the bootloader to halt instead of starting anything, as Linux does. All pins are inputs then.
const HALT: u32 = 63;

#[derive(Default)]
pub enum Off {
    #[default]
    Idle,
    /// `anyway`: also if something is lost by it. The shell asked, or else the menu.
    Wanted { anyway: bool, by_shell: bool },
    /// `over`: since when what runs has ended, or had its time as before a restart.
    Storing { anyway: bool, by_shell: bool, over: Option<u64> },
    /// For the shell, since when.
    Refused(String, u64),
    /// Nothing is left to be stored, or nobody wants it: since when, and whether something is lost. What says goodbye does.
    Stored { since: u64, lost: bool, parked: bool, left: bool },
    Closing { until: u64, lost: bool },
}

impl Off {
    /// No Bluetooth any more, and whoever is connected is told.
    pub fn is_leaving(&self) -> bool {
        matches!(self, Off::Closing { .. })
    }

    /// For the shell: asks for it, and says what became of it.
    pub fn ask(&mut self, anyway: bool) -> Poll<Result<(), String>> {
        match self {
            Off::Stored { .. } | Off::Closing { .. } => return Poll::Ready(Ok(())),
            Off::Wanted { .. } | Off::Storing { .. } => return Poll::Pending,
            Off::Refused(why, _) if !anyway => {
                let why = core::mem::take(why);
                *self = Off::Idle;
                return Poll::Ready(Err(why));
            }
            Off::Idle | Off::Refused(..) => *self = Off::Wanted { anyway, by_shell: true },
        }
        Poll::Pending
    }
}

impl Osd {
    /// Call in every turn of the main loop, after `leave` for a restart.
    pub(super) fn switch_off(&mut self, display: &mut Display, audio: &mut Audio, shelf: &mut Shelf) {
        let now = time::micros();
        if self.reset {
            // Whoever wants it back at once.
            self.flyback.off = Off::Idle;
        }
        self.flyback.off = match core::mem::take(&mut self.flyback.off) {
            Off::Idle => return,
            Off::Refused(_, since) if now > since + REFUSED_US => Off::Idle,
            // The shell has asked about that itself.
            Off::Wanted { anyway, by_shell } => match self.flyback.unsaved.as_ref().filter(|_| !by_shell).map(|file| format!("{file} is still open and isn't saved")).or_else(|| self.would_lose(shelf)) {
                Some(why) if !anyway => self.refuse(why, by_shell),
                _ => {
                    println!("switching off");
                    self.menu.tell(format_args!("Storing everything ..."), now);
                    let _ = shelf.take_lost();
                    self.unwritten = None;
                    Off::Storing { anyway, by_shell, over: None }
                }
            },
            Off::Storing { anyway, by_shell, over: None } => Off::Storing { anyway, by_shell, over: self.leave(shelf, false).then_some(now) },
            // Nobody is in a hurry here, unlike before a restart: the last states may still be on their way to the card.
            Off::Storing { anyway, by_shell, over: Some(since) } if now < since + STATES_US && (shelf.is_writing() || !self.play.is_done()) => {
                Off::Storing { anyway, by_shell, over: Some(since) }
            }
            Off::Storing { anyway, by_shell, over: Some(since) } => match shelf.nets.store() {
                Poll::Pending => Off::Storing { anyway, by_shell, over: Some(since) },
                Poll::Ready(stored) => match stored.err().or_else(|| self.has_lost(shelf)) {
                    Some(why) if !anyway => self.refuse(why, by_shell),
                    why => {
                        audio::tell(Event::Off);
                        println!("off: {}", why.as_deref().unwrap_or("everything stored"));
                        Off::Stored { since: now, lost: why.is_some(), parked: false, left: false }
                    }
                },
            },
            Off::Stored { since, lost, parked, left } => {
                // Whatever is written after a disk has stopped makes it start and stop once more, a second each time for some.
                let parked = parked || (shelf.is_tidy() || now > since + TIDY_US) && shelf.sticks.park() || now > since + STICKS_US;
                let left = left || now > since + SAID_US && (shelf.nets.leave() || now > since + SAID_US + GOODBYE_US);
                if parked && left { Off::Closing { until: now + CLOSING_US, lost } } else { Off::Stored { since, lost, parked, left } }
            }
            Off::Closing { until, lost } if now > until && (audio.desk.is_silent() || now > until + SOUND_US) && !display.is_changing() => off(display, audio, shelf, lost),
            still => still,
        };
    }

    fn refuse(&mut self, why: String, by_shell: bool) -> Off {
        println!("off: not yet, {why}");
        self.menu.hush();
        if by_shell {
            return Off::Refused(why, time::micros());
        }
        self.menu.ask_to_lose(&why, time::micros());
        Off::Idle
    }

    /// What is known before anything ends.
    fn would_lose(&self, shelf: &Shelf) -> Option<String> {
        if self.play.is_done() && !shelf.is_writing() {
            return None;
        }
        match shelf.home() {
            Home::Gone(mark) => Some(format!("{} isn't plugged in: what the open games have reached can't be stored", mark.name)),
            Home::Unknown | Home::Card if !seat::is_usb() && sd::cid() == [0; 4] => Some("There is no card: what the open games have reached can't be stored".into()),
            _ => None,
        }
    }

    /// What is known when there was time enough for all of it.
    fn has_lost(&mut self, shelf: &mut Shelf) -> Option<String> {
        if !shelf.sticks.is_quiet() {
            return Some("A USB disk hasn't stored everything yet".into());
        }
        if let Some((_, why)) = shelf.take_lost() {
            return Some(format!("What a game has reached can't be stored: {why}"));
        }
        if shelf.is_writing() || !self.play.is_done() {
            return Some("What the open games have reached isn't stored yet".into());
        }
        self.unwritten.take().map(|why| format!("The settings can't be stored: {why}"))
    }
}

fn off(display: &mut Display, audio: &mut Audio, shelf: &mut Shelf, lost: bool) -> ! {
    audio.silence();
    shelf.sync();
    // At once, if nothing was written since they have stopped.
    let end = time::micros() + STICKS_US;
    while !shelf.sticks.park() && time::micros() < end {
        restart::watchdog();
        usb::turn();
    }
    bluetooth::stop();
    wifi::stop();
    println!("off: the plug may be pulled");
    uart::flush();
    led::set(false);
    show(display, Some(if lost { "You can pull the plug now. Not everything is stored." } else { "Everything is stored. You can pull the plug now." }));
    wait(display, READ_US);
    show(display, None);
    // A TV set gets black first, and then no signal from pins that drive nothing: as with every change of the mode.
    wait(display, PICTURES_US);
    if display.mode().is_scart() && scart::present() && let Some((_, valve)) = display::port() {
        scart::dark(valve);
        time::sleep(PICTURES_US);
    }
    restart::restart_from(HALT)
}

/// Nothing else runs any more.
fn wait(display: &mut Display, us: u64) {
    let end = time::micros() + us;
    while time::micros() < end {
        restart::watchdog();
        display.vsync();
        time::sleep(500);
    }
}

/// Words on black, or only that.
fn show(display: &mut Display, words: Option<&str>) {
    display.pull(Pulled::default());
    display.show_overlay(None);
    wait(display, PICTURES_US);
    let Some(page) = display.free_page() else { return };
    let mut v = View::new((display.fb.width, display.fb.height));
    let (w, h) = v.size();
    v.fill(0, 0, w + 1, h + 1, 0xFF00_0000);
    if let Some(words) = words {
        grow::words(&mut v, "FLYBACK IS OFF", words);
    }
    for y in 0..display.fb.height {
        v.draw(y, display.fb.line(page, y));
    }
    display.fb.show_lines(page, 0, display.fb.height);
    display.present(page);
}
