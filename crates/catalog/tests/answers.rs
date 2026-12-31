//! What the sources answer, whole and damaged. The answers are made up, in the form that the real ones have.

use luneo_beam_catalog::{Place, archive, csdb, decoded, licence, name_of, own::{NEW, Source, sources}};
use luneo_beam_web::Url;

const LIST: &str = r#"{"responseHeader":{"status":0},"response":{"numFound":252,"start":0,"docs":[
{"collection":["open_source_software"],"creator":"Kim","downloads":107,"identifier":"tiny920a","item_size":596710,"licenseurl":"https://creativecommons.org/licenses/by/4.0/","title":"tiny draughts 9.20","year":1993},
{"creator":["A","B"],"emulator":"dosbox","identifier":"Two_1","item_size":"300827","title":["Red \u001b[31mtitle"],"year":"1993"},
{"identifier":"../evil","title":"x"},{"title":"no name"},{"identifier":"bare"}]}}"#;
const ITEM: &str = r#"{"created":1,"files":[
{"name":"shot.png","source":"original","size":"6102","md5":"ef771ad6f4f330671f19f266f18ebb09"},
{"name":"shot_thumb.jpg","source":"derivative","size":"9"},{"name":"tiny_meta.xml","source":"original","size":"9"},{"name":"__ia_thumb.jpg","source":"original","size":"9"},
{"name":"DOS/tiny 9%.zip","source":"original","size":"233402","md5":"1BE5B853F6C989530EE66D5907515327"},
{"name":"../../x","source":"original","size":"1"},{"name":"secret.zip","source":"original","size":"5","private":"true"},{"name":"odd.zip","source":"original","size":"-3","md5":"xyz"}],
"item_size":596710,"metadata":{"identifier":"tiny","title":"Tiny","creator":"Kim","date":"1993-01-01","licenseurl":"http://creativecommons.org/publicdomain/zero/1.0/","rights":"<b>Free</b> for all",
"description":"<b>Tiny</b><div><br /></div><div>Plays &amp; wins</div>\u001b[2J<script>evil()</script>"}}"#;

