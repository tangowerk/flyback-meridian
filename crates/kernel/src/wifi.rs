//! The network without a cable: the Pi's Wi-Fi chip (CYW43455) at the older SD controller, pins 34 to 39. Off until somebody wants it, and nothing is touched
//! before that.
//!
//! What is said to the chip is in crates/wifi. Here are its bus, its files on the card, and its place in the network. The processor copies all data, a few blocks
//! in a turn: this controller can't reach the memory, so there is nothing to stop but the chip's power.

use crate::card::{Shelf, User};
use crate::eth::{self, Ethernet};
use crate::{PERIPHERALS, mailbox, println, rest, time};
use alloc::{boxed::Box, format, rc::Rc, vec::Vec};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use core::{cell::RefCell, future::Future, pin::Pin, task::{Context, Poll, Waker}};
use flyback_home::{Fault as Gone, Tune, Wave, places::WIFI_FILES};
use smoltcp::{phy::{self, Device, DeviceCapabilities}, time::Instant};
use flyback_wifi::{Answer, Data, Desk, Error, Fault, Files, Known, Lock, News, Order, Slot, Wish};

/// On the firmware's GPIO expander.
const POWER: u32 = 128 + 1;
/// Of each of its files. The firmware has 0.6 MB.
const MOST: usize = 1 << 20;
/// For the chip, of each turn of the main loop.
const BUDGET_US: u64 = 300;

const GPIO: usize = PERIPHERALS + 0x20_0000;
const FUNCTION_3: *mut u32 = (GPIO + 0x0C) as _;
const PULL_2: *mut u32 = (GPIO + 0xEC) as _;
/// In `FUNCTION_3`: the pins 34 to 39, and alternate function 3 for each.
const PINS: u32 = 0o777777 << 12;

/// The chip has power.
static ON: AtomicBool = AtomicBool::new(false);
/// When this turn's time for it is over.
static END: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
enum State {
    #[default]
    Off,
    /// Its files, as far as they are here.
    Reads(Vec<Vec<u8>>),
    /// Something without which it can't work. Another try when it is switched on again.
    Lacks,
    On(Pin<Box<dyn Future<Output = ()>>>),
    /// It doesn't work, and is tried again then.
    Failed(u64),
}

/// After a fault.
const AGAIN_US: u64 = 30_000_000;

#[derive(Default)]
pub struct Wifi {
    state: State,
    pub desk: Rc<RefCell<Desk>>,
    /// What went wrong will go wrong again.
    is_hopeless: bool,
    /// Each time it may be another network.
    joins: u32,
    way: Way,
    /// Of the chip.
    mac: [u8; 6],
    #[cfg(feature = "test-keys")]
    trial: Trial,
}

/// Into the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    None,
    /// Megabits in a second, and whether both sides may speak at once.
    Cable(u32, bool),
    /// The network that was joined as this one.
    Air(u32),
}

