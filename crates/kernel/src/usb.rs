//! Remotes, keyboards, game controllers and storage at the Pi's USB sockets.
//!
//! All four sockets hang on a hub inside the USB controller; others may follow. Everything here runs in small steps from the
//! main loop, so plugging something in doesn't disturb picture and sound, nor who is playing: whatever is waited for, the
//! reports of the others are taken meanwhile (see `Listener`).
//!
//! A device of USB 3 in a blue socket has a port of the controller for itself. One of USB 2 comes through the hub there, and so does everything
//! behind a hub of USB 3: that has one of USB 2 in it, too, and only that one is used.

use crate::xhci::{BUFFER, Endpoint, Error, FULL, HIGH, Listener, PIPES, Place, ROOTS, SLOTS, SUPER, Slot, Transfer, Xhci};
use crate::{osd::Keys, pcie, println, sticks::Sticks, time};
use crate::global::Global;
use alloc::{boxed::Box, string::String};
use core::{fmt, future::Future, pin::Pin, sync::atomic::{AtomicBool, Ordering::Relaxed}, task::{Context, Waker}};
use flyback_storage::{Buffer, End, Hands, Line, MOST_FAST, PAGE, Passport, Plugged, Service, Way, pages, share};
use flyback_usb::{BOOT_MOUSE, Buttons, CLEAR, Decoder, GREASEWEAZLE, Interface, Kind, Message, Moved, Path, Protocol, Reader, SERIAL, STORAGE, Serial, Swap, Who, bulk, has_interface, interfaces, is_boot_keyboard, is_mouse, link, milliamperes};

const DEVICE: u8 = 1;
const CONFIGURATION: u8 = 2;
const REPORT: u8 = 0x22;
const STRING: u8 = 3;
const ENGLISH: u16 = 0x0409;
/// A device's class: its maker's own.
const OWN_CLASS: u8 = 255;
const HUB_CLASS: u8 = 9;
const HUB_DESCRIPTOR: u8 = 0x29;

const GET_DESCRIPTOR: [u8; 2] = [0x80, 6];
const GET_STATUS: [u8; 2] = [0x80, 0];
const SET_CONFIGURATION: [u8; 2] = [0, 9];
const SET_INTERFACE: [u8; 2] = [1, 11];
/// Value 0x100: the first report that it sends.
const HID_GET_REPORT: [u8; 2] = [0xA1, 1];
const HID_GET_DESCRIPTOR: [u8; 2] = [0x81, 6];
/// Value 0 is the boot protocol.
const HID_SET_PROTOCOL: [u8; 2] = [0x21, 11];
/// Some copies of the Xbox 360's controller only start after this question (Linux, xpad.c).
const XBOX_360_ASK: [u8; 2] = [0xC1, 1];
const CLEAR_ENDPOINT: [u8; 2] = [2, 1];
/// Of the storage class: everything anew, and the number of the last unit.
const STORAGE_RESET: [u8; 2] = [0x21, 0xFF];
const STORAGE_UNITS: [u8; 2] = [0xA1, 0xFE];
/// The speed of a serial line, and the rest of what belongs to it: 8 bits, one to stop.
const SET_LINE: [u8; 2] = [0x21, 0x20];
const HUB_GET_DESCRIPTOR: [u8; 2] = [0xA0, 6];
const PORT_GET_STATUS: [u8; 2] = [0xA3, 0];
const PORT_SET: [u8; 2] = [0x23, 3];
const PORT_CLEAR: [u8; 2] = [0x23, 1];

// Features of a port, and their bits in its status
/// About the part of a fast hub that speaks to slow devices (USB 2.0, 11.24.2): what is left of a request, and all of it.
const CLEAR_TRANSLATOR_BUFFER: [u8; 2] = [0x23, 8];
const RESET_TRANSLATOR: [u8; 2] = [0x23, 9];
const ENABLE: u16 = 1;
const RESET: u16 = 4;
const POWER: u16 = 8;
const CONNECTED: u32 = 1;
const ENABLED: u32 = 1 << 1;
const LOW_SPEED: u32 = 1 << 9;
const HIGH_SPEED: u32 = 1 << 10;
/// The bits that say "changed"; each is cleared by the feature with its number.
const CHANGES: core::ops::Range<u16> = 16..21;

/// Hubs at once: the Pi's own and two more.
const HUBS: usize = 3;
const PORTS: usize = 7;
/// How often the hubs are asked what is plugged in.
const LOOK_US: u64 = 200_000;
/// A plug may still be moving for so long.
const PLUG_US: u64 = 100_000;
/// So long at most for the first question to a new disk that the start waits for.
const ASKS_US: u64 = 20_000;
const TRIES: u8 = 3;
/// A device that didn't answer so often is asked again after this time, then after twice as long, and so on, five times.
const AGAIN_US: u64 = 2_000_000;
/// Whatever worked so long has all its attempts again.
const STEADY_US: u64 = 60_000_000;
/// What worked for so long gets all tries again.
const PROVEN_US: u64 = 10_000_000;
/// Interfaces of one device.
const INTERFACES: usize = 4;

struct Controller {
    /// Of the endpoint that it sends from.
    index: usize,
    reader: Reader,
    who: Who,
    /// Its number, once there is a place for it.
    player: Option<usize>,
    /// Reports in the log so far.
    logged: u8,
}

/// Storage: a stick, a disk, a card reader.
struct Stick {
    slot: Slot,
    interface: u8,
    /// Of the endpoints in and out, as the controller numbers them.
    input: usize,
    output: usize,
    passport: Passport,
    line: Line,
}

impl Stick {
    fn index(&self, way: Way) -> usize {
        if way == Way::In { self.input } else { self.output }
    }
}

/// Bytes of one transfer on a serial line, and how many of them wait for what the device says: together an eighth of a second of a disk.
const PIECE: usize = 4 * PAGE;
const PIECES: usize = 4;

/// A device that only carries bytes (`Serial`).
struct Wire {
    slot: Slot,
    interface: u8,
    input: usize,
    output: usize,
    /// Transfers that wait for it. They stay when the line is closed: taking them back would need a request that this device doesn't know.
    asked: usize,
}

struct Device {
    slot: u8,
    /// Vendor and product
    id: (u16, u16),
    /// What it calls itself, once somebody asked.
    name: String,
    /// One of its interfaces is a keyboard.
    types: bool,
    /// Whether two of its keys have each other's names.
    swap: Swap,
    /// The key sources by the endpoint they send from.
    keys: [Option<(usize, Decoder)>; INTERFACES],
    controllers: [Option<Controller>; 2],
    stick: Option<Stick>,
    wire: Option<Wire>,
    /// Reports without a key: mostly the mouse moving.
    others: u32,
    /// Reports that weren't understood.
    unknown: u32,
    /// It no longer answers: gone, or it needs a new start.
    stopped: bool,
}

