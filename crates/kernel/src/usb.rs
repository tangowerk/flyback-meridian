//! Remotes and keyboards at the Pi's USB sockets.
//!
//! All four sockets hang on a hub inside the USB controller; hubs behind it are not supported. Everything here runs in
//! small steps from the main loop, so plugging something in doesn't disturb picture and sound.

use crate::xhci::{BUFFER, Endpoint, Error, FULL, HIGH, Place, Position, Receiver, Slot, Xhci};
use crate::{osd::Keys, pcie, println, time};
use core::fmt;
use luneo_beam_usb::{Decoder, Protocol, sources};

const DEVICE: u8 = 1;
const CONFIGURATION: u8 = 2;
const HUB_CLASS: u8 = 9;
const HUB_DESCRIPTOR: u8 = 0x29;

const GET_DESCRIPTOR: [u8; 2] = [0x80, 6];
const SET_CONFIGURATION: [u8; 2] = [0, 9];
const HUB_GET_DESCRIPTOR: [u8; 2] = [0xA0, 6];
const PORT_GET_STATUS: [u8; 2] = [0xA3, 0];
const PORT_SET: [u8; 2] = [0x23, 3];
const PORT_CLEAR: [u8; 2] = [0x23, 1];

// Features of a port, and their bits in its status
const RESET: u16 = 4;
const POWER: u16 = 8;
const CONNECTED: u32 = 1;
const ENABLED: u32 = 1 << 1;
const LOW_SPEED: u32 = 1 << 9;
const HIGH_SPEED: u32 = 1 << 10;
/// The bits that say "changed"; each is cleared by the feature with its number.
const CHANGES: core::ops::Range<u16> = 16..21;

const PORTS: usize = 4;
/// How often the hub is asked what is plugged in.
const LOOK_US: u64 = 200_000;
const TRIES: u8 = 3;

type Sources = [Option<(Receiver, Protocol, Decoder)>; 4];

struct Device {
    slot: Slot,
    sources: Sources,
    /// Reports without a key: mostly the mouse moving.
    others: u32,
    /// It no longer answers: gone, or it needs a new start.
    stopped: bool,
}

#[derive(Default)]
struct Port {
    device: Option<Device>,
    /// How often the device there couldn't be used, since it was plugged in.
    failed: u8,
}

/// Never ends.
pub async fn run(keys: &Keys) {
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let Err(e) = serve(keys).await;
        println!("usb: attempt {attempt}: {e:?}");
        pcie::stop();
        // A Pi without the controller, or one that broke: no reason to fill the log.
        time::pause(if attempt < TRIES as u32 { 2_000_000 } else { 60_000_000 }).await;
    }
}

async fn serve(keys: &Keys) -> Result<core::convert::Infallible, Error> {
    let started = time::micros();
    let base = pcie::start().await.map_err(Error::Bridge)?;
    let mut usb = Xhci::start(base).await?;
    let root = time::until(2_000_000, || usb.connected()).await.ok_or(Error::Timeout("hub"))?;
    let speed = usb.reset_port(root).await?;
    let place = usb.place();
    let mut hub = usb.attach(&place, root, Position::Root, speed).await?;
    let descriptor: [u8; 18] = descriptor(&mut usb, &mut hub, DEVICE).await?;
    if descriptor[4] != HUB_CLASS || speed != HIGH {
        return Err(Error::Unsupported("hub class", descriptor[4] as u32));
    }
    let start: [u8; 9] = configuration(&mut usb, &mut hub).await?;
    usb.control(&mut hub, setup(SET_CONFIGURATION, start[5] as u16, 0, 0), &mut []).await?;
    let mut about = [0; 9];
    usb.control(&mut hub, setup(HUB_GET_DESCRIPTOR, (HUB_DESCRIPTOR as u16) << 8, 0, 9), &mut about).await?;
    let ports = (about[2] as usize).min(PORTS);
    usb.set_hub(&hub, about[2], about[3] as u32 >> 5 & 3).await?;
    for port in 1..=ports {
        usb.control(&mut hub, setup(PORT_SET, POWER, port as u16, 0), &mut []).await?;
    }
    time::pause(about[5] as u64 * 2000 + 100_000).await;
    println!("usb: hub {} with {} ports, {} ms after the start", Id(&descriptor), about[2], (time::micros() - started) / 1000);

    let places: [Place; PORTS] = core::array::from_fn(|_| usb.place());
    let mut state: [Port; PORTS] = Default::default();
    let mut next_look = 0;
    loop {
        time::until(LOOK_US, || {
            usb.poll();
            for port in &mut state {
                if let Some(device) = port.device.as_mut().filter(|d| !d.stopped)
                    && let Err(e) = reports(&mut usb, device, keys)
                {
                    println!("usb: a device stopped: {e:?}");
                    device.stopped = true;
                    port.failed += 1;
                }
            }
            (time::micros() >= next_look).then_some(())
        })
        .await;
        next_look = time::micros() + LOOK_US;
        usb.check()?;
        for (i, port) in state.iter_mut().enumerate().take(ports) {
            look(&mut usb, &mut hub, root, i as u8 + 1, port, &places[i], keys).await?;
        }
    }
}

