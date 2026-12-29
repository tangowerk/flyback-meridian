//! One line of any words, and the stations that fit: each word is in the name, in a genre, or says where the station is.
//!
//! radio-browser.info has a field for each of these, and all fields of a question have to fit. So it is asked some short questions, and what comes is
//! sifted and sorted here. Its genres are written small, and it knows countries by their official English names only: `COUNTRIES` helps.

use alloc::{collections::VecDeque, format, string::{String, ToString}, vec::Vec};
use core::cmp::Reverse;

use luneo_beam_web::{Item, Json, Station, Url, encode, plain};

use super::Found;
use crate::page;

/// Stations in one answer. Each takes about 1200 bytes, and an answer may have 256 KB.
const ANSWER: usize = 160;
/// Questions of one search.
const QUESTIONS: usize = 8;
/// Read in one picture: all at once would take longer than the sound can wait.
const PORTION: usize = 12;
const WORDS: usize = 6;
const LETTERS: usize = 100;
/// Longer addresses are left out: all that is found has to go into a state.
const LONGEST: usize = 300;

/// What people call them, in English and German, without accents; more than one word too.
const COUNTRIES: &[(&str, &str)] = &[
    ("AE", "united arab emirates,emirates,emirate"), ("AL", "albania,albanien"), ("AR", "argentina,argentinien"), ("AT", "austria,osterreich"), ("AU", "australia,australien"), ("BA", "bosnia,bosnien"), ("BE", "belgium,belgien"), ("BG", "bulgaria,bulgarien"),
    ("BO", "bolivia,bolivien"), ("BR", "brazil,brasil,brasilien"), ("BY", "belarus"), ("CA", "canada,kanada"), ("CH", "switzerland,schweiz,suisse"), ("CL", "chile"), ("CN", "china"), ("CO", "colombia,kolumbien"), ("CU", "cuba,kuba"), ("CY", "cyprus,zypern"),
    ("CZ", "czechia,czech republic,tschechien"), ("DE", "germany,deutschland"), ("DK", "denmark,danemark"), ("DO", "dominican republic"), ("DZ", "algeria,algerien"), ("EC", "ecuador"), ("EE", "estonia,estland"), ("EG", "egypt,agypten"),
    ("ES", "spain,spanien,espana"), ("FI", "finland,finnland"), ("FR", "france,frankreich"), ("GB", "uk,united kingdom,great britain,britain,england,grossbritannien"), ("GR", "greece,griechenland"), ("HR", "croatia,kroatien"), ("HU", "hungary,ungarn"),
    ("ID", "indonesia,indonesien"), ("IE", "ireland,irland"), ("IL", "israel"), ("IN", "india,indien"), ("IR", "iran"), ("IS", "iceland,island"), ("IT", "italy,italien,italia"), ("JM", "jamaica,jamaika"), ("JP", "japan"), ("KE", "kenya,kenia"),
    ("KR", "korea,south korea,sudkorea"), ("LB", "lebanon,libanon"), ("LT", "lithuania,litauen"), ("LU", "luxembourg,luxemburg"), ("LV", "latvia,lettland"), ("MA", "morocco,marokko"), ("MX", "mexico,mexiko"), ("NG", "nigeria"), ("NL", "netherlands,holland,niederlande"),
    ("NO", "norway,norwegen"), ("NZ", "new zealand,neuseeland"), ("PE", "peru"), ("PH", "philippines,philippinen"), ("PL", "poland,polen"), ("PT", "portugal"), ("RO", "romania,rumanien"), ("RS", "serbia,serbien"), ("RU", "russia,russland"), ("SE", "sweden,schweden"),
    ("SI", "slovenia,slowenien"), ("SK", "slovakia,slowakei"), ("TH", "thailand"), ("TN", "tunisia,tunesien"), ("TR", "turkey,turkei,turkiye"), ("TW", "taiwan"), ("UA", "ukraine"), ("US", "usa,us,united states,america,amerika"), ("UY", "uruguay"),
    ("VE", "venezuela"), ("VN", "vietnam"), ("ZA", "south africa,sudafrika"),
];

