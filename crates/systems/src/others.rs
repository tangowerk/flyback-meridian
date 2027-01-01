//! Apps that aren't Flyback's: whoever writes one puts what there is to say about it into its file (`flyback_package::about`), and from then on it is a
//! [`System`] like all others, until the next start. It has one of a few places, by its name.
//!
//! What it is allowed to do doesn't hang on this: its author has written all of it. `flyback_package::trust` says whose a program is.

// Places that are filled while others look: no other way without a lock.
#![allow(unsafe_code)]

use alloc::{boxed::Box, string::String, vec::Vec};
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::{AcqRel, Acquire, Relaxed}};
use flyback_package::about::{self, Uses};

use crate::{About, Choice, Ending, System};

/// So many have a place.
pub const MOST: usize = System::OTHERS.len();
/// What was once said stays in memory, as anybody may still have it. Whoever writes an app copies it again and again, but seldom says something new.
const MOST_SAID: usize = 200;

/// All that is known of one of them.
pub struct Other {
    /// As its file has it.
    pub text: &'static str,
    pub version: &'static str,
    pub author: &'static str,
    pub licence: &'static str,
    pub source: &'static str,
    /// What it may ask a person for.
    pub uses: Uses,
    /// It takes the words behind its name, and these are the schemes of links that it opens.
    pub words: bool,
    pub opens: &'static [&'static str],
    pub(crate) about: About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It can't be read, or somebody has damaged it.
    Unclear,
    /// For a Flyback that knows more.
    Newer,
    /// The name is one of Flyback's, or looks like it.
    Taken,
    /// There is no place left.
    Full,
}

static PLACES: [AtomicPtr<Other>; MOST] = [const { AtomicPtr::new(core::ptr::null_mut()) }; MOST];
static SAID: AtomicUsize = AtomicUsize::new(0);

/// In a place where there is none yet. Nobody gets to see it.
pub(crate) const NOBODY: About = About {
    name: "", title: "", folder: "", app: true, alone: false, makes_code: false, draws: false, home: "", shared: &[], endings: &[], roms: &[], state_kb: 0, zip_kb: 0, pictures: &[], options: &[], functions: &[],
    layout: &[],
};

pub(crate) fn at(place: usize) -> Option<&'static Other> {
    let there = PLACES.get(place)?.load(Acquire);
    // SAFETY: only `learn` writes there, and what it writes is never changed or freed.
    unsafe { there.as_ref() }
}

/// Whether this name can be that of somebody else's app.
pub fn is_free(name: &str) -> bool {
    let ours: Vec<String> = System::ALL.iter().flat_map(|s| [s.folder(), s.name()]).map(str::to_lowercase).collect();
    about::is_free(name, ours.iter().map(String::as_str))
}

/// What the file of an app says about itself. One with the name of another one takes its place.
///
/// Only one processor may do this at a time.
pub fn learn(text: &str) -> Result<System, Why> {
    let read = about::About::read(text).map_err(|e| if matches!(e, about::Error::Newer(_)) { Why::Newer } else { Why::Unclear })?;
    let mut free = None;
    for place in 0..MOST {
        match at(place) {
            Some(there) if there.text == text => return Ok(System::OTHERS[place]),
            Some(there) if there.about.folder == read.name => {
                free = Some(place);
                break;
            }
            None => free = free.or(Some(place)),
            _ => {}
        }
    }
    if !is_free(read.name) {
        return Err(Why::Taken);
    }
    let place = free.ok_or(Why::Full)?;
    if SAID.fetch_add(1, Relaxed) >= MOST_SAID {
        return Err(Why::Full);
    }
    // From here on nothing can go wrong, so nothing is left behind.
    let text: &'static str = Box::leak(Box::from(text));
    let read = about::About::read(text).map_err(|_| Why::Unclear)?;
    let endings = read.endings.iter().map(|e| Ending { name: Box::leak(e.to_uppercase().into_boxed_str()), disk: false, whole: false });
    let options = read.options.into_iter().map(|o| Choice { name: o.name, values: Vec::leak(o.values), standard: o.standard });
    let about = About {
        name: Box::leak(read.name.to_uppercase().into_boxed_str()), title: read.title, folder: read.name, alone: true, draws: read.uses.chip, endings: Vec::leak(endings.collect()), options: Vec::leak(options.collect()),
        // Nobody knows: more takes a moment once.
        state_kb: 64, ..NOBODY
    };
    let new = Other { text, version: read.version, author: read.author, licence: read.licence, source: read.source, uses: read.uses, words: read.words, opens: Vec::leak(read.opens), about };
    PLACES[place].swap(Box::leak(Box::new(new)), AcqRel);
    Ok(System::OTHERS[place])
}
