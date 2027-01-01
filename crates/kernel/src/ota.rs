//! Updates over the network: takes a signed package over TCP and starts the kernel in it, from RAM or by way of the SD
//! card (scripts/ota.sh sends one).

use crate::restart::{self, Origin, Start};
use crate::{audio::Audio, card::{self, Shelf, User, bring::Bring}, heat::Heat, load, log, mailbox, println, sd, time};
use alloc::{format, string::String};
use core::{fmt::Write, task::Poll};
use flyback_menu::Clock;
use flyback_update::{APPS_REQUEST, Action, HEADER, LOG_REQUEST, MAX_PACKAGE, Update, VerifyingKey, config};
use smoltcp::socket::tcp;

/// For a card without a key of its own.
const KEY: &[u8; 32] = include_bytes!(concat!(env!("OUT_DIR"), "/update.key"));
const SILENCE_US: u64 = 5_000_000;
/// Time for the answer to reach the sender before the network goes down.
const GOODBYE_US: u64 = 200_000;
/// A kernel on trial that has no address by then gives up.
const TRIAL_US: u64 = if cfg!(feature = "short-trial") { 3_000_000 } else { 60_000_000 };

/// And how long it waits for apps that would be missing.
const APPS_US: u64 = if cfg!(feature = "test-keys") { 10_000_000 } else { 20_000_000 };

enum State {
    /// Collecting: the length first, then the package.
    Receiving { length: [u8; 4], got: usize },
    Answered,
    /// Somebody asks which apps are on the card. With what is free there, once that is known.
    Apps(Option<u64>),
    /// An app on its way to the card, this many bytes in the staging memory.
    Bringing { app: Bring, len: usize },
    /// The log, this many bytes in the staging memory, sent up to `at`.
    Sending { len: usize, at: usize },
    /// At this time: starts the kernel in the package, of this length, or without one restarts the device.
    Starting { kernel: Option<usize>, at: u64 },
}

pub struct Ota {
    state: State,
    heard: u64,
    boot: Start,
    confirmed: bool,
    /// Nothing gets lost with this kernel; or it waits for what would be. And whether it is another one than the card starts.
    is_whole: bool,
    is_waiting: bool,
    is_another: Option<bool>,
    began: u64,
    clock: Option<Clock>,
}

fn fail() -> ! {
    println!("trial failed, going back");
    crate::uart::flush();
    restart::restart();
}

const START: State = State::Receiving { length: [0; 4], got: 0 };

impl Ota {
    pub fn new(boot: Start) -> Self {
        let faster = mailbox::property(mailbox::BOARD_REVISION, [0]).ok().and_then(|[code]| config::faster(code)).filter(|_| !boot.no_trials());
        let clock = faster.and_then(|which| card::clock(boot.origin == Origin::Trial).map(|(fast, trial)| Clock { over: which == 1, fast, trial }));
        Self { state: START, heard: 0, boot, confirmed: false, is_whole: false, is_waiting: false, is_another: None, began: time::micros(), clock }
    }

    /// What can be chosen for the processor.
    pub fn clock(&self) -> Option<Clock> {
        self.clock
    }

    /// Restarts the device as after an install: what runs is ended first, and answers still get out.
    pub fn restart(&mut self) {
        if !matches!(self.state, State::Starting { .. }) {
            self.state = State::Starting { kernel: None, at: time::micros() + GOODBYE_US };
        }
    }

    pub fn on_trial(&self) -> bool {
        self.boot.origin == Origin::Trial && !self.confirmed
    }

    /// Makes a kernel on trial permanent once it is `reachable`: then the next update can replace it. Another clock has to run for a while
    /// instead. True if that has just become permanent.
    pub fn trial(&mut self, mut reachable: bool, audio: &mut Audio, shelf: &mut Shelf) -> bool {
        if !self.on_trial() {
            return false;
        }
        let clock = self.clock.as_mut().filter(|c| c.trial);
        if clock.is_some() {
            if time::micros() - self.began < TRIAL_US || mailbox::is_busy() {
                return false;
            }
            let heat = Heat::now();
            println!("another clock on trial: {heat}");
            reachable = !heat.starved();
        }
        let now = time::micros();
        // Then it goes on for as long as that takes.
        if matches!(self.state, State::Bringing { .. }) {
            self.began = now;
        }
        // The kernel before may have had apps in itself that this one needs as files. Without them it would take games away from whoever has just updated.
        if reachable && clock.is_none() && !self.is_whole {
            match shelf.loses() {
                Poll::Pending => reachable = false,
                Poll::Ready(Some(why)) if *self.is_another.get_or_insert_with(card::is_another) => {
                    // A receiver that took no apps gets them now.
                    if !self.is_waiting {
                        println!("trial: {why}");
                        (self.is_waiting, self.began) = (true, now);
                    }
                    if now - self.began > APPS_US {
                        fail();
                    }
                    reachable = false;
                }
                Poll::Ready(_) => self.is_whole = true,
            }
        }
        if reachable {
            audio.silence();
            match card::confirm() {
                Ok(build) => {
                    println!("trial passed, build {build} is permanent");
                    self.confirmed = true;
                    shelf.apps.stays = true;
                    return clock.is_some_and(|c| core::mem::take(&mut c.trial));
                }
                Err(e) => println!("trial: {e:?}"),
            }
        } else if time::micros() - self.began < TRIAL_US {
            return false;
        }
        fail();
    }

