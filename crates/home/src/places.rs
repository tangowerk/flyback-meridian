//! Where Flyback keeps what it needs itself: one folder of the card. Whoever adds a file adds it here, and what is said here goes for everybody: who may
//! see and change it, and where an older kernel looks for it.
//!
//! What the firmware starts from and what an update needs stays in the root: `config.txt`, `tryboot.txt`, the kernels, `update.pub`, `overlays`. The mark
//! of a disk that is a home stays in the root of that disk (`beam-home.txt`), as whoever looks for it doesn't know yet what that disk is.
//!
//! Until 2026-12 all of it lay in the root and in `/ssh`. `flyback_files::Moving` brings it here at the first start and keeps the old places
//! as a copy for older kernels, see there.

use alloc::string::String;

pub const SYSTEM: &str = "/system";
/// For what has to do with SSH and nothing else.
pub const SSH: &str = "/system/ssh";
/// What the radio's chip needs of its maker. The only folder here in which everybody may change something.
pub const FIRMWARE: &str = "/system/firmware";
pub const LICENSES: &str = "/system/licenses";
/// All that are to be there.
pub const FOLDERS: [&str; 4] = [SYSTEM, SSH, FIRMWARE, LICENSES];

/// The secret half of this device's key.
pub const HOST: &str = "/system/ssh/host";
/// The same of the key that this device shows others.
pub const LOGIN: &str = "/system/ssh/login";
/// Who may come in.
pub const KNOWN: &str = "/system/ssh/authorized_keys";
/// Other computers.
pub const HOSTS: &str = "/system/ssh/known_hosts";
/// Storage in the network, with what opens it.
pub const SHARES: &str = "/system/mounts";
/// Who can be called by a name: written by people, for `dial` and for the modems of machines.
pub const DIAL: &str = "/home/dial.txt";
/// The gopher places that somebody keeps, the news server and what is read there, a text that isn't sent yet, and the server for IRC.
pub const GOPHER: &str = "/home/gopher.txt";
/// The certificates of its servers in Gemini.
pub const GEMINI: &str = "/home/.gemini";
pub const NEWS: &str = "/home/news.txt";
pub const NEWS_READ: &str = "/home/.newsrc";
pub const NEWS_DRAFT: &str = "/home/article.txt";
pub const IRC: &str = "/home/irc.txt";
/// Which drives are at the Greaseweazle: `a 3.5hd`.
pub const FLOPPY: &str = "/home/floppy.txt";
/// Where else programs are looked for.
pub const SOURCES: &str = "/home/sources.txt";
/// An address in the network that somebody has set, and a name. Without it both are as config.txt and the network say.
pub const NETWORK: &str = "/system/network";
/// What apps may do: `weather yes`.
pub const PERMISSIONS: &str = "/system/permissions";
/// Whom at home the commands for the old services may call without a question: `news 192.0.2.7:119`.
pub const VISITS: &str = "/system/visits";
/// The apps that signed updates have brought: `NEOGEO` and a sum. Whoever could write there would make an app Flyback's own.
pub const PROGRAMS: &str = "/system/programs";
/// The apps that a kernel has found in `/apps` which older ones had in themselves.
pub const APART: &str = "/system/apart.txt";
/// Paired devices, with their keys.
pub const PAIRED: &str = "/system/bluetooth";
/// Which disk is the home. Without it the card is.
pub const HOME: &str = "/system/home.txt";
pub const RADIO: &str = "/system/firmware/BCM4345C0.hcd";
/// The networks without a cable that this device goes to, with their passwords.
pub const WIFI: &str = "/system/wifi";
/// Which computer answers for Stan, with the key for it.
pub const STAN: &str = "/system/stan";
/// What was said with him: the user's own.
pub const TALK: &str = "/home/.stan";
/// What the chip needs for that of its maker: its firmware, how the board is made, and which channels may be used where.
pub const WIFI_FILES: [&str; 3] = ["/system/firmware/cyfmac43455-sdio-minimal.bin", "/system/firmware/brcmfmac43455-sdio.txt", "/system/firmware/cyfmac43455-sdio.clm_blob"];
/// The settings, written in turn, so that one is whole when the power goes. The newer one counts, by the number in it.
pub const SETTINGS: [&str; 2] = ["/system/BEAM-A.CFG", "/system/BEAM-B.CFG"];
/// Says how far the move is.
pub const MOVED: &str = "/system/moved.txt";
/// There while the file of the start runs. If it is there at a start, the one before didn't get through it.
pub const BEGUN: &str = "/system/begun.txt";

