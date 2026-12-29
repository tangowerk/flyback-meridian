//! Remotes, keyboards and game controllers at the Pi's USB sockets.
//!
//! All four sockets hang on a hub inside the USB controller; others may follow. Everything here runs in small steps from the
//! main loop, so plugging something in doesn't disturb picture and sound, nor who is playing: whatever is waited for, the
//! reports of the others are taken meanwhile (see `Listener`).

use crate::xhci::{BUFFER, Endpoint, Error, FULL, HIGH, Listener, PIPES, Place, SLOTS, Slot, Xhci};
use crate::{osd::Keys, pcie, println, time};
use alloc::string::String;
use core::fmt;
use luneo_beam_usb::{Decoder, Interface, Kind, Message, Path, Protocol, Reader, has_interface, interfaces, is_boot_keyboard};

const DEVICE: u8 = 1;
const CONFIGURATION: u8 = 2;
const REPORT: u8 = 0x22;
const STRING: u8 = 3;
const ENGLISH: u16 = 0x0409;
const HUB_CLASS: u8 = 9;
const HUB_DESCRIPTOR: u8 = 0x29;

const GET_DESCRIPTOR: [u8; 2] = [0x80, 6];
const SET_CONFIGURATION: [u8; 2] = [0, 9];
const SET_INTERFACE: [u8; 2] = [1, 11];
const HID_GET_DESCRIPTOR: [u8; 2] = [0x81, 6];
/// Value 0 is the boot protocol.
const HID_SET_PROTOCOL: [u8; 2] = [0x21, 11];
/// Some copies of the Xbox 360's controller only start after this question (Linux, xpad.c).
const XBOX_360_ASK: [u8; 2] = [0xC1, 1];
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
    /// Its number, once there is a place for it.
    player: Option<usize>,
    /// Reports in the log so far.
    logged: u8,
}

struct Device {
    slot: u8,
    /// Vendor and product
    id: (u16, u16),
    /// Of a device with keys: what it calls itself.
    name: String,
    /// The key sources by the endpoint they send from.
    keys: [Option<(usize, Protocol, Decoder)>; INTERFACES],
    controllers: [Option<Controller>; 2],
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
    list: [Option<Device>; SLOTS],
}

impl Devices<'_> {
    fn get(&mut self, slot: u8) -> Option<&mut Device> {
        self.list.iter_mut().flatten().find(|d| d.slot == slot)
    }

    fn add(&mut self, mut device: Device) {
        for controller in device.controllers.iter_mut().flatten() {
            controller.player = self.keys.plug_pad();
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
        let Some(device) = self.list.iter_mut().find_map(|d| d.take_if(|d| d.slot == slot)) else { return };
        for (_, _, mut decoder) in device.keys.into_iter().flatten() {
            decoder.release(|key, down| self.keys.push(key, down));
        }
        for player in device.controllers.into_iter().flatten().filter_map(|c| c.player) {
            self.keys.unplug_pad(player);
        }
        println!("usb: slot {slot}: {} gone, {} reports without a key, {} unknown", Id(device.id), device.others, device.unknown);
        self.name();
    }

    /// The diagnostics name the first device with keys.
    fn name(&self) {
        self.keys.set_device(self.list.iter().flatten().find(|d| d.keys.iter().any(Option::is_some)).map(|d| (d.id, d.name.as_str())));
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
        for (_, protocol, decoder) in device.keys.iter_mut().flatten().filter(|k| k.0 == index) {
            // As of the keys: report 1 of a remote or a receiver.
            if let (Protocol::Mouse, &[1, _, x, y, ref rest @ ..]) = (*protocol, data) {
                keys.move_mouse(x as i8, y as i8, rest.first().map_or(0, |w| *w as i8));
            }
            let mut changes = 0;
            let known = decoder.report(*protocol, data, |key, down| {
                changes += 1;
                keys.push(key, down);
            });
            if !known && !data.is_empty() {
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
            // A place may have become free.
            controller.player = controller.player.or_else(|| keys.plug_pad());
            if let Some(player) = controller.player {
                keys.update_pad(player, state);
            }
        }
    }

    fn message(&mut self, slot: u8) -> Option<Message> {
        self.get(slot)?.controllers.iter_mut().flatten().find_map(|c| c.reader.message(c.player))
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
    path: Path,
    ports: usize,
    state: [Port; PORTS],
    /// It no longer answers.
    stopped: bool,
}

struct Tree<'k> {
    usb: Xhci<Devices<'k>>,
    /// The controller's port that everything hangs on.
    root: u8,
    /// The first is the Pi's own.
    hubs: [Option<Hub>; HUBS],
    /// Memory for each device, and the slot that uses it.
    places: [(Place, Option<u8>); SLOTS],
}

/// Never ends.
pub async fn run(keys: &Keys) {
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let since = time::micros();
        let Err(e) = serve(keys, attempt < TRIES as u32).await;
        println!("usb: attempt {attempt}: {e:?}");
        pcie::stop();
        if time::micros() - since > STEADY_US {
            attempt = 1;
        }
        // A Pi without the controller, or one that broke: no reason to fill the log.
        time::pause(if attempt < TRIES as u32 { 2_000_000 } else { 60_000_000 }).await;
    }
}