/// Genres that are written in another way there.
const GENRES: &[(&str, &str)] = &[("hiphop", "hip hop"), ("hip-hop", "hip hop"), ("r&b", "rnb"), ("klassik", "classical"), ("nachrichten", "news"), ("weihnachten", "christmas")];

/// They say nothing, as all are that; only for the order they count.
const EMPTY: &[&str] = &["radio", "station", "stations", "sender", "fm"];

/// Small letters without accents, to compare them.
fn bare(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match page::plain(c) {
            'ä' => out.push('a'),
            'ö' => out.push('o'),
            'ü' => out.push('u'),
            'ß' => out += "ss",
            // What is left of an İ.
            '\u{307}' => {}
            c => out.push(c),
        }
    }
    out
}

fn country(name: &str) -> Option<&'static str> {
    COUNTRIES.iter().find(|(_, names)| names.split(',').any(|n| n == name)).map(|c| c.0)
}

/// Where a word begins.
fn begins(all: &str, word: &str) -> bool {
    all.match_indices(word).any(|(at, _)| !all[..at].chars().next_back().is_some_and(char::is_alphabetic))
}

/// Short words only where a word begins: rap isn't in therapy.
fn is_in(all: &str, word: &str) -> bool {
    let short = word.len() <= 3 && word.bytes().all(|b| b.is_ascii_alphabetic());
    if short { begins(all, word) } else { all.contains(word) }
}

#[derive(Clone, Debug)]
struct Word {
    /// As it was written, but small.
    said: String,
    bare: String,
    /// As a genre is written there.
    genre: String,
}

impl Word {
    fn new(said: &str) -> Self {
        let (said, bare) = (said.to_lowercase(), bare(said));
        let digits = bare.bytes().take_while(u8::is_ascii_digit).count();
        // 80s, 80er, 80's, 1980er: the genres are 1980s and the like.
        let years = (digits == 2 || digits == 4) && ["s", "er", "'s", "ies"].contains(&&bare[digits..]);
        let genre = if years { format!("{}s", &bare[digits - 2..digits]) } else { GENRES.iter().find(|g| g.0 == bare).map_or_else(|| said.clone(), |g| g.1.to_string()) };
        Self { said, bare, genre }
    }

    fn is_name(&self, name: &str) -> bool {
        is_in(name, &self.bare)
    }