/// What was in `/tmp`, until it is gone.
pub const OLD_TMP: &str = "/system/old-tmp";
/// Empty after each start from the card.
pub const TMP: &str = "/tmp";

/// The user's folders, which are there from the first start on.
pub const USERS: [&str; 9] = ["/games", "/roms", "/saves", "/music", "/pictures", "/apps", "/home", BIN, TMP];
/// The user's scripts. They were in the other one until 2026-12.
pub const BIN: &str = "/home/bin";
pub const OLD_BIN: &str = "/programs";
/// The user's own: runs with the start.
pub const AUTOEXEC: &str = "/home/autoexec.sh";

/// Nobody gets to read these, also while the new one is written: only the server for SSH.
const SECRETS: [&str; 6] = [HOST, LOGIN, SHARES, PAIRED, WIFI, STAN];

/// Where the same was before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Before {
    pub old: &'static str,
    pub now: &'static str,
    /// Whether it is this device's own, and may be taken back: then the old one always says the same as the new one, or is gone. The others come with
    /// the image and only have to be there.
    pub is_own: bool,
}

const fn own(old: &'static str, now: &'static str) -> Before {
    Before { old, now, is_own: true }
}

const fn shipped(old: &'static str, now: &'static str) -> Before {
    Before { old, now, is_own: false }
}

/// The note of the home was `/beam-home.txt` on a card. On a disk that Flyback is started from that is the disk's own mark, and it was `/beam-start.txt`.
pub const OLD_HOME: [&str; 2] = ["/beam-home.txt", "/beam-start.txt"];
/// The folders in which only these were.
pub const OLD_FOLDERS: [&str; 2] = ["/ssh", "/firmware"];
/// In the root, with the same names.
pub const OLD_SETTINGS: [&str; 2] = ["/BEAM-A.CFG", "/BEAM-B.CFG"];
/// No kernel reads these: they move, without a copy.
pub const TEXTS: [(&str, &str); 3] = [("/gpl-3.0.txt", "/system/licenses/gpl-3.0.txt"), ("/licenses.txt", "/system/licenses/licenses.txt"), ("/LICENCE.broadcom", "/system/licenses/LICENCE.broadcom")];

/// What moved, the smallest first. `usb`: Flyback was started from a USB disk.
pub fn before(usb: bool) -> [Before; 10] {
    [
        own("/ssh/host", HOST),
        own("/ssh/login", LOGIN),
        own("/ssh/authorized_keys", KNOWN),
        own("/ssh/known_hosts", HOSTS),
        own("/ssh/mounts", SHARES),
        own("/ssh/apps", PERMISSIONS),
        own("/ssh/bluetooth", PAIRED),
        own(OLD_HOME[usb as usize], HOME),
        shipped("/firmware/LICENSE.cypress", "/system/firmware/LICENSE.cypress"),
        shipped("/firmware/BCM4345C0.hcd", RADIO),
    ]
}

/// Whether `MOVED` says that these places count, and not the old ones.
pub fn has_moved(note: &str) -> bool {
    note.lines().any(|l| matches!(l.trim(), "state: moved" | "state: alone"))
}

/// The names in a path, as a FAT writer has them: dots and spaces at the end don't count.
fn names(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').map(|p| p.trim_end_matches(['.', ' '])).filter(|p| !p.is_empty())
}

/// The same path without them.
pub fn plain(path: &str) -> String {
    names(path).fold(String::new(), |all, name| all + "/" + name)
}

fn is_in(path: &str, folder: &str) -> bool {
    let mut path = names(path);
    names(folder).all(|f| path.next().is_some_and(|p| p.eq_ignore_ascii_case(f)))
}

/// Whether it belongs to Flyback itself, here or in the old place: others may look, but let nobody in by writing there.
pub fn is_ours(path: &str) -> bool {
    (is_in(path, SYSTEM) || is_in(path, OLD_FOLDERS[0])) && !(is_in(path, FIRMWARE) && names(path).count() > names(FIRMWARE).count())
}

/// Files in the root that the Pi starts from, or that say how: nobody may remove them.
pub fn is_vital(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let (stem, ending) = name.rsplit_once('.').unwrap_or((&name, ""));
    matches!(ending, "elf" | "dat" | "dtb" | "cfg") || ending == "img" && stem.starts_with("kernel") || matches!(&name[..], "config.txt" | "tryboot.txt" | "cmdline.txt" | "bootcode.bin" | "update.pub")
}

