use super::forecast::tests::answer;
use super::*;
use crate::Calling;
use alloc::vec;

const NOW: u64 = 1_798_545_600;
const PLACES: &str = r#"{"results":[{"name":"Berlin","latitude":52.52,"longitude":13.41,"country":"Germany","admin1":"Berlin"},{"name":"Berlin","latitude":44.4,"longitude":-71.1,"country":"United States","admin1":"New Hampshire"}]}"#;

/// Everything outside of the app.
struct Outside {
    app: Weather,
    now: u64,
    pictures: u64,
    notes: String,
    /// `None`: there is no network.
    network: bool,
    /// The lines with GET, and the answer to the last one.
    asked: Vec<String>,
    answer: Option<Vec<u8>>,
}

impl Outside {
    fn new(notes: &str) -> Self {
        Self { app: Weather::load(), now: NOW, pictures: 0, notes: notes.into(), network: true, asked: vec![], answer: None }
    }

    fn run(&mut self, input: &Input, pictures: u32) {
        for _ in 0..pictures {
            self.app.run_frame(input, &mut Vec::new());
            self.pictures += 1;
            let Some(wish) = self.app.wants() else { continue };
            let told = match wish {
                Wish::Notes => Told::Notes(self.notes.clone()),
                Wish::Layout => Told::Layout(Default::default()),
                Wish::Time => Told::Time { now: if self.now == 0 { 0 } else { self.now + self.pictures * MICROS as u64 / 1_000_000 }, zone: 3600 },
                Wish::Note(text) => {
                    self.notes = text;
                    Told::Written
                }
                Wish::Secure { host, .. } => {
                    assert!(host.ends_with(".open-meteo.com"));
                    Told::Call(7)
                }
                Wish::Say { data, .. } => {
                    let line = String::from_utf8(data.clone()).unwrap();
                    let body = if line.contains("/search") { PLACES.to_string() } else { answer((self.now.max(NOW) + self.pictures / 50) / 900 * 900) };
                    self.answer = Some(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes());
                    self.asked.push(line.lines().next().unwrap().to_string());
                    Told::Said(data.len())
                }
                Wish::Take { .. } if !self.network => Told::Taken(vec![], Calling::Failed("no network".into())),
                Wish::Take { len, .. } => match self.answer.take_if(|_| len > 0) {
                    Some(answer) => Told::Taken(answer, Calling::Ended),
                    None => Told::Taken(vec![], Calling::Open),
                },
                Wish::HangUp(_) => Told::HungUp,
                other => panic!("{other:?}"),
            };
            self.app.told(&told);
        }
    }

    fn wait(&mut self, seconds: u32) {
        self.run(&Input::default(), seconds * 50 + 1);
    }

    fn key(&mut self, usage: u8) {
        let mut input = Input::default();
        input.keys.set(usage, true);
        self.run(&input, 2);
        self.run(&Input::default(), 2);
    }
}

#[test]
fn nobody_is_asked_before_a_place_is_set() {
    let mut o = Outside::new("");
    o.wait(60);
    assert!(o.asked.is_empty() && o.app.desk.screen == Screen::Search && o.notes.is_empty());
    // "berlin" on a keyboard.
    [0x05, 0x08, 0x15, 0x0F, 0x0C, 0x11, 0x28].into_iter().for_each(|k| o.key(k));
    o.wait(1);
    assert_eq!(o.asked, ["GET /v1/search?name=berlin&count=7&language=en&format=json HTTP/1.1"]);
    assert!(o.app.desk.screen == Screen::Results && o.app.desk.found.len() == 2);
    o.key(0x28);
    o.wait(5);
    assert!(o.asked.len() == 2 && o.asked[1].starts_with("GET /v1/forecast?latitude=52.52&longitude=13.41&"), "{:?}", o.asked);
    assert!(o.app.forecast.is_some() && o.notes.contains("place Berlin|Berlin, Germany|52.5200|13.4100") && o.notes.contains("answer {"));
    assert!(o.app.desk.trouble.is_empty());
}

fn with_a_place() -> Outside {
    Outside::new("place Berlin|Berlin, Germany|52.52|13.41\n")
}

#[test]
fn once_in_a_quarter_of_an_hour() {
    let mut o = with_a_place();
    o.wait(3600);
    assert_eq!(o.asked.len(), 4);
    // Whoever starts it again and again doesn't ask more often.
    for _ in 0..5 {
        o.app = Weather::load();
        o.wait(60);
    }
    assert!(o.asked.len() <= 5, "{:?}", o.asked.len());
    assert!(o.app.forecast.is_some(), "the last answer is there at once");
}

#[test]
fn without_a_network_the_last_answer_stays() {
    let mut o = with_a_place();
    o.wait(10);
    let was = o.app.forecast.clone().unwrap();
    o.network = false;
    o.now += 5 * 3600;
    o.wait(120);
    assert!(o.app.forecast.as_ref() == Some(&was) && o.app.desk.trouble == "no network");
    assert_eq!(o.app.news(), ("From 13:00: no network".to_string(), true));
    // It isn't what was measured any more, but what was foretold for now.
    assert_eq!(was.at(o.app.now()).unwrap().time, NOW + 5 * 3600);
    o.network = true;
    o.wait(300);
    assert!(o.app.desk.trouble.is_empty() && o.app.forecast.as_ref() != Some(&was));
}

#[test]
fn without_a_clock() {
    let mut o = with_a_place();
    o.now = 0;
    o.wait(1000);
    // The made-up answers begin at 0 then.
    assert!((1..=2).contains(&o.asked.len()), "{:?}", o.asked.len());
}

#[test]
fn damaged_notes_do_no_harm() {
    let mut o = with_a_place();
    o.wait(10);
    let good = o.notes.clone();
    assert_eq!(Kept::read(&good).text(), good);
    for i in (0..good.len()).step_by(37) {
        let mut o = Outside::new(&good[..i]);
        o.network = false;
        o.wait(1);
        let mut o = Outside::new(&good.replacen(&good[i..i + 1], "9", 3));
        o.wait(1);
    }
}

#[test]
fn a_state_with_all_of_it() {
    let mut o = with_a_place();
    o.wait(10);
    for screen in [Screen::Main, Screen::Settings, Screen::Search, Screen::Results] {
        o.app.desk.screen = screen;
        o.wait(5);
        let state = o.app.save_state();
        let mut other = Weather::load();
        other.load_state(&state).unwrap();
        assert!(other.save_state() == state, "{screen:?}");
        let mut lines = [vec![0; WIDTH], vec![0; WIDTH]];
        o.app.draw();
        for y in 0..HEIGHT {
            o.app.line(y, &mut lines[0]);
            other.line(y, &mut lines[1]);
            assert!(lines[0] == lines[1], "{screen:?} {y}");
        }
    }
}

/// After a restart nobody knows the call any more: the word is still there, and Enter asks again.
#[test]
fn a_state_from_the_middle_of_a_search() {
    let mut o = Outside::new("");
    o.wait(1);
    [0x05, 0x08, 0x15, 0x28].into_iter().for_each(|k| o.key(k));
    assert!(o.app.searching && o.app.desk.screen == Screen::Search);
    let state = o.app.save_state();
    let mut o = Outside::new("");
    o.app.load_state(&state).unwrap();
    o.wait(30);
    assert!(o.asked.is_empty() && !o.app.searching && o.app.desk.trouble.is_empty() && o.app.desk.entry.text == "ber");
    o.key(0x28);
    o.wait(1);
    assert!(o.asked.len() == 1 && o.app.desk.screen == Screen::Results);
}