    fn is_genre(&self, tag: &str) -> bool {
        is_in(tag, &self.bare) || is_in(tag, &self.genre)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Name,
    Genre,
    Place,
}

struct Question {
    /// The fields, ready for the address.
    fields: String,
    /// The one word it is about: too many answers are asked for again, together with another word.
    about: Option<By>,
}

struct Hit {
    found: Found,
    /// For each word that the name doesn't have 2, for one within another word 1.
    others: usize,
    clicks: u32,
    /// The same station, though it has several addresses.
    same: (String, String),
}

pub(super) struct Search {
    /// All must fit; the longest is the first one.
    words: Vec<Word>,
    /// All of them, for the order.
    said: Vec<Word>,
    /// Which country the words name.
    country: Option<&'static str>,
    /// The field for the country, of every question.
    filter: String,
    questions: VecDeque<Question>,
    asked: usize,
    about: Option<By>,
    /// The answer that is just read, up to where, and how many were in it.
    answer: Option<(Vec<u8>, usize, usize)>,
    hits: Vec<Hit>,
}

impl Search {
    pub fn new(text: &str, land: &str) -> Self {
        let [text, land] = [text, land].map(|t| t.char_indices().nth(LETTERS).map_or(t, |(end, _)| &t[..end]));
        let mut list: Vec<Word> = Vec::new();
        for word in text.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).take(WORDS) {
            let word = Word::new(word);
            if !list.iter().any(|w| w.bare == word.bare) {
                list.push(word);
            }
        }
        let phrase = list.iter().map(|w| &w.said[..]).collect::<Vec<_>>().join(" ");
        let said = list.clone();
        let land = land.trim();
        let filter = match country(&bare(land)) {
            _ if land.is_empty() => String::new(),
            Some(code) => format!("&countrycode={code}"),
            None if land.len() == 2 => format!("&countrycode={}", encode(&land.to_uppercase())),
            // There it begins with a large letter, each word of it.
            None => {
                let words = land.split_whitespace().map(|w| w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1).flat_map(char::to_lowercase)).collect::<String>());
                format!("&country={}", encode(&words.collect::<Vec<_>>().join(" ")))
            }
        };
        // A country among the words, in one word or two.
        let mut named = None;
        'all: for many in [2, 1] {
            for at in 0..(list.len() + 1).saturating_sub(many) {
                let name = list[at..at + many].iter().map(|w| &w.bare[..]).collect::<Vec<_>>().join(" ");
                named = country(&name);
                if named.is_some() {
                    list.drain(at..at + many);
                    break 'all;
                }
            }
        }
        if list.iter().any(|w| !EMPTY.contains(&&w.bare[..])) || named.is_some() {
            list.retain(|w| !EMPTY.contains(&&w.bare[..]));
        }
        list.sort_by_key(|w| Reverse(w.said.chars().count()));
        let mut new = Self { words: list, said, country: named, filter, questions: VecDeque::new(), asked: 0, about: None, answer: None, hits: Vec::new() };
        // Who names a country looks for stations in it, or for one that is called like this.
        let only = named.map_or(String::new(), |code| format!("&countrycode={code}"));
        if new.said.len() != 1 || named.is_some() {
            new.ask(format!("name={}", encode(&phrase)), None);
        }
        if new.words.is_empty() && !only.is_empty() {
            new.ask(only[1..].to_string(), None);
        }
        if new.words.len() > 1 {
            new.ask(format!("tagList={}{only}", new.genres(0)), None);
        }
        if let Some(first) = new.words.first().cloned() {
            for by in [By::Name, By::Genre, By::Place] {
                // No place has a number.
                if by != By::Place || !first.said.starts_with(|c: char| c.is_ascii_digit()) {
                    new.ask(format!("{}{only}", field(&first, by)), Some(by));
                }
            }
        }
        new
    }

    fn genres(&self, from: usize) -> String {
        self.words[from..].iter().map(|w| encode(&w.genre)).collect::<Vec<_>>().join(",")
    }

    fn ask(&mut self, fields: String, about: Option<By>) {
        if self.asked + self.questions.len() < QUESTIONS {
            self.questions.push_back(Question { fields, about });
        }
    }

    /// Where the next question goes. `None`: all is said.
    pub fn next(&mut self) -> Option<String> {
        let question = self.questions.pop_front()?;
        self.asked += 1;
        self.about = question.about;
        let country = if question.fields.contains("countrycode=") && !self.filter.is_empty() {
            // Both, and they may differ: then it is what stands in the field for it.
            let fields: Vec<_> = question.fields.split('&').filter(|f| !f.starts_with("countrycode=")).collect();
            format!("{}{}", fields.join("&"), self.filter)
        } else {
            format!("{}{}", question.fields, self.filter)
        };
        Some(format!("http://all.api.radio-browser.info/json/stations/search?{}&codec=MP3&is_https=false&hidebroken=true&order=clickcount&reverse=true&limit={ANSWER}", country.trim_start_matches('&')))
    }

    pub fn answered(&mut self, body: Vec<u8>) {
        self.answer = Some((body, 0, 0));
    }

    /// Reads on in the answer. `None`: there is none; false: it is damaged.
    pub fn read(&mut self) -> Option<bool> {
        let (body, mut at, mut count) = self.answer.take()?;
        for _ in 0..PORTION {
            match Json::item(&body, &mut at) {
                Item::One(station) if count < ANSWER => {
                    let hit = self.hit(&station);
                    self.hits.extend(hit);
                    count += 1;
                }
                Item::Bad => return Some(false),
                _ => {
                    self.refine(count);
                    return Some(true);
                }
            }
        }
        self.answer = Some((body, at, count));
        Some(true)
    }

    fn refine(&mut self, count: usize) {
        if count >= ANSWER
            && let (Some(by), Some(second)) = (self.about, self.words.get(1).cloned())
        {
            // Those that nobody clicks on are missing. Together with the others there are less.
            let only = self.country.map_or(String::new(), |code| format!("&countrycode={code}"));
            let first = field(&self.words[0], by);
            let genres = format!("tagList={}", self.genres(1));
            let more = match by {
                By::Name => [genres, field(&second, By::Place)],
                By::Genre => [field(&second, By::Name), field(&second, By::Place)],
                By::Place => [genres, field(&second, By::Name)],
            };
            more.into_iter().for_each(|m| self.ask(format!("{first}&{m}{only}"), None));
        }
    }

    /// If it fits.
    fn hit(&self, s: &Json) -> Option<Hit> {
        let text = |name: &str| s.get(name).and_then(Json::text).unwrap_or("");
        let url = [text("url_resolved"), text("url")].into_iter().find_map(|u| Url::parse(u).ok().filter(|u| !u.secure))?;
        let address = url.to_string();
        if address.len() > LONGEST {
            return None;
        }
        let (name, code) = (plain(text("name"), 60), plain(text("countrycode"), 2).to_uppercase());
        let (tags, place) = (plain(text("tags"), 400), bare(&plain(text("state"), 60)));
        let bare_name = bare(&name);
        let tags: Vec<(String, &str)> = tags.split(',').map(str::trim).filter(|t| !t.is_empty()).map(|t| (bare(t), t)).collect();
        let fits = |w: &Word| w.is_name(&bare_name) || tags.iter().any(|t| w.is_genre(&t.0)) || is_in(&place, &w.bare);
        // A country is there, or the name has every word.
        let called = self.said.iter().all(|w| w.is_name(&bare_name));
        if !called && !(self.words.iter().all(fits) && self.country.is_none_or(|c| c == code || !self.filter.is_empty())) {
            return None;
        }
        let kbits = s.get("bitrate").and_then(Json::number).filter(|b| (8.0..=640.0).contains(b)).map_or(String::new(), |b| format!(" {} kbit/s", b as u32));
        // First what was looked for.
        let (wanted, rest): (Vec<_>, Vec<_>) = tags.iter().partition(|t| self.words.iter().any(|w| w.is_genre(&t.0)));
        let genre = wanted.iter().chain(&rest).map(|t| t.1).collect::<Vec<_>>().join(", ");
        let same = (bare_name.chars().filter(|c| c.is_alphanumeric()).collect(), code.clone());
        Some(Hit {
            // Rock isn't what trocken is about, but it may be a part of the name.
            others: self.said.iter().map(|w| if begins(&bare_name, &w.bare) { 0 } else if w.is_name(&bare_name) { 1 } else { 2 }).sum(),
            clicks: s.get("clickcount").and_then(Json::number).map_or(0, |n| n as u32),
            same,
            found: Found { station: Station { name: if name.is_empty() { url.host.clone() } else { name }, url: address }, info: plain(&format!("{code}{kbits}"), 30), genre: plain(&genre, 40) },
        })
    }

    /// How many there are up to now, some of them twice.
    pub fn count(&self) -> usize {
        self.hits.len()
    }

    /// The best ones first: those with the words in their names, then those that many listen to.
    pub fn found(mut self, most: usize) -> Vec<Found> {
        self.hits.sort_by_key(|h| (h.others, Reverse(h.clicks)));
        let mut seen: Vec<(String, String)> = Vec::new();
        let mut out: Vec<Found> = Vec::new();
        for hit in self.hits {
            let end = |url: &str| url.trim_end_matches(['/', ';']).len();
            let known = out.iter().any(|f| f.station.url[..end(&f.station.url)] == hit.found.station.url[..end(&hit.found.station.url)]);
            if known || !hit.same.0.is_empty() && seen.contains(&hit.same) {
                continue;
            }
            seen.push(hit.same);
            out.push(hit.found);
            if out.len() == most {
                break;
            }
        }
        out
    }
}

