use super::*;
use crate::Calling;

/// 441 Hz left, 661.5 Hz right, 64 kbit/s, 44.1 kHz.
const TONE: &[u8] = include_bytes!("tone.mp3");
const RATE: u32 = 48_000;
const PER_SECOND: usize = 8000;

#[derive(Clone, Copy, PartialEq)]
enum Mood {
    Good,
    /// Nothing comes between these seconds.
    Stalls(u32, u32),
    /// It hangs up after so many.
    Cuts(u32),
    /// From this second on there is no network, until this one.
    Gone(u32, u32),
    Rubbish,
    Says(&'static str),
}

struct Air {
    app: Radio,
    mood: Mood,
    pictures: u64,
    /// The picture in which the line was opened, bytes sent on it, and whether the head went out.
    line: Option<(u64, usize, bool)>,
    calls: Vec<String>,
    notes: String,
    sound: Vec<[i16; 2]>,
}

impl Air {
    fn new(mood: Mood) -> Self {
        let station = Station { name: "radio.example".into(), url: "http://radio.example/live".into() };
        Self::with(mood, write_list(&[station]).as_bytes())
    }

    fn with(mood: Mood, list: &[u8]) -> Self {
        let mut app = Radio::load(&Game { name: "a.m3u", disks: &[list], first: 0, options: &[] }).unwrap();
        app.set_sound_rate(RATE);
        Self { app, mood, pictures: 0, line: None, calls: vec![], notes: String::new(), sound: vec![] }
    }

    fn seconds(&self) -> f64 {
        self.pictures as f64 * MICROS as f64 / 1e6
    }

    fn take(&mut self, len: usize) -> (Vec<u8>, Calling) {
        let (now, at) = (self.seconds(), self.pictures);
        if matches!(self.mood, Mood::Gone(from, to) if (from as f64..to as f64).contains(&now)) {
            self.line = None;
            return (vec![], Calling::Failed("no network".into()));
        }
        let Some((since, sent, head)) = &mut self.line else { return (vec![], Calling::Ended) };
        if len == 0 {
            return (vec![], Calling::Open);
        }
        if !*head {
            *head = true;
            if let Mood::Says(text) = self.mood {
                return (text.as_bytes().to_vec(), Calling::Ended);
            }
            return (b"ICY 200 OK\r\nicy-name: Tone FM\r\nicy-metaint: 1000\r\nContent-Type: audio/mpeg\r\n\r\n".to_vec(), Calling::Open);
        }
        let age = (at - *since) as f64 * MICROS as f64 / 1e6;
        if let Mood::Cuts(after) = self.mood && age > after as f64 {
            self.line = None;
            return (vec![], Calling::Ended);
        }
        // Three seconds at once, then as fast as it is heard.
        let quiet = match self.mood {
            Mood::Stalls(from, to) if now > from as f64 => (now.min(to as f64)) - from as f64,
            _ => 0.0,
        };
        let due = ((age + 3.0 - quiet) * PER_SECOND as f64) as usize;
        let mut out = Vec::new();
        while *sent < due && out.len() < len - 1100 {
            if self.mood == Mood::Rubbish {
                let mut n = *sent as u32 | 1;
                out.extend((0..1000).map(|_| {
                    n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    (n >> 16) as u8
                }));
                out.push(0);
            } else {
                out.extend((*sent..*sent + 1000).map(|i| TONE[i % TONE.len()]));
                let text = if *sent % 32_000 == 0 { format!("StreamTitle='Tone {}';", *sent / 32_000) } else { String::new() };
                out.push(text.len().div_ceil(16) as u8);
                out.extend(text.bytes().chain([0; 16]).take(text.len().next_multiple_of(16)));
            }
            *sent += 1000;
        }
        (out, Calling::Open)
    }

    fn run(&mut self, input: &Input, seconds: f64) {
        for _ in 0..(seconds * 1e6 / MICROS as f64) as u32 {
            self.app.run_frame(input, &mut self.sound);
            self.pictures += 1;
            let Some(wish) = self.app.wants() else { continue };
            let told = match wish {
                Wish::Notes => Told::Notes(self.notes.clone()),
                Wish::Layout => Told::Layout(Default::default()),
                Wish::Note(text) => {
                    self.notes = text;
                    Told::Written
                }
                Wish::Call { host, port } | Wish::Secure { host, port } => {
                    self.calls.push(format!("{host}:{port}"));
                    self.line = Some((self.pictures, 0, false));
                    Told::Call(self.calls.len() as u32)
                }
                Wish::Say { data, .. } => Told::Said(data.len()),
                Wish::Take { len, .. } => {
                    let (data, state) = self.take(len);
                    Told::Taken(data, state)
                }
                Wish::HangUp(_) => {
                    self.line = None;
                    Told::HungUp
                }
                other => panic!("{other:?}"),
            };
            self.app.told(&told);
        }
    }

