//! The one list of guests: the systems whose machines are imitated, and Flyback's own apps. Whoever deals with games asks it, and nobody
//! else knows one by its name: the list of games (`crates/games`), the menu, the kernel. The machines themselves are in `crates/emu`.
//!
//! On the card a system has `games/FOLDER`, `roms/FOLDER` and `saves/NAME`, and while its game runs it is the folder `/FOLDER`.
#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

pub mod buttons;
pub mod others;

use buttons::{Function, key, mouse, pad};

/// All there is to say about a system.
pub struct About {
    /// For people, and of the folder with the states: letters and digits, 8 at most. Never changed: the states would be lost.
    pub name: &'static str,
    /// For people, where there is room.
    pub title: &'static str,
    /// Of its games, ROMs and of the running machine: the same, small. Another one only where the whole name is longer than 8 letters.
    pub folder: &'static str,
    /// An app of Flyback's own and no imitated machine: not in the list of games.
    pub app: bool,
    /// It also starts without a file, by its name: `/apps/FOLDER`. Also a machine with something in its ROM.
    pub alone: bool,
    /// Its machine makes code of its own: it gets memory for that, and is only slower without.
    pub makes_code: bool,
    /// It draws with the graphics chip itself. Only an app from a file can.
    pub draws: bool,
    /// Of an app with files: the folder of the card where people have them, `/HOME`, looked into first.
    pub home: &'static str,
    /// Files that it may read beside those of its folder, by their whole paths.
    pub shared: &'static [&'static str],
    /// The files it can load. Never put in another order.
    pub endings: &'static [Ending],
    pub roms: &'static [Rom],
    /// What a state takes on the card, rather more than less, packed: a game gets this room before it starts, as it takes longer than
    /// the sound can wait. More is no fault, only a gap once.
    pub state_kb: usize,
    /// The largest file of a game that is taken out of a .zip, in KB. 0: none is, its files are read and written in pieces or aren't games.
    pub zip_kb: usize,
    /// Every picture its machine can start with, the usual one first. Each gets a signal of its own over SCART, which is in the list of
    /// modes and has a place of its own on the TV set.
    pub pictures: &'static [Picture],
    /// What can be set for each game, and for an app with files once for all of them. In force from the next start or reset on, but for [`DRIVE_SOUND`], [`RUN_AHEAD`] and [`INTERLACE`]; what is changed
    /// within an app holds at once and is kept, too. At most [`OPTIONS`].
    pub options: &'static [Choice],
    /// What a person can lay on the buttons of a controller, in the order of the menu, at most [`FUNCTIONS`]. Any key of a keyboard can be chosen
    /// besides, by pressing it. Empty: the controller always is as `crates/emu/src/input.rs` has it, and there is no page for it.
    pub functions: &'static [Function],
    /// Which of them lies on which button to begin with, by the names of both. Empty: each where `input.rs` has it, if there is a function for it.
    pub layout: &'static [(&'static str, &'static str)],
}

/// Most functions of a system.
pub const FUNCTIONS: usize = 21;

/// How loud the disk drives are, one setting for all games, and which of them holds if nobody has said anything.
pub const DRIVE_SOUNDS: [&str; 4] = ["off", "soft", "normal", "loud"];
pub const DRIVE_SOUND_STANDARD: usize = 3;

/// The same for one game, which may differ: in the options of every system that has disk drives. It holds at once.
pub const DRIVE_SOUND: Choice = Choice { name: "drive-sound", values: &["as set", "off", "soft", "normal", "loud"], standard: 0 };

/// Whether the signal over SCART becomes an interlaced one while the machine makes two fields of a picture. The kernel's business, so it holds at
/// once, too, and the machine knows nothing of it.
pub const INTERLACE: Choice = Choice { name: "interlace", values: &["as set", "auto", "off"], standard: 0 };

/// Options that can be set for all games of a system as well, by the same words without the first one: that says that a game goes with the others.
pub const FOR_ALL: [&Choice; 2] = [&RUN_AHEAD, &INTERLACE];

/// Which of [`DRIVE_SOUNDS`] holds in a game with this value of [`DRIVE_SOUND`], if `all` is set for all games.
pub fn drive_sound(own: usize, all: usize) -> usize {
    own.checked_sub(1).unwrap_or(all).min(DRIVE_SOUNDS.len() - 1)
}

/// How many pictures ahead of the machine the one is that is shown: a game answers so much sooner. In the options of every system that is quick enough and can go back exactly. Without a word of its own it is as for all games of
/// the system. It holds at once.
pub const RUN_AHEAD: Choice = Choice { name: "run-ahead", values: &["as set", "off", "1", "2"], standard: 0 };

/// Most options of a system.
pub const OPTIONS: usize = 12;
/// So many of them, the first ones, can also be changed within an app. A part of what kernel and apps say to each other.
pub const WITHIN: usize = 8;

/// The name of the option that says whether there is a modem, `off` first.
const MODEM: &str = "modem";
/// One at a serial port, by the speed of its line in bits a second. `fast`: as fast as the port. It is no part of a state's machine: one goes on with any.
const MODEM_SPEEDS: Choice = Choice { name: MODEM, values: &["off", "300", "2400", "14400", "33600", "fast"], standard: 0 };
/// The same as a number, 0 for `fast`. `None`: there is no modem.
pub fn modem_speed(value: usize) -> Option<u32> {
    if value == 0 { None } else { MODEM_SPEEDS.values.get(value).map(|v| v.parse().unwrap_or(0)) }
}
/// Most drives of a system.
pub const DRIVES: usize = 4;

/// The drives of a running game, and what is in them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drives {
    /// How many disks the game has, and how many drives there are for them.
    pub disks: usize,
    pub count: usize,
    /// The disk in each, from 0.
    pub inside: [Option<usize>; DRIVES],
}

/// A machine by one name, for people: which options it sets, and to what, all by their words.
#[derive(Debug, PartialEq, Eq)]
pub struct Whole {
    pub name: &'static str,
    pub sets: &'static [(&'static str, &'static str)],
}

/// Something that can be set for a game, one of a few words. Kept by these words: they are never changed, others may be added.
#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    /// Small letters, digits and `-`; in the values single spaces, too.
    pub name: &'static str,
    pub values: &'static [&'static str],
    /// Which of `values` holds if nobody has said anything.
    pub standard: usize,
}

impl Whole {
    /// The options it sets, by their places in all those of its system, and to which of their values.
    pub fn places<'a>(&self, options: impl Iterator<Item = &'a Choice> + Clone) -> impl Iterator<Item = (usize, usize)> {
        self.sets.iter().filter_map(move |(name, value)| {
            let (i, option) = options.clone().enumerate().find(|(_, o)| o.name == *name)?;
            Some((i, option.values.iter().position(|v| v == value)?))
        })
    }
}

impl Choice {
    fn is_drive_sound(&self) -> bool {
        self.name == DRIVE_SOUND.name
    }

    fn is_run_ahead(&self) -> bool {
        self.name == RUN_AHEAD.name
    }