/// `anew`: whether silence of all devices is a reason to end, for another start of the controller.
async fn serve(keys: &Keys, anew: bool) -> Result<core::convert::Infallible, Error> {
    let base = pcie::start().await.map_err(Error::Bridge)?;
    let mut usb = Xhci::start(base, Devices { keys, list: [const { None }; SLOTS] }).await?;
    let root = time::until(2_000_000, || usb.connected()).await.ok_or(Error::Timeout("hub"))?;
    let speed = usb.reset_port(root).await?;
    let places = core::array::from_fn(|_| (usb.place(), None));
    let mut tree = Tree { usb, root, hubs: [const { None }; HUBS], places };
    let result = tree.watch(speed, anew).await;
    // Whatever was held is let go; the next start finds the devices anew.
    for slot in 1..=SLOTS as u8 {
        tree.usb.listener.remove(slot);
    }
    result
}

impl Tree<'_> {
    async fn watch(&mut self, speed: u32, anew: bool) -> Result<core::convert::Infallible, Error> {
        if !matches!(self.attach(Path::ROOT, speed).await?, Child::Hub(0)) || speed != HIGH {
            return Err(Error::Unsupported("speed of the first hub", speed));
        }
        loop {
            self.usb.pause(LOOK_US).await;
            self.usb.check()?;
            if anew && self.all_silent() {
                return Err(Error::Timeout("any device"));
            }
            for h in 0..HUBS {
                for number in 1..=PORTS {
                    // Asked every time: a look at another port may have ended it.
                    if self.hubs[h].as_ref().is_none_or(|hub| hub.stopped || number > hub.ports) {
                        break;
                    }
                    match self.look(h, number).await {
                        // Pulled out itself; its own port will say so.
                        Err(e @ (Error::Transfer(_) | Error::Timeout("device"))) if h > 0 => {
                            println!("usb: hub {h} stopped: {e:?}");
                            if let Some(hub) = &mut self.hubs[h] {
                                hub.stopped = true;
                            }
                        }
                        result => result?,
                    }
                }
            }
        }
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

    /// Follows what is plugged into one port of a hub. An error is one of the hub or the controller, not of a device.
    async fn look(&mut self, h: usize, number: usize) -> Result<(), Error> {
        let status = self.port_status(h, number).await?;
        for feature in CHANGES.filter(|change| status >> change & 1 != 0) {
            self.port(h, PORT_CLEAR, feature, number).await?;
        }
        let gone = status & CONNECTED == 0 || status >> CHANGES.start & 1 != 0;
        let Some(mut port) = self.hubs[h].as_ref().map(|hub| hub.state[number - 1]) else { return Ok(()) };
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
        if let Some(child) = port.child.take_if(|_| gone || stopped) {
            self.keep(h, number, port);
            self.remove(child).await?;
            if !gone {
                self.port(h, PORT_CLEAR, ENABLE, number).await?;
            }
        }
        self.keep(h, number, port);
        if status & CONNECTED == 0 || port.child.is_some() || port.rests() {
            return Ok(());
        }
        self.usb.pause(100_000).await; // the plug may still be moving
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
        let path = self.hubs[h].as_ref().and_then(|hub| hub.path.behind(hub.slot.id, number as u8, (hub.slot.speed == HIGH, speed == HIGH)));
        let result = match path {
            _ if status & ENABLED == 0 => Err(Error::Unsupported("no device after the reset, status", status)),
            None => Err(Error::Unsupported("too many hubs in a row", h as u32)),
            Some(path) => self.attach(path, speed).await,
        };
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
    async fn attach(&mut self, path: Path, speed: u32) -> Result<Child, Error> {
        let Some(at) = self.places.iter().position(|p| p.1.is_none()) else {
            return Err(Error::Unsupported("devices at once, more than", SLOTS as u32));
        };
        let place = self.places[at].0;
        let mut slot = self.usb.attach(&place, self.root, &path, speed).await?;
        self.places[at].1 = Some(slot.id);
        let result = self.open(&mut slot, &place, path).await;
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
        self.usb.detach(slot).await?;
        for place in &mut self.places {
            place.1.take_if(|s| *s == slot);
        }
        Ok(())
    }

    /// Finds out what a new device is and starts to use it.
    async fn open(&mut self, slot: &mut Slot, place: &Place, path: Path) -> Result<Child, Error> {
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
        if about[4] == HUB_CLASS {
            usb.control(slot, setup(SET_CONFIGURATION, start[5] as u16, 0, 0), &mut []).await?;
            return self.open_hub(slot, path).await;
        }

        let len = (u16::from_le_bytes([start[2], start[3]]) as usize).min(BUFFER);
        let mut buffer = [0; BUFFER];
        let all = &mut buffer[..len];
        usb.control(slot, setup(GET_DESCRIPTOR, (CONFIGURATION as u16) << 8, 0, len as u16), all).await?;
        let mut found = [None; INTERFACES];
        let mut endpoints = [Endpoint { index: 0, max_packet: 0, interval: 0 }; PIPES];
        let mut count = 0;
        for (this, out) in interfaces(all).zip(&mut found) {
            // Only controllers get messages.
            let output = this.output.filter(|_| !matches!(this.kind, Kind::Hid { .. })).map(|e| (e.number as usize * 2, e));
            for (index, e) in [Some((this.input.number as usize * 2 + 1, this.input)), output].into_iter().flatten() {
                if count == PIPES || endpoints[..count].iter().any(|e| e.index == index) {
                    return Err(Error::Unsupported("endpoints, too many or one twice", index as u32));
                }
                endpoints[count] = Endpoint { index, max_packet: e.max_packet, interval: e.interval_exponent(slot.speed == HIGH) };
                count += 1;
            }
            *out = Some(this);
        }
        if count == 0 {
            println!("usb: slot {}: nothing of use in {}", slot.id, Hex(all));
            return Err(Error::Unsupported("device without keys, class", about[4] as u32));
        }
        let sound = has_interface(all, 1);
        usb.open(slot, place, &endpoints[..count]).await?;
        usb.control(slot, setup(SET_CONFIGURATION, start[5] as u16, 0, 0), &mut []).await?;

        let mut device = Device { slot: slot.id, id, name: String::new(), keys: [None; INTERFACES], controllers: [const { None }; 2], others: 0, unknown: 0, stopped: false };
        let mut asked = [(0, 0); INTERFACES];
        for (i, this) in found.into_iter().flatten().enumerate() {
            let Interface { number, kind, input, output } = this;
            println!(
                "usb: slot {}: interface {number} {kind:?}, endpoint {} in, {} bytes, interval {}{}", slot.id, input.number, input.max_packet,
                input.interval, Output(output)
            );
            let index = input.number as usize * 2 + 1;
            let described = self.describe(slot, &this, &mut buffer).await?;
            // Some controllers have to be told that nobody wants their sound, before they send all their buttons (xpad.c).
            if kind == Kind::XboxOne && sound {
                self.usb.try_control(slot, setup(SET_INTERFACE, 0, 1, 0), &mut []).await?;
            }
            let reader = match kind {
                Kind::Hid { protocol: Protocol::Keyboard | Protocol::Mouse, .. } => None,
                _ => Reader::new(kind, &buffer[..described], id),
            };
            let free = device.controllers.iter_mut().find(|c| c.is_none());
            asked[i] = (index, input.max_packet as usize);
            if let (Some(reader), Some(free)) = (reader, free) {
                asked[i].1 = reader.transfer_len(input.max_packet);
                *free = Some(Controller { index, reader, player: None, logged: 0 });
            } else if let Kind::Hid { protocol, .. } = kind {
                device.keys[i] = Some((index, protocol, Decoder::default()));
            }
        }
        if device.keys.iter().any(Option::is_some) {
            device.name = self.name(slot, about[14], about[15]).await?;
            println!("usb: slot {}: calls itself {:?}", slot.id, device.name);
        }
        // First known, then heard. From now on it also gets its messages.
        self.usb.listener.add(device);
        for (index, len) in asked.into_iter().filter(|a| a.1 > 0) {
            self.usb.listen(slot.id, index, len);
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
                *name = luneo_beam_usb::text(&text);
            }
        }
        let [maker, product] = names;
        Ok(luneo_beam_usb::full_name(&maker, &product))
    }

    /// Reads the report descriptor of an interface into `buffer`, as far as it is of use, and returns its length. A keyboard
    /// with reports of its own kind is told to use the simple ones.
    async fn describe(&mut self, slot: &mut Slot, this: &Interface, buffer: &mut [u8; BUFFER]) -> Result<usize, Error> {
        let Kind::Hid { protocol, boot, descriptor } = this.kind else { return Ok(0) };
        let mut len = (descriptor as usize).min(BUFFER);
        if protocol == Protocol::Mouse || len == 0 && !boot {
            return Ok(0);
        }
        if len > 0 {
            let request = setup(HID_GET_DESCRIPTOR, (REPORT as u16) << 8, this.number as u16, len as u16);
            if !self.usb.try_control(slot, request, &mut buffer[..len]).await? {
                println!("usb: slot {}: interface {} doesn't give its report descriptor", slot.id, this.number);
                len = 0;
            }
        }
        if protocol == Protocol::Other {
            println!("usb: slot {}: interface {} reports {}", slot.id, this.number, Hex(&buffer[..len]));
        } else if boot && !is_boot_keyboard(&buffer[..len]) {
            let done = self.usb.try_control(slot, setup(HID_SET_PROTOCOL, 0, this.number as u16, 0), &mut []).await?;
            println!("usb: slot {}: interface {} {} simple reports", slot.id, this.number, if done { "changed to" } else { "refuses" });
        }
        Ok(len)
    }

    /// Turns on the ports of a hub that has its configuration.
    async fn open_hub(&mut self, slot: &mut Slot, path: Path) -> Result<Child, Error> {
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
        self.hubs[h] = Some(Hub { slot: *slot, path, ports, state: [Port::default(); PORTS], stopped: false });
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

struct Output(Option<luneo_beam_usb::Endpoint>);

impl fmt::Display for Output {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Some(e) = self.0 else { return Ok(()) };
        write!(f, "; endpoint {} out, {} bytes, interval {}", e.number, e.max_packet, e.interval)
    }
}
