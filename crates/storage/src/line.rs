//! Between a drive and the endpoints of its device: which transfers make a command, and what to do when one of them doesn't end well.
//!
//! The command and what is to be written go to the controller at once. An answer, data or status, is only asked for when what comes before it
//! is through: the two directions are two endpoints, and the controller may ask for the answer before it has sent the command (the VL805 does now
//! and then). Real devices then stall both of them, and QEMU's doesn't survive it. The buffers come back from there in any case, as it writes to
//! them: an answer is only given when nothing of the data is under way any more.

use crate::port::{Answer, BLOCK, Broken, Buffer, Data, Job, Outcome, PAGE, STATUS, Stage, Way, Why, pages};
use crate::{Drive, drive::Kept};
use alloc::collections::VecDeque;

/// One movement of data.
pub struct Transfer {
    pub way: Way,
    pub data: Buffer,
    pub len: usize,
}

/// How it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// So many bytes.
    Moved(usize),
    /// The endpoint has stalled, after so many.
    Stall(usize),
    Failed,
    /// It was taken back, after so many.
    Stopped(usize),
}

/// What can't be done by moving data. Meanwhile nothing else is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// Everything that is under way comes back (as `Stopped`), and both endpoints begin anew at both ends.
    Stop,
    /// The same for one endpoint.
    Clear(Way),
    /// The request of the class that resets, and then both endpoints as with `Stop`.
    Reset,
    /// The request for the number of the last unit.
    Units,
    /// Any question on the control endpoint: is anybody there? What is under way goes on. An answer is also a no.
    Probe,
    /// The device begins anew from the reset of its port. The end of this line.
    Restart,
}

struct Exchange {
    data: Option<Data>,
    /// What to ask for when the device has the command.
    after: Option<Data>,
    got: usize,
    status: Option<([u8; STATUS], usize)>,
    broken: Option<Broken>,
    us: u64,
    /// Not known before the first look at the clock.
    end: Option<u64>,
    /// When it is to be asked whether anybody is there, and how often there was no answer.
    probe: u64,
    silent: u8,
}

impl Exchange {
    fn new(data: Option<Data>, after: Option<Data>, broken: Option<Broken>, us: u64, probe: u64) -> Self {
        Self { data, after, got: 0, status: None, broken, us, end: None, probe, silent: 0 }
    }
}

/// So long a command may take before the device is asked whether it is still there, and then as often as this in a row. One that is only busy
/// answers, or gets a longer time with each reset that it didn't need.
const QUIET_US: u64 = 4_000_000;
const AGAIN_US: u64 = 700_000;
const SILENT: u8 = 3;

#[derive(Default)]
pub struct Line {
    pub drive: Drive,
    /// To go to the controller.
    out: VecDeque<Transfer>,
    /// What is with the controller, or will be: in each direction the first one ends first.
    under_way: VecDeque<(Way, Stage)>,
    exchange: Option<Exchange>,
    service: Option<Service>,
    /// Somebody does it.
    is_served: bool,
    now: u64,
    command: Option<Buffer>,
    status: Option<Buffer>,
}

impl Line {
    /// For a device that is there again: see `Drive::keep`.
    pub fn again(kept: Kept) -> Self {
        Self { drive: Drive::again(kept), ..Self::default() }
    }

    /// Nothing is to be moved now.
    fn is_blocked(&self) -> bool {
        self.service.is_some_and(|s| s != Service::Probe)
    }

    /// What the controller is to do next; ask until there is nothing more, in every turn.
    pub fn next(&mut self, now: u64) -> Option<Transfer> {
        self.now = now;
        if self.service.is_none() {
            match &mut self.exchange {
                Some(exchange) => {
                    let us = exchange.us;
                    if now > *exchange.end.get_or_insert(now + us) {
                        self.service = Some(Service::Stop);
                    } else if now > exchange.probe {
                        self.service = Some(Service::Probe);
                    }
                }
                None => {
                    if let Some(job) = self.drive.poll(now) {
                        self.begin(job, now);
                    }
                }
            }
        }
        if self.is_blocked() { None } else { self.out.pop_front() }
    }

    fn begin(&mut self, job: Job, now: u64) {
        let probe = now + QUIET_US * self.drive.patience();
        match job {
            Job::Exchange { command, data, us } => {
                // An old status still under way would take what belongs to this one.
                if !self.under_way.is_empty() {
                    self.exchange = Some(Exchange::new(Some(data), None, Some(Broken { stage: Stage::Command, why: Why::Failed }), us, probe));
                    self.service = Some(Service::Stop);
                    return;
                }
                let mut page = self.command.take().unwrap_or_else(|| pages(command.len()));
                if let Some(page) = page.first_mut() {
                    page.0[..command.len()].copy_from_slice(&command);
                }
                self.send(Way::Out, Stage::Command, page, command.len());
                let after = match data {
                    Data::Out(buffer, len) => {
                        self.send(Way::Out, Stage::Data, buffer, len);
                        None
                    }
                    after => Some(after),
                };
                self.exchange = Some(Exchange { end: Some(now + us), ..Exchange::new(None, after, None, us, probe) });
            }
            Job::Status { us } => {
                self.exchange = Some(Exchange { end: Some(now + us), ..Exchange::new(Some(Data::None), None, None, us, probe) });
                if self.under_way.is_empty() {
                    self.ask_status();
                }
            }
            Job::Clear(way) => self.service = Some(Service::Clear(way)),
            Job::Reset => self.service = Some(Service::Reset),
            Job::Units => self.service = Some(Service::Units),
            Job::Restart => self.service = Some(Service::Restart),
        }
    }