    /// Whether it holds at once in an emulator, not only from the next reset on.
    pub fn at_once(&self) -> bool {
        self.is_drive_sound() || self.is_run_ahead() || self.name == INTERLACE.name
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Picture {
    /// In the list of modes and in the settings: 10 letters at most, no spaces. Never changed: the place on the TV set would be lost.
    pub name: &'static str,
    pub width: u16,
    pub height: u16,
    /// It lasts `ticks / clock` seconds, exactly.
    pub clock: u32,
    pub ticks: u32,
}

/// A kind of file, by its ending.
#[derive(Debug, PartialEq, Eq)]
pub struct Ending {
    /// In capitals.
    pub name: &'static str,
    /// Such files may be the disks of one game: "Name (Disk 2 of 3)".
    pub disk: bool,
    /// Loaded before the game starts. If not, the machine reads and writes it in pieces (`Wish` in crates/emu), it may be of any size, and the
    /// disks of the game are those beside it: the files of its folder with an ending that is a disk, or none.
    pub whole: bool,
}

/// What a system needs besides the game. None of it is in this project: the user brings it.
#[derive(Debug, PartialEq, Eq)]
pub struct Rom {
    /// For people, e.g. "KERNAL".
    pub name: &'static str,
    /// The names a file with it usually has, the usual one first, in small letters.
    pub files: &'static [&'static str],
    pub size: usize,
    /// Of its contents (`sum` in crates/emu): by it a file is known, whatever its name.
    pub sum: u64,
    /// Changed ones are in use, too: with one of its names a file counts whatever is in it.
    pub changed: bool,
    /// Endings of the games that need it; empty: all.
    pub only: &'static [&'static str],
    /// Nobody is told that it is missing: only some games want it, and the machine says so itself.
    pub extra: bool,
}

impl Rom {
    pub fn needed_by(&self, game: &str) -> bool {
        self.only.is_empty() || self.only.iter().any(|e| has_ending(game, e))
    }

    /// Whether a file with it usually has this name.
    pub fn is_file(&self, name: &str) -> bool {
        self.files.iter().any(|f| f.eq_ignore_ascii_case(name))
    }

    /// The name to tell people: a short one, which needs no spaces, the long ones are for those who have them already.
    pub fn file(&self) -> &'static str {
        self.files.iter().find(|n| n.ends_with(".rom") && !n.contains(' ')).or(self.files.first()).unwrap_or(&"")
    }
}