/// The devices in use, and where their reports go.
struct Devices<'k> {
    keys: &'k Keys,
    sticks: &'k Sticks,
    serial: &'k Serial,
    list: [Option<Device>; SLOTS],
}

impl Devices<'_> {
    fn get(&mut self, slot: u8) -> Option<&mut Device> {
        self.list.iter_mut().flatten().find(|d| d.slot == slot)
    }

    fn add(&mut self, mut device: Device) {
        for controller in device.controllers.iter_mut().flatten() {
            // Many adapters say that they have two with only one plugged in: the others get their place with their first button.
            if controller.who.number == 0 {
                controller.player = self.keys.plug_pad(controller.who);
                name_pad(self.keys, controller.player, &device.name);
            }
            println!("usb: slot {}: controller, player {:?}", device.slot, controller.player);
        }
        // There are as many places as slots.
        if let Some(free) = self.list.iter_mut().find(|d| d.is_none()) {
            *free = Some(device);
        }
        self.name();
    }

    /// Lets go of all that a device held, if it was in use.
    fn remove(&mut self, slot: u8) {
        let Some(mut device) = self.list.iter_mut().find_map(|d| d.take_if(|d| d.slot == slot)) else { return };
        if let Some(stick) = &mut device.stick {
            self.sticks.part_with(&mut stick.line.drive, slot, stick.passport.clone(), device.stopped, time::micros());
        }
        if device.wire.is_some() {
            self.serial.unplug();
        }
        for (_, mut decoder) in device.keys.into_iter().flatten() {
            decoder.release(|key, down| self.keys.push_of(device.swap, key, down));
        }
        for player in device.controllers.into_iter().flatten().filter_map(|c| c.player) {
            self.keys.unplug_pad(player);
        }
        println!("usb: slot {slot}: {} gone, {} reports without a key, {} unknown", Id(device.id), device.others, device.unknown);
        self.name();
    }

    /// Keys that were down before anybody listened.
    fn held(&mut self, slot: u8, index: usize, data: &[u8]) {
        let keys = self.keys;
        let Some(device) = self.get(slot) else { return };
        let swap = device.swap;
        for (_, decoder) in device.keys.iter_mut().flatten().filter(|k| k.0 == index) {
            decoder.held(data, |key, down| {
                if down {
                    println!("usb: slot {slot}: {key} was held already");
                }
                keys.push_of(swap, key, down);
            });
        }
    }

    /// The diagnostics name the first device with keys.
    fn name(&self) {
        let types = self.list.iter().flatten().any(|d| d.types);
        self.keys.set_device(self.list.iter().flatten().find(|d| d.keys.iter().any(Option::is_some)).map(|d| d.id), types);
    }
}

fn name_pad(keys: &Keys, player: Option<usize>, name: &str) {
    if let Some(player) = player {
        keys.name_pad(player, link(name), name);
    }
}

impl Listener for Devices<'_> {
    fn report(&mut self, slot: u8, index: usize, data: Result<&[u8], Error>) {
        let keys = self.keys;
        let Some(device) = self.get(slot) else { return };
        let data = match data {
            Ok(data) => data,
            Err(e) => {
                println!("usb: slot {slot}: endpoint {} {} stopped: {e:?}", index / 2, if index % 2 == 1 { "in" } else { "out" });
                // Without its light a controller still plays.
                device.stopped |= index % 2 == 1;
                return;
            }
        };
        for (_, decoder) in device.keys.iter_mut().flatten().filter(|k| k.0 == index) {
            let mut changes = 0;
            let known = decoder.report(data, |key, down| {
                changes += 1;
                keys.push_of(device.swap, key, down);
            });
            if let Some(m) = known.filter(|m| *m != Moved::default()) {
                keys.move_mouse(m.x, m.y, m.wheel);
            }
            if known.is_none() && !data.is_empty() {
                device.unknown += 1;
                // Some never stop sending, and the log has room for more useful things.
                if device.unknown <= 8 {
                    println!("usb: slot {slot}: unknown report {}", Hex(data));
                }
            }
            device.others += (changes == 0) as u32;
        }
        for controller in device.controllers.iter_mut().flatten().filter(|c| c.index == index) {
            let state = controller.reader.report(data);
            // The first ones, to see on a controller that doesn't work what it sends.
            if controller.logged < 4 {
                controller.logged += 1;
                println!("usb: slot {slot}: controller sent {}{}", Hex(data), if state.is_some() { "" } else { ", not its state" });
            }
            let Some(state) = state else { continue };
            // A place may have become free, for whoever wants to play: most of them send all the time.
            if controller.player.is_none() && state.buttons != Buttons::NONE {
                controller.player = keys.plug_pad(controller.who);
                name_pad(keys, controller.player, &device.name);
                if let Some(player) = controller.player {
                    println!("usb: slot {slot}: controller, player {player}");
                }
            }
            if let Some(player) = controller.player {
                keys.update_pad(player, state);
            }
        }
    }

    fn message(&mut self, slot: u8) -> Option<Message> {
        self.get(slot)?.controllers.iter_mut().flatten().find_map(|c| c.reader.message(c.player, time::micros()))
    }

    fn transfer(&mut self) -> Option<Transfer> {
        for d in self.list.iter_mut().flatten().filter(|d| !d.stopped) {
            let Some(wire) = &mut d.wire else { continue };
            if wire.asked < PIECES && self.serial.has_room(PIECE * (wire.asked + 1)) {
                wire.asked += 1;
                return Some(Transfer { slot: d.slot, index: wire.input, data: pages(PIECE), len: PIECE });
            }
            if let Some(bytes) = self.serial.next(PIECE) {
                let mut data = pages(bytes.len());
                data.iter_mut().zip(bytes.chunks(PAGE)).for_each(|(page, some)| page.0[..some.len()].copy_from_slice(some));
                return Some(Transfer { slot: d.slot, index: wire.output, data, len: bytes.len() });
            }
        }
        share(self.list.iter_mut().flatten().filter(|d| !d.stopped).filter_map(|d| d.stick.as_mut()).map(|s| &mut s.line), time::micros());
        self.list.iter_mut().flatten().filter(|d| !d.stopped).find_map(|d| {
            let stick = d.stick.as_mut()?;
            let next = stick.line.next(time::micros());
            self.sticks.attend(&mut stick.line.drive, d.slot);
            next.map(|t| Transfer { slot: d.slot, index: stick.index(t.way), data: t.data, len: t.len })
        })
    }

    fn moved(&mut self, slot: u8, index: usize, data: Buffer, len: usize, end: End) {
        let serial = self.serial;
        if let Some(d) = self.get(slot).filter(|d| d.wire.is_some()) {
            if !matches!(end, End::Moved(_)) {
                // Pulled out, or broken. Whoever has the line hears it now, and nothing waits any more for a device that isn't asked again.
                (d.stopped, d.wire) = (true, None);
                return serial.unplug();
            }
            let Some(wire) = &mut d.wire else { return };
            if index == wire.output {
                return serial.sent();
            }
            wire.asked = wire.asked.saturating_sub(1);
            if let End::Moved(n) = end {
                data.iter().zip((0..n).step_by(PAGE)).for_each(|(page, from)| serial.came(&page.0[..(n - from).min(PAGE)]));
            }
            return;
        }
        if let Some(stick) = self.get(slot).and_then(|d| d.stick.as_mut()) {
            stick.line.moved(if index == stick.input { Way::In } else { Way::Out }, data, len, end);
        }
    }

    fn is_waiting(&self) -> bool {
        self.list.iter().flatten().any(|d| d.stick.as_ref().is_some_and(|s| s.line.is_waiting()) || d.wire.is_some() && self.serial.is_clearing())
    }

    fn hurries(&self, slot: u8) -> bool {
        self.serial.is_busy() || self.list.iter().flatten().any(|d| d.slot == slot && d.wire.is_none())
    }
}