impl Wifi {
    /// Call in every turn of the main loop. `shares`: Bluetooth is on, too.
    #[inline(never)]
    pub fn poll(&mut self, wanted: bool, shares: bool, shelf: &mut Shelf, wifi: &mut flyback_home::Wifi) {
        match &mut self.state {
            State::Off if !wanted => return,
            State::Off if !cfg!(feature = "qemu-card") => {
                self.state = State::Reads(Vec::from([Vec::new()]));
                wifi.state = "starts".into();
            }
            // There the card is at this controller.
            State::Off => {
                (self.state, wifi.state) = (State::Lacks, "needs a Pi".into());
            }
            _ if !wanted => {
                self.end();
                self.state = State::Off;
                *wifi = flyback_home::Wifi { kept: core::mem::take(&mut wifi.kept), known: wifi.known, changed: wifi.changed, ..Default::default() };
                println!("wifi: off");
            }
            State::Reads(files) => match read(files, shelf) {
                Poll::Pending => {}
                Poll::Ready(Err(path)) => {
                    println!("wifi: no {path} on the card");
                    wifi.state = format!("needs a file from the maker of the radio's chip: {path}, see help wifi");
                    self.state = State::Lacks;
                }
                Poll::Ready(Ok(())) if mailbox::is_busy() => {}
                Poll::Ready(Ok(())) => {
                    let mut files = core::mem::take(files).into_iter();
                    let mut next = || files.next().unwrap_or_default();
                    let files = Files { firmware: next(), board: next(), countries: next() };
                    ON.store(true, Relaxed);
                    self.state = State::On(flyback_wifi::run(Box::new(Line::new()), files, self.desk.clone()));
                }
            },
            // Somebody wants it once more.
            State::Lacks | State::Failed(_) if wifi.state.is_empty() => self.state = State::Off,
            State::Lacks => {}
            State::Failed(until) => {
                if time::micros() > *until {
                    self.state = State::Off;
                }
            }
            State::On(flow) => {
                if let Some(tune) = wifi.tune.take() {
                    self.desk.borrow_mut().wish = Some(match tune {
                        Tune::Look => Wish::Scan,
                        Tune::Join(to) => Wish::Join(Known { name: to.name, password: to.password }),
                        Tune::Leave => Wish::Leave,
                    });
                }
                // With a list of a few lines nobody notices the comparison.
                let mut desk = self.desk.borrow_mut();
                desk.shares = shares;
                if desk.known.len() != wifi.kept.len() || desk.known.iter().zip(&wifi.kept).any(|(a, b)| a.name != b.name || a.password != b.password) {
                    desk.known = wifi.kept.iter().map(|k| Known { name: k.name.clone(), password: k.password.clone() }).collect();
                }
                drop(desk);
                let begin = time::micros();
                END.store(begin + BUDGET_US, Relaxed);
                let is_over = flow.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_ready();
                #[cfg(feature = "test-keys")]
                LONGEST.fetch_max(time::micros() - begin, Relaxed);
                loop {
                    let news = self.desk.borrow_mut().take_news();
                    let Some(news) = news else { break };
                    self.hear(news, wifi);
                }
                #[cfg(feature = "test-keys")]
                self.try_out();
                if is_over {
                    self.end();
                    self.state = if self.is_hopeless { State::Lacks } else { State::Failed(time::micros() + AGAIN_US) };
                }
            }
        }
    }

    /// For tests, as nobody else's network is to be needed: `h`, the channel, how long the name is, the name and a password: is a network itself. `a` and a number: so
    /// many seconds as if the cable was pulled out. `f`, a number and an address: sends as much as it can for so many seconds to that one.
    #[cfg(feature = "test-keys")]
    pub fn pretend(&mut self, data: &[u8]) -> bool {
        let now = time::micros();
        match data.strip_prefix(b"LB-WIFI") {
            Some([b'h', channel, len, rest @ ..]) if let Some((name, password)) = rest.split_at_checked(*len as usize) => {
                let text = |b: &[u8]| alloc::string::String::from_utf8_lossy(b).into_owned();
                self.trial.hosts = true;
                self.desk.borrow_mut().wish = Some(Wish::Host(Known { name: text(name), password: text(password) }, *channel));
            }
            Some([b'a', seconds]) => self.trial.alone = now + u64::from(*seconds) * 1_000_000,
            Some([b'f', seconds, to @ ..]) if let Some(to) = to.first_chunk() => self.trial.flood = (now + u64::from(*seconds) * 1_000_000, *to),
            _ => return false,
        }
        true
    }

    #[cfg(feature = "test-keys")]
    fn try_out(&mut self) {
        let (now, mut desk) = (time::micros(), self.desk.borrow_mut());
        if self.trial.hosts {
            while let Some(frame) = desk.take() {
                if let Some(back) = flyback_wifi::router::reply(self.mac, &frame) {
                    desk.send(back);
                }
            }
        }
        if now < self.trial.flood.0 {
            while desk.has_room() {
                let mut frame = alloc::vec![0x55; 1514];
                frame[..6].copy_from_slice(&self.trial.flood.1);
                frame[6..12].copy_from_slice(&self.mac);
                // A kind for experiments.
                frame[12..14].copy_from_slice(&[0x88, 0xB5]);
                desk.send(frame);
            }
        }
        if now > self.trial.told + 1_000_000 {
            self.trial.told = now;
            let count = core::mem::take(&mut desk.count);
            let longest = LONGEST.swap(0, Relaxed);
            if count[0] + count[1] > 20_000 || longest > 1000 {
                println!("wifi: in this second {} KB came, {} KB went, lost {:?}, longest turn {longest} us", count[0] / 1000, count[1] / 1000, desk.lost);
            }
        }
    }

