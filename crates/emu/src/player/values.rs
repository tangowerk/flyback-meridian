//! The player as a folder.

use alloc::{format, string::String};
use core::fmt::Write;

use super::Player;
use crate::inside::{Value, Values};

/// One value for every channel there can be: 1 is silent.
macro_rules! mutes {
    ($($name:literal $bit:literal)*) => {
        [$(Value::new($name, 1, |c: &Player| c.tune.muted() >> $bit & 1, |c, v| c.tune.mute(c.tune.muted() & !(1 << $bit) | (v as u32) << $bit)),)*]
    };
}

static MUTE: [Value<Player>; 32] = mutes!(
    "01" 0 "02" 1 "03" 2 "04" 3 "05" 4 "06" 5 "07" 6 "08" 7 "09" 8 "10" 9 "11" 10 "12" 11 "13" 12 "14" 13 "15" 14 "16" 15
    "17" 16 "18" 17 "19" 18 "20" 19 "21" 20 "22" 21 "23" 22 "24" 23 "25" 24 "26" 25 "27" 26 "28" 27 "29" 28 "30" 29 "31" 30 "32" 31
);

static SONG: [Value<Player>; 19] = [
    Value::new("again", 1, |c: &Player| c.desk.again.into(), |c, v| c.desk.again = v != 0),
    Value::words("author", |c| c.record.source.sid.as_ref().map_or("", |s| &s.author).into()),
    Value::fixed("channels", |c| c.record.source.song.channels as u32),
    Value::words("file", |c| c.record.name.clone()),
    // Seconds that a tune of a SID file plays, 0: for ever.
    Value::new("length", 5999, |c| c.desk.length.into(), |c, v| c.desk.length = v),
    // All that the shell's status line says: whether it plays, where it is and its end in seconds, and its name.
    Value::words("now", |c| {
        let title = c.record.source.song.title.trim();
        format!("{} {} {} {}", !c.desk.paused as u8, c.tune.time() / 1_000_000, c.seconds(), if title.is_empty() { &c.record.name } else { title })
    }),
    // In the folder, from 1; what is written there is played.
    Value::new("number", 9999, |c| c.playing() as u32 + 1, |c, v| {
        if let Some(i) = (v as usize).checked_sub(1).filter(|i| !c.is_broken(*i)) {
            c.play_song(i, false);
        }
    }),
    Value::new("order", 255, |c| c.tune.now().0 as u32, |c, v| c.tune.seek(v as usize)),
    Value::fixed("orders", |c| c.record.source.song.orders.len() as u32),
    Value::new("paused", 1, |c| c.desk.paused.into(), |c, v| c.desk.paused = v != 0),
    Value::fixed("row", |c| c.tune.now().1.into()),
    // Of the song and of the folder.
    Value::fixed("seconds", |c| (c.tune.time() / 1_000_000) as u32),
    Value::fixed("seconds-all", |c| c.seconds()),
    Value::fixed("songs", |c| c.songs().len() as u32),
    Value::new("speed", 31, |c| c.tune.module().map_or(0, |m| m.speed().0), |c, v| _ = c.tune.module_mut().map(|m| m.set_speed(v.into()))),
    Value::new("tempo", 255, |c| c.tune.module().map_or(0, |m| m.speed().1), |c, v| _ = c.tune.module_mut().map(|m| m.set_tempo(v.into()))),
    Value::words("title", |c| c.record.source.song.title.clone()),
    Value::words("tracker", |c| c.record.source.song.tracker.clone()),
    // Of a SID file, from 1.
    Value::new("tune", 256, |c| c.tune.now().0 as u32 + 1, |c, v| c.tune.seek((v as usize).wrapping_sub(1))),
];

static SOUND: [Value<Player>; 3] = [
    // Of SID files: 0 as they ask for, 1 the 6581, 2 the 8580.
    Value::new("chip", 2, |c: &Player| c.desk.chip.into(), |c, v| c.desk.chip = v as u8),
    Value::new("volume", 100, |c| c.desk.volume.into(), |c, v| c.desk.volume = v as u8),
    // How far apart the channels are.
    Value::new("width", 100, |c| c.tune.apart().into(), |c, v| c.tune.set_apart(v as u8)),
];

static VIDEO: [Value<Player>; 1] = [Value::new("view", super::picture::VIEWS as u16 - 1, |c: &Player| c.desk.view.into(), |c, v| c.desk.view = v as u8)];

impl Player {
    /// How long the song is, 0: nobody knows.
    fn seconds(&self) -> u32 {
        if self.tune.sid().is_some() { self.limit().into() } else { (self.record.source.song.length / 1_000_000) as u32 }
    }

    /// The words of the song, as its musician wrote them.
    fn words(&self) -> String {
        let song = &self.record.source.song;
        let mut text = format!("{}\n{}\n{}\n\n", self.record.name, song.title, song.tracker);
        for i in 1..=song.instruments.len() {
            let _ = writeln!(text, "{i:3} {}", song.name(i));
        }
        text
    }
}

impl Values for Player {
    type Chips = Player;
    const FOLDERS: &'static [(&'static str, &'static [Value<Player>])] = &[("mute", &MUTE), ("song", &SONG), ("sound", &SOUND), ("video", &VIDEO)];
    /// Its words, with spaces behind them. They can't be written.
    const MEMORY: usize = 4096;

    fn chips(&self) -> &Player {
        self
    }

    fn chips_mut(&mut self) -> &mut Player {
        self
    }

    fn look(&mut self, from: usize, out: &mut [u8]) {
        let words = self.words();
        out.iter_mut().zip(from..).for_each(|(to, i)| *to = words.as_bytes().get(i).copied().unwrap_or(b' '));
    }

    fn poke(&mut self, _: usize, _: u8) {}
}