#[test]
fn the_archive() {
    let ask = archive::search("Tiny (draughts) OR *", 2, true).unwrap();
    let words = decoded(&ask);
    assert!(words.starts_with("https://archive.org/advancedsearch.php?q=(title:(tiny) OR creator:(tiny) OR subject:(tiny)) AND (title:(draughts)") && words.contains("title:(or) ") && words.contains("licenseurl:*") && !words.contains("(*)"), "{words}");
    assert!(words.contains("NOT access-restricted-item:true") && words.ends_with("&page=2&output=json") && Url::parse(&ask).is_ok_and(|u| u.to_string() == ask));
    assert_eq!(archive::search(" *() ", 1, false), None);
    let list = archive::list(LIST.as_bytes()).unwrap();
    assert_eq!((list.all, list.found.len()), (Some(252), 3));
    let [a, b, c] = &list.found[..] else { panic!() };
    assert_eq!((&*a.title, &*a.by, &*a.year, a.size, &*a.licence, &a.place), ("tiny draughts 9.20", "Kim", "1993", Some(596_710), "CC BY 4.0", &Place::Item("tiny920a".into())));
    assert_eq!((&*b.title, &*b.by, &*b.year, b.size, &*b.kind), ("Red title", "A, B", "1993", Some(300_827), "dosbox"));
    assert_eq!(c.title, "bare");
    assert_eq!(archive::list(br#"{"error":"[RANGE] too \u001b[31mfar"}"#).unwrap_err(), "it says: [RANGE] too far");
    let d = archive::detail("tiny", ITEM.as_bytes()).unwrap();
    assert_eq!((&*d.about.title, &*d.about.year, &*d.about.licence, &*d.rights, d.shut), ("Tiny", "1993", "CC0", "Free for all", 1));
    assert_eq!(d.text, "Tiny\n\nPlays & wins");
    let names: Vec<_> = d.files.iter().map(|f| (&*f.name, f.size, f.md5.is_some())).collect();
    assert_eq!(names, [("shot.png", Some(6102), true), ("DOS/tiny 9%.zip", Some(233_402), true), ("odd.zip", None, false)]);
    assert_eq!(d.files[1].address, "https://archive.org/download/tiny/DOS/tiny%209%25.zip");
    assert_eq!(d.files[1].md5.as_deref(), Some("1be5b853f6c989530ee66d5907515327"));
    assert_eq!(archive::detail("none", b"{}").unwrap_err(), "there is no none");
    assert!(archive::detail("dark", br#"{"is_dark":true,"metadata":{}}"#).unwrap_err().contains("taken away"));
    let shut = ITEM.replace(r#""title":"Tiny","#, r#""title":"Tiny","access-restricted-item":"true","#);
    let d = archive::detail("tiny", shut.as_bytes()).unwrap();
    assert_eq!((d.files.len(), d.shut), (0, 5));
}

const FOUND: &str = r#"<html><head><meta property="og:url" content="https://csdb.dk/search/?search=red"></head><body><a href="/release/?id=9">Latest</a>
<b>3 release matches:</b><br><OL><li><a href="/release/?id=11"><img src="x.gif"></a> <a href="/release/?id=11">Red &amp; Blue</a> (C64 Demo) by <a href="/group/?id=1">Kim</a>, <a href="/group/?id=2">Pat</a></li>
<li><a href='/release/?id=12&x=1'>Redder</a></li><li><a href="/release/?id=evil">no</a></li><li><a href="/scener/?id=5">Red</a></li>
<li><a href="https://csdb.dk/release/?id=13">&#x1b;[31mReddest</a> (C64 Music)</li></OL><a href="/release/?id=14">Other</a>"#;
const RELEASE: &str = r#"<?xml version="1.0" encoding="UTF-8"?><!-- x > y --><CSDbData><Release><ID>11</ID><Name>Red &amp; Blue</Name><Type>C64 Demo</Type><AKA/><ReleaseYear>1991</ReleaseYear>
<ReleasedBy><Group><ID>1</ID><Name>Kim</Name></Group><Handle><ID>4</ID><Handle>Pat</Handle></Handle></ReleasedBy><ReleasedAt><Event><ID>1</ID><Name>Party 91</Name></Event></ReleasedAt>
<Credits><Credit><CreditType>Code</CreditType><Handle><ID>4</ID><Handle><![CDATA[<Pat>]]></Handle></Handle></Credit></Credits>
<DownloadLinks><DownloadLink><Link>http://csdb.dk/getinternalfile.php/1/red%20blue.zip</Link><Downloads>5</Downloads><Status>Ok</Status></DownloadLink>
<DownloadLink><Link>ftp://files.example/red.d64</Link><Status>Ok</Status></DownloadLink><DownloadLink><Link>http://old.example/red.d64</Link><Status>Broken</Status></DownloadLink>
<DownloadLink><Link>file:///x</Link></DownloadLink></DownloadLinks></Release></CSDbData>"#;

#[test]
fn the_scene() {
    assert_eq!(csdb::search(" red  & blue ").unwrap(), "https://csdb.dk/search/?seinsel=releases&search=red%20%26%20blue");
    assert_eq!(csdb::search("  "), None);
    let list = csdb::list(FOUND.as_bytes()).unwrap().found;
    let all: Vec<_> = list.iter().map(|f| (&*f.title, &*f.kind, &*f.by, f.place.clone())).collect();
    let id = |n: &str| Place::Item(n.into());
    assert_eq!(all, [("Red & Blue", "C64 Demo", "Kim, Pat", id("11")), ("Redder", "", "", id("12")), ("Reddest", "C64 Music", "", id("13"))]);
    // Only one was found, and its page is there at once.
    let one = csdb::list(br#"<META property="og:url" content="https://csdb.dk/release/?id=77"/><ol><li><a href="/release/?id=5">x</a></ol>"#).unwrap().found;
    assert_eq!((one.len(), &one[0].place), (1, &id("77")));
    assert_eq!(csdb::list(b"<b>nothing</b>").unwrap().found, []);
    let d = csdb::detail("11", RELEASE.as_bytes()).unwrap();
    assert_eq!((&*d.about.title, &*d.about.by, &*d.about.year, &*d.about.kind, d.shut), ("Red & Blue", "Kim, Pat", "1991", "C64 Demo", 1));
    assert_eq!(d.text, "Shown at Party 91\nCode: <Pat>");
    let files: Vec<_> = d.files.iter().map(|f| (&*f.name, &*f.address)).collect();
    assert_eq!(files, [("red blue.zip", "https://csdb.dk/getinternalfile.php/1/red%20blue.zip"), ("red.d64", "ftp://files.example/red.d64")]);
    assert!(csdb::detail("1", b"<CSDbData></CSDbData>").unwrap_err().contains("no release 1"));
    for bad in ["<a", "<a><b></a></b>", "</a>", "<!--", "<a><![CDATA[", &"<a>".repeat(100)] {
        assert_eq!(csdb::detail("1", bad.as_bytes()).unwrap_err(), "its answer can't be read", "{bad}");
    }
}

#[test]
fn sources_of_ones_own() {
    let from = Url::parse("http://nas/lists/games.txt").unwrap();
    assert_eq!(sources(NEW), (vec![], vec![]));
    // The examples in it work once somebody takes the sign away.
    let examples: String = NEW.lines().filter_map(|l| l.strip_prefix("#   ")).map(|l| format!("{l}\n")).collect();
    let (all, bad) = sources(&examples);
    assert_eq!((all.len(), bad), (3, vec![]), "{examples}");
    assert_eq!(all[0].ask(" two  words&"), "https://example.org/search?q=two%20words%26");
    let text = "# mine\nTiny | tiny one.d64 | Kim | 1993-05 | 174848 | CC0\n\nhttp://b.example/x/Big%20one.prg\nRed\t/red.prg\tPat\nBad | mailto://x\n | c.prg\n";
    let list = all[1].list("", &from, text.as_bytes()).unwrap().found;
    let all_: Vec<_> = list.iter().map(|f| (&*f.title, &*f.by, &*f.year, f.size, f.place.clone())).collect();
    let file = |a: &str| Place::File(a.into());
    assert_eq!(all_, [
        ("Tiny", "Kim", "1993", Some(174_848), file("http://nas/lists/tiny%20one.d64")), ("Big one.prg", "", "", None, file("http://b.example/x/Big%20one.prg")), ("Red", "Pat", "", None, file("http://nas/red.prg")), ("c.prg", "", "", None, file("http://nas/lists/c.prg")),
    ]);
    // The whole list is there: the words are looked for here.
    assert_eq!(all[1].list("KIM tiny", &from, text.as_bytes()).unwrap().found.len(), 1);
    let json = br#"{"results":[{"name":"A","url":"a.prg","info":{"by":["x","y"]}},{"name":"B"},{"url":"/c.prg","bytes":"12"}]}"#;
    let found = all[2].list("nobody", &from, json).unwrap().found;
    assert_eq!(found.iter().map(|f| &*f.title).collect::<Vec<_>>(), ["A", "c.prg"]);
    let source = Source::parse("s http://a/ json list=results title=name file=url by=info.by.1 size=bytes").unwrap();
    let found = source.list("", &from, json).unwrap().found;
    assert_eq!((&*found[0].title, &*found[0].by, found[1].size), ("A", "y", Some(12)));
    for (answer, why) in [("x", "no JSON"), ("{}", "there is no results"), (r#"{"results":3}"#, "doesn't lead to a list")] {
        assert!(source.list("", &from, answer.as_bytes()).unwrap_err().contains(why), "{answer}");
    }
    for (l, why) in [
        ("a", "address is missing"), ("csdb http://x/", "can't have this name"), ("a ftp://x/", "only addresses"), ("a http://{words}/", "behind the name"), ("a http://x/ xml", "text or json"), ("a http://x/ json tilte=a", "there is only"),
        ("a http://x/ json title", "isn't like"), ("a http://x/ text more", "too much"),
    ] {
        assert!(Source::parse(l).unwrap_err().contains(why), "{l}");
    }
    let (all, bad) = sources("a http://x/\nA http://y/\n?\n");
    assert_eq!((all.len(), bad.len()), (1, 2));
    assert!(bad[0].starts_with("line 2: there are two"), "{bad:?}");
}

#[test]
fn names_and_licences() {
    for (text, is) in [
        ("http://creativecommons.org/licenses/by-nc-sa/3.0/", "CC BY-NC-SA 3.0"), ("https://creativecommons.org/publicdomain/mark/1.0/", "public domain"), ("https://www.gnu.org/licenses/gpl-3.0.html", "GPL"), ("GPL-2.0", "GPL-2.0"), ("", ""),
        ("http://a.example/licence", "a.example"), ("free\nfor \x1b[1mall", "free for all"),
    ] {
        assert_eq!(licence(text), is, "{text}");
    }
    for (address, name) in [("http://a/b/c%20d.zip?x=/y", "c d.zip"), ("http://a", ""), ("http://a/%2e%2e%2fx", "../x"), ("ftp://a/%1bcx%", "x%"), ("http://a/b/", "")] {
        assert_eq!(name_of(address), name, "{address}");
    }
}

/// Every byte of each answer is another one once, and each one ends too early.
#[test]
fn damaged_answers() {
    let from = Url::parse("http://nas/x").unwrap();
    let source = Source::parse("s http://a/ json list=response.docs title=title file=identifier").unwrap();
    let text = Source::parse("s http://a/").unwrap();
    for good in [LIST, ITEM, FOUND, RELEASE] {
        let good = good.as_bytes();
        let try_all = |data: &[u8]| {
            for list in [archive::list(data), csdb::list(data), source.list("a", &from, data), text.list("", &from, data)].into_iter().flatten() {
                for f in &list.found {
                    assert!([&f.title, &f.by, &f.licence, &f.kind].iter().all(|t| !t.chars().any(char::is_control) && t.chars().count() <= 200), "{f:?}");
                    assert!(match &f.place { Place::Item(id) => archive::is_id(id), Place::File(a) => Url::parse(a).is_ok() });
                }
            }
            for d in [archive::detail("tiny", data), csdb::detail("11", data)].into_iter().flatten() {
                assert!(d.files.iter().all(|f| !f.name.chars().any(char::is_control) && (f.address.starts_with("ftp://") || Url::parse(&f.address).is_ok())) && !d.text.contains('\x1b'));
            }
        };
        for i in 0..good.len() {
            try_all(&good[..i]);
            for b in [0, 0xFF, b'<', b'"', b'>', good[i] ^ 1] {
                let mut bad = good.to_vec();
                bad[i] = b;
                try_all(&bad);
            }
        }
    }
}

#[test]
fn whose_it_is() {
    for host in ["csdb.dk", "www.csdb.dk", "CSDB.dk.", "noname.c64.org"] {
        assert!(csdb::is_its(host), "{host}");
    }
    for host in ["", "dk", "notcsdb.dk", "csdb.dk.example.org", "c64.org"] {
        assert!(!csdb::is_its(host), "{host}");
    }
}