macro_rules! systems {
    ($($(#[$when:meta])* $system:ident: $about:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum System {
            $($(#[$when])* $system,)*
            /// Those of others, see `others`.
            Other0, Other1, Other2, Other3, Other4, Other5, Other6, Other7, Other8, Other9, Other10, Other11, Other12, Other13, Other14, Other15,
        }

        impl System {
            /// All that Flyback itself knows.
            pub const ALL: &[System] = &[$($(#[$when])* System::$system,)*];

            /// The same as `about` for those of `ALL`, also before there is a program.
            ///
            /// Never inline: every crate that asks would have a copy of all this in the kernel, 6 KB each.
            #[inline(never)]
            pub const fn known(self) -> &'static About {
                match self {
                    $($(#[$when])* System::$system => const { &$about },)*
                    _ => &others::NOBODY,
                }
            }
        }
    };
}

systems! {
    C64: About {
        name: "C64",
        title: "Commodore 64",
        folder: "c64",
        app: false,
        alone: false,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            DRIVE_SOUND,
            RUN_AHEAD,
            // At the user port, as those of the time were, or as a cartridge for faster ones (SwiftLink).
            Choice { name: MODEM, values: &["off", "user-port", "swiftlink"], standard: 0 },
        ],
        endings: &[Ending { name: "D64", disk: true, whole: true }, Ending { name: "PRG", disk: false, whole: true }, Ending { name: "CRT", disk: false, whole: true }],
        // Usual names first (as the archives and VICE have them), then short ones that a card without long names can hold.
        roms: &[
            Rom { name: "BASIC", files: &["basic.901226-01.bin", "basic-901226-01.bin", "basic.rom", "basic.bin", "basic"], size: 0x2000, sum: 0xf64d_3d86_49fd_7b13, changed: true, only: &[], extra: false },
            Rom { name: "KERNAL", files: &["kernal.901227-03.bin", "kernal-901227-03.bin", "kernal.rom", "kernal.bin", "kernal"], size: 0x2000, sum: 0xb6f8_d474_f55e_922c, changed: true, only: &[], extra: false },
            Rom {
                name: "character set",
                files: &["characters.901225-01.bin", "chargen-901225-01.bin", "chargen.rom", "chargen.bin", "chargen"],
                size: 0x1000,
                sum: 0xbc27_0670_7f80_b3bd,
                changed: true,
                only: &[],
                extra: false,
            },
            Rom {
                name: "1541 DOS",
                files: &["1541-ii.251968-03.bin", "dos1541ii-251968-03.bin", "dos1541.rom", "dos1541.bin", "dos1541-ii", "dos1541"],
                size: 0x4000,
                sum: 0xb6af_988f_26bd_05df,
                changed: true,
                only: &["d64"],
                extra: false,
            },
        ],
        state_kb: 256,
        zip_kb: 2048,
        pictures: &[Picture { name: "C64", width: 384, height: 272, clock: 985_248, ticks: 63 * 312 }],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("fire", "Fire", 4),
            key("space", "Space", 0x2C), key("return", "Return", 0x28), key("run-stop", "Run/Stop", 0x29), key("c64-key", "C= key", 0xE0), key("ctrl", "Ctrl", 0x2B), key("shift", "Shift", 0xE1),
            key("f1", "F1", 0x3A), key("f3", "F3", 0x3C), key("f5", "F5", 0x3E), key("f7", "F7", 0x40),
            key("1", "Key 1", 0x1E), key("2", "Key 2", 0x1F), key("y", "Key Y", 0x1C), key("n", "Key N", 0x11),
        ],
        layout: &[],
    };
    Amiga: About {
        name: "Amiga",
        title: "Amiga 500",
        folder: "amiga",
        app: false,
        alone: false,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            // OCS with 1 MB of chip memory has the newer Agnus, as the last A500s had it: the older one doesn't know so much.
            Choice { name: "chips", values: &["ocs", "ecs"], standard: 0 },
            Choice { name: "chip-memory", values: &["512k", "1m"], standard: 0 },
            Choice { name: "slow-memory", values: &["none", "512k"], standard: 1 },
            // Fast: a disk doesn't take its time to turn. Some programs notice.
            Choice { name: "floppy", values: &["normal", "fast"], standard: 0 },
            Choice { name: "drives", values: &["1", "2"], standard: 0 },
            DRIVE_SOUND,
            RUN_AHEAD,
            INTERLACE,
            // At the serial port.
            MODEM_SPEEDS,
        ],
        endings: &[Ending { name: "ADF", disk: true, whole: true }, Ending { name: "HDF", disk: false, whole: false }, Ending { name: "SCP", disk: true, whole: true }, Ending { name: "IPF", disk: true, whole: true }],
        roms: &[Rom {
            name: "Kickstart 1.3",
            files: &[
                "kickstart v1.3 rev 34.5 (1987)(commodore)(a500-a1000-a2000-cdtv)[!].rom",
                "kickstart v1.3 rev 34.5 (1987)(commodore)(a500-a1000-a2000-cdtv).rom",
                "kickstart v1.3 rev 34.5 (1987)(commodore)(a500-a1000-a2000).rom",
                "kick34005.a500",
                "kick13.rom",
                "kick.rom",
            ],
            size: 0x4_0000,
            // Version 34.5
            sum: 0x4eaf_3a47_908f_4712,
            changed: false,
            only: &[],
                extra: false,
        }],
        // Its memory of 1 MB, if it doesn't pack at all.
        state_kb: 1088,
        zip_kb: 48 << 10,
        // All that a TV set shows, in high resolution; the lines of an interlaced picture come one half after the other.
        pictures: &[Picture { name: "AMIGA", width: 720, height: 285, clock: 3_546_895, ticks: 227 * 313 }],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("fire", "Fire", 4), pad("fire-2", "Fire 2", 5),
            mouse("mouse-left", "Mouse L", 0), mouse("mouse-right", "Mouse R", 1),
            key("space", "Space", 0x2C), key("return", "Return", 0x28), key("esc", "Esc", 0x29), key("help", "Help", 0x49), key("ctrl", "Ctrl", 0xE0), key("alt", "Alt", 0xE2), key("shift", "Shift", 0xE1),
            key("f1", "F1", 0x3A), key("f2", "F2", 0x3B), key("f10", "F10", 0x43), key("p", "Key P", 0x13),
        ],
        layout: &[],
    };
    // Started from the image of its hard disk; its BIOS is in crates/pc.
    Pc: About {
        name: "PC",
        title: "IBM PC 486",
        folder: "pc",
        app: false,
        alone: false,
        makes_code: true,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            // Many older games are as fast as the processor.
            Choice { name: "speed", values: &["286", "386", "486", "full"], standard: 3 },
            // Pictures a second. A TV set shows 60: with 70 the games have their right speed, and some pictures are left out.
            Choice { name: "refresh", values: &["60", "70"], standard: 0 },
            // At COM1.
            MODEM_SPEEDS,
        ],
        endings: &[Ending { name: "IMG", disk: false, whole: false }],
        roms: &[],
        // Its memory of 16 MB, most of it empty, packed.
        state_kb: 4096,
        zip_kb: 0,
        // It takes the modes that are there anyway: one for games, one for text.
        pictures: &[],
        // It has no joystick: with a controller one plays the keys that most games use.
        functions: &[
            key("up", "Up", 0x52), key("down", "Down", 0x51), key("left", "Left", 0x50), key("right", "Right", 0x4F),
            key("ctrl", "Ctrl", 0xE0), key("alt", "Alt", 0xE2), key("shift", "Shift", 0xE1), key("space", "Space", 0x2C), key("enter", "Enter", 0x28), key("esc", "Esc", 0x29), key("tab", "Tab", 0x2B),
            mouse("mouse-left", "Mouse L", 0), mouse("mouse-right", "Mouse R", 1), mouse("mouse-mid", "Mouse M", 2),
            key("f1", "F1", 0x3A), key("y", "Key Y", 0x1C), key("n", "Key N", 0x11), key("p", "Key P", 0x13), key("1", "Key 1", 0x1E), key("2", "Key 2", 0x1F),
        ],
        layout: &[
            ("up", "up"), ("down", "down"), ("left", "left"), ("right", "right"), ("a", "ctrl"), ("b", "alt"), ("x", "space"), ("y", "enter"), ("lb", "shift"), ("rb", "tab"),
            ("lt", "mouse-right"), ("rt", "mouse-left"), ("select", "esc"), ("start", "enter"),
        ],
    };
    Nes: About {
        name: "NES",
        title: "Nintendo NES",
        folder: "nes",
        app: false,
        alone: false,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            // By the file, or its name: "(Europe)".
            Choice { name: "region", values: &["auto", "ntsc", "pal"], standard: 0 },
            Choice { name: "palette", values: &["neutral", "warm"], standard: 0 },
            // What a TV set of the time didn't show.
            Choice { name: "overscan", values: &["show", "hide lines", "hide all"], standard: 0 },
            // Eight sprites in a line, as it was. Without it they don't flicker.
            Choice { name: "sprite-limit", values: &["on", "off"], standard: 0 },
            Choice { name: "sound", values: &["nes", "famicom"], standard: 0 },
            // The light gun instead of the second controller, moved with the mouse.
            Choice { name: "zapper", values: &["off", "on"], standard: 0 },
            RUN_AHEAD,
        ],
        endings: &[Ending { name: "NES", disk: false, whole: true }],
        roms: &[],
        // Without a cartridge's memory it is 12 KB.
        state_kb: 48,
        zip_kb: 8192,
        pictures: &[
            Picture { name: "NES", width: 256, height: 240, clock: 10_738_636, ticks: 178_683 },
            Picture { name: "NES-PAL", width: 256, height: 240, clock: 10_640_685, ticks: 212_784 },
        ],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("b", "B", 4), pad("a", "A", 5), pad("select", "Select", 11), pad("start", "Start", 10),
            // The light gun's trigger.
            mouse("shoot", "Shoot", 0),
        ],
        layout: &[],
    };
    // A game of our own, crates/ringlet.
    Ringlet: About {
        name: "Ringlet",
        title: "Ringlet",
        folder: "ringlet",
        app: true,
        alone: true,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[],
        endings: &[],
        roms: &[],
        state_kb: 24,
        zip_kb: 0,
        pictures: &[],
        functions: &[],
        layout: &[],
    };
    // A film that the graphics chip draws, crates/scene. Its data is in its file.
    Meridian: About {
        name: "MERIDIAN",
        title: "Meridian comes home",
        folder: "meridian",
        app: true,
        alone: true,
        makes_code: false,
        draws: true,
        home: "",
        shared: &[],
        options: &[],
        endings: &[],
        roms: &[],
        state_kb: 1,
        zip_kb: 0,
        pictures: &[],
        functions: &[],
        layout: &[],
    };
    Player: About {
        name: "PLAYER",
        title: "Music player",
        folder: "player",
        app: true,
        alone: false,
        makes_code: false,
        draws: false,
        home: "music",
        shared: &["/music/Songlengths.md5", "/music/DOCUMENTS/Songlengths.md5"],
        options: &[
            // Of SID files.
            Choice { name: "sid-chip", values: &["file", "6581", "8580"], standard: 0 },
            // They don't know how long they are.
            Choice { name: "sid-minutes", values: &["1", "2", "3", "5", "10", "endless"], standard: 2 },
            Choice { name: "view", values: &["waves", "notes", "names"], standard: 0 },
            // In percent.
            Choice { name: "volume", values: &["0", "10", "20", "30", "40", "50", "60", "70", "80", "90", "100"], standard: 10 },
            // The same song again and again.
            Choice { name: "again", values: &["off", "on"], standard: 0 },
        ],
        endings: &[Ending { name: "XM", disk: false, whole: true }, Ending { name: "MOD", disk: false, whole: true }, Ending { name: "SID", disk: false, whole: true }],
        roms: &[],
        state_kb: 80,
        zip_kb: 0,
        // It has one of the modes that are in the list anyway.
        pictures: &[],
        functions: &[],
        layout: &[],
    };
    // The name of a file says less than its first bytes: each of them may have any picture in it.
    Viewer: About {
        name: "VIEWER",
        title: "Pictures",
        folder: "viewer",
        app: true,
        alone: false,
        makes_code: false,
        draws: false,
        home: "pictures",
        shared: &[],
        options: &[
            // How long each picture of a slide show stays.
            Choice { name: "slide-seconds", values: &["2", "3", "5", "8", "12", "20", "30", "60", "120"], standard: 2 },
        ],
        endings: &[
            Ending { name: "JPG", disk: false, whole: true }, Ending { name: "JPEG", disk: false, whole: true }, Ending { name: "PNG", disk: false, whole: true }, Ending { name: "GIF", disk: false, whole: true },
            Ending { name: "BMP", disk: false, whole: true }, Ending { name: "IFF", disk: false, whole: true }, Ending { name: "ILBM", disk: false, whole: true }, Ending { name: "LBM", disk: false, whole: true },
        ],
        roms: &[],
        state_kb: 4,
        zip_kb: 0,
        pictures: &[],
        functions: &[],
        layout: &[],
    };
    Weather: About {
        name: "WEATHER",
        title: "Clock and weather",
        folder: "weather",
        app: true,
        alone: true,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[],
        endings: &[],
        roms: &[],
        state_kb: 16,
        zip_kb: 0,
        pictures: &[],
        functions: &[],
        layout: &[],
    };
    // It starts by itself, or with a list of stations.
    Radio: About {
        name: "RADIO",
        title: "Web radio",
        folder: "radio",
        app: true,
        alone: true,
        makes_code: false,
        draws: false,
        home: "music",
        shared: &[],
        options: &[],
        endings: &[Ending { name: "M3U", disk: false, whole: true }, Ending { name: "PLS", disk: false, whole: true }],
        roms: &[],
        state_kb: 32,
        zip_kb: 0,
        pictures: &[],
        functions: &[],
        layout: &[],
    };
    // Its program is a file, `/apps/neogeo.app`: a game may have 90 MB, and only such a guest has the room.
    NeoGeo: About {
        name: "NEOGEO",
        title: "Neo Geo",
        folder: "neogeo",
        app: false,
        alone: false,
        makes_code: false,
        draws: false,
        home: "",
        // The board's own chips, all in one, as collections have them.
        shared: &["/roms/neogeo/neogeo.zip"],
        options: &[
            // Which country the board is from: language, warnings, colour of the blood.
            Choice { name: "board", values: &["europe", "usa", "japan", "universe"], standard: 0 },
            RUN_AHEAD,
        ],
        // A game is a .zip with a file for each chip.
        endings: &[Ending { name: "ZIP", disk: false, whole: false }],
        roms: &[],
        state_kb: 192,
        zip_kb: 0,
        pictures: &[Picture { name: "NEOGEO", width: 320, height: 224, clock: 6_000_000, ticks: 101_376 }],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("a", "A", 4), pad("b", "B", 5), pad("c", "C", 6), pad("d", "D", 7), pad("coin", "Coin", 11), pad("start", "Start", 10),
        ],
        layout: &[],
    };
    // Text adventures, crates/story: no machine with a picture and a sound, but something that is read and typed. The shell runs them.
    Story: About {
        name: "STORY",
        title: "Text adventures",
        folder: "story",
        app: false,
        alone: false,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[],
        // By the version of the machine they are made for. As they once came on disks they are called .dat, like so much else: see `of_file`.
        endings: &[
            Ending { name: "Z3", disk: false, whole: true }, Ending { name: "Z5", disk: false, whole: true }, Ending { name: "Z8", disk: false, whole: true }, Ending { name: "Z4", disk: false, whole: true },
            Ending { name: "Z1", disk: false, whole: true }, Ending { name: "Z2", disk: false, whole: true }, Ending { name: "Z6", disk: false, whole: true }, Ending { name: "Z7", disk: false, whole: true },
            Ending { name: "DAT", disk: false, whole: true },
        ],
        roms: &[],
        state_kb: 64,
        zip_kb: 0,
        pictures: &[],
        functions: &[],
        layout: &[],
    };
    // Its program is a file, `/apps/mac.app`: it needs the room of one. Started from the image of a hard disk or of a CD.
    Mac: About {
        name: "MAC",
        title: "Macintosh Quadra 800",
        folder: "mac",
        app: false,
        alone: false,
        makes_code: true,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            Choice { name: "memory", values: &["16m", "32m", "64m"], standard: 1 },
            // Faster than double isn't possible: its system counts how often a loop runs in a millisecond, and stops if that doesn't fit into 16 bits.
            Choice { name: "speed", values: &["quarter", "half", "full", "double"], standard: 3 },
            // From the CD beside the hard disk: to put a system on it, or to repair one.
            Choice { name: "start", values: &["disk", "cd"], standard: 0 },
            // Soft: lines that are one point high flicker less on a TV set.
            Choice { name: "picture", values: &["sharp", "soft"], standard: 0 },
        ],
        // The PC has files of the first kind, too: the folder tells.
        endings: &[Ending { name: "IMG", disk: false, whole: false }, Ending { name: "HDA", disk: false, whole: false }, Ending { name: "ISO", disk: false, whole: false }, Ending { name: "TOAST", disk: false, whole: false }, Ending { name: "CDR", disk: false, whole: false }],
        roms: &[Rom {
            name: "ROM of a Quadra 800",
            files: &["quadra800.rom", "f1acad13.rom", "f1acad13 - quadra 610,650,maybe 800.rom", "quadra 800.rom", "quadra650.rom", "mac.rom"],
            size: 1 << 20,
            sum: 0xa27e_9a3c_cc08_b235,
            changed: true,
            only: &[],
                extra: false,
        }],
        // What of its memory has been used, packed.
        state_kb: 8192,
        zip_kb: 0,
        // The PC's mode for all that is fine.
        pictures: &[],
        functions: &[
            key("up", "Up", 0x52), key("down", "Down", 0x51), key("left", "Left", 0x50), key("right", "Right", 0x4F),
            mouse("mouse", "Mouse", 0), key("command", "Command", 0xE3), key("option", "Option", 0xE2), key("ctrl", "Ctrl", 0xE0), key("shift", "Shift", 0xE1), key("space", "Space", 0x2C), key("return", "Return", 0x28),
            key("esc", "Esc", 0x29), key("tab", "Tab", 0x2B), key("y", "Key Y", 0x1C), key("n", "Key N", 0x11), key("p", "Key P", 0x13), key("1", "Key 1", 0x1E), key("2", "Key 2", 0x1F),
        ],
        layout: &[
            ("up", "up"), ("down", "down"), ("left", "left"), ("right", "right"), ("a", "command"), ("b", "option"), ("x", "space"), ("y", "return"), ("lb", "shift"), ("rb", "tab"),
            ("rt", "mouse"), ("select", "esc"), ("start", "return"),
        ],
    };
    // The machine that draws with a beam, crates/vectrex. A game of its own is in its ROM: without a file that one starts.
    Vectrex: About {
        name: "VECTREX",
        title: "Vectrex",
        folder: "vectrex",
        app: false,
        alone: true,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            // The beam is laid over the lines of a TV set: the more there are, the finer it is. Where they flicker, half as many don't.
            Choice { name: "mode", values: &["576i50", "480i60", "288p50", "240p60"], standard: 0 },
            // For a TV set that stands on its side: where the top of the picture is then.
            Choice { name: "top", values: &["up", "left", "right"], standard: 0 },
            Choice { name: "beam", values: &["fine", "normal", "wide"], standard: 1 },
            Choice { name: "glow", values: &["off", "normal", "strong"], standard: 1 },
            Choice { name: "afterglow", values: &["off", "normal", "long"], standard: 1 },
            // The colour of a foil in front of the glass.
            Choice { name: "foil", values: &["none", "blue", "green", "yellow", "orange", "red", "violet"], standard: 0 },
            // Moved by a mouse, in place of the second player's buttons.
            Choice { name: "light-pen", values: &["off", "on"], standard: 0 },
            RUN_AHEAD,
        ],
        endings: &[Ending { name: "VEC", disk: false, whole: true }, Ending { name: "BIN", disk: false, whole: true }, Ending { name: "GAM", disk: false, whole: true }],
        roms: &[Rom {
            name: "Vectrex ROM",
            files: &["exec_rom.bin", "vectrex.rom", "vectrex.bin", "exec_rom_intl_284001-1.bin", "exec.rom", "exec.bin", "bios.rom", "bios.bin"],
            size: 0x2000,
            sum: 0xdd30_a449_a759_f4e5,
            changed: true,
            only: &[],
                extra: false,
        }],
        // Mostly the strokes of the last moment.
        state_kb: 128,
        zip_kb: 64,
        // It has some of the modes that are in the list anyway.
        pictures: &[],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("button-1", "Button 1", 6), pad("button-2", "Button 2", 7), pad("button-3", "Button 3", 4), pad("button-4", "Button 4", 5),
        ],
        layout: &[],
    };
    // Super Nintendo and Super Famicom, crates/snes.
    Snes: About {
        name: "SNES",
        title: "Super Nintendo",
        folder: "snes",
        app: false,
        alone: false,
        makes_code: false,
        draws: false,
        home: "",
        // The programs of chips in cartridges.
        shared: &["/roms/snes/dsp1b.rom", "/roms/snes/dsp1.rom", "/roms/snes/dsp1a.rom", "/roms/snes/dsp2.rom", "/roms/snes/dsp3.rom", "/roms/snes/dsp4.rom", "/roms/snes/st010.rom", "/roms/snes/st011.rom"],
        options: &[
            // As the cartridge says.
            Choice { name: "region", values: &["auto", "ntsc", "pal"], standard: 0 },
            // In this socket; the first controller is in the other one then.
            Choice { name: "mouse", values: &["off", "socket 1", "socket 2"], standard: 0 },
            RUN_AHEAD,
            INTERLACE,
        ],
        endings: &[Ending { name: "SFC", disk: false, whole: true }, Ending { name: "SMC", disk: false, whole: true }],
        roms: &[],
        state_kb: 320,
        zip_kb: 8192,
        // Always 512 dots: most games use each twice, some have as many, and some do both in one picture.
        pictures: &[
            Picture { name: "SNES", width: 512, height: 240, clock: 118_125_000, ticks: 1_965_513 },
            Picture { name: "SNES-PAL", width: 512, height: 240, clock: 21_281_370, ticks: 425_568 },
        ],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("b", "B", 4), pad("a", "A", 5), pad("y", "Y", 6), pad("x", "X", 7), pad("l", "L", 8), pad("r", "R", 9),
            pad("select", "Select", 11), pad("start", "Start", 10), mouse("mouse-left", "Mouse L", 0), mouse("mouse-right", "Mouse R", 1),
        ],
        layout: &[],
    };
    // The Atari 2600, crates/a2600.
    A2600: About {
        name: "A2600",
        title: "Atari 2600",
        folder: "a2600",
        app: false,
        alone: false,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            // By the lines of its pictures and the file's name. The program is the same everywhere, only its colours aren't.
            Choice { name: "region", values: &["auto", "ntsc", "pal", "secam"], standard: 0 },
            // By what the program asks for.
            Choice { name: "controllers", values: &["auto", "joysticks", "paddles", "keypads", "wheels", "keypad and joystick"], standard: 0 },
            Choice { name: "paddle-speed", values: &["slow", "normal", "fast"], standard: 1 },
            // The console's switches, which keys change at once.
            Choice { name: "picture", values: &["colour", "black and white"], standard: 0 },
            Choice { name: "left-player", values: &["b", "a"], standard: 0 },
            Choice { name: "right-player", values: &["b", "a"], standard: 0 },
            RUN_AHEAD,
        ],
        endings: &[Ending { name: "A26", disk: false, whole: true }, Ending { name: "BIN", disk: false, whole: true }],
        roms: &[],
        state_kb: 48,
        zip_kb: 512,
        // How many lines there are is the program's business: these are what most have. Each of the 160 dots of a line is there twice. The last one is for 60 Hz with a European console's colours and clock.
        pictures: &[
            Picture { name: "A2600", width: 320, height: 240, clock: 3_579_545, ticks: 228 * 262 },
            Picture { name: "A2600-PAL", width: 320, height: 288, clock: 3_546_894, ticks: 228 * 312 },
            Picture { name: "A2600-P60", width: 320, height: 240, clock: 3_546_894, ticks: 228 * 262 },
        ],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("fire", "Fire", 4), pad("select", "Select", 11), pad("reset", "Reset", 10), mouse("paddle", "Paddle", 0),
            key("colour", "Colour", 0x3C), key("black-white", "B/W", 0x3D), key("left-a", "Left A", 0x3E), key("left-b", "Left B", 0x3F), key("right-a", "Right A", 0x40), key("right-b", "Right B", 0x41),
        ],
        layout: &[],
    };
    // A 48K and a 128K, crates/spectrum. Without a file: BASIC.
    Spectrum: About {
        name: "SPECTRUM",
        title: "ZX Spectrum",
        folder: "spectrum",
        app: false,
        alone: true,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            // By the file, or its name: "(128K)". A snapshot is always of the one it was made on.
            Choice { name: "model", values: &["auto", "48k", "128k"], standard: 0 },
            // Of the first controller. A Kempston for a program that asks for it, or else Sinclair's, and in BASIC the keys of the cursor.
            Choice { name: "joystick", values: &["auto", "kempston", "sinclair", "cursor"], standard: 0 },
            // Real: with the time it took, the stripes and the noise.
            Choice { name: "loading", values: &["fast", "real"], standard: 0 },
            // A few old programs only know the keyboards of the first boards.
            Choice { name: "board", values: &["issue 3", "issue 2"], standard: 0 },
            RUN_AHEAD,
        ],
        endings: &[Ending { name: "TAP", disk: false, whole: true }, Ending { name: "TZX", disk: false, whole: true }, Ending { name: "Z80", disk: false, whole: true }, Ending { name: "SNA", disk: false, whole: true }],
        // Names that archives have for them, too. There is a later 48K, and some in other languages: under one of the names any does.
        roms: &[
            Rom { name: "48K ROM", files: &["48.rom", "spectrum.rom", "zx48.rom"], size: 0x4000, sum: 0x26b0_8de2_1e4e_12c8, changed: true, only: &[], extra: false },
            Rom { name: "128K ROM", files: &["128.rom", "spec128.rom", "zx128.rom"], size: 0x8000, sum: 0xf571_b9dc_7a1d_d617, changed: true, only: &[], extra: true },
            Rom { name: "128K ROM, first half", files: &["128-0.rom", "zx128_0.rom"], size: 0x4000, sum: 0x9c31_fa50_8808_6bf4, changed: true, only: &[], extra: true },
            Rom { name: "128K ROM, second half", files: &["128-1.rom", "zx128_1.rom"], size: 0x4000, sum: 0xc2a1_6e3e_0806_ee0d, changed: true, only: &[], extra: true },
        ],
        // All the memory of a 128K, if it doesn't pack at all.
        state_kb: 256,
        zip_kb: 4096,
        pictures: &[
            Picture { name: "SPECTRUM", width: 352, height: 288, clock: 3_500_000, ticks: 224 * 312 },
            Picture { name: "SPEC-128", width: 352, height: 288, clock: 3_546_900, ticks: 228 * 311 },
        ],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("fire", "Fire", 4),
            key("space", "Space", 0x2C), key("enter", "Enter", 0x28), key("1", "Key 1", 0x1E), key("2", "Key 2", 0x1F), key("3", "Key 3", 0x20), key("4", "Key 4", 0x21), key("5", "Key 5", 0x22), key("0", "Key 0", 0x27),
            key("q", "Key Q", 0x14), key("a", "Key A", 0x04), key("o", "Key O", 0x12), key("p", "Key P", 0x13), key("m", "Key M", 0x10), key("s", "Key S", 0x16), key("play", "Tape", 0x3A), key("rewind", "Rewind", 0x3B),
        ],
        // Most menus are left by a digit, and most of the rest by Space or Enter.
        layout: &[("up", "up"), ("down", "down"), ("left", "left"), ("right", "right"), ("a", "fire"), ("b", "space"), ("x", "1"), ("y", "2"), ("lb", "3"), ("rb", "4"), ("select", "0"), ("start", "enter")],
    };
    // Also called Genesis, crates/megadrive.
    MegaDrive: About {
        name: "MD",
        title: "Mega Drive",
        folder: "md",
        app: false,
        alone: false,
        makes_code: false,
        draws: false,
        home: "",
        shared: &[],
        options: &[
            // As the cartridge says; of several the one with 60 Hz.
            Choice { name: "region", values: &["auto", "japan", "america", "europe"], standard: 0 },
            // A few early games don't know the later one.
            Choice { name: "controller", values: &["6 buttons", "3 buttons"], standard: 0 },
            // Real: in the colour that the program sets for it.
            Choice { name: "border", values: &["real", "black"], standard: 0 },
            // As of the first consoles, with their filter and the gap in their converter, or without both.
            Choice { name: "sound", values: &["first", "clean"], standard: 0 },
            // Real: a colour that changes within the picture is seen there as a dot.
            Choice { name: "dots", values: &["real", "off"], standard: 0 },
            RUN_AHEAD,
            INTERLACE,
        ],
        endings: &[Ending { name: "MD", disk: false, whole: true }, Ending { name: "GEN", disk: false, whole: true }, Ending { name: "SMD", disk: false, whole: true }, Ending { name: "BIN", disk: false, whole: true }],
        roms: &[],
        state_kb: 256,
        zip_kb: 8192,
        // Wide enough for both of its widths, with a bit of what is beside them.
        pictures: &[
            Picture { name: "MEGADRIVE", width: 692, height: 240, clock: 53_693_175, ticks: 3420 * 262 },
            Picture { name: "MD-PAL", width: 692, height: 288, clock: 53_203_424, ticks: 3420 * 313 },
        ],
        functions: &[
            pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("a", "A", 6), pad("b", "B", 4), pad("c", "C", 5), pad("x", "X", 8), pad("y", "Y", 7), pad("z", "Z", 9),
            pad("mode", "Mode", 11), pad("start", "Start", 10),
        ],
        layout: &[],
    };
    #[cfg(feature = "probe")]
    Probe: About { name: "PROBE", title: "Probe", folder: "probe", app: false, alone: false, makes_code: true, draws: false, home: "", shared: &[], functions: &[pad("up", "Up", 0), pad("down", "Down", 1), pad("left", "Left", 2), pad("right", "Right", 3), pad("fire", "Fire", 4), pad("east", "East", 5), pad("select", "Select", 11), key("space", "Space", 0x2C), mouse("mouse-left", "Mouse L", 0)], layout: &[], options: &[
            Choice { name: "tone", values: &["low", "high"], standard: 0 }, DRIVE_SOUND, RUN_AHEAD,
        ], endings: &[Ending { name: "PRB", disk: true, whole: true }], roms: &[], state_kb: 16, zip_kb: 0,
        pictures: &[Picture { name: "PROBE", width: 256, height: 240, clock: 1_789_773, ticks: 29_781 }] };
}

