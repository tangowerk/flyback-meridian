//! What an app needs to understand of the web: addresses, answers of HTTP servers, JSON, lists of radio stations and the titles between their
//! sound. Only bytes in and values out: who carries them is `crates/emu/src/caller.rs`. All of it comes from strangers: everything has a limit, and
//! nothing is believed.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod http;
mod json;
mod model;
pub mod page;
mod radio;
mod search;
mod url;

pub use http::{Head, Reader};
pub use json::{Item, Json, quoted};
pub use model::{Answer, models, question};
pub use radio::{Icy, Station, read_list, write_list};
pub use search::{Hit, hits};
pub use url::{Url, encode};

/// Text of strangers for a line on the screen: without what isn't seen, and at most so many letters.
pub fn plain(text: &str, most: usize) -> alloc::string::String {
    let mut out = alloc::string::String::new();
    let words = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty());
    for word in words {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() > most * 4 {
            break;
        }
    }
    out.char_indices().nth(most).map(|(i, _)| i).into_iter().for_each(|i| out.truncate(i));
    out
}

/// UTF-8, or what old servers send: Latin 1.
pub(crate) fn text(bytes: &[u8]) -> alloc::string::String {
    core::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|b| *b as char).collect(), Into::into)
}