/// What is plugged into a port.
#[derive(Clone, Copy)]
enum Child {
    /// By its slot.
    Device(u8),
    /// By its place in `Tree::hubs`.
    Hub(usize),
}

#[derive(Clone, Copy, Default)]
struct Port {
    child: Option<Child>,
    since: u64,
    /// When something was first seen there, behind a hub.
    seen: Option<u64>,
    /// How often the device there couldn't be used, since it was plugged in.
    failed: u8,
    /// It didn't answer, in contrast to one that nobody here knows how to use: worth another try, at this time.
    again: Option<u64>,
}

impl Port {
    fn fail(&mut self, silent: bool) {
        self.failed = self.failed.saturating_add(1);
        self.again = silent.then(|| time::micros() + (AGAIN_US << self.failed.saturating_sub(TRIES).min(4)));
    }

    /// Whether to leave the device there alone for now.
    fn rests(&self) -> bool {
        self.failed >= TRIES && self.again.is_none_or(|at| time::micros() < at)
    }
}

struct Hub {
    slot: Slot,
    /// The port of the controller that it is behind.
    root: u8,
    path: Path,
    ports: usize,
    state: [Port; PORTS],
    /// It no longer answers.
    stopped: bool,
}

struct Tree<'k> {
    usb: Xhci<Devices<'k>>,
    /// The ports of the controller itself.
    roots: [Root; ROOTS],
    /// The first is the Pi's own.
    hubs: [Option<Hub>; HUBS],
    /// The hub before the device that is being opened has a supply of its own, so the Pi has nothing to give.
    supplied: bool,
    /// Memory for each device, and the slot that uses it.
    places: [(Place, Option<u8>); SLOTS],
    /// How many disks there were with the last look.
    storages: usize,
}

#[derive(Clone, Copy, Default)]
struct Root {
    port: Port,
    /// Somebody is to try it with USB 2.
    disabled: bool,
}

/// All that the main loop has of it.
struct Host {
    keys: &'static Keys,
    sticks: &'static Sticks,
    serial: &'static Serial,
    /// `None`: it is being polled.
    run: Option<Pin<Box<dyn Future<Output = ()>>>>,
}

/// All that was plugged in at the start was looked at.
static SETTLED: AtomicBool = AtomicBool::new(false);
/// The start waits for the disk that Flyback was started from.
static WANTED: AtomicBool = AtomicBool::new(false);

/// From now on the disks come first, or not any more.
pub fn want_disk(wanted: bool) {
    WANTED.store(wanted, Relaxed);
}

/// Whether a key that is held since the start would be known by now.
pub fn is_settled() -> bool {
    SETTLED.load(Relaxed)
}

static HOST: Global<Option<Host>> = Global::new(None);

fn the_host() -> &'static mut Host {
    // SAFETY: only core 0 comes here, and nobody keeps the reference.
    unsafe { HOST.get() }.get_or_insert_with(|| {
        let (keys, sticks): (&'static Keys, &'static Sticks) = (Box::leak(Box::new(Keys::new())), Box::leak(Box::default()));
        let serial: &'static Serial = Box::leak(Box::default());
        #[cfg(feature = "usb-sim")]
        crate::usb_sim::begin(sticks);
        Host { keys, sticks, serial, run: Some(Box::pin(run(keys, sticks, serial))) }
    })
}

/// What comes from USB. It begins with the first `turn`.
pub fn host() -> (&'static Keys, &'static Sticks) {
    let host = the_host();
    (host.keys, host.sticks)
}

/// The line to the device with floppy drives.
pub fn serial() -> &'static Serial {
    the_host().serial
}

/// In every turn of the main loop, and by whoever waits for a disk.
pub fn turn() {
    let Some(mut run) = the_host().run.take() else { return };
    let _ = run.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    the_host().run = Some(run);
    #[cfg(feature = "usb-sim")]
    crate::usb_sim::poll(the_host().sticks, time::micros());
}

/// Never ends.
async fn run(keys: &Keys, sticks: &Sticks, serial: &Serial) {
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let since = time::micros();
        let Err(e) = serve(keys, sticks, serial, attempt < TRIES as u32).await;
        println!("usb: attempt {attempt}: {e:?}");
        SETTLED.store(true, Relaxed);
        pcie::stop();
        if time::micros() - since > STEADY_US {
            attempt = 1;
        }
        // A Pi without the controller, or one that broke: no reason to fill the log.
        time::pause(if attempt < TRIES as u32 { 2_000_000 } else { 60_000_000 }).await;
    }
}

/// `anew`: whether silence of all devices is a reason to end, for another start of the controller.
async fn serve(keys: &Keys, sticks: &Sticks, serial: &Serial, anew: bool) -> Result<core::convert::Infallible, Error> {
    let base = pcie::start().await.map_err(Error::Bridge)?;
    let mut usb = Xhci::start(base, Devices { keys, sticks, serial, list: [const { None }; SLOTS] }).await?;
    if pcie::HAS_HUB {
        time::until(2_000_000, || usb.connected()).await.ok_or(Error::Timeout("hub"))?;
    }
    let places = core::array::from_fn(|_| (usb.place(), None));
    let mut tree = Tree { usb, roots: [Root::default(); ROOTS], hubs: [const { None }; HUBS], supplied: false, places, storages: 0 };
    let result = tree.watch(anew).await;
    // Before anything is given back that the controller may write to.
    pcie::stop();
    // Whatever was held is let go; the next start finds the devices anew.
    for slot in 1..=SLOTS as u8 {
        tree.usb.listener.remove(slot);
        sticks.unplug(slot);
    }
    result
}