/// Follows what is plugged into one port of the hub. An error is one of the hub, not of a device.
async fn look(
    usb: &mut Xhci, hub: &mut Slot, root: u8, number: u8, port: &mut Port, place: &Place, keys: &Keys,
) -> Result<(), Error> {
    let status = port_status(usb, hub, number).await?;
    for feature in CHANGES.filter(|change| status >> change & 1 != 0) {
        usb.control(hub, setup(PORT_CLEAR, feature, number as u16, 0), &mut []).await?;
    }
    let gone = status & CONNECTED == 0 || status >> CHANGES.start & 1 != 0;
    if gone {
        port.failed = 0;
    }
    // A device that is still there but stopped sending starts again from its reset.
    if let Some(device) = port.device.take_if(|d| gone || d.stopped) {
        for (_, _, mut decoder) in device.sources.into_iter().flatten() {
            decoder.release(|key, down| keys.push(key, down));
        }
        keys.set_device(None);
        println!("usb: port {number}: device gone, {} other reports", device.others);
        usb.detach(device.slot.id).await?;
    }
    if status & CONNECTED == 0 || port.device.is_some() || port.failed >= TRIES {
        return Ok(());
    }
    time::pause(100_000).await; // the plug may still be moving
    usb.control(hub, setup(PORT_SET, RESET, number as u16, 0), &mut []).await?;
    let mut status = 0;
    for _ in 0..50 {
        time::pause(10_000).await;
        status = port_status(usb, hub, number).await?;
        if status >> CHANGES.start >> RESET & 1 != 0 {
            break;
        }
    }
    usb.control(hub, setup(PORT_CLEAR, CHANGES.start + RESET, number as u16, 0), &mut []).await?;
    time::pause(20_000).await;
    if status & ENABLED == 0 {
        port.failed += 1;
        println!("usb: port {number}: no device after the reset, status {status:#x}");
        return Ok(());
    }
    let speed = match status & (LOW_SPEED | HIGH_SPEED) {
        LOW_SPEED => 2,
        HIGH_SPEED => HIGH,
        _ => FULL,
    };
    match usb.attach(place, root, Position::Hub { slot: hub.id, port: number }, speed).await {
        Ok(mut slot) => match open(usb, &mut slot, place, number, keys).await {
            Ok(sources) => {
                port.device = Some(Device { slot, sources, others: 0, stopped: false });
            }
            Err(e) => {
                port.failed += 1;
                println!("usb: port {number}: {e:?}");
                usb.detach(slot.id).await?;
            }
        },
        Err(e @ Error::Timeout(_)) => return Err(e), // the controller itself
        Err(e) => {
            port.failed += 1;
            println!("usb: port {number}: no address: {e:?}");
        }
    }
    Ok(())
}

async fn port_status(usb: &mut Xhci, hub: &mut Slot, port: u8) -> Result<u32, Error> {
    let mut status = [0; 4];
    usb.control(hub, setup(PORT_GET_STATUS, 0, port as u16, 4), &mut status).await?;
    Ok(u32::from_le_bytes(status))
}

