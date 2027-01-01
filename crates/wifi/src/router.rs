//! For tests with a network of our own: as much of a router as one guest needs. It gives the address, and answers to ARP and ping.

use alloc::vec::Vec;

pub const HERE: [u8; 4] = [10, 77, 0, 1];
pub const GUEST: [u8; 4] = [10, 77, 0, 2];

fn sum(bytes: &[u8]) -> [u8; 2] {
    let all: u32 = bytes.chunks(2).map(|b| u32::from(b[0]) << 8 | u32::from(*b.get(1).unwrap_or(&0))).sum();
    let all = (all >> 16) + (all & 0xFFFF);
    (!((all >> 16) + all) as u16).to_be_bytes()
}

/// What goes back for a frame, if it is one of these. `mac`: ours.
pub fn reply(mac: [u8; 6], frame: &[u8]) -> Option<Vec<u8>> {
    let from = frame.get(6..12)?;
    let mut out = [from, &mac].concat();
    match frame.get(12..14)? {
        [8, 6] if frame.get(20..22)? == [0, 1] && frame.get(38..42)? == HERE => {
            out.extend_from_slice(&[8, 6, 0, 1, 8, 0, 6, 4, 0, 2]);
            out.extend_from_slice(&mac);
            out.extend_from_slice(&HERE);
            out.extend_from_slice(frame.get(22..32)?);
        }
        [8, 0] if *frame.get(14)? == 0x45 => {
            let len = usize::from(u16::from_be_bytes([frame[16], frame[17]]));
            let packet = frame.get(14..)?.get(..len)?;
            out.extend_from_slice(&[8, 0]);
            match *packet.get(9)? {
                1 if *packet.get(20)? == 8 && packet[16..20] == HERE => {
                    let mut echo = packet[20..].to_vec();
                    (echo[0], echo[2], echo[3]) = (0, 0, 0);
                    let s = sum(&echo);
                    echo[2..4].copy_from_slice(&s);
                    ip(&mut out, 1, packet[12..16].try_into().ok()?, &echo);
                }
                17 if packet.get(22..24)? == [0, 67] => ip(&mut out, 17, [255; 4], &lease(packet.get(28..)?)?),
                _ => return None,
            }
        }
        _ => return None,
    }
    Some(out)
}

fn ip(out: &mut Vec<u8>, kind: u8, to: [u8; 4], data: &[u8]) {
    let [a, b] = (20 + data.len() as u16).to_be_bytes();
    let mut head = [0x45, 0, a, b, 0, 0, 0, 0, 64, kind, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    head[12..16].copy_from_slice(&HERE);
    head[16..].copy_from_slice(&to);
    let s = sum(&head);
    head[10..12].copy_from_slice(&s);
    out.extend_from_slice(&head);
    out.extend_from_slice(data);
}

/// UDP with the answer of a DHCP server.
fn lease(asked: &[u8]) -> Option<Vec<u8>> {
    let mut options = asked.get(240..)?;
    let kind = loop {
        match options {
            [53, 1, kind, ..] => break *kind,
            [0, rest @ ..] => options = rest,
            [_, len, rest @ ..] => options = rest.get(usize::from(*len)..)?,
            _ => return None,
        }
    };
    let mut d = alloc::vec![0; 240];
    (d[0], d[1], d[2]) = (2, 1, 6);
    d[4..8].copy_from_slice(&asked[4..8]);
    // To all: it has no address yet.
    d[10] = 0x80;
    d[16..20].copy_from_slice(&GUEST);
    d[20..24].copy_from_slice(&HERE);
    d[28..44].copy_from_slice(&asked[28..44]);
    d[236..240].copy_from_slice(&[99, 130, 83, 99]);
    d.extend_from_slice(&[53, 1, if kind == 1 { 2 } else { 5 }, 54, 4]);
    d.extend_from_slice(&HERE);
    d.extend_from_slice(&[51, 4, 0, 0, 14, 16, 1, 4, 255, 255, 255, 0, 3, 4]);
    d.extend_from_slice(&HERE);
    d.push(255);
    let [a, b] = (8 + d.len() as u16).to_be_bytes();
    Some([&[0, 67, 0, 68, a, b, 0, 0][..], &d].concat())
}
