//! The Internet Archive: its search for programs, and what it says about one thing. <https://archive.org/developers/> says how one asks: with a name of one's
//! own, one question after the other. Nothing is asked for that it only shows in a browser.

use crate::{Detail, File, Found, List, MOST, MOST_FILES, Place, line, licence, size_of, stripped, text, words_of, year};
use alloc::{format, string::String, vec::Vec};
use luneo_beam_web::{Json, encode};

/// All it says and has comes from there, or from something before it.
pub const HOST: &str = "archive.org";
/// In one answer.
pub const ROWS: usize = 50;
/// So many bytes an answer may have: of a list, and about one thing with all its files.
pub const MOST_LIST: usize = 512 << 10;
pub const MOST_DETAIL: usize = 3 << 20;

/// Nothing in what a person types is a sign of its language.
fn word(typed: &str) -> String {
    typed.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect()
}

/// The address of a search: each word has to be in the title, in the name of who has made it, or in what it is about. `free`: only what has a licence.
/// `page` begins at 1. `None`: there is no word in it.
pub fn search(words: &str, page: usize, free: bool) -> Option<String> {
    let words = word(words);
    let mut asks: Vec<String> = words.split_whitespace().take(12).map(|w| {
        // AND, OR and NOT are only words here.
        let w = w.to_lowercase();
        format!("(title:({w}) OR creator:({w}) OR subject:({w}))")
    }).collect();
    if asks.is_empty() {
        return None;
    }
    asks.push("mediatype:software".into());
    asks.push("NOT access-restricted-item:true".into());
    if free {
        asks.push("licenseurl:*".into());
    }
    let ask = encode(&asks.join(" AND "));
    Some(format!("https://{HOST}/advancedsearch.php?q={ask}&fl%5B%5D=identifier,title,creator,year,item_size,licenseurl,emulator&sort%5B%5D=downloads%20desc&rows={ROWS}&page={page}&output=json"))
}

/// Whether something there can have this name.
pub fn is_id(id: &str) -> bool {
    (1..=200).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && !id.starts_with('.')
}

pub fn list(answer: &[u8]) -> Result<List, String> {
    let answer = Json::parse(answer).ok_or("its answer can't be read")?;
    let Some(all) = answer.get("response") else {
        let why = line(&words_of(answer.get("error")));
        return Err(if why.is_empty() { "its answer can't be read".into() } else { format!("it says: {why}") });
    };
    let found = all.get("docs").map(Json::list).unwrap_or_default().iter().take(MOST).filter_map(|one| {
        let id = one.get("identifier").and_then(Json::text).filter(|id| is_id(id))?;
        let title = line(&words_of(one.get("title")));
        Some(Found {
            title: if title.is_empty() { id.into() } else { title },
            by: line(&words_of(one.get("creator"))),
            year: year(&words_of(one.get("year"))),
            size: size_of(one.get("item_size")),
            licence: licence(&words_of(one.get("licenseurl"))),
            kind: line(&words_of(one.get("emulator"))),
            place: Place::Item(id.into()),
        })
    });
    Ok(List { found: found.collect(), all: size_of(all.get("numFound")) })
}

pub fn item(id: &str) -> String {
    format!("https://{HOST}/metadata/{id}")
}

/// Where people read about it.
pub fn page(id: &str) -> String {
    format!("{HOST}/details/{id}")
}

/// What it has made itself for each thing: lists, small pictures.
fn is_its_own(id: &str, name: &str) -> bool {
    name.starts_with("__ia_") || name.starts_with("history/") || name.strip_prefix(id).is_some_and(|rest| ["_meta.xml", "_files.xml", "_reviews.xml", "_meta.sqlite", "_archive.torrent"].contains(&rest))
}

pub fn detail(id: &str, answer: &[u8]) -> Result<Detail, String> {
    let answer = Json::parse(answer).ok_or("its answer can't be read")?;
    if answer.get("is_dark") == Some(&Json::Bool(true)) {
        return Err(format!("{id} has been taken away there"));
    }
    let about = answer.get("metadata").ok_or_else(|| format!("there is no {id}"))?;
    let words = |name| words_of(about.get(name));
    let restricted = words("access-restricted-item") == "true";
    let title = line(&words("title"));
    let mut detail = Detail {
        about: Found {
            title: if title.is_empty() { id.into() } else { title },
            by: line(&words("creator")),
            year: Some(year(&words("year"))).filter(|y| !y.is_empty()).unwrap_or_else(|| year(&words("date"))),
            size: size_of(answer.get("item_size")),
            licence: licence(&words("licenseurl")),
            kind: line(&words("emulator")),
            place: Place::Item(id.into()),
        },
        rights: stripped(&words("rights")),
        text: text(&words("description")),
        ..Detail::default()
    };
    for one in answer.get("files").map(Json::list).unwrap_or_default() {
        let Some(name) = one.get("name").and_then(Json::text) else { continue };
        if is_its_own(id, name) || one.get("source").and_then(Json::text) != Some("original") {
            continue;
        }
        if restricted || one.get("private").is_some_and(|p| words_of(Some(p)) == "true") {
            detail.shut += 1;
            continue;
        }
        let is_path = name.len() <= 1000 && !name.chars().any(char::is_control) && name.split('/').all(|part| !matches!(part, "" | "." | ".."));
        if !is_path || detail.files.len() == MOST_FILES {
            continue;
        }
        let path: Vec<String> = name.split('/').map(encode).collect();
        let md5 = one.get("md5").and_then(Json::text).filter(|m| m.len() == 32 && m.bytes().all(|b| b.is_ascii_hexdigit()));
        detail.files.push(File { name: line(name), address: format!("https://{HOST}/download/{id}/{}", path.join("/")), size: size_of(one.get("size")), md5: md5.map(str::to_ascii_lowercase) });
    }
    Ok(detail)
}