impl System {
    /// The places for apps of others.
    pub const OTHERS: [System; 16] = {
        use System::*;
        [Other0, Other1, Other2, Other3, Other4, Other5, Other6, Other7, Other8, Other9, Other10, Other11, Other12, Other13, Other14, Other15]
    };

    pub fn about(self) -> &'static About {
        // A guest that is one of Flyback's own never looks at the places, which are the kernel's.
        match self.is_other() {
            true => self.other().map_or(&others::NOBODY, |o| &o.about),
            false => self.known(),
        }
    }

    /// Whether it isn't one of `ALL`: nothing that is said about it is Flyback's word.
    pub const fn is_other(self) -> bool {
        self as u8 >= System::Other0 as u8
    }

    pub fn other(self) -> Option<&'static others::Other> {
        others::at((self as usize).checked_sub(System::Other0 as usize)?)
    }

    /// All of Flyback's, then those of others that have been seen since the start, whether they still have a file or not.
    pub fn every() -> impl Iterator<Item = System> {
        System::ALL.iter().copied().chain(System::OTHERS.into_iter().filter(|s| s.other().is_some()))
    }

    /// The one with this folder.
    pub fn of_folder(name: &str) -> Option<System> {
        System::every().find(|s| s.folder().eq_ignore_ascii_case(name))
    }

    pub fn name(self) -> &'static str {
        self.about().name
    }

    pub fn folder(self) -> &'static str {
        self.about().folder
    }

    pub fn endings(self) -> &'static [Ending] {
        self.about().endings
    }

    pub fn options(self) -> &'static [Choice] {
        self.about().options
    }

    /// The place of [`DRIVE_SOUND`] in its options.
    pub fn drive_sound(self) -> Option<usize> {
        self.options().iter().position(Choice::is_drive_sound)
    }

    /// The same of [`RUN_AHEAD`].
    pub fn run_ahead(self) -> Option<usize> {
        self.options().iter().position(Choice::is_run_ahead)
    }

    /// Which of its options is this one of [`FOR_ALL`].
    pub fn for_all(self, which: usize) -> Option<usize> {
        self.options().iter().position(|o| o.name == FOR_ALL[which].name)
    }

    /// What holds as long as nobody has said anything.
    pub fn standard(self) -> impl Iterator<Item = usize> {
        self.options().iter().map(|o| o.standard)
    }

    /// Whole machines for people to whom the options say nothing, the usual one first. Each sets the same options.
    pub fn machines(self) -> &'static [Whole] {
        match self {
            // Early games don't expect more memory than there was, late ones want more of it where the chips see it.
            Self::Amiga => &[
                Whole { name: "A500 1 MB, as usual", sets: &[("chips", "ocs"), ("chip-memory", "512k"), ("slow-memory", "512k")] },
                Whole { name: "A500 512 KB, early games", sets: &[("chips", "ocs"), ("chip-memory", "512k"), ("slow-memory", "none")] },
                Whole { name: "A500 1.5 MB, late games", sets: &[("chips", "ecs"), ("chip-memory", "1m"), ("slow-memory", "512k")] },
            ],
            _ => &[],
        }
    }

    /// An app that shows or plays files. One of each is enough: another file goes to the one that is open.
    pub fn is_for_files(self) -> bool {
        self.about().app && !self.about().alone
    }

    /// What can be heard of it goes on behind the shell: the value in its folder that says what that is, the one that stops it, and what is written there
    /// so that it goes on.
    pub fn plays_on(self) -> Option<(&'static str, &'static str, bool)> {
        match self {
            Self::Player => Some(("song/now", "song/paused", false)),
            Self::Radio => Some(("radio/now", "radio/on", true)),
            _ => None,
        }
    }

    /// It had the key with the window itself, as the Amiga key or Command, and gets it but for Flyback's own hotkeys.
    pub fn has_super(self) -> bool {
        matches!(self, Self::Amiga | Self::Mac)
    }

    /// An app that wants to call into the network. Whether it may is what a person says.
    pub fn may_call(self) -> bool {
        match self {
            System::Weather | System::Radio => true,
            #[cfg(feature = "probe")]
            System::Probe => true,
            _ => self.other().is_some_and(|o| o.uses.internet),
        }
    }

    /// An app that gets the words that somebody types behind its name.
    pub fn takes_words(self) -> bool {
        self.other().is_some_and(|o| o.words)
    }

    /// Schemes of links that it says it can open.
    pub fn opens(self) -> &'static [&'static str] {
        self.other().map_or(&[], |o| o.opens)
    }

    /// The endings of files whose place is known without a question, whatever is in them, with small letters: only one of Flyback's own can load them.
    pub fn sure_endings() -> alloc::vec::Vec<alloc::string::String> {
        let all = || System::ALL.iter().flat_map(|s| s.endings()).map(|e| e.name);
        let is_sure = |ending: &&str| all().filter(|e| e == ending).count() == 1 && !OF_ANYTHING.iter().any(|a| a.eq_ignore_ascii_case(ending));
        all().filter(is_sure).filter(|e| *e != "ZIP").map(str::to_lowercase).chain(["zip".into()]).collect()
    }

    /// Whether there may be a modem at its serial port, which dials for the game.
    pub fn has_modem(self) -> bool {
        self.options().iter().any(|o| o.name == MODEM)
    }

    /// Whether its joysticks are known by the number of their port, not by the player.
    pub const fn has_ports(self) -> bool {
        matches!(self, System::C64 | System::Amiga)
    }

    /// Its games are texts, which the shell runs itself: nothing goes in front of it, and no guest gets a room.
    pub const fn is_text(self) -> bool {
        matches!(self, System::Story)
    }

    /// Whether games of it are looked for in a .zip.
    pub fn is_in_zips(self) -> bool {
        !self.about().app && !self.is_text()
    }

    /// Whether it runs without a file of its own: what the shell runs itself, and the one for tests. All others are only files, which images of cards and
    /// updates have to bring.
    pub const fn is_built_in(self) -> bool {
        match self {
            #[cfg(feature = "probe")]
            System::Probe => true,
            _ => self.is_text(),
        }
    }

    /// One that was in the kernel once, the first three up to 0.2.0 and the others up to 0.3.0: whoever comes from there has never needed a file for it, so
    /// nobody may lose it with an update.
    pub const fn has_left(self) -> bool {
        matches!(self, System::C64 | System::Amiga | System::Nes | System::Player | System::Viewer | System::Ringlet)
    }

    /// One that has enough in a small room, on every Pi: eight can be open then, and it is there sooner than in a large one, which has to be emptied first.
    pub const fn is_modest(self) -> bool {
        self.has_left()
    }

    /// One that is too large to come with every card and update: whoever wants it gets it as a package of its own.
    pub const fn is_extra(self) -> bool {
        matches!(self, System::Meridian)
    }

    /// Whether it hears how far a stick is pushed (`Input::sticks` in crates/emu), not only where to.
    pub const fn has_sticks(self) -> bool {
        matches!(self, System::Vectrex | System::A2600)
    }

    /// The app of this name that starts without a file, or the machine that does.
    pub fn alone(folder: &str) -> Option<System> {
        System::every().find(|s| s.about().alone && s.folder().eq_ignore_ascii_case(folder))
    }

    pub fn roms(self) -> &'static [Rom] {
        self.about().roms
    }

    pub fn can_load(self, name: &str) -> bool {
        self.endings().iter().any(|e| has_ending(name, e.name))
    }

    /// Whether this file has to be unpacked before its games are known. For a system with a file for each chip a .zip is the game itself.
    pub fn unpacks(self, name: &str) -> bool {
        is_zip(name) && !self.can_load(name)
    }

    /// Whether a file may be a game or something for an app: by its ending, and any .zip. Of those with an ending that anything has ask `is_known_in`.
    pub fn is_known(name: &str) -> bool {
        // Asked for each of thousands of names in one turn: its ending is looked for once.
        let Some((_, ending)) = name.rsplit_once('.') else { return false };
        let is = |e: &str| ending.eq_ignore_ascii_case(e);
        is("zip") || !OF_ANYTHING.iter().any(|e| is(e)) && System::every().any(|s| s.endings().iter().any(|e| is(e.name)))
    }

    /// The first system for a file, by its ending. Endings may belong to more than one, and some to anything: with a path ask `of_path`.
    pub fn of_file(name: &str) -> Option<System> {
        System::every().find(|s| s.can_load(name) && !is_zip(name) && !OF_ANYTHING.iter().any(|e| has_ending(name, e)))
    }

    /// The same for files of a folder: what `of_place` says of it is asked for once for all of them. A story with such an ending is looked into by the shell.
    pub fn is_known_in(of: Option<System>, name: &str) -> bool {
        System::is_known(name) || of.is_some_and(|s| !s.is_text() && s.can_load(name))
    }

    /// The system for the file at this path: that of its folder below `games`, if it can load it. A file in a .zip has the path `FILE.zip/NAME`.
    pub fn of_path(path: &str) -> Option<System> {
        if let Some(name) = app_of(path) {
            return System::alone(name);
        }
        System::of_place(path).filter(|s| s.can_load(path)).or_else(|| System::of_file(path))
    }

    /// The system in whose folder below `games` this is, or whose folder it is: on the card (also as `/card`), a stick or a share.
    pub fn of_place(path: &str) -> Option<System> {
        let path = path.trim_start_matches('/');
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        let there = if ["usb", "net"].iter().any(|p| first.eq_ignore_ascii_case(p)) { rest.split_once('/').map_or("", |(_, there)| there) } else if first.eq_ignore_ascii_case("card") { rest } else { path };
        let mut parts = there.split('/');
        let folder = parts.next().filter(|p| p.eq_ignore_ascii_case("games")).and(parts.next())?;
        System::of_folder(folder)
    }
}