    fn ask_status(&mut self) {
        let page = self.status.take().unwrap_or_else(|| pages(STATUS));
        self.send(Way::In, Stage::Status, page, STATUS);
    }

    fn send(&mut self, way: Way, stage: Stage, data: Buffer, len: usize) {
        self.under_way.push_back((way, stage));
        self.out.push_back(Transfer { way, data, len });
    }

    /// The oldest transfer in this direction has ended; its buffer comes back.
    pub fn moved(&mut self, way: Way, data: Buffer, len: usize, end: End) {
        let Some(at) = self.under_way.iter().position(|u| u.0 == way) else { return };
        let Some((_, stage)) = self.under_way.remove(at) else { return };
        let n = if let End::Moved(n) | End::Stall(n) | End::Stopped(n) = end { n.min(len) } else { 0 };
        if let Some(exchange) = &mut self.exchange {
            if stage == Stage::Status && matches!(end, End::Moved(1..)) && let Some(page) = data.first() {
                let mut status = [0; STATUS];
                status.copy_from_slice(&page.0[..STATUS]);
                exchange.status = Some((status, n));
            }
            let why = match end {
                End::Moved(0) if stage == Stage::Status => Some(Why::Failed),
                End::Moved(_) => None,
                End::Stall(_) => Some(Why::Stall),
                End::Failed => Some(Why::Failed),
                End::Stopped(_) => Some(Why::Timeout),
            };
            if let Some(why) = why {
                exchange.broken.get_or_insert(Broken { stage, why });
            }
        }
        let is_blocked = self.is_blocked();
        match (stage, &mut self.exchange) {
            (Stage::Command, exchange) => {
                self.command = Some(data);
                if let Some(exchange) = exchange
                    && let Some(after) = exchange.after.take()
                {
                    let goes_on = !is_blocked && exchange.broken.is_none();
                    match after {
                        Data::In(buffer, len) if goes_on => self.send(Way::In, Stage::Data, buffer, len),
                        after => {
                            exchange.data = Some(after);
                            if goes_on {
                                self.ask_status();
                            }
                        }
                    }
                }
            }
            (Stage::Status, _) => self.status = Some(data),
            (Stage::Data, Some(exchange)) => {
                exchange.got = n;
                exchange.data = Some(if way == Way::In { Data::In(data, len) } else { Data::Out(data, len) });
            }
            (Stage::Data, None) => {}
        }
        if stage == Stage::Data && !is_blocked && self.exchange.as_ref().is_some_and(|e| e.broken.is_none()) {
            self.ask_status();
        }
        self.settle();
    }

    /// Ends the exchange if it is over.
    fn settle(&mut self) {
        if self.is_blocked() {
            return;
        }
        let Some(exchange) = &mut self.exchange else { return };
        if exchange.broken.is_some() && (exchange.data.is_none() || exchange.broken.is_some_and(|b| b.stage == Stage::Command)) && !self.under_way.is_empty() {
            self.service = Some(Service::Stop);
            return;
        }
        let status = match (exchange.broken, exchange.status) {
            (Some(broken), _) => Err(broken),
            (None, Some(status)) if exchange.data.is_some() => Ok(status),
            _ => return,
        };
        let outcome = Outcome { data: exchange.data.take().unwrap_or(Data::None), got: exchange.got, status };
        self.exchange = None;
        self.drive.answer(Answer::Outcome(outcome));
    }

    /// Whether `service` has something.
    pub fn is_waiting(&self) -> bool {
        self.service.is_some() && !self.is_served
    }

    /// Something to be done by whoever talks to the device, once for each. Then `served`.
    pub fn service(&mut self) -> Option<Service> {
        self.service.filter(|_| !core::mem::replace(&mut self.is_served, true))
    }

    /// It is done, and everything that had to come back is there. `ok`: whether the device agreed; `last`: the last unit.
    pub fn served(&mut self, ok: bool, last: Option<u8>) {
        self.is_served = false;
        // Those that never went anywhere.
        if self.service == Some(Service::Stop) {
            while let Some(Transfer { way, data, len }) = self.out.pop_front() {
                self.moved(way, data, len, End::Stopped(0));
            }
        }
        match self.service.take() {
            Some(Service::Stop) => self.settle(),
            Some(Service::Clear(_) | Service::Reset) => self.drive.answer(Answer::Done(ok)),
            // Not if it was for one that is over meanwhile.
            Some(Service::Probe) => {
                let quiet = QUIET_US * self.drive.patience();
                if let Some(exchange) = self.exchange.as_mut().filter(|e| self.now > e.probe) {
                    (exchange.silent, exchange.probe) = if ok { (0, self.now + quiet) } else { (exchange.silent + 1, self.now + AGAIN_US) };
                    if exchange.silent >= SILENT {
                        self.drive.be_patient();
                        self.service = Some(Service::Stop);
                    }
                }
            }
            Some(Service::Units) => self.drive.answer(Answer::Units(last)),
            Some(Service::Restart) | None => {}
        }
    }
}

const _: () = assert!(BLOCK <= PAGE && STATUS <= PAGE);