    fn wait(&mut self, seconds: f64) {
        self.run(&Input::default(), seconds);
    }

    fn key(&mut self, usage: u8) {
        let mut input = Input::default();
        input.keys.set(usage, true);
        self.run(&input, 0.05);
        self.run(&Input::default(), 0.05);
    }

    /// How often it is silent for more than a hundredth of a second, once it was heard.
    fn silences(&self) -> usize {
        let from = self.sound.iter().position(|s| s[0].abs() > 1000).unwrap_or(self.sound.len());
        let (mut count, mut quiet) = (0, 0);
        for s in &self.sound[from..] {
            quiet = if s[0].abs() < 20 { quiet + 1 } else { 0 };
            count += (quiet == 480) as usize;
        }
        count
    }
}

#[test]
fn a_steady_line_has_no_gaps_and_the_right_pitch() {
    let mut air = Air::new(Mood::Good);
    air.wait(60.0);
    assert_eq!((air.app.stream.gaps, air.silences(), air.calls.len()), (0, 0, 1));
    assert!(air.app.says.0.starts_with("Playing, 64 kbit/s") && air.app.desk.title.starts_with("Tone 1"), "{:?} {}", air.app.says, air.app.desk.title);
    assert_eq!(air.app.desk.station.as_ref().unwrap().name, "Tone FM");
    // Turns of the wave in the last 20 seconds, but for the thousandth it may be slower.
    let last = &air.sound[air.sound.len() - 20 * RATE as usize..];
    for (side, hz) in [(0, 441.0), (1, 661.5)] {
        let turns = last.windows(2).filter(|w| w[0][side] < 0 && w[1][side] >= 0).count() as f64 / 20.0;
        assert!((turns - hz).abs() < hz * 0.004, "{turns} Hz, not {hz}");
    }
    // At a volume of 70 of 100, squared.
    let most = last.iter().map(|s| s[0]).max().unwrap() as f64 / 32768.0;
    assert!((most - 0.3 * 0.49).abs() < 0.02, "{most}");
}

#[test]
fn a_line_that_stalls() {
    // The three seconds that wait are enough for a short time.
    let mut air = Air::new(Mood::Stalls(20, 22));
    air.wait(60.0);
    assert_eq!((air.app.stream.gaps, air.silences()), (0, 0));
    let mut air = Air::new(Mood::Stalls(20, 32));
    air.wait(28.0);
    assert_eq!((air.app.stream.gaps, &air.app.says.0[..]), (1, "Too slow, filling up, 1 gap"));
    air.wait(40.0);
    assert!(air.app.stream.plays && air.app.stream.gaps == 1 && air.silences() == 1, "{} {}", air.app.stream.gaps, air.silences());
    // Silence for so long is no line any more.
    let mut air = Air::new(Mood::Stalls(20, 60));
    air.wait(45.0);
    assert!(air.calls.len() > 1);
}

#[test]
fn a_line_that_is_cut_off() {
    let mut air = Air::new(Mood::Cuts(15));
    air.wait(80.0);
    assert!((4..8).contains(&air.calls.len()) && air.app.desk.on, "{}", air.calls.len());
    // What waits lasts until it is there again.
    assert_eq!(air.silences(), 0);
    let mut air = Air::new(Mood::Gone(20, 60));
    air.wait(40.0);
    assert!(air.app.desk.on && air.app.says.0.starts_with("no network. Again in "), "{:?}", air.app.says);
    air.wait(60.0);
    assert!(air.app.stream.plays);
}

#[test]
fn what_never_plays_is_given_up() {
    for (mood, why) in [
        (Mood::Gone(0, 1000), "no network"), (Mood::Rubbish, "it sends something else than MP3"), (Mood::Says("HTTP/1.1 404 x\r\n\r\n"), "this station isn't there any more"),
        (Mood::Says("HTTP/1.1 200 OK\r\nContent-Type: audio/aacp\r\n\r\n"), "it sends AAC, only MP3 can be played"), (Mood::Says("\0\0\0\0\0"), "the server sends rubbish"), (Mood::Says("HTTP/1.1 302 x\r\nLocation: ftp://a.example/\r\n\r\n"), "only addresses with http can be reached"),
        (Mood::Says("HTTP/1.1 200 OK\r\nContent-Type: audio/x-mpegurl\r\n\r\n#EXTM3U\n#EXT-X-VERSION:3\nx.ts\n"), "there is no station in this list that can be played"),
        (Mood::Says("HTTP/1.1 200 OK\r\nContent-Type: audio/x-mpegurl\r\n\r\nhttp://radio.example/list"), "there is no station in this list that can be played"),
    ] {
        let mut air = Air::new(mood);
        air.wait(60.0);
        assert_eq!((air.app.desk.on, &air.app.desk.trouble[..]), (false, why));
        assert!(air.calls.len() <= 4 && air.sound.iter().all(|s| *s == [0; 2]), "{why}");
    }
}

#[test]
fn damaged_sound_does_no_harm() {
    let mut n = 1u32;
    for each in [3, 40, 700, 5000] {
        let mut stream = Stream::default();
        let mut bad: Vec<u8> = TONE.iter().cycle().take(100_000).copied().collect();
        for at in (0..bad.len()).step_by(each) {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            bad[at] = (n >> 16) as u8;
        }
        stream.add(&bad);
        let mut out = [[0.0; 2]; 960];
        for i in 0..800 {
            stream.play(&mut out, RATE, i > 700);
            assert!(out.iter().flatten().all(|s| s.abs() < 3.0));
        }
    }
}

#[test]
fn favourites_are_kept() {
    let mut air = Air::new(Mood::Good);
    air.wait(8.0);
    // "Keep this station" is the first line.
    air.key(0x28);
    assert_eq!(air.app.desk.favourites, [Station { name: "Tone FM".into(), url: "http://radio.example/live".into() }]);
    air.key(0x50);
    air.wait(4.0);
    assert!(air.notes.contains("# volume 65\n") && air.notes.contains("#EXTINF:-1,Tone FM\nhttp://radio.example/live\n"), "{}", air.notes);
    let mut again = Radio::load(&Game { name: "", disks: &[], first: 0, options: &[] }).unwrap();
    again.take_notes(&air.notes);
    assert!(again.desk.favourites == air.app.desk.favourites && again.desk.volume == 65 && again.desk.station.is_some() && !again.desk.on);
    // OK on the one that plays switches it off, and its line ends.
    air.key(0x28);
    air.wait(1.0);
    assert!(!air.app.desk.on && air.line.is_none());
    air.key(0x51);
    air.key(0x28);
    assert!(air.app.desk.favourites.is_empty());
}

#[test]
fn a_state_goes_on_playing() {
    let mut air = Air::new(Mood::Good);
    air.wait(8.0);
    let state = air.app.save_state();
    assert!(state.len() < 32 << 10);
    air.app.load_state(&state).unwrap();
    assert!(air.app.save_state() == state);
    air.line = None;
    air.wait(8.0);
    assert!(air.app.stream.plays && air.calls.len() == 2);
}

#[test]
fn the_answer_of_a_search() {
    const ANSWER: &str = r#"[{"name":" One  FM ","url":"x","url_resolved":"http://one.example:8000/live","bitrate":128,"countrycode":"DE","tags":"pop,rock","clickcount":7},{"name":"Two","url_resolved":"https://two.example/"},{"name":"","url":"http://three.example/","bitrate":0},{"name":5}]"#;
    let answer: &'static str = Box::leak(format!("HTTP/1.1 200 OK\r\n\r\n{ANSWER}").into_boxed_str());
    let mut air = Air::new(Mood::Says(answer));
    air.app.switch_off();
    air.app.write(Field::Words);
    // "one rock", Enter.
    [0x12, 0x11, 0x08, 0x2C, 0x15, 0x12, 0x06, 0x0E, 0x28].into_iter().for_each(|k| air.key(k));
    air.wait(2.0);
    let found: Vec<_> = air.app.desk.found.iter().map(|f| (&f.station.name[..], &f.station.url[..], &f.info[..], &f.genre[..])).collect();
    // The others don't have both words.
    assert_eq!(found, [("One FM", "http://one.example:8000/live", "DE 128 kbit/s", "rock, pop")]);
    assert_eq!((air.app.desk.screen, &air.calls[..]), (Screen::Results, &vec!["all.api.radio-browser.info:443".to_string(); 5][..]));
    // Nothing fits: what to try instead.
    air.app.desk.words = "polka".into();
    air.app.search();
    air.wait(3.0);
    assert!(air.app.desk.screen == Screen::Search && air.app.desk.trouble.starts_with("No station like this. Try "), "{}", air.app.desk.trouble);
    // No more questions than a minute has room for: the others wait.
    for _ in 0..4 {
        air.app.search();
        air.wait(3.0);
    }
    assert!(air.calls.len() == CALLS && air.app.search.is_some(), "{}", air.calls.len());
    air.wait(60.0);
    assert!(air.calls.len() > CALLS && air.app.search.is_none());
    // Without a network the first question is the only one.
    air.wait(60.0);
    air.mood = Mood::Gone(0, 10_000);
    let calls = air.calls.len();
    air.app.search();
    air.wait(3.0);
    assert_eq!((air.calls.len(), &air.app.desk.trouble[..]), (calls + 1, "no network"));
}

#[test]
fn a_country_that_is_deleted() {
    let mut air = Air::new(Mood::Good);
    air.app.desk.country = "de".into();
    air.app.write(Field::Country);
    [0x2A, 0x2A].into_iter().for_each(|k| air.key(k));
    assert!(air.app.desk.screen == Screen::Entry);
    air.key(0x29);
    assert!(air.app.desk.screen == Screen::Search && air.app.desk.country.is_empty());
}