/// The name in `/apps/NAME`, where the apps are that start without a file.
pub fn app_of(path: &str) -> Option<&str> {
    let (first, name) = path.trim_start_matches('/').split_once('/')?;
    first.eq_ignore_ascii_case("apps").then_some(name)
}

/// Endings that anything has: a file with one is only a game's in the folder of a system that can load it.
const OF_ANYTHING: [&str; 3] = ["dat", "bin", "md"];

pub fn is_zip(name: &str) -> bool {
    has_ending(name, "zip")
}

/// The .zip that the file at this path may be in, and its name there.
pub fn in_zip(path: &str) -> Option<(&str, &str)> {
    path.match_indices('/').map(|(i, _)| (&path[..i], &path[i + 1..])).find(|(file, name)| is_zip(file) && !name.is_empty())
}

/// Whether `name` ends in ".`ending`", in letters of any size.
pub fn has_ending(name: &str, ending: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(ending))
}

#[cfg(test)]
mod tests {
    use super::*;

    extern crate std;
    use std::{format, string::ToString};

    #[test]
    fn what_is_known_has_a_system_or_is_packed() {
        let endings = System::ALL.iter().flat_map(|s| s.endings()).map(|e| e.name).chain(["zip", "ZIP", "dat", "Dat", "Bin", "txt", "", "d64x"]);
        for name in endings.flat_map(|e| [format!("a.b.{e}"), format!("A.{}", e.to_uppercase()), e.to_string(), format!("{e}.x")]) {
            assert_eq!(System::is_known(&name), System::of_file(&name).is_some() || is_zip(&name), "{name}");
        }
    }

