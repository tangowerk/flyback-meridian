//! What a guest wants of the card: a hard disk, or the next picture of a folder. It never waits for it. An app also gets the time, a page for
//! notes and calls into the network.

use alloc::{string::String, vec::Vec};

/// How a call stands that an app has made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Calling {
    /// A person is asked whether this app may.
    Asks,
    Opening,
    Open,
    /// The other side sends no more; there may be more to take.
    Ended,
    /// In words for a person.
    Failed(String),
}

/// Most bytes of one wish. The card gives about 20 MB a second, and more than one turn of the main loop is never spent on it.
pub const MOST: usize = 256 << 10;

/// Bytes of the notes of an app, and of one piece of a call.
pub const PIECE: usize = 16 << 10;

/// Letters of `Wish::Give::from`, and endings in `Told::Knows`.
pub const MOST_FROM: usize = 80;
pub const MOST_ENDINGS: usize = 100;

/// Of the words that an app is started with.
pub const MOST_WORDS: usize = 2000;

/// Whether an app can get these: some, not too many, and nothing in them that isn't seen.
pub fn are_words(text: &str) -> bool {
    !text.is_empty() && text.len() <= MOST_WORDS && !text.chars().any(char::is_control)
}

/// Which file is meant says the beginning of its name:
///
/// - `a.txt` lies beside the file that the app was started with. An app without a file has none of these.
/// - `./a.txt` or `./letters/a.txt` lies in the app's own folder, `/home/apps/NAME`, which it may use as it likes.
/// - `/music/a.xm` is anywhere. The app says `uses: files`, and Flyback asks a person the first time. What Flyback itself needs, and the folders of other apps,
///   nobody gets.
/// - [`DATA`] is what the app has brought in its own file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// The files that this guest can load.
    Names,
    /// At most [`MOST`] bytes.
    Read { file: String, from: u64, len: usize },
    /// Into a file that is there, and not beyond its end.
    Write { file: String, from: u64, data: Vec<u8> },
    /// A file for itself that nobody else sees, kept as long as its states: from then on it is called [`JOURNAL`].
    Journal,
    /// Of the day.
    Time,
    /// What this app has noted with `Note`, a text of [`PIECE`] bytes at most. It outlives its states: what a person has set there.
    Notes,
    /// All of its notes from now on.
    Note(String),
    /// Calls a computer somewhere in the network, by TCP. Flyback asks a person the first time: apps never see an address, and never reach a
    /// device at home. The answer is a number at once, and `Take` says how it stands. All calls are over when the app isn't in front any more.
    Call { host: String, port: u16 },
    /// [`PIECE`] bytes at most. Only some of them may be taken.
    Say { call: u32, data: Vec<u8> },
    /// What has come since, [`PIECE`] bytes at most; it isn't waited for.
    Take { call: u32, len: usize },
    HangUp(u32),
    /// The same as `Call`, but with TLS, as for https: nobody on the way can read or change what is said, and `host` is who it says that it is. Until
    /// that is sure it is `Calling::Opening`.
    Secure { host: String, port: u16 },
    /// What was typed behind the `ATD` of a machine's modem: a name or number of the list of `dial`, or an address. Like `Call` otherwise, but the person is
    /// asked for each game, and what they have written into that list may also be at home.
    Dial(String),
    /// [`NOISE`] random numbers from the chip's generator, for whoever wants to encrypt something itself.
    Noise,
    /// What is in a folder: `.`, `./letters` or `/music`. The answer is `Names`, where a folder has a `/` behind its name.
    List(String),
    /// This is the file from now on, [`MOST`] bytes at most, with its folders if they weren't there. All of it or, if the power goes, what was there
    /// before.
    Save { file: String, data: Vec<u8> },
    /// Behind what is in the file, which is made if it isn't there: for those that are larger than `MOST`.
    Append { file: String, data: Vec<u8> },
    /// A file, or a folder with nothing in it.
    Remove(String),
    /// What is printed on the keys, for [`crate::Typing`].
    Layout,
    /// A file in its own folder (`./load/Elite.d64`) that belongs elsewhere: a person hears that it is there and what is said of where it is from (`from`, at
    /// most [`MOST_FROM`] letters), and says whether Flyback keeps it, puts it where files like it are, and starts it. Until then it can't be changed. Told::Given,
    /// also after the app was away, or Told::Failed: then the file is where it was. One at a time, and after a no not for the next ten seconds.
    Give { file: String, from: String },
    /// The endings of files that `Give` has a place for, without a question: Told::Knows.
    Knows,
    /// Those of the shell, for an app that wants to look like it: Told::Colours. Ask again when it comes to the front, somebody may have changed them.
    Colours,
    /// Nobody asks for these: `told` has it with [`Told::Words`], when somebody has typed more behind the name of an app that is open already, or opened
    /// a link with it. The app is in front again then.
    Words,
}

impl Wish {
    /// It is about the network, not about the card. `Dial` begins on the card, with the list.
    pub fn is_call(&self) -> bool {
        matches!(self, Wish::Call { .. } | Wish::Secure { .. } | Wish::Say { .. } | Wish::Take { .. } | Wish::HangUp(_))
    }

    /// The journal lies on the card as blocks of 512 bytes, and is read and written in whole ones. Other files don't.
    pub fn is_in_blocks(&self) -> bool {
        let good = |from: u64, len: usize| len > 0 && len.is_multiple_of(512) && from.is_multiple_of(512);
        match self {
            Wish::Read { file, from, len } if file == JOURNAL => good(*from, *len),
            Wish::Write { file, from, data } if file == JOURNAL => good(*from, data.len()),
            _ => true,
        }
    }
}

/// Bytes of [`Wish::Noise`]: enough to begin a generator of one's own with.
pub const NOISE: usize = 32;

/// No file can have this name.
pub const JOURNAL: &str = "*";

/// The app's own data, which lies in its file behind the program, to be read only. 0 is where that begins, and nothing of
/// the file outside of it can be read. It hasn't been looked at by anybody, so the app checks what it reads.
pub const DATA: &str = "|";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// With their sizes, by name.
    Names(Vec<(String, u64)>),
    /// Less than was asked for: the file ends there.
    Read(Vec<u8>),
    /// The same for `Save`, `Append` and `Remove`.
    Written,
    /// Its size; which file the guest was started with: another number as soon as somebody else has written it; and a number that nobody has
    /// been told before. The note stands in the journal's first block, for whoever finds it later and wants to know whether it is still of use.
    Journal { size: u64, whose: u64, seed: u64, note: String },
    /// Seconds since 1970, 0: nobody knows; and seconds to add for a clock here.
    Time { now: u64, zone: i32 },
    /// Empty: there are none yet.
    Notes(String),
    /// The number of the call.
    Call(u32),
    /// So many bytes.
    Said(usize),
    Taken(Vec<u8>, Calling),
    HungUp,
    Noise([u8; NOISE]),
    Layout(crate::Layout),
    /// As `Start::words`, for an app that is open already: it comes without a question, also between a wish and its answer.
    Words(String),
    /// Where it is now, and whether it was started. If Flyback has written the app to the card meanwhile it doesn't wait for this any more: then the wish that comes
    /// with it names no file.
    Given { path: String, started: bool },
    /// Each 0x00RRGGBB. `text` on `back`; `dim` for what matters less, `link` for what can be followed, `accent` behind what is chosen, with letters in `back`.
    Colours { back: u32, text: u32, dim: u32, link: u32, accent: u32 },
    /// In small letters, without a dot.
    Knows(Vec<String>),
    /// In words for a person.
    Failed(String),
}
