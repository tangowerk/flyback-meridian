//! The apps that hear from strangers: a radio station, and the answers about the weather.

use super::{Input, KB, MB, pieces};
use crate::Target;
use luneo_beam_emu::{Calling, Emulator, Input as Hands, Progress, Roms, System, Told, Wish};

pub const ALL: &[Target] = &[
    Target { name: "radio", seeds: stations, run: |d| _ = listen(System::Radio, d), longest: 12 * KB, memory: 32 * MB, cases: 60 },
    Target { name: "weather", seeds: skies, run: |d| _ = listen(System::Weather, d), longest: 8 * KB, memory: 32 * MB, cases: 200 },
];

/// The list or the notes, the head of an answer, and what comes behind it, again and again.
fn stations() -> Vec<Vec<u8>> {
    let tone = include_bytes!("../../../emu/src/radio/tone.mp3");
    let list = b"#EXTM3U\n#EXTINF:-1,One\nhttp://radio.example/one\n";
    let ok = b"ICY 200 OK\r\nicy-name: Tone FM\r\nicy-metaint: 1000\r\nContent-Type: audio/mpeg\r\n\r\n";
    let mut told = tone[..1000].to_vec();
    told.push(2);
    told.extend(b"StreamTitle='A title';".iter().chain(&[0; 10]));
    let plain = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: audio/mpeg\r\n\r\n";
    let lists = b"HTTP/1.1 200 OK\r\nContent-Type: audio/x-scpls\r\n\r\n[playlist]\nFile1=http://radio.example/two\nTitle1=Two\n";
    vec![pieces(&[list, ok, &told]), pieces(&[list, b"HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n", &tone[..8 * KB]]), pieces(&[list, plain, &[b"400\r\n", &tone[..1024], b"\r\n"].concat()]),
        pieces(&[list, lists, b"\n"]), pieces(&[list, b"HTTP/1.1 302 x\r\nLocation: http://radio.example/there\r\n\r\n", b""])]
}

fn skies() -> Vec<Vec<u8>> {
    let from = 1_798_545_600u64;
    let row = |n: u64, f: &dyn Fn(u64) -> u64| (0..n).map(|i| f(i).to_string()).collect::<Vec<_>>().join(",");
    let [hours, small, days, late] = [row(48, &|i| from + i * 3600), row(48, &|i| i % 4), row(7, &|i| from - 3600 + i * 86_400), row(7, &|i| from + i * 86_400 + 50_000)];
    let answer = format!(
        r#"{{"latitude":52.5,"longitude":13.4,"utc_offset_seconds":3600,"current":{{"time":{from},"interval":900,"temperature_2m":-3.4,"apparent_temperature":-8.1,"relative_humidity_2m":81,"is_day":1,"weather_code":2,"wind_speed_10m":18.5,"wind_direction_10m":257}},"hourly":{{"time":[{hours}],"temperature_2m":[{small}],"precipitation_probability":[{small}],"weather_code":[{small}],"is_day":[{small}]}},"daily":{{"time":[{days}],"weather_code":[3,61,63,71,95,0,2],"temperature_2m_max":[1,2,3,4,5,6,7.5],"temperature_2m_min":[-1,-2,-3,-4,-5,-6,-7],"precipitation_probability_max":[0,10,20,30,40,50,60],"sunrise":[{days}],"sunset":[{late}]}}}}"#
    );
    let notes = "place Berlin|Germany|52.5200|13.4100\ndegrees celsius\nclock 24\nview 0\nasked 0\n";
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", answer.len());
    let places = br#"{"results":[{"name":"Berlin","latitude":52.52,"longitude":13.41,"country":"Germany","admin1":"Berlin"}]}"#;
    vec![pieces(&[notes.as_bytes(), head.as_bytes(), answer.as_bytes()]), pieces(&[format!("{notes}answer {answer}\n").as_bytes(), b"", b""]), pieces(&[b"", b"HTTP/1.1 200 OK\r\n\r\n", places])]
}

/// How loud it was at most, and how often it called.
fn listen(system: System, data: &[u8]) -> (i16, u32) {
    let mut input = Input(data);
    let [first, head, body] = [0; 3].map(|_| input.piece());
    let (name, file) = if system == System::Radio { ("one.m3u", first) } else { ("", &b""[..]) };
    let Ok(mut e) = Emulator::load(system, name, file, &Roms::default(), 48_000, None) else { return (0, 0) };
    let (mut sound, mut line, mut loud, mut calls, mut sent) = (Vec::new(), vec![0; 768], 0, 0, 0);
    for i in 0..150u32 {
        let mut hands = Hands::default();
        // Enter, down, a letter: in the lists and the search.
        if i > 100 && i % 6 < 2 {
            hands.keys.set([0x51, 0x28, 0x05, 0x28, 0x3A][i as usize / 6 % 5], true);
        }
        sound.clear();
        e.run_frame(&hands, &mut sound);
        loud = sound.iter().flatten().map(|s: &i16| s.saturating_abs()).fold(loud, i16::max);
        e.line(i as usize * 7 % e.video().height, &mut line);
        if let Progress::Failed(why) = e.progress() {
            assert!(!why.is_empty());
            break;
        }
        let Some(wish) = e.wants() else { continue };
        e.told(&match wish {
            Wish::Notes => Told::Notes(String::from_utf8_lossy(if system == System::Radio { b"" } else { first }).into_owned()),
            Wish::Note(_) => Told::Written,
            Wish::Time => Told::Time { now: 1_798_545_600 + i as u64, zone: 3600 },
            Wish::Call { .. } | Wish::Secure { .. } => {
                (calls, sent) = (calls + 1, 0);
                Told::Call(calls)
            }
            Wish::Say { data, .. } => Told::Said(data.len()),
            Wish::Take { len, .. } => {
                let all = head.iter().chain(body.iter().cycle().take(if system == System::Radio { 60_000 } else { body.len() }));
                let out: Vec<u8> = all.skip(sent).take(len).copied().collect();
                sent += out.len();
                let ends = out.is_empty() && len > 0;
                Told::Taken(out, if ends { Calling::Ended } else { Calling::Open })
            }
            Wish::HangUp(_) => Told::HungUp,
            Wish::Noise => Told::Failed("none".into()),
            _ => Told::Failed("not here".into()),
        });
    }
    let state = e.save_state();
    e.load_state(&state).unwrap_or_else(|e| panic!("its own state: {e}"));
    (loud, calls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_play() {
        let all: Vec<_> = stations().iter().map(|s| listen(System::Radio, s)).collect();
        assert!(all[..3].iter().all(|a| a.0 > 1000) && all.iter().all(|a| a.1 > 0), "{all:?}");
        let all: Vec<_> = skies().iter().map(|s| listen(System::Weather, s).1).collect();
        assert!(all[0] > 0, "{all:?}");
    }
}