    /// A picture of a disk or a chip is no game, except where those of a system are that has them.
    #[test]
    fn endings_of_anything_count_in_their_folder() {
        let known = |path: &str| {
            let (folder, name) = path.rsplit_once('/').unwrap();
            System::is_known_in(System::of_place(folder), name)
        };
        for path in ["/games/vectrex/a.bin", "/card/Games/VECTREX/old/A.BIN", "/usb/STICK/games/vectrex/a.bin", "/net/nas/games/vectrex/a.bin", "/games/c64/a.prg", "/a.zip", "/home/a.vec"] {
            assert!(known(path), "{path}");
            assert!(is_zip(path) || System::of_path(path).is_some(), "{path}");
        }
        for path in ["/a.bin", "/home/a.bin", "/usb/STICK/a.bin", "/net/nas/a.bin", "/games/a.bin", "/games/c64/a.bin", "/usb/games/vectrex/a.bin", "/games/story/a.dat", "/games/vectrex/a.dat", "/games/vectrex/a.txt"] {
            assert!(!known(path), "{path}");
        }
    }

    #[test]
    fn names_fit_every_card() {
        for (i, s) in System::ALL.iter().enumerate() {
            assert_eq!(*s as usize, i);
            assert!((1..=8).contains(&s.name().len()) && s.name().bytes().all(|b| b.is_ascii_alphanumeric()));
            assert!(s.folder().bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && s.folder().eq_ignore_ascii_case(s.name()));
            // What the shell has in its root.
            assert!(!["apps", "games", "music", "open", "pictures", "roms", "saves", "programs", "home"].contains(&s.folder()));
            assert!(System::ALL[..i].iter().all(|o| o.folder() != s.folder()));
            assert!((s.about().alone || !s.endings().is_empty()) && s.endings().iter().all(|e| e.name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())));
            // A machine that starts without a file has what it starts in a ROM.
            assert!(!s.about().alone || s.about().app || !s.roms().is_empty());
            // Whoever can open files has a folder for them, also an app that starts without one.
            assert_eq!(s.about().app && !s.endings().is_empty(), !s.about().home.is_empty(), "{}", s.name());
            assert!(s.options().len() <= OPTIONS);
            // Its settings are in the file where those for all games of a system are.
            assert!(!s.is_for_files() || s.about().functions.is_empty());
            for o in s.options() {
                assert!(o.values.len() > 1 && o.standard < o.values.len(), "{}", o.name);
                assert!(!o.name.contains(' '));
                let words = o.values.iter().flat_map(|v| v.split(' ')).chain([o.name]);
                assert!(words.clone().all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')), "{}", o.name);
            }
            // Whoever has drives has them heard, all in the same way.
            assert_eq!(s.drive_sound().is_some(), s.endings().iter().any(|e| e.disk), "{}", s.name());
            assert!(s.drive_sound().is_none_or(|i| s.options()[i] == DRIVE_SOUND));
            assert!(DRIVE_SOUND.values[1..] == DRIVE_SOUNDS && (0..4).all(|i| drive_sound(0, i) == i && drive_sound(i + 1, 2) == i));
            assert_eq!(s.run_ahead().is_some(), matches!(s.folder(), "c64" | "amiga" | "nes" | "neogeo" | "vectrex" | "snes" | "a2600" | "spectrum" | "md" | "probe"), "{}", s.name());
            // Its value for all games is in the file of the buttons.
            assert!(s.run_ahead().is_none() || !s.about().functions.is_empty());
            assert!(FOR_ALL.iter().all(|c| c.values[0] == "as set" && c.standard == 0));
            for rom in s.roms() {
                assert!(rom.size > 0 && !rom.files.is_empty() && rom.files.iter().all(|f| *f == f.to_ascii_lowercase()), "{}", rom.name);
                assert!(rom.only.iter().all(|e| s.can_load(&std::format!("a.{e}"))), "{}", rom.name);
            }
        }
        // Zero in the kernel's file.
        assert_eq!(System::C64 as u8, 0);
    }

