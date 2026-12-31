//! The main loop: Ethernet, DHCP, picture packets, status.
//!
//! No pairing yet: any host in the network can send a picture.

use crate::{audio::Audio, card::{self, Shelf}, cores, date, front::Front, display::Display, eth::Ethernet, global::Global, heat, led, load::Loader, osd::{self, Keys, Osd, Report}, ota::Ota, picture::Picture, post::Facts, println, record::Tape, rest, restart::{self, Start}, seat, spent::Part, status::{self, Status}, sticks::Sticks, time, uart, usb};
use alloc::{format, vec::Vec};
use luneo_beam_home::Link;
use luneo_beam_menu::Settings;
use luneo_beam_proto::{Error, MAX_PACKET, PORT, Packet, VERSION, VSYNC_LEN, Vsync, hello};
use luneo_beam_signal::output::Output;
use luneo_beam_storage::News;
use luneo_beam_synth::Event;
use smoltcp::iface::{Config, Interface, PollIngressSingleResult, PollResult, SocketSet};
use smoltcp::socket::{dhcpv4, tcp, udp};
use smoltcp::time::{Duration, Instant};
use smoltcp::wire::{DhcpOption, EthernetAddress, IpAddress, IpCidr, Ipv4Address};

static TCP_RX: Global<[u8; 65535]> = Global::new([0; 65535]);
static TCP_TX: Global<[u8; 4096]> = Global::new([0; 4096]);

/// Option of DHCP for the name.
const HOST_NAME: u8 = 12;
const LINK_CHECK_US: u64 = 250_000;
/// A sender that is silent for this long gets no more vsync reports.
const SENDER_TIMEOUT_US: u64 = 1_000_000;

/// How often a sender of another version gets an answer.
const HELLO_US: u64 = 500_000;

/// How often the texts of the menu are written while they are on the screen.
const REPORT_US: u64 = 500_000;
/// Every notice about a stick stays for a while.
const NOTICE_US: u64 = 2_500_000;

/// What the last second brought.
#[derive(Default)]
struct Second {
    frames: u32,
    torn: u32,
    lost: u32,
    missing: u32,
    longest: u64,
}

