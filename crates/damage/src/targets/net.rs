//! Frames of the network, the packets of a sender, and lines to other computers.

use super::{Input, KB, MB, pieces};
use crate::Target;
use crate::cable::{Both, FAR, HERE, THERE};
use luneo_beam_home::{LineId, Net, Reply, SocketAddrV4, Stage, Way};
use luneo_beam_proto as proto;
use luneo_beam_secure::{Answer, Stage as Now, Why};
use smoltcp::socket::{dhcpv4, udp};
use std::cell::RefCell;
use std::sync::OnceLock;

pub const ALL: &[Target] = &[
    Target { name: "frames", seeds: frames, run: frame, longest: 12 * KB, memory: 4 * MB, cases: 1500 },
    Target { name: "sender", seeds: packets, run: receive, longest: 8 * KB, memory: 2 * MB, cases: 5000 },
    Target { name: "helper", seeds: helped, run: help, longest: 40 * KB, memory: 4 * MB, cases: 2000 },
];

/// The sum of the internet, over parts that begin at even places.
fn sum(parts: &[&[u8]]) -> u16 {
    let all: u64 = parts.iter().flat_map(|p| p.chunks(2)).map(|b| u64::from(b[0]) << 8 | u64::from(*b.get(1).unwrap_or(&0))).sum();
    let mut all = all;
    while all > 0xFFFF {
        all = (all & 0xFFFF) + (all >> 16);
    }
    !(all as u16)
}

/// Lengths and sums of IPv4 and of what is in it.
fn mend(frame: &mut [u8], lengths: bool) {
    if frame.len() < 34 || frame[12..14] != [8, 0] {
        return;
    }
    let ip = &mut frame[14..];
    let head = ((ip[0] & 15) as usize * 4).max(20);
    if head > ip.len() {
        return;
    }
    if lengths {
        let n = ip.len() as u16;
        ip[2..4].copy_from_slice(&n.to_be_bytes());
        ip[6..8].fill(0);
    }
    ip[10..12].fill(0);
    let s = sum(&[&ip[..head]]);
    ip[10..12].copy_from_slice(&s.to_be_bytes());
    let end = (u16::from_be_bytes([ip[2], ip[3]]) as usize).clamp(head, ip.len());
    let (before, body) = ip[..end].split_at_mut(head);
    let len = (body.len() as u16).to_be_bytes();
    let kind = before[9];
    let addresses = [&before[12..20], &[0, kind], &len].concat();
    let at = match kind {
        1 => 2,
        6 => 16,
        17 => 6,
        _ => return,
    };
    if body.len() < at + 2 {
        return;
    }
    if kind == 17 && lengths && body.len() >= 6 {
        body[4..6].copy_from_slice(&len);
    }
    body[at..at + 2].fill(0);
    let s = if kind == 1 { sum(&[body]) } else { sum(&[&addresses, body]) };
    body[at..at + 2].copy_from_slice(&s.to_be_bytes());
}

/// Each of the kinds of line, and a socket for an address, as the kernel has it.
fn work(data: Option<&[u8]>, seen: &RefCell<Vec<Vec<u8>>>) {
    let mut b = Both::new();
    let dhcp = b.here.sockets.add(dhcpv4::Socket::new());
    let buffer = || udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 8], vec![0; 8192]);
    let mut own = udp::Socket::new(buffer(), buffer());
    own.bind(24198).unwrap();
    let own = b.here.sockets.add(own);
    let theirs = b.listener(23);
    b.listener(22);
    b.listener(443);
    let there = |port| SocketAddrV4::new(THERE, port);
    let ways = [
        Way::Tcp(there(23)), Way::Listen(8000), Way::Udp(Some(5000)), Way::Echo, Way::Tls { to: there(443), host: "a.example".into() }, Way::Private { to: there(563), host: "a.example".into() }, Way::Trust { to: there(1965), host: "a.example".into() },
        Way::Ssh { to: there(22), host: "pc".into(), user: "me".into(), command: None, term: "xterm".into(), size: (80, 25) },
    ];
    let lines: Vec<LineId> = ways.into_iter().filter_map(|w| b.lines.open(w).ok()).collect();
    let mut input = Input(data.unwrap_or_default());
    // What the input doesn't say comes from the good one.
    let mut answer = b"\xFF\xFB\x01hello".as_slice();
    for turn in 0..40 {
        if turn == 6 {
            b.lines.send(lines[0], b"some words");
            b.lines.send_to(lines[2], SocketAddrV4::new(THERE, 53), &[0; 40], None);
            b.lines.send_to(lines[2], SocketAddrV4::new(FAR, 53), &[0; 40], Some(1));
            b.lines.echo(lines[3], THERE, 1, 56, None);
        }
        b.turns(1);
        let socket = b.tcp(theirs);
        if socket.can_send() && !answer.is_empty() {
            let n = socket.send_slice(answer).unwrap();
            answer = &answer[n..];
        }
        match data {
            None => {
                seen.borrow_mut().extend(b.here.card.from.borrow().iter().cloned());
            }
            Some(_) => {
                let how = input.byte();
                let mut frame = input.piece().to_vec();
                if !frame.is_empty() {
                    if how & 1 == 0 {
                        mend(&mut frame, how & 2 == 0);
                    }
                    let mut queue = b.here.card.from.borrow_mut();
                    if how & 4 != 0 {
                        queue.clear();
                    }
                    queue.push_back(frame);
                }
            }
        }
        for l in &lines {
            while b.lines.news(*l).is_some() {}
            if let Stage::Asks(_) = b.lines.stage(*l) {
                b.lines.answer(*l, Reply::Yes);
            }
        }
        while b.here.sockets.get_mut::<udp::Socket>(own).recv().is_ok() {}
        _ = b.here.sockets.get_mut::<dhcpv4::Socket>(dhcp).poll();
    }
    for l in lines {
        b.lines.finish(l);
        b.lines.close(l);
    }
    b.turns(3);
}