fn field(word: &Word, by: By) -> String {
    match by {
        By::Name => format!("name={}", encode(&word.said)),
        By::Genre => format!("tag={}", encode(&word.genre)),
        By::Place => format!("state={}", encode(&word.said)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn questions(text: &str, land: &str) -> Vec<String> {
        let mut s = Search::new(text, land);
        let all: Vec<_> = core::iter::from_fn(|| s.next()).collect();
        all.iter().map(|u| {
            let u = Url::parse(u).unwrap().path;
            u.strip_prefix("/json/stations/search?").unwrap().split("&codec=").next().unwrap().to_string()
        }).collect()
    }

    fn tell(s: &mut Search, body: &str) -> bool {
        s.answered(body.into());
        let mut good = true;
        while let Some(g) = s.read() {
            good = g;
        }
        good
    }

    fn station(name: &str, tags: &str, state: &str, code: &str, clicks: u32) -> String {
        format!(r#"{{"name":"{name}","url":"http://{}.example/{clicks}","tags":"{tags}","state":"{state}","countrycode":"{code}","clickcount":{clicks},"bitrate":128}}"#, bare(name).replace(|c: char| !c.is_ascii_alphanumeric(), "-"))
    }

    fn found(text: &str, land: &str, all: &[String]) -> Vec<String> {
        let mut s = Search::new(text, land);
        while s.next().is_some() {
            assert!(tell(&mut s, &format!("[{}]", all.join(","))));
        }
        s.found(80).into_iter().map(|f| f.station.name).collect()
    }

    #[test]
    fn what_is_asked() {
        assert_eq!(questions("80er", ""), ["name=80er", "tag=80s"]);
        assert_eq!(questions("Jazz", ""), ["name=jazz", "tag=jazz", "state=jazz"]);
        assert_eq!(questions("jazz, berlin", ""), ["name=jazz%20berlin", "tagList=berlin,jazz", "name=berlin", "tag=berlin", "state=berlin"]);
        // Countries, in two languages, of one word and two.
        assert_eq!(questions("jazz Österreich", ""), ["name=jazz%20%C3%B6sterreich", "name=jazz&countrycode=AT", "tag=jazz&countrycode=AT", "state=jazz&countrycode=AT"]);
        assert_eq!(questions("New Zealand", ""), ["name=new%20zealand", "countrycode=NZ"]);
        assert_eq!(questions("germany", ""), ["name=germany", "countrycode=DE"]);
        for (land, field) in [("germany", "countrycode=DE"), ("de", "countrycode=DE"), ("Türkei", "countrycode=TR"), ("burkina faso", "country=Burkina%20Faso")] {
            assert_eq!(questions("80s", land), [format!("name=80s&{field}"), format!("tag=80s&{field}")]);
        }
        // The field counts more.
        assert_eq!(questions("80s usa", "de"), ["name=80s%20usa&countrycode=DE", "name=80s&countrycode=DE", "tag=80s&countrycode=DE"]);
        // Only a country, and nothing at all: what most people listen to.
        assert_eq!(questions("", "de"), ["name=&countrycode=DE"]);
        assert_eq!(questions("radio", ""), ["name=radio", "tag=radio", "state=radio"]);
        assert_eq!(questions("radio paradise", ""), ["name=radio%20paradise", "name=paradise", "tag=paradise", "state=paradise"]);
    }

    #[test]
    fn too_many_are_asked_for_with_the_other_words() {
        let mut s = Search::new("rock leipzig", "");
        let full = format!("[{}]", vec![station("x", "rock", "", "DE", 1); ANSWER].join(","));
        let mut all = Vec::new();
        while let Some(u) = s.next() {
            all.push(u.split("search?").nth(1).unwrap().split("&codec").next().unwrap().to_string());
            assert!(tell(&mut s, &full));
        }
        assert_eq!(all.len(), QUESTIONS);
        assert_eq!(all[5..], ["name=leipzig&tagList=rock", "name=leipzig&state=rock", "tag=leipzig&name=rock"]);
        assert_eq!(s.count(), 0);
    }

    #[test]
    fn the_best_ones_first_and_none_twice() {
        let all = [
            station("Blue Note", "jazz,blues", "Berlin", "DE", 900), station("Jazz Berlin", "", "", "DE", 3), station("JAZZ  Berlin!", "jazz", "Berlin", "DE", 2), station("Jazzradio", "smooth", "Berlin", "DE", 10),
            station("Berlin Pop", "pop", "Berlin", "DE", 5000), station("Jazz Bavaria", "jazz", "Bayern", "DE", 4000), station("Späti", "Jazz", "Berlin", "DE", 1000),
            station("Trocken", "talk", "", "DE", 100), station("Ein Rock", "", "", "DE", 1),
        ];
        assert_eq!(found("jazz berlin", "", &all), ["Jazz Berlin", "Jazzradio", "Späti", "Blue Note"]);
        assert_eq!(found("spati", "", &all), ["Späti"]);
        assert_eq!(found("rock", "", &all), ["Ein Rock", "Trocken"]);
        assert_eq!(found("jazz radio", "", &all)[..2], ["Jazzradio", "Jazz Bavaria"]);
        let mut s = Search::new("blues", "");
        tell(&mut s, &format!("[{}]", all[0]));
        assert_eq!(s.found(80), [Found { station: Station { name: "Blue Note".into(), url: "http://blue-note.example/900".into() }, info: "DE 128 kbit/s".into(), genre: "blues, jazz".into() }]);
    }

    #[test]
    fn words_and_countries() {
        let all = [station("A", "1980s,pop", "", "US", 9), station("B 80er", "", "", "DE", 1), station("Therapy", "talk", "", "DE", 5), station("C", "hip hop,rap", "", "FR", 4), station("Salsa Cuba", "salsa", "Florida", "US", 3), station("D", "salsa", "", "CU", 2)];
        assert_eq!(found("80er", "", &all), ["B 80er", "A"]);
        assert_eq!(found("80s", "", &all), ["A"]);
        assert_eq!(found("rap", "", &all), ["C"]);
        assert_eq!(found("hiphop", "", &all), ["C"]);
        // In the country, or called like this.
        assert_eq!(found("salsa cuba", "", &all), ["Salsa Cuba", "D"]);
        assert_eq!(found("kuba", "", &all), ["D"]);
        assert_eq!(found("", "", &all).len(), 6);
    }

    #[test]
    fn rubbish() {
        let mut s = Search::new("a b", "");
        for bad in ["", "{}", "\0", "[", "5"] {
            assert!(!tell(&mut s, bad));
        }
        assert!(tell(&mut s, r#"[5, null, {}, {"name":5}, {"url":"https://a.example"}, {"url":"http://a b"}, {"url":"http://a.example","clickcount":-1e300,"bitrate":1e300,"countrycode":"\u0000xyz","tags":",,,"}]"#));
        for text in ["", " , ", "'s", "80", "19800er", "\u{130}\u{307}", "ß", "& = # %", &"x ".repeat(999)] {
            let mut s = Search::new(text, text);
            let mut count = 0;
            while let Some(url) = s.next() {
                assert!(Url::parse(&url).is_ok(), "{url}");
                count += 1;
            }
            assert!(count <= QUESTIONS);
        }
        let long = format!(r#"[{{"name":"b","url":"http://a.example/{}"}}]"#, "x".repeat(LONGEST));
        let mut s = Search::new("b", "");
        assert!(tell(&mut s, &long) && s.count() == 0);
    }
}
