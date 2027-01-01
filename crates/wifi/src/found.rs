//! What a scan brings: one record for each access point, as the chip writes them.

use alloc::{string::String, vec::Vec};

/// How a network is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Open,
    /// With what everybody can break: not for us.
    Old,
    Wpa2,
    /// The newer one only, which the chip's firmware can't do by itself.
    Wpa3,
    /// With a name and a password for each person.
    Company,
}

impl Lock {
    /// Whether we can get in.
    pub fn is_ours(self) -> bool {
        matches!(self, Self::Open | Self::Wpa2)
    }
}

/// A network: the strongest of its access points.
#[derive(Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    /// In dBm: near is -40, far away -90.
    pub strength: i8,
    pub channel: u8,
    pub lock: Lock,
}

/// So many are kept.
pub(crate) const MOST: usize = 64;
/// Of a name.
pub(crate) const NAME: usize = 32;

fn half(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..)?.first_chunk().map(|b| u16::from_le_bytes(*b))
}

/// From an event of a scan, which has one record behind twelve bytes. `None`: nothing of use, such as a network without a name.
pub(crate) fn read(event: &[u8]) -> Option<Found> {
    let record = event.get(12..)?;
    let len = u32::from_le_bytes(*record.get(4..)?.first_chunk()?) as usize;
    let record = &record[..len.min(record.len())];
    let secret = half(record, 16)? & 1 << 4 != 0;
    let name = record.get(19..51)?.get(..usize::from(record[18]))?;
    // What a person can't read or type isn't shown. Nothing of it may move a cursor.
    let name = core::str::from_utf8(name).ok().filter(|n| !n.is_empty() && !n.chars().any(char::is_control))?;
    let strength = half(record, 78)? as i16;
    let channel = *record.get(88)?;
    let (from, len) = (usize::from(half(record, 116)?), u32::from_le_bytes(*record.get(120..)?.first_chunk()?) as usize);
    let rest = record.get(from..).unwrap_or(&[]);
    let lock = lock(&rest[..len.min(rest.len())], secret);
    Some(Found { name: name.into(), strength: strength.clamp(-127, 0) as i8, channel, lock })
}

/// By the elements that an access point sends with its name: a number, a length, and so many bytes.
fn lock(mut elements: &[u8], secret: bool) -> Lock {
    let mut lock = if secret { Lock::Old } else { Lock::Open };
    while let [kind, len, rest @ ..] = elements {
        let Some((element, others)) = rest.split_at_checked((*len).into()) else { break };
        if *kind == 48 {
            lock = keys(element).unwrap_or(Lock::Old);
        }
        elements = others;
    }
    lock
}

/// The element of WPA2 and WPA3: version, the cipher for all, those for one, and how to show that one may come in.
fn keys(element: &[u8]) -> Option<Lock> {
    const AES: [u8; 4] = [0, 0x0F, 0xAC, 4];
    let pairs = element.get(8..)?.get(..4 * usize::from(half(element, 6)?))?;
    let behind = &element[8 + pairs.len()..];
    let ways = behind.get(2..)?.get(..4 * usize::from(half(behind, 0)?))?;
    let has = |way: u8| ways.as_chunks().0.contains(&[0, 0x0F, 0xAC, way]);
    Some(if !pairs.as_chunks().0.contains(&AES) {
        Lock::Old
    } else if has(2) {
        Lock::Wpa2
    } else if has(8) || has(24) {
        Lock::Wpa3
    } else if has(1) || has(5) {
        Lock::Company
    } else {
        Lock::Old
    })
}

/// One more access point. Of several with the same name the strongest counts.
pub(crate) fn keep(list: &mut Vec<Found>, found: Found) {
    if let Some(same) = list.iter_mut().find(|f| f.name == found.name && f.lock == found.lock) {
        if same.strength < found.strength {
            *same = found;
        }
    } else if list.len() < MOST {
        list.push(found);
    } else if let Some(weakest) = list.iter_mut().min_by_key(|f| f.strength).filter(|f| f.strength < found.strength) {
        *weakest = found;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const WPA2: &[u8] = &[48, 20, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 2, 0, 0];

    pub fn record(name: &[u8], strength: i16, channel: u8, secret: bool, elements: &[u8]) -> Vec<u8> {
        let mut r = vec![0; 140];
        r[12 + 16] = if secret { 0x11 } else { 1 };
        r[12 + 18] = name.len() as u8;
        r[12 + 19..][..name.len()].copy_from_slice(name);
        r[12 + 78..][..2].copy_from_slice(&strength.to_le_bytes());
        r[12 + 88] = channel;
        r[12 + 116] = 128;
        r[12 + 120..][..4].copy_from_slice(&(elements.len() as u32).to_le_bytes());
        r.extend_from_slice(elements);
        let len = (r.len() - 12) as u32;
        r[16..20].copy_from_slice(&len.to_le_bytes());
        r
    }

    #[test]
    fn reads() {
        let f = read(&record(b"Example", -61, 11, true, WPA2)).unwrap();
        assert!(f.name == "Example" && f.strength == -61 && f.channel == 11 && f.lock == Lock::Wpa2);
        assert_eq!(read(&record(b"Cafe", -300, 1, false, &[0, 4, 1, 2, 3, 4])).unwrap().lock, Lock::Open);
        assert_eq!(read(&record(b"Old", 9, 1, true, &[])).unwrap().lock, Lock::Old);
        assert!(read(&record(b"", -61, 11, true, WPA2)).is_none());
        assert!(read(&record(&[0; 8], -61, 11, true, WPA2)).is_none());
        assert!(read(&record(b"a\x1B[2Jb", -61, 11, true, WPA2)).is_none());
        let mut long = record(b"Example", -61, 11, true, WPA2);
        long[12 + 18] = 33;
        assert!(read(&long).is_none());
    }

    #[test]
    fn locks() {
        let with = |ways: &[u8]| {
            let mut e = WPA2[..14].to_vec();
            e.extend([ways.len() as u8, 0]);
            ways.iter().for_each(|w| e.extend([0, 15, 172, *w]));
            e[1] = e.len() as u8 - 2;
            lock(&e, true)
        };
        assert_eq!([with(&[2]), with(&[2, 8]), with(&[8]), with(&[1]), with(&[6])], [Lock::Wpa2, Lock::Wpa2, Lock::Wpa3, Lock::Company, Lock::Old]);
        for cut in 0..WPA2.len() {
            lock(&WPA2[..cut], true);
        }
        assert_eq!(lock(&[48, 8, 1, 0, 0, 15, 172, 2, 255, 255], true), Lock::Old);
    }

    #[test]
    fn damaged_records() {
        let whole = record(b"Example", -61, 11, true, WPA2);
        for cut in 0..whole.len() {
            _ = read(&whole[..cut]);
        }
        for at in 0..whole.len() {
            for b in [0, 1, 0x7F, 0x80, 0xFF] {
                let mut r = whole.clone();
                r[at] = b;
                _ = read(&r);
            }
        }
    }

    #[test]
    fn keeps_the_strongest() {
        let one = |i: usize, strength| Found { name: alloc::format!("N{i}"), strength, channel: 1, lock: Lock::Open };
        let mut list = Vec::new();
        (0..100).for_each(|i| keep(&mut list, one(i, -90 + (i % 50) as i8)));
        assert_eq!(list.len(), MOST);
        keep(&mut list, one(49, -10));
        assert_eq!(list.iter().filter(|f| f.name == "N49").map(|f| f.strength).collect::<Vec<_>>(), [-10]);
    }
}