    #[test]
    fn systems_by_file() {
        for (name, system) in [("A.D64", Some(System::C64)), ("a.b.prg", Some(System::C64)), ("a.crt", Some(System::C64)), ("a.xyz", None), ("prg", None), ("", None)] {
            assert_eq!(System::of_file(name), system, "{name}");
        }
        for path in ["/games/c64/Fun/a.prg", "/GAMES/C64/a.prg", "/games/other/a.prg", "/a.prg", "a.prg", "/games/a.prg"] {
            assert_eq!(System::of_path(path), Some(System::C64), "{path}");
        }
        assert_eq!(System::of_path("/games/c64/readme.txt"), None);
        for (path, system) in [("/games/story/Zork I.z3", Some(System::Story)), ("/a.Z8", Some(System::Story)), ("/games/story/old/PLANET.DAT", Some(System::Story)), ("/games/c64/a.dat", None), ("/a.dat", None), ("/games/vectrex/a.bin", Some(System::Vectrex)), ("/usb/A/games/vectrex/b.zip/a.BIN", Some(System::Vectrex)), ("/a.bin", None), ("/games/md/a.bin", Some(System::MegaDrive)), ("/usb/A/games/md/b.zip/a.MD", Some(System::MegaDrive)), ("/home/readme.md", None), ("/a.gen", Some(System::MegaDrive)), ("/roms/c64/a.bin", None), ("/a.vec", Some(System::Vectrex))] {
            assert_eq!(System::of_path(path), system, "{path}");
        }
    }