    /// The cable goes first. Some: another way from now on, with our address on it.
    pub fn turns(&mut self, cable: Option<(u32, bool)>, mac: [u8; 6]) -> Option<(Way, [u8; 6])> {
        #[cfg(feature = "test-keys")]
        let cable = cable.filter(|_| time::micros() > self.trial.alone);
        self.desk.borrow_mut().cable = cable.is_some();
        let way = match cable {
            Some((mbit, both)) => Way::Cable(mbit, both),
            None if self.desk.borrow().is_up() && !self.hosts() => Way::Air(self.joins),
            None => Way::None,
        };
        if way == self.way {
            return None;
        }
        self.way = way;
        Some((way, if matches!(way, Way::Air(_)) { self.mac } else { mac }))
    }

    /// Only in a test.
    fn hosts(&self) -> bool {
        #[cfg(feature = "test-keys")]
        return self.trial.hosts;
        #[cfg(not(feature = "test-keys"))]
        false
    }

    /// The network's device, whichever way it is.
    pub fn ways<'a>(&'a self, eth: &'a mut Ethernet) -> Ways<'a> {
        let by_air = matches!(self.way, Way::Air(_));
        if !by_air && !self.hosts() {
            // Who is in a network gets what is for all there.
            self.desk.borrow_mut().drop_frames();
        }
        Ways { eth, desk: by_air.then_some(&*self.desk) }
    }

    fn end(&mut self) {
        self.state = State::Off;
        stop();
        // Nothing of it is of use any more, and its frames belong to a network that we have left.
        *self.desk.borrow_mut() = Desk::default();
    }

    /// Names of networks never go to the log.
    fn hear(&mut self, news: News, wifi: &mut flyback_home::Wifi) {
        match news {
            News::Step(what) => println!("wifi: {} ms: {what}", time::micros() / 1000),
            News::Ready(about) => {
                let m = about.mac;
                self.mac = m;
                println!("wifi: ready, {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, WPA2 {}", m[0], m[1], m[2], m[3], m[4], m[5], if about.has_keys { "by itself" } else { "isn't in this firmware" });
                println!("wifi: {}", about.version);
                (wifi.state, wifi.works) = ("is on".into(), true);
            }
            News::Failed(why) => {
                println!("wifi: {why}");
                self.is_hopeless = matches!(why, Error::Chip(..) | Error::File(_));
                (wifi.state, wifi.works, wifi.inside) = (format!("doesn't work: {why}"), false, None);
            }
            News::Scanned => {
                let desk = self.desk.borrow();
                println!("wifi: {} networks around, {} of them with WPA2", desk.found.len(), desk.found.iter().filter(|f| f.lock == Lock::Wpa2).count());
                wifi.near = desk.found.iter().map(|f| Wave { name: f.name.clone(), strength: f.strength, channel: f.channel, lock: word(f.lock), needs_password: f.lock != Lock::Open, is_ours: f.lock.is_ours() }).collect();
                wifi.looked = true;
            }
            News::Joined(name) => {
                println!("wifi: in a network");
                (wifi.inside, wifi.done) = (Some(name), true);
                self.joins += 1;
            }
            News::Left => {
                println!("wifi: out of the network");
                wifi.inside = None;
            }
            News::NotJoined(name, why) => {
                println!("wifi: not in a network: {why}");
                wifi.why = Some((name, why.into()));
            }
        }
    }
}

#[cfg(feature = "test-keys")]
#[derive(Default)]
struct Trial {
    hosts: bool,
    /// Until then.
    alone: u64,
    flood: (u64, [u8; 6]),
    told: u64,
}

pub struct Ways<'a> {
    eth: &'a mut Ethernet,
    /// Some: without the cable.
    desk: Option<&'a RefCell<Desk>>,
}

