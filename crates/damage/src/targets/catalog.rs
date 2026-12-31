//! What `get` hears: the lists of the archive, of CSDb and of sources that somebody has written down, and all about one thing there.

use super::{Input, KB, MB, pieces};
use crate::Target;
use luneo_beam_catalog::{Found, Place, archive, csdb, own};
use luneo_beam_web::Url;

pub const ALL: &[Target] = &[
    Target { name: "archive", seeds: items, run: item, longest: 20 * KB, memory: 4 * MB, cases: 6000 },
    Target { name: "csdb", seeds: releases, run: release, longest: 20 * KB, memory: 4 * MB, cases: 6000 },
    Target { name: "sources", seeds: lists, run: list, longest: 20 * KB, memory: 4 * MB, cases: 6000 },
];

/// Only letters, not many, and an address that is one.
fn look(all: &[Found]) {
    assert!(all.len() <= luneo_beam_catalog::MOST);
    for f in all {
        [&f.title, &f.by, &f.year, &f.kind, &f.licence].into_iter().for_each(|t| calm(t, 200));
        match &f.place {
            Place::Item(id) => assert!(archive::is_id(id), "{id:?}"),
            Place::File(address) => assert!(Url::parse(address).is_ok(), "{address:?}"),
        }
    }
}

fn calm(text: &str, most: usize) {
    assert!(text.chars().count() <= most && !text.chars().any(|c| c.is_control() && c != '\n'), "{text:?}");
}

fn about(detail: &luneo_beam_catalog::Detail) {
    look(core::slice::from_ref(&detail.about));
    calm(&detail.rights, 200);
    calm(&detail.text, 20 * KB);
    assert!(detail.files.len() <= luneo_beam_catalog::MOST_FILES);
    for f in &detail.files {
        calm(&f.name, 200);
        assert!(f.address.starts_with("ftp://") || Url::parse(&f.address).is_ok(), "{:?}", f.address);
    }
}

fn items() -> Vec<Vec<u8>> {
    let list = br#"{"response":{"numFound":2,"start":0,"docs":[{"identifier":"tiny","title":["Tiny","2"],"creator":"Kim","year":1993,"item_size":"596710","licenseurl":"https://creativecommons.org/licenses/by/4.0/","emulator":"dosbox"},{"identifier":"b"}]}}"#;
    let item = br#"{"files":[{"name":"a b/x.zip","source":"original","size":"12","md5":"1be5b853f6c989530ee66d5907515327"},{"name":"p","source":"original","private":"true"}],"item_size":9,"metadata":{"title":"Tiny","date":"1993-01-01","rights":"<b>free</b>","description":"<p>a &amp; b</p>\u001b[2J"}}"#;
    vec![pieces(&[b"tiny words", list, item]), pieces(&[b"a OR (", br#"{"error":"no"}"#, br#"{"is_dark":true}"#])]
}

fn item(data: &[u8]) {
    let mut input = Input(data);
    let [words, list, item] = [0; 3].map(|_| input.piece());
    if let Some(ask) = archive::search(&String::from_utf8_lossy(words), 1, true) {
        assert!(Url::parse(&ask).map_or(ask.len() > 2000, |url| url.host == archive::HOST));
    }
    if let Ok(list) = archive::list(list) {
        look(&list.found);
    }
    if let Ok(detail) = archive::detail("tiny", item) {
        about(&detail);
    }
}

fn releases() -> Vec<Vec<u8>> {
    let list = br#"<ol><li><a href="/release/?id=11"><img></a><a href='/release/?id=11'>Red &amp; Blue</a> (C64 Demo) by <a href="/group/?id=1">Kim</a>, 1991</li><li><a href="/release/?id=12">x</a></ol>"#;
    let one = br#"<meta property="og:url" content="https://csdb.dk/release/?id=77">"#;
    let release = br#"<?xml version="1.0"?><CSDbData><Release><Name>Red &amp; <![CDATA[Blue]]></Name><AKA/><ReleaseYear>1991</ReleaseYear><ReleasedBy><Group><Name>Kim</Name></Group><Handle><Handle>Pat</Handle></Handle></ReleasedBy><Credits><Credit><CreditType>Code</CreditType><Handle><Handle>Pat</Handle></Handle></Credit></Credits><DownloadLinks><DownloadLink><Link>http://csdb.dk/getinternalfile.php/1/a%20b.zip</Link><Status>Ok</Status></DownloadLink><DownloadLink><Link>ftp://x/y</Link></DownloadLink></DownloadLinks></Release></CSDbData>"#;
    vec![pieces(&[list, release]), pieces(&[one, b"<a><b>"])]
}

fn release(data: &[u8]) {
    let mut input = Input(data);
    let [list, release] = [0; 2].map(|_| input.piece());
    if let Ok(list) = csdb::list(list) {
        look(&list.found);
    }
    if let Ok(detail) = csdb::detail("11", release) {
        about(&detail);
    }
}

fn lists() -> Vec<Vec<u8>> {
    let sources = b"# mine\nclub https://a.example/x?q={words}\nnas http://nas/list.txt text\nshelf http://b.example/api json list=results.0 title=name by=who.0 size=n file=url\n";
    let text = b"# all\nTiny | tiny one.d64 | Kim | 1993-05 | 174848 | CC0\nhttp://b.example/x%20y.prg\nRed\t/red.prg\tPat\n";
    let json = br#"{"results":[[{"name":"A","url":"a.prg","who":["x"],"n":12},{"url":"//c/d"}]]}"#;
    vec![pieces(&[sources, b"tiny", text]), pieces(&[sources, b"", json])]
}

fn list(data: &[u8]) {
    let mut input = Input(data);
    let [text, words, answer] = [0; 3].map(|_| input.piece());
    let (all, bad) = own::sources(&String::from_utf8_lossy(text));
    bad.iter().for_each(|why| calm(why, 400));
    let words = String::from_utf8_lossy(words);
    for source in all.iter().take(4) {
        let _ = Url::parse(&source.ask(&words));
        if let Ok(list) = source.list(&words, &Url::parse("http://nas/lists/x").unwrap(), answer) {
            look(&list.found);
        }
    }
}