fn frames() -> Vec<Vec<u8>> {
    static GOOD: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    let good = GOOD.get_or_init(|| {
        let seen = RefCell::new(Vec::new());
        work(None, &seen);
        seen.into_inner()
    });
    let input = |frames: &[Vec<u8>], how: u8| -> Vec<u8> { frames.iter().flat_map(|f| [&[how][..], &pieces(&[f])].concat()).collect() };
    let udp = |from: u16, to: u16, data: &[u8]| {
        let ip = [&[0x45, 0, 0, 0, 0, 0, 0, 0, 64, 17, 0, 0][..], &THERE.octets(), &HERE.octets(), &from.to_be_bytes(), &to.to_be_bytes(), &[0; 4], data].concat();
        [&[2, 0, 0, 0, 0, 17, 2, 0, 0, 0, 0, 1, 8, 0][..], &ip].concat()
    };
    let icmp = |kind: u8, code: u8, rest: &[u8]| {
        let ip = [&[0x45, 0, 0, 0, 0, 0, 0, 0, 64, 1, 0, 0][..], &THERE.octets(), &HERE.octets(), &[kind, code, 0, 0], rest].concat();
        [&[2, 0, 0, 0, 0, 17, 2, 0, 0, 0, 0, 1, 8, 0][..], &ip].concat()
    };
    // An offer, of an address with everything around it.
    let mut lease = vec![2, 1, 6, 0, 1, 2, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0, 192, 0, 2, 50];
    lease.resize(236, 0);
    lease[28..34].copy_from_slice(&[2, 0, 0, 0, 0, 17]);
    lease.extend([99, 130, 83, 99, 53, 1, 2, 54, 4, 192, 0, 2, 1, 51, 4, 0, 0, 14, 16, 1, 4, 255, 255, 255, 0, 3, 4, 192, 0, 2, 1, 6, 8, 192, 0, 2, 1, 192, 0, 2, 2, 255]);
    let quoted = [&[0; 4][..], &[0x45, 0, 0, 68, 0, 0, 0, 0, 1, 17, 0, 0], &HERE.octets(), &FAR.octets(), &5000u16.to_be_bytes(), &53u16.to_be_bytes(), &[0, 48, 0, 0]].concat();
    let made = [udp(67, 68, &lease), udp(53, 5000, &[0; 30]), udp(4000, 24198, &[1; 40]), icmp(0, 0, &[0, 1, 0, 1, 9, 9, 9, 9]), icmp(11, 0, &quoted), icmp(3, 3, &quoted), icmp(8, 0, &[0, 1, 0, 1, 5, 5])];
    vec![input(&good[..good.len().min(12)], 0), input(&good[good.len() / 2..][..good.len().min(12) / 2], 3), input(&made, 0)]
}

fn frame(data: &[u8]) {
    work(Some(data), &RefCell::default());
}