impl Device for Ways<'_> {
    type RxToken<'a> = Came<'a> where Self: 'a;
    type TxToken<'a> = Goes<'a> where Self: 'a;

    fn receive(&mut self, now: Instant) -> Option<(Came<'_>, Goes<'_>)> {
        match self.desk {
            Some(desk) => {
                let frame = desk.borrow_mut().take()?;
                Some((Came::Air(frame), Goes::Air(desk)))
            }
            None => self.eth.receive(now).map(|(rx, tx)| (Came::Cable(rx), Goes::Cable(tx))),
        }
    }

    fn transmit(&mut self, now: Instant) -> Option<Goes<'_>> {
        match self.desk {
            Some(desk) => desk.borrow().has_room().then_some(Goes::Air(desk)),
            None => self.eth.transmit(now).map(Goes::Cable),
        }
    }

    fn capabilities(&self) -> DeviceCapabilities {
        self.eth.capabilities()
    }
}

pub enum Came<'a> {
    Cable(eth::RxToken<'a>),
    Air(Vec<u8>),
}

impl phy::RxToken for Came<'_> {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        match self {
            Self::Cable(token) => token.consume(f),
            Self::Air(frame) => f(&frame),
        }
    }
}

pub enum Goes<'a> {
    Cable(eth::TxToken<'a>),
    Air(&'a RefCell<Desk>),
}

impl phy::TxToken for Goes<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        match self {
            Self::Cable(token) => token.consume(len, f),
            Self::Air(desk) => {
                let mut frame = alloc::vec![0; len];
                let result = f(&mut frame);
                desk.borrow_mut().send(frame);
                result
            }
        }
    }
}

fn word(lock: Lock) -> &'static str {
    match lock {
        Lock::Open => "open",
        Lock::Old => "too old",
        Lock::Wpa2 => "WPA2",
        Lock::Wpa3 => "only WPA3",
        Lock::Company => "with accounts",
    }
}

/// The longest time in one turn, for tests.
#[cfg(feature = "test-keys")]
pub static LONGEST: AtomicU64 = AtomicU64::new(0);

/// The next piece of the last one. Ready: all are there, or which one isn't.
fn read(files: &mut Vec<Vec<u8>>, shelf: &mut Shelf) -> Poll<Result<(), &'static str>> {
    let at = files.len() - 1;
    let Some(path) = WIFI_FILES.get(at) else { return Poll::Ready(Ok(())) };
    let mut piece = [0; 4096];
    if core::task::ready!(shelf.system()).is_err() {
        return Poll::Ready(Err(path));
    }
    let file = &mut files[at];
    match core::task::ready!(shelf.at(User::Wifi, path, |t, path| t.read(path, file.len() as u64, &mut piece))) {
        Ok(n) if file.len() + n <= MOST => {
            file.extend_from_slice(&piece[..n]);
            if n < piece.len() {
                files.push(Vec::new());
            }
            Poll::Pending
        }
        Ok(_) => Poll::Ready(Err(path)),
        Err(why) => {
            if !matches!(why, Gone::NotFound) {
                println!("wifi: {path}: {why}");
            }
            Poll::Ready(Err(path))
        }
    }
}

/// Takes the chip's power, so that another kernel finds everything as after power on.
pub fn stop() {
    if ON.swap(false, Relaxed) {
        power(false);
        write(CLOCK, 0);
        // SAFETY: registers of the pins 34 to 39, which nothing else uses: inputs again.
        unsafe { write_volatile(FUNCTION_3, read_volatile(FUNCTION_3) & !PINS) };
    }
}

fn power(on: bool) {
    if let Err(why) = mailbox::set_line(POWER, on) {
        println!("wifi: no power: {why:?}");
    }
}

// The controller: that of the SD card (sd.rs) in an older make. It only takes 32 bit accesses.
const BASE: usize = PERIPHERALS + 0x30_0000;
const BLOCK_SIZE_COUNT: usize = 0x04;
const ARGUMENT: usize = 0x08;
const COMMAND: usize = 0x0C;
const RESPONSE: usize = 0x10;
const DATA: usize = 0x20;
const PRESENT: usize = 0x24;
const HOST_CONTROL: usize = 0x28;
const CLOCK: usize = 0x2C;
const INTERRUPT: usize = 0x30;
const INTERRUPT_ENABLE: usize = 0x34;
const SIGNAL_ENABLE: usize = 0x38;