impl Tree<'_> {
    async fn watch(&mut self, anew: bool) -> Result<core::convert::Infallible, Error> {
        if pcie::HAS_HUB {
            let root = self.usb.connected().ok_or(Error::Timeout("hub"))?;
            self.look_root(root).await?;
            if !self.hubs[0].as_ref().is_some_and(|hub| hub.slot.speed == HIGH) {
                return Err(Error::Unsupported("the first hub", root as u32));
            }
        }
        let mut next_look = 0;
        let mut before = None;
        // The hub has just waited for its ports: what is there already needn't wait for the first look, too.
        let mut at_once = WANTED.load(Relaxed);
        loop {
            if !at_once {
                self.usb.rest(LOOK_US).await;
            }
            self.serve_sticks().await?;
            self.serve_wire().await?;
            if time::micros() < next_look {
                continue;
            }
            next_look = time::micros() + LOOK_US;
            self.usb.check()?;
            if anew && self.all_silent() {
                return Err(Error::Timeout("any device"));
            }
            // Hubs first: somebody may wait with a finger on a key, and what is at the controller itself is mostly storage.
            for h in 0..HUBS {
                match self.look_hub(h).await {
                    // Pulled out itself; its own port will say so.
                    Err(e @ (Error::Transfer(_) | Error::Timeout("device"))) if h > 0 || !pcie::HAS_HUB => {
                        println!("usb: hub {h} stopped: {e:?}");
                        if let Some(hub) = &mut self.hubs[h] {
                            hub.stopped = true;
                        }
                    }
                    result => result?,
                }
            }
            self.look_roots().await?;
            if core::mem::take(&mut at_once) {
                // Whoever is slow still has the time until the second look before it counts as nothing.
                continue;
            }
            // What is behind a hub comes a round later than the hub.
            let here = (self.usb.listener.list.iter().flatten().count(), self.hubs.iter().flatten().count());
            if before.replace(here) == Some(here) && !SETTLED.swap(true, Relaxed) {
                println!("usb: all known {} ms after the start", time::micros() / 1000);
            }
        }
    }

    /// What storage needs besides moving data.
    async fn serve_sticks(&mut self) -> Result<(), Error> {
        for i in 0..SLOTS {
            let Some(stick) = self.usb.listener.list[i].as_mut().and_then(|d| d.stick.as_mut()) else { continue };
            let Some(service) = stick.line.service() else { continue };
            let (mut slot, interface, ends) = (stick.slot, stick.interface as u16, [stick.output, stick.input]);
            let (mut ok, mut last, begun) = (true, None, time::micros());
            let usb = &mut self.usb;
            match service {
                Service::Units => {
                    let mut answer = [0];
                    if usb.try_control(&mut slot, setup(STORAGE_UNITS, 0, interface, 1), &mut answer).await? {
                        last = Some(answer[0]);
                    }
                }
                Service::Restart => println!("usb: slot {}: storage doesn't answer any more", slot.id),
                Service::Stop | Service::Clear(_) | Service::Reset => {
                    println!("usb: slot {}: storage: {service:?}", slot.id);
                    // First nothing moves any more, then the device is told.
                    let ends = ends.into_iter().filter(|e| !matches!(service, Service::Clear(way) if (way == Way::In) != (e % 2 == 1)));
                    for index in ends.clone() {
                        usb.renew(&slot, index).await?;
                    }
                    if service == Service::Reset {
                        ok = usb.try_control(&mut slot, setup(STORAGE_RESET, 0, interface, 0), &mut []).await?;
                    }
                    for index in ends {
                        let address = (index / 2) as u16 | ((index % 2) as u16) << 7;
                        ok = ok && usb.try_control(&mut slot, setup(CLEAR_ENDPOINT, 0, address, 0), &mut []).await?;
                    }
                }
            }
            if !ok {
                println!("usb: slot {}: storage: {service:?} didn't work, {} ms", slot.id, (time::micros() - begun) / 1000);
            }
            let Some(device) = &mut self.usb.listener.list[i] else { continue };
            let Some(stick) = &mut device.stick else { continue };
            stick.slot = slot;
            stick.line.served(ok, last);
            // Begins again from the reset of its port.
            device.stopped |= service == Service::Restart;
        }
        Ok(())
    }

    /// Tells the device at the serial line to forget what it was at.
    async fn serve_wire(&mut self) -> Result<(), Error> {
        let serial = self.usb.listener.serial;
        for i in 0..SLOTS {
            let Some(device) = self.usb.listener.list[i].as_mut().filter(|d| !d.stopped) else { continue };
            let Some(wire) = &device.wire else { continue };
            let (mut slot, interface) = (wire.slot, wire.interface);
            let Some(mut ok) = serial.clears(time::micros()) else { continue };
            for speed in CLEAR {
                let mut line = [0, 0, 0, 0, 0, 0, 8];
                line[..4].copy_from_slice(&speed.to_le_bytes());
                ok = ok && self.usb.try_control(&mut slot, setup(SET_LINE, 0, interface.into(), 7), &mut line).await?;
            }
            serial.cleared(ok);
            if !ok {
                println!("usb: slot {}: the serial line doesn't answer any more", slot.id);
            }
            let Some(device) = &mut self.usb.listener.list[i] else { continue };
            if !ok {
                (device.stopped, device.wire) = (true, None);
                self.usb.listener.serial.unplug();
            } else if let Some(wire) = &mut device.wire {
                wire.slot = slot;
            }
        }
        Ok(())
    }

    /// Devices are there, but none of them answers: it is rather the hub or the controller.
    fn all_silent(&self) -> bool {
        self.hubs[0].as_ref().is_some_and(|hub| {
            hub.state.iter().all(|p| p.child.is_none()) && hub.state.iter().any(|p| p.failed >= TRIES && p.again.is_some())
        })
    }

    /// After a slow device that didn't answer: the hub may still hold its request, and then takes no other.
    async fn free_translator(&mut self, h: usize) -> Result<(), Error> {
        let Some(hub) = self.hubs[h].as_mut().filter(|hub| hub.slot.speed == HIGH) else { return Ok(()) };
        // One for all ports, as no hub is switched to several here.
        const TRANSLATOR: u16 = 1;
        if hub.state.iter().all(|p| p.child.is_none()) {
            self.usb.try_control(&mut hub.slot, setup(RESET_TRANSLATOR, 0, TRANSLATOR, 0), &mut []).await?;
        } else {
            // Address 0, control endpoint, out and in.
            for request in [0, 1 << 15] {
                self.usb.try_control(&mut hub.slot, setup(CLEAR_TRANSLATOR_BUFFER, request, TRANSLATOR, 0), &mut []).await?;
            }
        }
        Ok(())
    }

    async fn look_roots(&mut self) -> Result<(), Error> {
        for root in self.usb.ports() {
            self.look_root(root).await?;
        }
        Ok(())
    }

    /// Between two ports of a hub, while the start waits for its disk: a fast one is at the controller itself, and each mouse and keyboard
    /// before it would take a quarter of a second.
    async fn disk_first(&mut self) -> Result<(), Error> {
        if !WANTED.load(Relaxed) {
            return Ok(());
        }
        self.look_roots().await?;
        let storages = self.usb.listener.list.iter().flatten().filter(|d| d.stick.is_some()).count();
        if core::mem::replace(&mut self.storages, storages) < storages {
            // Its first question comes in the next turn.
            self.usb.rest(ASKS_US).await;
        }
        self.serve_sticks().await
    }

    /// Follows what is plugged into one port of the controller itself.
    async fn look_root(&mut self, root: u8) -> Result<(), Error> {
        let (connected, changed) = self.usb.look(root);
        let Root { mut port, disabled } = self.roots[root as usize - 1];
        let gone = !connected || changed && port.child.is_some();
        if !self.prepare(&mut port, gone, |tree, port| tree.roots[root as usize - 1].port = port).await? || !connected || disabled || port.rests() {
            return Ok(());
        }
        self.usb.pause(PLUG_US).await;
        let speed = self.usb.reset_port(root).await?;
        let result = match speed {
            None => Err(Error::Unsupported("no device after the reset, port", root as u32)),
            Some(speed) => self.attach(root, Path::ROOT, speed).await,
        };
        match result {
            Ok(child) => (port.child, port.since) = (Some(child), time::micros()),
            Err(e @ Error::Timeout("command")) => return Err(e),
            Err(e) => {
                let silent = !matches!(e, Error::Unsupported(..)) || speed.is_none();
                port.fail(silent);
                println!("usb: port {root} of the controller: {e:?}, {} times", port.failed);
                let superspeed = speed.is_none_or(|s| s >= SUPER);
                if superspeed && silent && port.failed >= TRIES {
                    println!("usb: port {root} of the controller: now with USB 2");
                    self.usb.disable_port(root, true);
                    (self.roots[root as usize - 1].disabled, port.failed) = (true, 0);
                } else if !superspeed {
                    self.usb.disable_port(root, false);
                }
            }
        }
        self.roots[root as usize - 1].port = port;
        Ok(())
    }

    /// Ends what was at a port if it is gone or needs a new start. True: the port is free.
    async fn prepare(&mut self, port: &mut Port, gone: bool, keep: impl Fn(&mut Self, Port)) -> Result<bool, Error> {
        // A device that is still there but stopped sending starts again from its reset.
        let stopped = match port.child {
            Some(Child::Device(slot)) => self.usb.listener.get(slot).is_none_or(|d| d.stopped),
            Some(Child::Hub(at)) => self.hubs[at].as_ref().is_none_or(|hub| hub.stopped),
            None => false,
        };
        if stopped {
            if time::micros() - port.since > PROVEN_US {
                port.failed = 0;
            }
            port.fail(true);
        }
        if gone {
            port.failed = 0;
        }
        let child = port.child.take_if(|_| gone || stopped);
        // As it is from now on, whatever happens.
        keep(self, *port);
        if let Some(child) = child {
            self.remove(child).await?;
        }
        Ok(port.child.is_none())
    }

    /// Something was pulled out: ports for USB 3 that were given up may get another device now.
    fn enable_roots(&mut self) {
        for (root, number) in self.roots.iter_mut().zip(1..).filter(|(r, _)| r.disabled) {
            self.usb.enable_port(number);
            *root = Root::default();
        }
    }

    /// All ports of a hub, if there is one.
    async fn look_hub(&mut self, h: usize) -> Result<(), Error> {
        // First what is new at any of them, so that all plugs come to rest at the same time.
        for look in [false, true] {
            for number in 1..=PORTS {
                if look {
                    self.disk_first().await?;
                }
                // Asked every time: a look at another port may have ended it.
                let Some(hub) = self.hubs[h].as_ref().filter(|hub| !hub.stopped && number <= hub.ports) else { break };
                let port = hub.state[number - 1];
                if look {
                    self.look(h, number).await?;
                } else if port.child.is_none() && port.seen.is_none() {
                    self.notice(h, number).await?;
                }
            }
        }
        Ok(())
    }

    /// Something is at a port that was empty.
    async fn notice(&mut self, h: usize, number: usize) -> Result<(), Error> {
        let status = self.port_status(h, number).await?;
        if status & CONNECTED != 0 {
            // From here on a change is another one.
            if status >> CHANGES.start & 1 != 0 {
                self.port(h, PORT_CLEAR, CHANGES.start, number).await?;
            }
            self.keep(h, number, Port { seen: Some(time::micros()), ..Port::default() });
        }
        Ok(())
    }

    /// Follows what is plugged into one port of a hub. An error is one of the hub or the controller, not of a device.
    async fn look(&mut self, h: usize, number: usize) -> Result<(), Error> {
        let status = self.port_status(h, number).await?;
        for feature in CHANGES.filter(|change| status >> change & 1 != 0) {
            self.port(h, PORT_CLEAR, feature, number).await?;
        }
        let gone = status & CONNECTED == 0 || status >> CHANGES.start & 1 != 0;
        let Some(mut port) = self.hubs[h].as_ref().map(|hub| hub.state[number - 1]) else { return Ok(()) };
        if gone {
            port.seen = (status & CONNECTED != 0).then(time::micros);
        }
        let had = port.child.is_some();
        let is_free = self.prepare(&mut port, gone, |tree, port| tree.keep(h, number, port)).await?;
        if had && is_free {
            if gone {
                self.enable_roots();
            } else {
                self.port(h, PORT_CLEAR, ENABLE, number).await?;
            }
        }
        if status & CONNECTED == 0 || port.child.is_some() || port.rests() {
            return Ok(());
        }
        let seen = *port.seen.get_or_insert_with(time::micros);
        self.usb.pause((seen + PLUG_US).saturating_sub(time::micros())).await;
        self.port(h, PORT_SET, RESET, number).await?;
        let mut status = 0;
        for _ in 0..50 {
            self.usb.pause(10_000).await;
            status = self.port_status(h, number).await?;
            if status >> CHANGES.start >> RESET & 1 != 0 {
                break;
            }
        }
        self.port(h, PORT_CLEAR, CHANGES.start + RESET, number).await?;
        self.usb.pause(20_000).await;
        let speed = match status & (LOW_SPEED | HIGH_SPEED) {
            LOW_SPEED => 2,
            HIGH_SPEED => HIGH,
            _ => FULL,
        };
        let root = self.hubs[h].as_ref().map_or(1, |hub| hub.root);
        let path = self.hubs[h].as_ref().and_then(|hub| hub.path.behind(hub.slot.id, number as u8, (hub.slot.speed == HIGH, speed == HIGH)));
        self.supplied = self.has_supply(h).await?;
        let result = match path {
            _ if status & ENABLED == 0 => Err(Error::Unsupported("no device after the reset, status", status)),
            None => Err(Error::Unsupported("too many hubs in a row", h as u32)),
            Some(path) => self.attach(root, path, speed).await,
        };
        self.supplied = false;
        match result {
            Ok(child) => (port.child, port.since) = (Some(child), time::micros()),
            Err(e @ Error::Timeout("command")) => return Err(e), // the controller itself
            Err(e) => {
                let silent = !matches!(e, Error::Unsupported(..)) || status & ENABLED == 0;
                port.fail(silent);
                if port.failed <= TRIES || port.failed.is_power_of_two() {
                    println!("usb: hub {h} port {number}: {e:?}, {} times", port.failed);
                }
                // It would go on listening at address 0, where the next device is to be: none would understand a word.
                self.port(h, PORT_CLEAR, ENABLE, number).await?;
                if silent && speed != HIGH {
                    self.free_translator(h).await?;
                }
            }
        }
        self.keep(h, number, port);
        Ok(())
    }

    /// Whether a hub has a supply of its own right now. The one in the Pi has only the Pi's.
    async fn has_supply(&mut self, h: usize) -> Result<bool, Error> {
        const OWN: u8 = 1;
        let Some(mut slot) = self.hubs[h].as_ref().filter(|hub| hub.path != Path::ROOT || !pcie::HAS_HUB).map(|hub| hub.slot) else { return Ok(false) };
        let mut status = [0; 2];
        let known = self.usb.try_control(&mut slot, setup(GET_STATUS, 0, 0, 2), &mut status).await?;
        if let Some(hub) = &mut self.hubs[h] {
            hub.slot = slot;
        }
        Ok(known && status[0] & OWN != 0)
    }

    fn keep(&mut self, h: usize, number: usize, port: Port) {
        if let Some(hub) = &mut self.hubs[h] {
            hub.state[number - 1] = port;
        }
    }

    async fn port_status(&mut self, h: usize, number: usize) -> Result<u32, Error> {
        let mut status = [0; 4];
        if let Some(hub) = &mut self.hubs[h] {
            self.usb.control(&mut hub.slot, setup(PORT_GET_STATUS, 0, number as u16, 4), &mut status).await?;
        }
        Ok(u32::from_le_bytes(status))
    }

    /// Sets or clears a feature of a port.
    async fn port(&mut self, h: usize, request: [u8; 2], feature: u16, number: usize) -> Result<(), Error> {
        let Some(hub) = &mut self.hubs[h] else { return Ok(()) };
        self.usb.control(&mut hub.slot, setup(request, feature, number as u16, 0), &mut []).await
    }

    /// Takes a freshly reset device into use, whatever it is.
    async fn attach(&mut self, root: u8, path: Path, speed: u32) -> Result<Child, Error> {
        let Some(at) = self.places.iter().position(|p| p.1.is_none()) else {
            return Err(Error::Unsupported("devices at once, more than", SLOTS as u32));
        };
        let place = self.places[at].0;
        let mut slot = self.usb.attach(&place, root, &path, speed).await?;
        self.places[at].1 = Some(slot.id);
        let result = self.open(&mut slot, &place, root, path).await;
        if result.is_err() {
            self.release(slot.id).await?;
        }
        result
    }

    /// Ends a device, or a hub with everything behind it.
    async fn remove(&mut self, child: Child) -> Result<(), Error> {
        let mut hubs = [None; HUBS];
        match child {
            Child::Device(slot) => self.release(slot).await?,
            Child::Hub(at) => hubs[0] = Some(at),
        }
        // No hub is there twice, so there is room for all.
        while let Some(at) = hubs.iter_mut().find_map(Option::take) {
            let Some(hub) = self.hubs[at].take() else { continue };
            for child in hub.state.iter().filter_map(|port| port.child) {
                match child {
                    Child::Device(slot) => self.release(slot).await?,
                    Child::Hub(at) => {
                        if let Some(free) = hubs.iter_mut().find(|h| h.is_none()) {
                            *free = Some(at);
                        }
                    }
                }
            }
            println!("usb: hub {at} gone");
            self.release(hub.slot.id).await?;
        }
        Ok(())
    }

    async fn release(&mut self, slot: u8) -> Result<(), Error> {
        self.usb.listener.remove(slot);
        self.usb.listener.sticks.unplug(slot);
        self.usb.detach(slot).await?;
        for place in &mut self.places {
            place.1.take_if(|s| *s == slot);
        }
        Ok(())
    }

    /// Finds out what a new device is and starts to use it.
    async fn open(&mut self, slot: &mut Slot, place: &Place, root: u8, path: Path) -> Result<Child, Error> {
        let usb = &mut self.usb;
        let start: [u8; 8] = descriptor(usb, slot, DEVICE).await?;
        if slot.speed < HIGH && start[7] != 8 {
            usb.set_control_packet(slot, start[7]).await?;
        }
        let about: [u8; 18] = descriptor(usb, slot, DEVICE).await?;
        let word = |at| u16::from_le_bytes([about[at], about[at + 1]]);
        let id = (word(8), word(10));
        let start: [u8; 9] = descriptor(usb, slot, CONFIGURATION).await?;
        println!("usb: slot {}: {} version {:x}, class {}, speed {}, route {:#x}", slot.id, Id(id), word(12), about[4], slot.speed, path.route);
        if about[4] == HUB_CLASS && slot.speed >= SUPER {
            // As long as nobody uses it, its sockets offer only USB 2, and the hub of USB 2 in the same case does the work.
            return Err(Error::Unsupported("hubs of USB 3 as such, speed", slot.speed));
        }
        if about[4] == HUB_CLASS {
            usb.control(slot, setup(SET_CONFIGURATION, start[5] as u16, 0, 0), &mut []).await?;
            return self.open_hub(slot, root, path).await;
        }

        // Receivers of controllers by radio that can be several things (8BitDo) go on as this one only after somebody has asked for the texts, as Windows and Linux do
        // with every device. Else they refuse to be configured, vanish and come back, for ever.
        let mut called = String::new();
        if about[4] == OWN_CLASS {
            let mut text = [0; 255];
            usb.try_control(slot, setup(GET_DESCRIPTOR, (STRING as u16) << 8, 0, 255), &mut text).await?;
            called = self.name(slot, about[14], about[15]).await?;
            if about[16] > 0 {
                self.usb.try_control(slot, setup(GET_DESCRIPTOR, (STRING as u16) << 8 | about[16] as u16, ENGLISH, 255), &mut text).await?;
            }
            println!("usb: slot {}: calls itself {called:?}", slot.id);
        }
        let usb = &mut self.usb;

        let len = (u16::from_le_bytes([start[2], start[3]]) as usize).min(BUFFER);
        let mut buffer = [0; BUFFER];
        let all = &mut buffer[..len];
        usb.control(slot, setup(GET_DESCRIPTOR, (CONFIGURATION as u16) << 8, 0, len as u16), all).await?;
        let mut found = [None; INTERFACES];
        let mut endpoints = [Endpoint { index: 0, max_packet: 0, interval: 0, bulk: None }; PIPES];
        let mut count = 0;
        for (this, out) in interfaces(all).zip(&mut found) {
            // Only some controllers get messages.
            let output = this.output.filter(|_| this.takes_messages(id)).map(|e| (e.number as usize * 2, e));
            for (index, e) in [Some((this.input.number as usize * 2 + 1, this.input)), output].into_iter().flatten() {
                if count == PIPES || endpoints[..count].iter().any(|e| e.index == index) {
                    return Err(Error::Unsupported("endpoints, too many or one twice", index as u32));
                }
                endpoints[count] = Endpoint { index, max_packet: e.max_packet, interval: e.interval_exponent(slot.speed >= HIGH), bulk: None };
                count += 1;
            }
            *out = Some(this);
        }
        let storage = bulk(all, |kind| kind == STORAGE);
        let serial = if id == GREASEWEAZLE { bulk(all, |kind| kind[0] == SERIAL) } else { None };
        let power = if self.supplied { 0 } else { milliamperes(all, slot.speed >= SUPER) };
        if let Some(storage) = storage.or(serial) {
            // Behind a hub the VL805 may damage what it sends in bursts to a device with USB 3 (Linux knows it as XHCI_VLI_SS_BULK_OUT_BUG).
            let out = if path.route == 0 { storage.output.burst } else { 0 };
            for (index, line, burst) in [(storage.output.number as usize * 2, storage.output, out), (storage.input.number as usize * 2 + 1, storage.input, storage.input.burst)] {
                if count == PIPES || endpoints[..count].iter().any(|e| e.index == index) {
                    return Err(Error::Unsupported("endpoints, too many or one twice", index as u32));
                }
                endpoints[count] = Endpoint { index, max_packet: line.max_packet, interval: 0, bulk: Some(burst) };
                count += 1;
            }
        }
        if count == 0 {
            println!("usb: slot {}: nothing of use in {}", slot.id, Hex(all));
            return Err(Error::Unsupported("device of no use here, class", about[4] as u32));
        }
        let sound = has_interface(all, 1);
        usb.open(slot, place, &endpoints[..count]).await?;
        usb.control(slot, setup(SET_CONFIGURATION, start[5] as u16, 0, 0), &mut []).await?;

        let mut device = Device { slot: slot.id, id, name: called, types: false, swap: Swap::No, keys: [const { None }; INTERFACES], controllers: [const { None }; 2], stick: None, wire: None, others: 0, unknown: 0, stopped: false };
        let mut asked = [(0, 0); INTERFACES];
        // Interfaces and endpoints of keyboards with simple reports.
        let mut keyboards = [None; INTERFACES];
        for (i, this) in found.into_iter().flatten().enumerate() {
            let Interface { number, kind, input, output } = this;
            println!(
                "usb: slot {}: interface {number} {kind:?}, endpoint {} in, {} bytes, interval {}{}", slot.id, input.number, input.max_packet,
                input.interval, Output(output)
            );
            let index = input.number as usize * 2 + 1;
            let (described, is_simple) = self.describe(slot, &this, &mut buffer).await?;
            // Some controllers have to be told that nobody wants their sound, before they send all their buttons (xpad.c).
            if kind == Kind::XboxOne && sound {
                self.usb.try_control(slot, setup(SET_INTERFACE, 0, 1, 0), &mut []).await?;
            }
            asked[i] = (index, input.max_packet as usize);
            let mut readers = (0..).map_while(|number| match kind {
                Kind::Hid { protocol: Protocol::Keyboard | Protocol::Mouse, .. } => None,
                _ => Reader::new(kind, &buffer[..described], id, number),
            });
            let had = device.controllers.iter().flatten().count();
            for (free, reader) in device.controllers.iter_mut().filter(|c| c.is_none()).zip(&mut readers) {
                asked[i].1 = reader.transfer_len(input.max_packet);
                *free = Some(Controller { index, reader, who: Who { id, socket: (root as u32) << 24 | path.route, number: 0 }, player: None, logged: 0 });
            }
            for (number, controller) in device.controllers.iter_mut().flatten().enumerate() {
                controller.who.number = number as u8;
            }
            if device.controllers.iter().flatten().count() > had {
                // Nothing else is read from it.
            } else if let Kind::Hid { protocol, country, .. } = kind {
                if protocol == Protocol::Keyboard {
                    device.swap = Swap::of(id, country);
                }
                let decoder = Decoder::new(protocol, &buffer[..described]);
                asked[i].1 = decoder.transfer_len(input.max_packet);
                if decoder.is_mouse() {
                    println!("usb: slot {}: interface {number} has a mouse", slot.id);
                }
                device.keys[i] = Some((index, decoder));
                keyboards[i] = (protocol == Protocol::Keyboard).then_some((number, index, is_simple));
            }
        }
        // Those that were asked before they were set up have said it.
        let to_name = about[4] != OWN_CLASS && (device.keys.iter().any(Option::is_some) || device.controllers.iter().any(Option::is_some));
        device.types = keyboards.iter().any(Option::is_some);
        let speed = match slot.speed {
            FULL => "12 Mbit/s",
            HIGH => "480 Mbit/s",
            SUPER.. => "5 Gbit/s",
            _ => "1.5 Mbit/s",
        };
        if let Some(storage) = storage {
            device.name = self.name(slot, about[14], about[15]).await?;
            println!("usb: slot {}: storage {:?} at {speed}, up to {power} mA, serial number {}", slot.id, device.name, if about[16] > 0 { "yes" } else { "no" });
            let (input, output) = (storage.input.number as usize * 2 + 1, storage.output.number as usize * 2);
            let mut serial = [0; 255];
            if about[16] > 0 && !self.usb.try_control(slot, setup(GET_DESCRIPTOR, (STRING as u16) << 8 | about[16] as u16, ENGLISH, 255), &mut serial).await? {
                serial = [0; 255];
            }
            let passport = Passport { id: (id.0, id.1, word(12)), serial: flyback_usb::text(&serial), socket: (root, path.route) };
            let line = self.usb.listener.sticks.meet(&passport).map_or_else(Line::default, Line::again);
            if slot.speed >= SUPER {
                line.drive.set_most(MOST_FAST);
            }
            device.stick = Some(Stick { slot: *slot, interface: storage.number, input, output, passport, line });
        }
        if let Some(line) = serial.filter(|_| self.usb.listener.serial.plug()) {
            println!("usb: slot {}: a Greaseweazle at {speed}, up to {power} mA", slot.id);
            device.wire = Some(Wire { slot: *slot, interface: line.number, input: line.input.number as usize * 2 + 1, output: line.output.number as usize * 2, asked: 0 });
        }
        let hands = Hands {
            keyboard: keyboards.iter().any(Option::is_some),
            mouse: device.keys.iter().flatten().any(|k| k.1.is_mouse()),
            keys: device.keys.iter().any(Option::is_some),
            pad: device.controllers.iter().flatten().next().map_or("", |c| c.reader.kind()),
        };
        let mut plugged = Plugged { slot: slot.id, name: device.name.clone(), storage: storage.is_some(), speed, id, hands, milliamperes: power };
        if storage.is_some() {
            self.usb.listener.sticks.plug(plugged.clone());
        }
        // First known, then heard. From now on it also gets its messages.
        self.usb.listener.add(device);
        for (index, len) in asked.into_iter().filter(|a| a.1 > 0) {
            self.usb.listen(slot.id, index, len);
        }
        for (number, index, is_simple) in keyboards.into_iter().flatten() {
            println!("usb: slot {}: keyboard ready {} ms after the start", slot.id, time::micros() / 1000);
            // Not every keyboard tells by itself what was held before.
            let mut data = [0; 8];
            if is_simple && self.usb.try_control(slot, setup(HID_GET_REPORT, 0x100, number as u16, 8), &mut data).await? {
                self.usb.listener.held(slot.id, index, &data);
            }
        }
        if storage.is_none() {
            // Nobody has to wait for a name.
            if to_name {
                plugged.name = self.name(slot, about[14], about[15]).await?;
                println!("usb: slot {}: calls itself {:?}", slot.id, plugged.name);
                let keys = self.usb.listener.keys;
                if let Some(device) = self.usb.listener.get(slot.id) {
                    device.name = plugged.name.clone();
                    device.controllers.iter().flatten().for_each(|c| name_pad(keys, c.player, &device.name));
                }
            }
            self.usb.listener.sticks.plug(plugged);
        }
        if found.iter().flatten().any(|i| i.kind == Kind::Xbox360) {
            self.usb.try_control(slot, setup(XBOX_360_ASK, 0x100, 0, 20), &mut [0; 20]).await?;
        }
        Ok(Child::Device(slot.id))
    }

    /// Maker and product in words, by the numbers of the texts.
    async fn name(&mut self, slot: &mut Slot, maker: u8, product: u8) -> Result<String, Error> {
        let mut names = [String::new(), String::new()];
        for (name, number) in names.iter_mut().zip([maker, product]).filter(|(_, number)| *number > 0) {
            let mut text = [0; 255];
            if self.usb.try_control(slot, setup(GET_DESCRIPTOR, (STRING as u16) << 8 | number as u16, ENGLISH, 255), &mut text).await? {
                *name = flyback_usb::text(&text);
            }
        }
        let [maker, product] = names;
        Ok(flyback_usb::full_name(&maker, &product))
    }

    /// Reads the report descriptor of an interface into `buffer`, as far as it is of use, and returns its length, and whether its reports are the simple ones. A keyboard
    /// with reports of its own kind is told to use the simple ones, and so is a mouse that doesn't say what its reports are like.
    async fn describe(&mut self, slot: &mut Slot, this: &Interface, buffer: &mut [u8; BUFFER]) -> Result<(usize, bool), Error> {
        let Kind::Hid { protocol, boot, descriptor, .. } = this.kind else { return Ok((0, false)) };
        let mut len = (descriptor as usize).min(BUFFER);
        if len == 0 && !boot {
            return Ok((0, false));
        }
        if len > 0 {
            let request = setup(HID_GET_DESCRIPTOR, (REPORT as u16) << 8, this.number as u16, len as u16);
            if !self.usb.try_control(slot, request, &mut buffer[..len]).await? {
                println!("usb: slot {}: interface {} doesn't give its report descriptor", slot.id, this.number);
                len = 0;
            }
        }
        if protocol != Protocol::Keyboard {
            println!("usb: slot {}: interface {} reports {}", slot.id, this.number, Hex(&buffer[..len]));
        }
        let mut is_simple = match protocol {
            Protocol::Keyboard => is_boot_keyboard(&buffer[..len]),
            Protocol::Mouse => is_mouse(&buffer[..len]),
            Protocol::Other => true,
        };
        if boot && !is_simple {
            let done = self.usb.try_control(slot, setup(HID_SET_PROTOCOL, 0, this.number as u16, 0), &mut []).await?;
            println!("usb: slot {}: interface {} {} simple reports", slot.id, this.number, if done { "changed to" } else { "refuses" });
            is_simple = done;
            if done && protocol == Protocol::Mouse {
                len = BOOT_MOUSE.len();
                buffer[..len].copy_from_slice(BOOT_MOUSE);
            }
        }
        Ok((len, is_simple))
    }

    /// Turns on the ports of a hub that has its configuration.
    async fn open_hub(&mut self, slot: &mut Slot, root: u8, path: Path) -> Result<Child, Error> {
        let Some(h) = self.hubs.iter().position(Option::is_none) else {
            return Err(Error::Unsupported("hubs at once, more than", HUBS as u32));
        };
        let usb = &mut self.usb;
        let mut about = [0; 9];
        usb.control(slot, setup(HUB_GET_DESCRIPTOR, (HUB_DESCRIPTOR as u16) << 8, 0, 9), &mut about).await?;
        // Only a fast one translates for slow devices.
        usb.set_hub(slot, about[2], if slot.speed == HIGH { about[3] as u32 >> 5 & 3 } else { 0 }).await?;
        let ports = (about[2] as usize).min(PORTS);
        for port in 1..=ports {
            usb.control(slot, setup(PORT_SET, POWER, port as u16, 0), &mut []).await?;
        }
        usb.pause(about[5] as u64 * 2000 + 100_000).await;
        println!("usb: slot {}: hub {h} with {} ports", slot.id, about[2]);
        self.hubs[h] = Some(Hub { slot: *slot, root, path, ports, state: [Port::default(); PORTS], stopped: false });
        Ok(Child::Hub(h))
    }
}