/// # Safety
/// Once.
pub unsafe fn run(mut eth: Ethernet, mac: [u8; 6], mut display: Display, boot: Start, settings: Settings) -> ! {
    // SAFETY: the caller calls once.
    let (mut picture, mut audio) = unsafe { (Picture::new(), Audio::new()) };
    let mut tape = Tape::new(&mut audio);
    let now = || Instant::from_micros(time::micros() as i64);

    let mut config = Config::new(EthernetAddress(mac).into());
    config.random_seed = time::micros() ^ u64::from_be_bytes([0, 0, mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]]);
    let mut interface = Interface::new(config, &mut eth, now());

    // Emptied after every frame, so few packets fit in it on purpose.
    let (mut rx_meta, mut tx_meta) = ([udp::PacketMetadata::EMPTY; 4], [udp::PacketMetadata::EMPTY; 4]);
    let (mut rx_data, mut tx_data) = ([0; 4 * MAX_PACKET], [0; MAX_PACKET]);
    let mut socket = udp::Socket::new(
        udp::PacketBuffer::new(&mut rx_meta[..], &mut rx_data[..]),
        udp::PacketBuffer::new(&mut tx_meta[..], &mut tx_data[..]),
    );
    socket.bind(PORT).expect("a valid port");
    let (mut date_rx_meta, mut date_tx_meta) = ([udp::PacketMetadata::EMPTY; 2], [udp::PacketMetadata::EMPTY; 1]);
    let (mut date_rx, mut date_tx) = ([0; 4 * date::LEN], [0; date::LEN]);
    let mut date_socket = udp::Socket::new(
        udp::PacketBuffer::new(&mut date_rx_meta[..], &mut date_rx[..]),
        udp::PacketBuffer::new(&mut date_tx_meta[..], &mut date_tx[..]),
    );
    date_socket.bind(date::PORT).expect("a valid port");
    let mut asking = date::Asking::default();
    let name = card::name(boot.origin == restart::Origin::Trial).map_or_else(
        // What it is called is on the card: it must not answer to another one's name.
        |_| format!("beam-{:02x}{:02x}{:02x}", mac[3], mac[4], mac[5]),
        |name| name.unwrap_or_else(|| status::NAME.into()),
    );
    println!("called {name}");
    let options = [DhcpOption { kind: HOST_NAME, data: name.as_bytes() }];
    let mut dhcp = dhcpv4::Socket::new();
    dhcp.set_outgoing_options(&options);
    // A switch may drop the first request right after the link came up, and the default is to wait 10 s.
    let mut retry = dhcp.get_retry_config();
    retry.discover_timeout = Duration::from_secs(2);
    dhcp.set_retry_config(retry);
    // SAFETY: the caller calls once.
    let (tcp_rx, tcp_tx) = unsafe { (TCP_RX.get(), TCP_TX.get()) };
    let tcp = tcp::Socket::new(tcp::SocketBuffer::new(&mut tcp_rx[..]), tcp::SocketBuffer::new(&mut tcp_tx[..]));
    // Grows with the lines of the shell.
    let mut sockets = SocketSet::new(Vec::new());
    let socket = sockets.add(socket);
    let dhcp = sockets.add(dhcp);
    let tcp = sockets.add(tcp);
    let date_socket = sockets.add(date_socket);
    let mut ssh = crate::ssh::Sockets::new(&mut sockets);
    let mut ota = Ota::new(boot);

    let mut loader = Loader::new(boot.tree);
    let start = time::micros();
    let mut next_link_check = 0;
    let mut sender = None;
    let mut next_hello = 0;
    let (mut shown_ready, mut least_ready, mut repeated, mut period_ns) = (0, u32::MAX, 0, 0);
    let mut status = Status::new();
    let mut seconds = 0;
    let mut discarded = eth.discarded();
    let mut dropped = 0;
    let mut audio_missing = 0;
    let mut longest = 0;
    let (keys, sticks): (&Keys, &Sticks) = usb::host();
    let mut osd = Osd::new(settings, &mut audio, &mut display);
    if card::settings_are_old() {
        // They come to the new place as if somebody had changed them.
        osd.change_nothing();
    }
    osd.beam.receive(cfg!(feature = "receive") || card::receive(boot.origin == restart::Origin::Trial));
    let mut front = Front::new(&display, &osd, boot.origin);
    let mut next_words = 0;
    // SAFETY: the caller calls once.
    let mut shelf = unsafe { Shelf::new(sticks) };
    shelf.apps.stays = boot.origin == restart::Origin::Card;
    let (mut report, mut next_report, mut last) = (Report::default(), 0, Second::default());
    let mut told = 0;
    let mut usb_longest = 0;
    let mut bluetooth = crate::bluetooth::Bluetooth::new(osd.beam.radio.clone());
    let mut heat = heat::Watch::default();
    let mut last_turn = time::micros();
    let mut asleep = (0, time::micros());
    // Servers for names.
    let mut names = Vec::new();
    let mut parts = crate::world::Parts::default();
    let mut https = crate::https::Https::default();
    rest::start(boot.bootloader.is_some());
    loop {
        parts.turn();
        let turn = time::micros();
        #[cfg(feature = "bench")]
        crate::bench::sample();
        longest = longest.max(turn - last_turn);
        #[cfg(feature = "test-keys")]
        crate::world::PARTS[0].fetch_max(turn - last_turn, core::sync::atomic::Ordering::Relaxed);
        last_turn = turn;
        cores::check();
        // A bounded number of frames, so the rest gets its turn under full load.
        for _ in 0..16 {
            match interface.poll_ingress_single(now(), &mut eth, &mut sockets) {
                PollIngressSingleResult::None => break,
                PollIngressSingleResult::PacketProcessed => {}
                PollIngressSingleResult::SocketStateChanged => {
                    let socket = sockets.get_mut::<udp::Socket>(socket);
                    while let Ok((data, from)) = socket.recv() {
                        // The display belongs to one sender until that one is silent.
                        let only = sender.map(|(_, session, _)| session);
                        picture.count(data.len());
                        #[cfg(feature = "test-keys")]
                        if osd::test_key(keys, data) || bluetooth.pretend(data, keys, &mut osd.beam.door.air) {
                            continue;
                        }
                        if !osd.beam.receiving {
                            continue;
                        }
                        let packet = Packet::parse(data);
                        if let Err(Error::Version(theirs)) = packet {
                            // One that sends in our version has the display, and the other one nothing to say.
                            if only.is_none() && time::micros() >= next_hello {
                                next_hello = time::micros() + HELLO_US;
                                if status.version(theirs) {
                                    println!("a sender at {} speaks version {theirs} of the protocol, this receiver {VERSION}", from.endpoint);
                                }
                                let session = luneo_beam_proto::session(data).unwrap_or(0);
                                let _ = socket.send_slice(&hello(session), from.endpoint);
                            }
                            continue;
                        }
                        if let Ok(Packet::Desk(desk)) = &packet {
                            if only == Some(desk.session) {
                                osd.desk(desk, picture.asked(), time::micros());
                            }
                            continue;
                        }
                        // Of the other output: no picture comes of it, so the screen stays with whoever has it. The sender hears which mode there is,
                        // as always, and that it isn't its own.
                        if let Ok(Packet::SetMode(asked)) = &packet
                            && !display.has(Output::of(asked.mode))
                        {
                            if only.is_none_or(|session| session == asked.session) {
                                if status.refused(asked.mode) {
                                    println!("a sender at {} wants {}, which is for the other output", from.endpoint, asked.mode);
                                }
                                let report = Vsync {
                                    session: asked.session, seq: display.count(), time_us: time::micros(), period_ns: display.period_ns() as u32, shown_frame: 0,
                                    missing_lines: 0, mode: display.mode(), lower_field: false, ready_us: 0, audio: None, remote: Some(osd.remote(display.mode())),
                                };
                                let mut packet = [0; VSYNC_LEN];
                                if report.write(&mut packet).is_ok() {
                                    let _ = socket.send_slice(&packet, from.endpoint);
                                }
                            }
                            continue;
                        }
                        let sound = matches!(packet, Ok(Packet::Audio(_)));
                        if let Some(session) = picture.packet(packet, only, &mut display, &mut audio) {
                            if only.is_none()
                                && let (IpAddress::Ipv4(ip), Some(own)) = (from.endpoint.addr, interface.ipv4_addr())
                            {
                                eth.introduce(ip.octets(), (mac, own.octets()));
                            }
                            // Sound may come from another port, but the reports go to the picture's.
                            let endpoint = sender.filter(|_| sound).map_or(from.endpoint, |(endpoint, ..)| endpoint);
                            sender = Some((endpoint, session, time::micros()));
                            let IpAddress::Ipv4(ip) = from.endpoint.addr;
                            status.sender(ip, &mut audio);
                        }
                    }
                }
            }
        }
        parts.done(Part::Network, "the network");
        let beam = &mut osd.beam;
        beam.lines.login = front.remote.login();
        beam.lines.poll(&mut interface, &mut sockets, &mut beam.door);
        parts.done(Part::Network, "lines");
        audio.poll();
        parts.done(Part::Sound, "sound");
        #[cfg(feature = "test-keys")]
        if crate::world::BOTH.swap(false, core::sync::atomic::Ordering::Relaxed) {
            display.set_output(None);
        }
        #[cfg(feature = "test-keys")]
        if let Some(mode) = crate::world::MODE.0.take().filter(|m| display.has(Output::of(*m))) {
            picture.hold(mode, &mut display);
        }
        display.poll();
        parts.done(Part::Drawing, "the display");
        audio.follow_display(&display, osd.sound_out());
        (audio.desk.level, audio.desk.manner) = (osd.system_sound(), osd.manner());
        parts.done(Part::Sound, "sound over HDMI");
        let vsync = display.vsync();
        if let Some(vsync) = vsync {
            let page = picture.page(vsync.page);
            let ready = core::mem::replace(&mut shown_ready, page.ready_us) != page.ready_us && page.ready_us > 0;
            let ready_us = if ready { vsync.time_us.saturating_sub(page.ready_us) as u32 } else { 0 };
            sender = sender.filter(|(_, _, heard)| osd.beam.receiving && time::micros() - heard < SENDER_TIMEOUT_US);
            if let Some((endpoint, session, _)) = sender {
                if ready {
                    least_ready = least_ready.min(ready_us);
                    picture.count.made.add(1, page.ready_us);
                } else {
                    repeated += 1;
                    picture.count.gaps = picture.count.gaps.wrapping_add(1);
                }
                let missing_lines = picture.missing(vsync.page, display.fb.height);
                let report = Vsync {
                    session,
                    seq: vsync.seq,
                    time_us: vsync.time_us,
                    period_ns: vsync.period_ns,
                    shown_frame: page.frame,
                    missing_lines,
                    mode: display.mode(),
                    lower_field: vsync.lower_field,
                    ready_us,
                    audio: audio.report(),
                    remote: Some(osd.remote(display.mode())),
                };
                let mut packet = [0; VSYNC_LEN];
                if report.write(&mut packet).is_ok() {
                    let _ = sockets.get_mut::<udp::Socket>(socket).send_slice(&packet, endpoint);
                }
            }
            #[cfg(feature = "test-keys")]
            osd.look_at_fields(&vsync, &mut display);
            period_ns = vsync.period_ns;
            if sender.is_none() && !picture.playing && !front.is_shown() {
                status.vsync(vsync.seq, &display, &mut audio);
            }
        }
        parts.done(Part::Drawing, "the vsync");
        tape.look(vsync, osd.private(), &mut display, &mut audio);
        status.poll(&mut display, &mut picture);
        if osd.wants_report() && turn >= next_report {
            next_report = turn + REPORT_US;
            let sending = sender.is_some().then(|| status.last_sender()).flatten();
            report = write_report(&display, &last, sending, interface.ipv4_addr(), eth.link().map(|l| l.mbit), keys, &mut status);
            if let Some(name) = tape.name() {
                osd::line(&mut report, "Recorded", format_args!("by {name}"));
            }
        }
        if turn >= next_words {
            next_words = turn + REPORT_US;
            let words = status.reception(eth.link().map(|l| l.mbit), interface.ipv4_addr());
            if words != osd.beam.reception {
                if osd.beam.receiving {
                    println!("receive: {words}");
                }
                osd.beam.reception = words;
            }
        }
        crate::date::set_zone(osd.zone());
        let part = |_n: usize, _since: u64| {
            #[cfg(feature = "test-keys")]
            crate::world::PARTS[_n].fetch_max(time::micros() - _since, core::sync::atomic::Ordering::Relaxed);
        };
        part(1, turn);
        parts.done(Part::Drawing, "recording and reports");
        let before = time::micros();
        osd.poll(keys, &report, sender.is_some(), &mut display, &mut picture, &mut audio, &mut shelf);
        part(2, before);
        parts.done(Part::Drawing, "game and menu");
        let before = time::micros();
        let facts = Facts { mbit: eth.link().map(|l| l.mbit), address: interface.ipv4_addr(), zone: osd.zone(), is_new: osd.is_new() };
        front.poll(facts, keys, sender.is_some(), &mut osd, &mut status, &mut display, &mut picture, &mut audio, &mut shelf);
        picture.menu_open = osd.is_used();
        part(3, before);
        parts.done(Part::Shell, "the shell");
        ota.poll(sockets.get_mut::<tcp::Socket>(tcp), PORT, &mut audio, &mut shelf, |shelf, cut| {
            // The next kernel begins with whole ones.
            let done = !display.is_changing() && osd.leave(shelf, cut);
            if done {
                shelf.sync();
            }
            done
        });
        parts.done(Part::Kernel, "updates");
        ssh.poll(&mut sockets, &mut front.remote, &osd.beam.door);
        parts.done(Part::Ssh, "SSH");
        tape.poll(&mut sockets, &mut front.remote, &mut osd.beam.door, &mut audio);
        if tape.take_restart() {
            ota.restart();
        }
        if ota.trial(interface.ipv4_addr().is_some(), &mut audio, &mut shelf) {
            osd.tell(format_args!("The processor's clock stays"));
        }
        osd.clock = ota.clock();
        if osd.beam.off.is_leaving() {
            // Whoever is still connected hears that it is over.
            for (_, socket) in sockets.iter_mut() {
                if let smoltcp::socket::Socket::Tcp(socket) = socket {
                    socket.close();
                }
            }
        }
        parts.done(Part::Kernel, "recording and clock");
        asking.poll(sockets.get_mut::<udp::Socket>(date_socket));
        https.turn(&mut osd.beam.lines, &mut shelf);
        osd.beam.tools.turn();
        let beam = &mut osd.beam;
        beam.lines.poll(&mut interface, &mut sockets, &mut beam.door);
        shelf.nets.poll(&mut interface, &mut sockets, &names, &mut beam.door, shelf.careful, date::now());
        interface.poll_maintenance(now());
        for _ in 0..tape.packets().max(ssh.packets(&sockets)).max(shelf.nets.packets(&sockets)) {
            if interface.poll_egress(now(), &mut eth, &mut sockets) == PollResult::None {
                break;
            }
        }

        parts.done(Part::Network, "what is sent");
        match sockets.get_mut::<dhcpv4::Socket>(dhcp).poll() {
            None => {}
            Some(dhcpv4::Event::Configured(lease)) => {
                println!("address {} port {PORT}, {} ms after the start", lease.address, time::micros() / 1000 - start / 1000);
                interface.update_ip_addrs(|a| {
                    a.clear();
                    let _ = a.push(IpCidr::Ipv4(lease.address));
                });
                osd.beam.door.name.clone_from(&name);
                osd.beam.door.address = Some(format!("{}", lease.address.address()));
                names = lease.dns_servers.to_vec();
                osd.beam.lines.set_link(Some(Link {
                    address: lease.address.address(),
                    prefix: lease.address.prefix_len(),
                    router: lease.router,
                    names: names.clone(),
                    mac,
                }));
                asking.router(lease.router);
                interface.routes_mut().remove_default_ipv4_route();
                if let Some(router) = lease.router {
                    let _ = interface.routes_mut().add_default_ipv4_route(router);
                }
            }
            Some(dhcpv4::Event::Deconfigured) => {
                osd.beam.door.address = None;
                osd.beam.lines.set_link(None);
                interface.update_ip_addrs(|a| a.clear());
                interface.routes_mut().remove_default_ipv4_route();
            }
        }

        let up = time::micros() - start;
        if up >= next_link_check {
            next_link_check = up + LINK_CHECK_US;
            restart::watchdog();
            if eth.update_link() {
                match eth.link() {
                    Some(l) => println!("link {} Mbit/s{}", l.mbit, if l.full_duplex { "" } else { " half duplex" }),
                    None => println!("link down"),
                }
                // Maybe another network: ask again.
                sockets.get_mut::<dhcpv4::Socket>(dhcp).reset();
            }
        }
        parts.done(Part::Network, "the link");
        led::set(up / 500_000 % 2 == 1);
        heat.poll();
        osd.chip = heat.last.map(|h| h.chip());
        if up / 1_000_000 > seconds {
            seconds = up / 1_000_000;
            let frames = status.take_frames();
            if seconds <= 3 || seconds.is_multiple_of(60) {
                println!("up {seconds} s, start screen {frames} frames/s, longest turn {longest} us, usb {usb_longest} us, asleep {} %", (rest::asleep() - asleep.0) * 100 / (turn - asleep.1).max(1));
                asleep = (rest::asleep(), turn);
                usb_longest = 0;
                status.tell_saver();
            }
            // Right away when the firmware slows the processor down or lets it go again, and how warm it is with each line above.
            if seconds.is_multiple_of(10) || osd.has_overlay() {
                heat.ask(seconds.is_multiple_of(60));
            }
            if interface.ipv4_addr().is_none() && seconds.is_multiple_of(10) {
                eth.log_counters();
            }
            let s = picture.take_stats();
            picture.count.late = picture.count.late.wrapping_add(s.skipped);
            if audio.missing() != audio_missing {
                println!("audio: {} samples came too late or never", audio.missing().wrapping_sub(audio_missing));
                audio_missing = audio.missing();
            }
            let (lost, given_up) = (eth.discarded().wrapping_sub(discarded), picture.dropped() - dropped);
            (discarded, dropped) = (eth.discarded(), picture.dropped());
            // A PC that only asks each second who is there would fill the log, and nobody could read the start any more.
            let is_greeting = s.packets == 1 && s.frames + s.torn + s.skipped + s.foreign + s.bad == 0;
            if s.packets > 0 && !is_greeting || lost > 0 {
                println!(
                    "picture: {} frames, {} torn, {} skipped, {repeated} repeated, ready {} us before vsync, period {period_ns} ns; \
                     {} packets, {} kbit; blocks incomplete {given_up}, discarded {lost}, longest turn {longest} us, foreign {}, bad {}",
                    s.frames, s.torn, s.skipped, if least_ready == u32::MAX { 0 } else { least_ready },
                    s.packets, s.bytes / 125, s.foreign, s.bad
                );
                (least_ready, repeated) = (u32::MAX, 0);
            }
            last = Second { frames: s.frames, torn: s.torn, lost, missing: audio.missing(), longest };
            longest = 0;
        }
        parts.done(Part::Kernel, "the log");
        let before = time::micros();
        usb::turn();
        parts.done(Part::Usb, "USB");
        sticks.poll(time::micros());
        seat::poll(boot.origin);
        if before > told + NOTICE_US && let Some(notice) = sticks.take_notice() {
            told = before;
            osd.tell(format_args!("{notice}"));
        }
        if let Some(news) = sticks.take_news() {
            crate::audio::tell(match news {
                News::Came => Event::DiskIn,
                News::Went => Event::DiskOut,
                News::Lost => Event::Lost,
            });
        }
        for line in sticks.take_log() {
            println!("usb: {line}");
        }
        let took = time::micros() - before;
        usb_longest = usb_longest.max(took);
        #[cfg(feature = "test-keys")]
        crate::world::PARTS[4].fetch_max(took, core::sync::atomic::Ordering::Relaxed);
        parts.done(Part::Usb, "sticks");
        let before = time::micros();
        bluetooth.poll(osd.bluetooth(), mac, keys, &mut shelf, &mut osd.beam.door.air);
        part(5, before);
        parts.done(Part::Bluetooth, "the radio");
        uart::poll();
        loader.poll();
    }
}