const COMMAND_BUSY: u32 = 1;
const DATA_BUSY: u32 = 1 << 1;
const COMMAND_DONE: u32 = 1;
const TRANSFER_DONE: u32 = 1 << 1;
const CAN_WRITE: u32 = 1 << 4;
const CAN_READ: u32 = 1 << 5;
const CARD_CALLS: u32 = 1 << 8;
const ERRORS: u32 = 0xFFFF << 16;
/// Of them: no answer at all.
const NO_ANSWER: u32 = 1 << 16;
const FOUR_LINES: u32 = 1 << 1;
const RESET_ALL: u32 = 1 << 24;
const RESET_LINES: u32 = 3 << 25;
const EMMC_CLOCK: u32 = 1;
/// So long a command may take, with all its data.
const PATIENCE_US: u64 = 50_000;

fn read_register(register: usize) -> u32 {
    // SAFETY: a register of the controller, which nothing else uses.
    unsafe { read_volatile((BASE + register) as *const u32) }
}

fn write(register: usize, value: u32) {
    // SAFETY: as above; it never touches memory.
    unsafe { write_volatile((BASE + register) as *mut u32, value) }
}

struct Line {
    /// Of the bus, for the pause that this controller needs between two writes: it may lose the second one.
    hz: u32,
    /// Until then the clock has to be steady.
    steady: bool,
    order: Option<Order>,
    is_sent: bool,
    began: u64,
    answer: Option<u32>,
    /// Blocks that have gone or come.
    done: usize,
}

impl Line {
    fn new() -> Self {
        // SAFETY: registers of the pins 34 to 39, which nothing else uses.
        unsafe {
            // Alternate function 3: clock, command, four data lines. Pull-ups on all but the clock.
            write_volatile(FUNCTION_3, read_volatile(FUNCTION_3) | PINS);
            write_volatile(PULL_2, read_volatile(PULL_2) & !0xFFF0 | 0x5540);
        }
        write(CLOCK, RESET_ALL);
        // Some clocks: nobody has to wait for that.
        let end = time::micros() + 100;
        while read_register(CLOCK) & RESET_ALL != 0 && time::micros() < end {}
        Self { hz: 400_000, steady: false, order: None, is_sent: false, began: 0, answer: None, done: 0 }
    }

    fn write(&self, register: usize, value: u32) {
        write(register, value);
        if self.hz <= 400_000 {
            time::sleep(10);
        }
    }

    fn send(&self, order: &Order) {
        const CHECKED: u32 = 1 << 19 | 1 << 20;
        const HAS_DATA: u32 = 1 << 21;
        let (mut command, mut mode) = (u32::from(order.index) << 24, 0);
        command |= match order.answer {
            Answer::None => 0,
            // That of command 5 has neither a checksum nor its number in it.
            Answer::Plain => 2 << 16,
            Answer::Checked => 2 << 16 | CHECKED,
            Answer::Busy => 3 << 16 | CHECKED,
        };
        if let Some(d) = order.data {
            self.write(BLOCK_SIZE_COUNT, u32::from(d.count) << 16 | u32::from(d.size));
            // Counts blocks; more than one; towards us.
            mode = 1 << 1 | u32::from(d.count > 1) << 5 | u32::from(!d.writes) << 4;
            command |= HAS_DATA;
        }
        // All but the card's call, which the chip takes back itself.
        self.write(INTERRUPT, !CARD_CALLS);
        self.write(ARGUMENT, order.argument);
        self.write(COMMAND, command | mode);
    }

    /// Lets the lines start over, without waiting for it: that is done long before the next command.
    fn fail(&mut self, fault: Fault) -> Poll<Result<u32, Fault>> {
        self.order = None;
        self.write(CLOCK, read_register(CLOCK) | RESET_LINES);
        self.write(INTERRUPT, !CARD_CALLS);
        Poll::Ready(Err(fault))
    }

    /// One block, if its time has come.
    fn block(&mut self, order: Data, data: &mut [u8], status: u32) -> bool {
        let bit = if order.writes { CAN_WRITE } else { CAN_READ };
        if status & bit == 0 {
            return false;
        }
        write(INTERRUPT, bit);
        let size = usize::from(order.size);
        let Some(block) = data.get_mut(self.done * size..).and_then(|d| d.get_mut(..size)) else { return false };
        for word in block.as_chunks_mut().0 {
            if order.writes {
                write(DATA, u32::from_le_bytes(*word));
            } else {
                *word = read_register(DATA).to_le_bytes();
            }
        }
        self.done += 1;
        true
    }
}