fn setup([kind, request]: [u8; 2], value: u16, index: u16, len: u16) -> [u8; 8] {
    let ([a, b], [c, d], [e, f]) = (value.to_le_bytes(), index.to_le_bytes(), len.to_le_bytes());
    [kind, request, a, b, c, d, e, f]
}

/// The first `N` bytes of a descriptor, which must be there.
async fn descriptor<const N: usize>(usb: &mut Xhci<Devices<'_>>, slot: &mut Slot, kind: u8) -> Result<[u8; N], Error> {
    let mut data = [0; N];
    usb.control(slot, setup(GET_DESCRIPTOR, (kind as u16) << 8, 0, N as u16), &mut data).await?;
    if data[1] == kind { Ok(data) } else { Err(Error::Unsupported("descriptor", data[1] as u32)) }
}

/// Vendor and product.
struct Id((u16, u16));

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:04x}:{:04x}", self.0.0, self.0.1)
    }
}

/// Bytes without anything between, for long ones.
struct Hex<'a>(&'a [u8]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

struct Output(Option<flyback_usb::Endpoint>);

impl fmt::Display for Output {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Some(e) = self.0 else { return Ok(()) };
        write!(f, "; endpoint {} out, {} bytes, interval {}", e.number, e.max_packet, e.interval)
    }
}
