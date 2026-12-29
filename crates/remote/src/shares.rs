//! The list of storage in the network that comes back after a start: a line for each, `name TAB //server:port/share TAB user TAB hash`.

use alloc::{format, string::String, vec::Vec};
use luneo_beam_home::Share;

/// More would be another file.
const MOST: usize = 16;

pub fn write(shares: &[Share]) -> String {
    shares.iter().map(|s| {
        let port = s.port.map_or(String::new(), |p| format!(":{p}"));
        let who = s.user.as_ref().map_or(String::new(), |(user, hash)| format!("\t{user}\t{}", hash.iter().map(|b| format!("{b:02x}")).collect::<String>()));
        format!("{}\t//{}{port}/{}{who}\n", s.name, s.server, s.share)
    }).collect()
}

/// What makes no sense is left out.
pub fn read(text: &str) -> Vec<Share> {
    text.lines().filter_map(line).take(MOST).collect()
}

fn line(line: &str) -> Option<Share> {
    let mut parts = line.split('\t');
    let (name, from) = (parts.next()?, parts.next()?);
    let user = match (parts.next(), parts.next()) {
        (None, _) => None,
        (Some(user), Some(hash)) => Some((user.into(), crate::store::from_hex(hash)?)),
        _ => return None,
    };
    let (server, share) = from.strip_prefix("//")?.split_once('/')?;
    let (server, port) = match server.split_once(':') {
        Some((server, port)) => (server, Some(port.parse().ok()?)),
        None => (server, None),
    };
    let is_name = |s: &str| !s.is_empty() && !matches!(s, "." | "..") && !s.contains(['/', '\\']);
    (is_name(name) && is_name(server) && is_name(share)).then(|| Share { name: name.into(), server: server.into(), port, share: share.into(), user })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let guest = Share { name: "music".into(), server: "192.0.2.9".into(), port: Some(4450), share: "My Music".into(), user: None };
        let all = [guest.clone(), Share { name: "Größe".into(), port: None, user: Some(("kim".into(), [0xA5; 16])), ..guest }];
        assert_eq!(read(&write(&all)), all);
        assert!(!format!("{all:?}").to_lowercase().contains("a5"));
        for bad in ["x", "x\t//nas", "..\t//nas/x", "a/b\t//nas/x", "x\t//nas/x/y", "x\t//nas:99999/x", "x\t//nas/x\tkim", "x\t//nas/x\tkim\t12", "\t//nas/x", "x\t//nas/x\tkim\tüüüüüüüüüüüüüüüü"] {
            assert_eq!(read(bad), [], "{bad}");
        }
    }
}