fn write_report(
    display: &Display, last: &Second, sender: Option<Ipv4Address>, own: Option<Ipv4Address>, mbit: Option<u32>, keys: &Keys, status: &mut Status,
) -> Report {
    let mut r = Report::default();
    let mode = display.mode();
    let (mhz, hz) = (1_000_000_000_000 / display.period_ns(), 1_000_000_000 / display.line_ns());
    let line = |r: &mut Report, name: &str, value: core::fmt::Arguments| osd::line(r, name, value);
    match display.mode_name() {
        Some(name) => line(&mut r, "Mode", format_args!("{name}")),
        None => line(&mut r, "Mode", format_args!("{}x{}", mode.width(), mode.height())),
    }
    if let Some(output) = display.output() {
        line(&mut r, "Output", format_args!("{output}"));
    }
    line(&mut r, "Rate", format_args!("{}.{:03} Hz", mhz / 1000, mhz % 1000));
    line(&mut r, "Lines", format_args!("{}.{:03} kHz", hz / 1000, hz % 1000));
    match own {
        Some(a) => line(&mut r, "Address", format_args!("{a}")),
        None => line(&mut r, "Address", format_args!("none")),
    }
    match mbit {
        Some(m) => line(&mut r, "Link", format_args!("{m} Mbit/s")),
        None => line(&mut r, "Link", format_args!("down")),
    }
    match sender {
        Some(a) => line(&mut r, "Sender", format_args!("{a}")),
        None => line(&mut r, "Sender", format_args!("nobody")),
    }
    line(&mut r, "Frames", format_args!("{}/s, {} torn", last.frames, last.torn));
    line(&mut r, "Lost", format_args!("{} packets", last.lost));
    line(&mut r, "Sound", format_args!("{} missing", last.missing));
    line(&mut r, "Loop", format_args!("{}.{} ms", last.longest / 1000, last.longest % 1000 / 100));
    match keys.device() {
        Some((vendor, product)) => line(&mut r, "Remote", format_args!("{vendor:04x}:{product:04x}")),
        None if keys.radio() == Some(true) => line(&mut r, "Remote", format_args!("by radio")),
        None => line(&mut r, "Remote", format_args!("none")),
    }
    status.write_system(|name, value| osd::line(&mut r, name, value));
    r
}