fn packets() -> Vec<Vec<u8>> {
    let info = |lines, encoding| proto::BlockInfo { session: 7, frame: 1, first_line: 0, lines, format: proto::PixelFormat::Rgb565, encoding, odd_field: false, last_block: true, len: 0 };
    let mut all: Vec<Vec<u8>> = Vec::new();
    let mut add = |write: &dyn Fn(&mut [u8]) -> Result<usize, proto::Error>| {
        let mut out = vec![0; 2000];
        let n = write(&mut out).unwrap();
        out.truncate(n);
        all.push(out);
    };
    proto::fragments(info(2, proto::Encoding::Raw), &[5; 2880]).for_each(|f| add(&|out| f.write(out)));
    let packed = [&[0xF1, 5, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20][..], &[2, 0, 0x50, 1, 2, 3, 4, 5]].concat();
    proto::fragments(info(1, proto::Encoding::Lz4), &packed).for_each(|f| add(&|out| f.write(out)));
    add(&|out| proto::SetMode { session: 7, mode: proto::Mode::PRESETS[0].1 }.write(out));
    for position in [0, 250] {
        add(&|out| proto::Audio { session: 7, position, lead: 100, data: &[3; 1000] }.write(out));
    }
    add(&|out| proto::Desk { session: 7, locked: true, shape: None, scenes: proto::SceneNames::new(["one", "two", "", "", "", "", "", "", "nine"]) }.write(out));
    vec![pieces(&all.iter().map(|p| &p[..]).collect::<Vec<_>>())]
}

fn receive(data: &[u8]) {
    let mut input = Input(data);
    let mut assembler = Box::new(proto::Assembler::<3, 16_800>::new());
    let mut sound = Box::new(proto::AudioBuffer::<4096>::new());
    let mut pixels = vec![0; 100_000];
    let mut names = proto::KeptNames::NONE;
    while !input.is_empty() {
        let packet = input.piece();
        _ = proto::version(packet);
        match proto::Packet::parse(packet) {
            Ok(proto::Packet::Lines(lines)) => {
                if let Some(block) = assembler.push(&lines) {
                    assert_eq!(block.data.len(), block.info.len as usize);
                    let n = proto::lz4::decode(block.data, &mut pixels).unwrap_or(0);
                    assert!(n <= pixels.len());
                }
            }
            Ok(proto::Packet::Audio(a)) => {
                sound.push(a.position, a.lead, a.data);
                (0..500).for_each(|_| _ = sound.pop());
            }
            Ok(proto::Packet::SetMode(m)) => {
                if let proto::Mode::Scart(s) = m.mode
                    && s.is_safe()
                {
                    _ = (m.mode.timing(), m.mode.name(), m.mode.width(), m.mode.height());
                    _ = s.signal(Default::default());
                }
            }
            Ok(proto::Packet::Desk(d)) => {
                names.keep(&d.scenes);
                names.names();
            }
            _ => (),
        }
    }
}

/// What the guest beside the kernel says that speaks TLS.
fn helped() -> Vec<Vec<u8>> {
    let answer = |stage, send: &[u8], plain: &[u8]| {
        let mut out = Vec::new();
        Answer { call: 1, stage, send, plain }.put(&mut out);
        out
    };
    let all = [answer(Now::Opening, b"hello", b""), answer(Now::Open, b"", b""), answer(Now::Open, b"some", &[7; 2000]), answer(Now::Ended, b"", b"rest")];
    let bad = [answer(Now::Opening, b"", b""), answer(Now::Failed(Why::Expired), b"", b"")];
    vec![pieces(&all.iter().map(|a| &a[..]).collect::<Vec<_>>()), pieces(&bad.iter().map(|a| &a[..]).collect::<Vec<_>>())]
}

fn help(data: &[u8]) {
    let mut input = Input(data);
    let mut b = Both::new();
    let theirs = b.listener(443);
    let line = b.lines.open(Way::Tls { to: SocketAddrV4::new(THERE, 443), host: "a.example".into() }).unwrap();
    b.turns(6);
    while !input.is_empty() {
        b.turns(1);
        if b.tcp(theirs).can_send() {
            _ = b.tcp(theirs).send_slice(b"what the server says");
        }
        b.turns(1);
        let mut question = Vec::new();
        if b.lines.question(Some(1_800_000_000), || Some([1; 32]), &mut question) {
            let mut said = input.piece().to_vec();
            // Its number is the one that was asked: both have it behind others.
            if let (Some(to), Some(from)) = (said.get_mut(4..8), question.get(44..48)) {
                to.copy_from_slice(from);
            }
            if b.lines.answered(&said).is_err() {
                b.lines.lose("it makes no sense", false);
            }
        } else {
            input.piece();
        }
        b.lines.send(line, b"a request");
        while b.lines.news(line).is_some() {}
    }
}