/// Finds out what a new device is and starts listening to its keys.
async fn open(usb: &mut Xhci, slot: &mut Slot, place: &Place, port: u8, keys: &Keys) -> Result<Sources, Error> {
    let start: [u8; 8] = descriptor(usb, slot, DEVICE).await?;
    if slot.speed < HIGH && start[7] != 8 {
        usb.set_control_packet(slot, start[7]).await?;
    }
    let about: [u8; 18] = descriptor(usb, slot, DEVICE).await?;
    let start: [u8; 9] = configuration(usb, slot).await?;
    let len = (u16::from_le_bytes([start[2], start[3]]) as usize).min(BUFFER);
    let mut all = [0; BUFFER];
    let all = &mut all[..len];
    let request = setup(GET_DESCRIPTOR, (CONFIGURATION as u16) << 8, 0, len as u16);
    usb.control(slot, request, all).await?;

    let mut found = [None; 4];
    let mut count = 0;
    for (source, out) in sources(all).zip(&mut found) {
        *out = Some(source);
        count += 1;
    }
    println!("usb: port {port}: device {}, speed {}, {count} key sources", Id(&about), slot.speed);
    if count == 0 {
        return Err(Error::Unsupported("device without keys, class", about[4] as u32));
    }
    let endpoints = core::array::from_fn::<_, 4, _>(|i| {
        let source = found[i].unwrap_or(found[0].expect("counted"));
        let interval = source.interval.max(1) as u32;
        // Fast devices say it in this form already, the others in ms.
        let interval = if slot.speed == HIGH { interval.min(16) - 1 } else { 3 + interval.ilog2() };
        Endpoint { number: source.endpoint, max_packet: source.max_packet, interval, memory: place.sources[i] }
    });
    let receivers = usb.open(slot, &endpoints[..count]).await?;
    usb.control(slot, setup(SET_CONFIGURATION, start[5] as u16, 0, 0), &mut []).await?;
    let mut out = [None; 4];
    for ((out, receiver), source) in out.iter_mut().zip(receivers).zip(found) {
        if let (Some(mut receiver), Some(source)) = (receiver, source) {
            println!(
                "usb: port {port}: interface {} {:?}, endpoint {}, {} bytes, interval {}",
                source.interface, source.protocol, source.endpoint, source.max_packet, source.interval
            );
            usb.receive(&mut receiver);
            *out = Some((receiver, source.protocol, Decoder::default()));
        }
    }
    let id = |at| u16::from_le_bytes([about[at], about[at + 1]]);
    keys.set_device(Some((id(8), id(10))));
    Ok(out)
}

/// Takes the reports that have come and asks for the next ones.
fn reports(usb: &mut Xhci, device: &mut Device, keys: &Keys) -> Result<(), Error> {
    for (receiver, protocol, decoder) in device.sources.iter_mut().flatten() {
        let mut data = [0; 64];
        let Some(len) = usb.received(receiver, &mut data) else { continue };
        let data = &data[..len?];
        let mut changes = 0;
        let known = decoder.report(*protocol, data, |key, down| {
            changes += 1;
            keys.push(key, down);
        });
        if !known && !data.is_empty() {
            println!("usb: unknown report {data:02x?}");
        }
        device.others += (changes == 0) as u32;
        usb.receive(receiver);
    }
    Ok(())
}

fn setup([kind, request]: [u8; 2], value: u16, index: u16, len: u16) -> [u8; 8] {
    let ([a, b], [c, d], [e, f]) = (value.to_le_bytes(), index.to_le_bytes(), len.to_le_bytes());
    [kind, request, a, b, c, d, e, f]
}

/// The first `N` bytes of a descriptor, which must be there.
async fn descriptor<const N: usize>(usb: &mut Xhci, slot: &mut Slot, kind: u8) -> Result<[u8; N], Error> {
    let mut data = [0; N];
    usb.control(slot, setup(GET_DESCRIPTOR, (kind as u16) << 8, 0, N as u16), &mut data).await?;
    if data[1] == kind { Ok(data) } else { Err(Error::Unsupported("descriptor", data[1] as u32)) }
}

/// The start of the configuration descriptor: how long the whole is, and the number to choose it by.
async fn configuration(usb: &mut Xhci, slot: &mut Slot) -> Result<[u8; 9], Error> {
    descriptor(usb, slot, CONFIGURATION).await
}

/// Vendor and product of a device descriptor.
struct Id<'a>(&'a [u8; 18]);

impl fmt::Display for Id<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let id = |at| u16::from_le_bytes([self.0[at], self.0[at + 1]]);
        write!(f, "{:04x}:{:04x}", id(8), id(10))
    }
}