    /// `port`: where to listen. `leave`: ends what runs here, true when that is done; it is told whether the power of the USB sockets goes, too.
    pub fn poll(&mut self, socket: &mut tcp::Socket, port: u16, audio: &mut Audio, shelf: &mut Shelf, mut leave: impl FnMut(&mut Shelf, bool) -> bool) {
        if let State::Starting { kernel, at } = self.state {
            if time::micros() > at && leave(shelf, kernel.is_none()) {
                println!("starting the update");
                match kernel {
                    Some(len) => load::start(load::STAGING + HEADER, len, self.boot.tree),
                    None => {
                        crate::uart::flush();
                        restart::restart();
                    }
                }
            }
            return;
        }
        if !socket.is_open() {
            self.state = START;
            let _ = socket.listen(port);
            return;
        }
        if !socket.is_active() {
            self.heard = time::micros();
            return;
        }
        if self.goes_on(socket, shelf) {
            return;
        }
        if time::micros() - self.heard > SILENCE_US {
            socket.abort();
            return;
        }
        if let State::Sending { len, at } = &mut self.state {
            while *at < *len
                && let Ok(n @ 1..) = socket.send_slice(&load::staging(*len)[*at..])
            {
                *at += n;
                self.heard = time::micros();
            }
            if at == len {
                self.state = State::Answered;
                socket.close();
            }
            return;
        }
        let State::Receiving { length, got } = &mut self.state else { return };
        while socket.can_recv() {
            self.heard = time::micros();
            let result = socket.recv(|data| {
                let n = if *got < 4 {
                    let n = data.len().min(4 - *got);
                    length[*got..*got + n].copy_from_slice(&data[..n]);
                    n
                } else {
                    let len = u32::from_le_bytes(*length) as usize;
                    // The rest of a package that is too large is not even read.
                    let n = if len > MAX_PACKAGE { 0 } else { data.len().min(len + 4 - *got) };
                    load::staging(*got - 4 + n)[*got - 4..].copy_from_slice(&data[..n]);
                    n
                };
                *got += n;
                (n, n)
            });
            if !matches!(result, Ok(1..)) {
                break;
            }
        }
        if *got == 4 && u32::from_le_bytes(*length) == LOG_REQUEST {
            self.state = State::Sending { len: log::read(load::staging(log::MAX_TEXT)), at: 0 };
            return;
        }
        if *got == 4 && u32::from_le_bytes(*length) == APPS_REQUEST {
            self.state = State::Apps(None);
            return;
        }
        let len = u32::from_le_bytes(*length) as usize;
        if *got < 4 || (len <= MAX_PACKAGE && *got < 4 + len) {
            if !socket.may_recv() && socket.state() != tcp::State::SynReceived {
                socket.abort(); // the sender gave up
            }
            return;
        }
        self.state = State::Answered;
        if len == 0 {
            let mut text = Text { data: [0; 64], len: 0 };
            let state = match self.boot.origin {
                Origin::Ram => "ram",
                Origin::Card => "card",
                Origin::Trial if self.confirmed => "confirmed",
                Origin::Trial => "trial",
            };
            let _ = match card::build() {
                Ok(build) => writeln!(text, "OK {state} build {build}"),
                Err(_) => writeln!(text, "ERROR no usable card"),
            };
            let _ = socket.send_slice(&text.data[..text.len]);
            socket.close();
            return;
        }
        // Writing the card takes seconds.
        audio.silence();
        let answer = if len > MAX_PACKAGE { Err("too large".into()) } else { self.check(len) };
        // An app has only just begun.
        if !matches!(self.state, State::Bringing { .. }) {
            say(socket, answer);
        }
    }

