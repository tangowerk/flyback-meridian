//! What a search service says: SearXNG's JSON, or only the list of it, as small services of one's own do.

use crate::{Json, plain};
use alloc::{string::String, vec::Vec};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    pub url: String,
    /// Some words of the page.
    pub text: String,
}

const TITLE: usize = 120;
const WORDS: usize = 300;

/// The first ones, each address once. `None`: that is no such answer.
pub fn hits(body: &[u8], most: usize) -> Option<Vec<Hit>> {
    let all = Json::parse(body)?;
    let list = match &all {
        Json::List(list) => list,
        all => match all.get("results")? {
            Json::List(list) => list,
            _ => return None,
        },
    };
    let mut hits: Vec<Hit> = Vec::new();
    for one in list {
        let text = |name: &str, most| match one.get(name) {
            Some(Json::Text(text)) => plain(text, most),
            _ => String::new(),
        };
        let Some(Json::Text(url)) = one.get("url") else { continue };
        let is_page = crate::Url::parse(url).is_ok() && url.contains("://");
        if is_page && hits.len() < most && !hits.iter().any(|h| h.url == *url) {
            hits.push(Hit { title: text("title", TITLE), url: url.clone(), text: text("content", WORDS) });
        }
    }
    Some(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds() {
        let list = r#"[{"title":"A\u001b[2J tube","url":"https://a.example/x","content":"Glows.\nWarm."},{"title":"again","url":"https://a.example/x"},{"url":"javascript:alert(1)"},{"url":"file:///system/stan"},{"title":"no address"},7,{"url":"http://b.example/"}]"#;
        for body in [list.into(), alloc::format!(r#"{{"query":"x","results":{list},"answers":[]}}"#)] {
            let all = hits(body.as_bytes(), 8).unwrap();
            assert_eq!(all.iter().map(|h| h.url.as_str()).collect::<Vec<_>>(), ["https://a.example/x", "http://b.example/"]);
            assert!(!all[0].title.contains('\u{1b}') && all[0].text.starts_with("Glows."));
            assert_eq!(hits(body.as_bytes(), 1).unwrap().len(), 1);
        }
        for bad in ["", "<html>", "{}", r#"{"results":3}"#, "[", "null"] {
            assert_eq!(hits(bad.as_bytes(), 8), None, "{bad}");
        }
    }
}