/// Whether a Pi would take a file of this name in the root for something to start or to renew itself from, though nothing of ours is called like this.
pub fn is_firmware(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(&name[..], "recovery.bin" | "autoboot.txt" | "bootcode4.bin") || ["pieeprom.", "vl805.", "armstub"].iter().any(|s| name.starts_with(s))
}

/// Whether something in the root isn't the user's: it is only listed for whoever asks for all.
pub fn is_inner(name: &str) -> bool {
    let name = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    // A file of the user's may end like one of the firmware's.
    let is_pi = is_vital(&name) && (name.ends_with(".img") || ["start", "fixup", "bcm2", "beam-", "config.", "tryboot.", "cmdline.", "bootcode.", "update."].iter().any(|s| name.starts_with(s)));
    let root = |path: &str| path.strip_prefix('/').is_some_and(|p| p.eq_ignore_ascii_case(&name));
    is_pi || matches!(&name[..], "overlays" | "kernel.new" | "system volume information") || [SYSTEM, TMP].iter().chain(&OLD_FOLDERS).chain(&OLD_HOME).any(|p| root(p)) || TEXTS.iter().any(|t| root(t.0))
}

/// Whether nobody gets to read it. By the name alone, wherever in our folders that is, and also by the short one that a FAT card has for a longer one.
pub fn is_secret(path: &str) -> bool {
    let Some(name) = names(path).last() else { return false };
    let name = name.rsplit_once('.').filter(|(_, ending)| ending.eq_ignore_ascii_case("new")).map_or(name, |(name, _)| name);
    is_ours(path) && (name.contains('~') || SECRETS.iter().filter_map(|s| names(s).last()).any(|s| s.eq_ignore_ascii_case(name)))
}

/// Whether a change there may have to be copied to the old place. What is still being written has another name.
pub fn is_followed(path: &str) -> bool {
    before(false).iter().any(|b| b.is_own && is_in(path, b.now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose_it_is_in_the_root() {
        for name in ["config.txt", "KERNEL8.IMG", "kernelb.img", "KERNEL.NEW", "start4.elf", "fixup4.dat", "bcm2711-rpi-4-b.dtb", "overlays", "System", "ssh", "firmware", "BEAM-A.CFG", "beam-home.txt", "beam-start.txt", "licenses.txt", "LICENCE.broadcom", "tmp", "update.pub"] {
            assert!(is_inner(name), "{name}");
        }
        for name in USERS.iter().filter(|f| **f != TMP).map(|f| &f[1..]).chain(["programs", "usb", "net", "c64", "map.dat", "game.cfg", "disk.img", "notes.txt", "starts", "systems", "config"]) {
            assert!(!is_inner(name), "{name}");
        }
    }

    #[test]
    fn who_may_do_what() {
        for (path, ours, secret) in [
            ("/", false, false), ("/config.txt", false, false), ("/home/system/host", false, false), ("/systems/host", false, false), ("/sshx", false, false),
            ("/system", true, false), ("/SYSTEM/", true, false), ("//system. /ssh", true, false), (KNOWN, true, false), (HOME, true, false), (SETTINGS[1], true, false), (PROGRAMS, true, false),
            (HOST, true, true), ("/System/SSH/Login.", true, true), ("/system/mounts.new", true, true), ("/system/bluetooth.NEW", true, true), (WIFI, true, true), ("/System/WIFI.new", true, true), (STAN, true, true), ("/SYSTEM/Stan.NEW", true, true), (TALK, false, false), (WIFI_FILES[0], false, false), ("/system/ssh/host.new", true, true),
            ("/ssh/host", true, true), ("/ssh/mounts", true, true), ("/ssh/apps", true, false), ("/ssh./bluetooth", true, true), ("/system/BLUETO~1", true, true), ("/ssh/blueto~2.new", true, true),
            // Whoever got the file from the chip's maker puts it there.
            (FIRMWARE, true, false), (RADIO, false, false), ("/system/firmware/x", false, false), ("/system/firmwares", true, false),
        ] {
            assert_eq!((is_ours(path), is_secret(path)), (ours, secret), "{path}");
        }
        assert!(is_followed(PAIRED) && is_followed("/SYSTEM/home.txt") && !is_followed("/system/bluetooth.new") && !is_followed(RADIO) && !is_followed("/ssh/host"));
    }

    #[test]
    fn everything_has_a_folder() {
        for usb in [false, true] {
            assert!(before(usb).iter().all(|b| FOLDERS.iter().any(|f| b.now.rsplit_once('/').unwrap().0 == *f)));
        }
        assert!(TEXTS.iter().all(|t| is_in(t.1, LICENSES)));
    }
}