impl Slot for Line {
    fn now(&self) -> u64 {
        time::micros()
    }

    fn power(&mut self, on: bool) {
        power(on);
    }

    fn speed(&mut self, hz: u32, wide: bool) {
        // The firmware's answer takes some 10 us, and this happens twice.
        let base = match mailbox::property(mailbox::CLOCK_RATE, [EMMC_CLOCK, 0]) {
            Ok([_, base]) if base >= 50_000_000 => base,
            // A lower one that isn't true would make the clock too fast.
            _ => 250_000_000,
        };
        let divider = base.div_ceil(2 * hz).min(1023);
        let value = 0xE << 16 | (divider & 0xFF) << 8 | (divider >> 8) << 6 | 1;
        println!("wifi: base clock {base}, divider {divider}");
        self.hz = hz.min(self.hz);
        self.write(SIGNAL_ENABLE, 0);
        self.write(INTERRUPT_ENABLE, !0);
        // 3.3 V, on.
        self.write(HOST_CONTROL, 0x0F << 8 | if wide { FOUR_LINES } else { 0 });
        self.write(CLOCK, value & !1);
        self.write(CLOCK, value);
        self.hz = hz;
        self.steady = false;
    }

    fn begin(&mut self, order: &Order) {
        (self.order, self.is_sent, self.began, self.answer, self.done) = (Some(*order), false, time::micros(), None, 0);
    }

    fn step(&mut self, data: &mut [u8]) -> Poll<Result<u32, Fault>> {
        let Some(order) = self.order else { return Poll::Ready(Err(Fault::Stuck)) };
        let is_late = time::micros() > self.began + PATIENCE_US;
        if is_late {
            #[cfg(feature = "test-keys")]
            println!("wifi: {} {:08x} hangs: status {:08x}, present {:08x}, clock {:08x}, {} blocks", order.index, order.argument, read_register(INTERRUPT), read_register(PRESENT), read_register(CLOCK), self.done);
            return self.fail(Fault::Stuck);
        }
        if !self.steady {
            let clock = read_register(CLOCK);
            if clock & 2 == 0 {
                return Poll::Pending;
            }
            self.write(CLOCK, clock | 4);
            self.steady = true;
            // The chip counts some clocks before the first command.
            time::sleep(200);
        }
        if !self.is_sent {
            if read_register(CLOCK) & RESET_LINES != 0 || read_register(PRESENT) & (COMMAND_BUSY | DATA_BUSY) != 0 {
                return Poll::Pending;
            }
            self.send(&order);
            self.is_sent = true;
            return Poll::Pending;
        }
        let status = read_register(INTERRUPT);
        if status & ERRORS != 0 {
            #[cfg(feature = "test-keys")]
            println!("wifi: {} {:08x}: status {status:08x}", order.index, order.argument);
            return self.fail(if status & ERRORS == NO_ANSWER { Fault::Silent } else { Fault::Damaged });
        }
        if self.answer.is_none() {
            if status & COMMAND_DONE == 0 {
                return Poll::Pending;
            }
            self.write(INTERRUPT, COMMAND_DONE);
            self.answer = Some(read_register(RESPONSE));
        }
        let answer = self.answer.unwrap_or(0);
        let is_over = match order.data {
            Some(d) if self.done < usize::from(d.count) => {
                self.block(d, data, status);
                return Poll::Pending;
            }
            None if order.answer != Answer::Busy => true,
            _ => status & TRANSFER_DONE != 0,
        };
        if !is_over {
            return Poll::Pending;
        }
        self.write(INTERRUPT, TRANSFER_DONE);
        self.order = None;
        Poll::Ready(Ok(answer))
    }

    fn calls(&self) -> bool {
        let calls = read_register(INTERRUPT) & CARD_CALLS != 0;
        if calls {
            // The mark stays, also when the chip has long been heard. Only so the next look is a new one.
            write(INTERRUPT_ENABLE, !CARD_CALLS);
            read_register(INTERRUPT_ENABLE);
            write(INTERRUPT_ENABLE, !0);
        }
        calls
    }

    fn has_time(&self) -> bool {
        rest::not_for(rest::STEP_US);
        time::micros() < END.load(Relaxed)
    }
}