    #[test]
    fn files_in_a_zip() {
        for (path, want) in [
            ("/games/c64/a.zip/b.d64", Some(("/games/c64/a.zip", "b.d64"))), ("/A.ZIP/dir/b.zip/c", Some(("/A.ZIP", "dir/b.zip/c"))), ("/games/a.zip", None), ("/games/a.zip/", None), ("a.zip.d64", None), ("", None),
        ] {
            assert_eq!(in_zip(path), want, "{path}");
        }
        for path in ["/games/neogeo/a.zip", "/card/games/neogeo/a.zip", "/usb/STICK/games/neogeo/a.zip", "/net/nas/Games/NeoGeo/more/a.ZIP"] {
            assert_eq!(System::of_path(path), Some(System::NeoGeo), "{path}");
        }
        assert_eq!(["/usb/STICK/games/nes/a.zip", "/usb/games/neogeo/a.zip", "/usb", "/neogeo/a.zip"].map(System::of_path), [None; 4]);
        assert_eq!((System::of_path("/games/c64/a.zip/b.nes"), System::of_path("/a.zip/b.D64")), (Some(System::Nes), Some(System::C64)));
        // In its folder it is a game, elsewhere it has some.
        assert_eq!(["/games/neogeo/sub/a.ZIP", "/games/nes/a.zip", "/a.zip"].map(System::of_path), [Some(System::NeoGeo), None, None]);
        assert!(System::Nes.unpacks("a.zip") && !System::NeoGeo.unpacks("a.zip"));
        assert!(System::is_known("a.ZIP") && System::is_known("a.d64") && !System::is_known("zip"));
        for s in System::ALL {
            // Nobody would find the size right for a system whose files aren't games.
            assert!(s.about().zip_kb == 0 || !s.about().app && s.endings().iter().any(|e| e.whole), "{}", s.name());
        }
    }

    #[test]
    fn roms_by_file() {
        let [basic, .., dos] = System::C64.roms() else { panic!() };
        assert!(basic.is_file("BASIC.ROM") && !basic.is_file("basic.txt"));
        assert_eq!((basic.file(), dos.file(), System::Amiga.roms()[0].file()), ("basic.rom", "dos1541.rom", "kick13.rom"));
        assert!(basic.needed_by("a.prg") && dos.needed_by("a.D64") && !dos.needed_by("a.prg"));
    }
}