    /// What takes many turns, while the sender waits. False: there is nothing.
    fn goes_on(&mut self, socket: &mut tcp::Socket, shelf: &mut Shelf) -> bool {
        let answer = match &mut self.state {
            State::Apps(free @ None) => match shelf.free(User::Update) {
                Poll::Pending => return true,
                Poll::Ready(Ok(room)) => {
                    *free = Some(room.free);
                    return true;
                }
                Poll::Ready(Err(why)) => Err(format!("{why}")),
            },
            State::Apps(Some(free)) => match shelf.card_apps() {
                Poll::Pending => return true,
                Poll::Ready(Ok(apps)) => Ok(apps.into_iter().filter(|a| flyback_update::is_app(a.as_bytes())).fold(format!("OK apps free {free} most={MAX_PACKAGE}"), |all, a| all + " " + &a)),
                Poll::Ready(Err(why)) => Err(format!("{why}")),
            },
            State::Bringing { app, len } => match app.poll(shelf, &load::staging(HEADER + *len)[HEADER..]) {
                Poll::Pending => return true,
                Poll::Ready(done) => done.map(|text| format!("OK {text}")),
            },
            _ => return false,
        };
        self.heard = time::micros();
        self.state = State::Answered;
        say(socket, answer);
        true
    }

    fn check(&mut self, len: usize) -> Result<String, String> {
        let key = card::update_key().map_err(|()| "update.pub on the card is no key, or can't be read")?;
        // Then an update that is signed for the card's key is refused, and people have to know why.
        let is_blind = key.is_none() && sd::is_missing();
        let key = key.unwrap_or(*KEY);
        let key = VerifyingKey::from_bytes(&key).map_err(|_| "this receiver has no valid key")?;
        let update = Update::open(load::staging(len), &key).map_err(|e| match e {
            flyback_update::Error::Signature if is_blind => {
                "wrong signature: the card can't be read, nor the key on it, so only the key in this kernel counts. Switch the Pi off and on"
            }
            flyback_update::Error::Signature => "wrong signature",
            _ => "not a package this receiver knows",
        })?;
        println!("update: build {}, {} bytes, {:?}", update.build, update.kernel.len(), update.action);
        // It would run without its card, and take no update from anybody.
        if flyback_update::is_for_qemu(update.kernel) && !cfg!(feature = "qemu-card") && self.boot.bootloader.is_some() {
            return Err("this kernel is built for QEMU: on a Pi it finds no card".into());
        }
        match update.action {
            Action::Run => {
                self.state = State::Starting { kernel: Some(update.kernel.len()), at: time::micros() + GOODBYE_US };
                Ok("OK starting".into())
            }
            Action::Install if self.on_trial() => Err("still on trial".into()),
            Action::App => {
                // Checked by `open`: small letters and digits.
                let name = core::str::from_utf8(update.config).map_err(|_| "no name")?;
                self.state = State::Bringing { app: Bring::new(name, update.build, update.kernel)?, len: update.kernel.len() };
                Ok(String::new())
            }
            Action::Install if self.boot.no_trials() => {
                Err("the bootloader in the EEPROM is too old for safe installs, it needs one from 2020-12 or later".into())
            }
            Action::Install => {
                let start = time::micros();
                card::install(&update).map_err(|e| {
                    println!("card: {e:?}");
                    match e {
                        card::Error::Loses => "this disk doesn't keep what is written to it. Nothing has changed, but use another disk for Flyback",
                        _ => "could not write to the card",
                    }
                })?;
                println!("written to the card in {} ms", (time::micros() - start) / 1000);
                restart::request_trial().map_err(|_| "written, but the firmware can't start it on trial")?;
                self.state = State::Starting { kernel: None, at: time::micros() + GOODBYE_US };
                Ok("OK installed, starting it on trial".into())
            }
        }
    }
}

/// The answer, and that was all.
fn say(socket: &mut tcp::Socket, answer: Result<String, String>) {
    let text = answer.unwrap_or_else(|why| {
        println!("update refused: {why}");
        format!("ERROR {why}")
    });
    let _ = socket.send_slice(text.as_bytes());
    let _ = socket.send_slice(b"\n");
    socket.close();
}

struct Text {
    data: [u8; 64],
    len: usize,
}

impl Write for Text {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.data.get_mut(self.len..self.len + s.len()).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.len += s.len();
        Ok(())
    }
}
