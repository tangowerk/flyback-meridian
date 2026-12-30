//! The answers of Open-Meteo: a forecast, and places with a name.

use alloc::{format, string::{String, ToString}, vec::Vec};

use luneo_beam_web::{Json, Url, encode, plain};

pub const HOUR: u64 = 3600;
pub const DAY: u64 = 24 * HOUR;
const LATEST: f64 = 32_503_680_000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// Region and country.
    pub region: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl Place {
    /// Where the question for the weather goes. Two digits are a kilometre: nobody has to know more.
    pub fn question(&self) -> Result<Url, &'static str> {
        Url::parse(&format!(
            "https://api.open-meteo.com/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,apparent_temperature,relative_humidity_2m,is_day,weather_code,wind_speed_10m,wind_direction_10m\
             &hourly=temperature_2m,precipitation_probability,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset\
             &timezone=auto&timeformat=unixtime&forecast_days=7&forecast_hours=48",
            self.latitude, self.longitude
        ))
    }

    /// As one line of the notes.
    pub fn line(&self) -> String {
        format!("{}|{}|{:.4}|{:.4}", self.name, self.region, self.latitude, self.longitude)
    }

    pub fn from_line(line: &str) -> Option<Self> {
        let mut parts = line.split('|');
        let mut next = || parts.next();
        let (name, region) = (plain(next()?, 40), plain(next()?, 60));
        let (latitude, longitude) = (next()?.trim().parse().ok()?, next()?.trim().parse().ok()?);
        Self { name, region, latitude, longitude }.checked()
    }

    fn checked(self) -> Option<Self> {
        (!self.name.is_empty() && (-90.0..=90.0).contains(&self.latitude) && (-180.0..=180.0).contains(&self.longitude)).then_some(self)
    }
}

pub fn search(name: &str) -> Result<Url, &'static str> {
    Url::parse(&format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=7&language=en&format=json", encode(name.trim())))
}

/// The places in an answer, the largest first. `None`: it is damaged.
pub fn places(answer: &[u8]) -> Option<Vec<Place>> {
    let all = Json::parse(answer)?;
    let word = |p: &Json, name: &str| p.get(name).and_then(Json::text).map(|t| plain(t, 40).replace('|', " ")).unwrap_or_default();
    let list = all.get("results").map_or(&[][..], Json::list);
    Some(list.iter().take(7).filter_map(|p| {
        let (part, country) = (word(p, "admin1"), word(p, "country"));
        let region = if part.is_empty() || country.is_empty() { part + &country } else { format!("{part}, {country}") };
        Place { name: word(p, "name"), region, latitude: p.get("latitude")?.number()?, longitude: p.get("longitude")?.number()? }.checked()
    }).collect())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    pub time: u64,
    /// All of them in degrees Celsius.
    pub heat: f32,
    pub feels: f32,
    pub humidity: u8,
    pub day: bool,
    pub code: u8,
    /// Kilometres in an hour, and where it comes from in degrees.
    pub wind: f32,
    pub from: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hour {
    pub time: u64,
    pub heat: f32,
    /// In percent, if somebody knows.
    pub rain: Option<u8>,
    pub code: u8,
    pub day: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    pub time: u64,
    pub least: f32,
    pub most: f32,
    pub rain: Option<u8>,
    pub code: u8,
    pub sunrise: u64,
    pub sunset: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forecast {
    /// Seconds to add for a clock there.
    pub zone: i32,
    pub now: Now,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
}

impl Forecast {
    /// `None`: the answer is damaged, or there is no weather in it.
    pub fn read(answer: &[u8]) -> Option<Self> {
        let all = Json::parse(answer)?;
        let time = |j: Option<&Json>| j.and_then(Json::number).filter(|t| (0.0..LATEST).contains(t)).map(|t| t as u64);
        let heat = |j: Option<&Json>| j.and_then(Json::number).filter(|t| (-100.0..100.0).contains(t)).map(|t| t as f32);
        let part = |j: Option<&Json>| j.and_then(Json::number).filter(|t| (0.0..=100.0).contains(t)).map(|t| t as u8);
        let is = |j: Option<&Json>| j.and_then(Json::number) != Some(0.0);
        let current = all.get("current")?;
        let now = Now {
            time: time(current.get("time"))?,
            heat: heat(current.get("temperature_2m"))?,
            feels: heat(current.get("apparent_temperature")).or(heat(current.get("temperature_2m")))?,
            humidity: part(current.get("relative_humidity_2m")).unwrap_or(0),
            day: is(current.get("is_day")),
            code: part(current.get("weather_code")).unwrap_or(3),
            wind: current.get("wind_speed_10m").and_then(Json::number).filter(|w| (0.0..500.0).contains(w)).unwrap_or(0.0) as f32,
            from: current.get("wind_direction_10m").and_then(Json::number).filter(|w| (0.0..=360.0).contains(w)).unwrap_or(0.0) as u16,
        };
        let (hourly, daily) = (all.get("hourly"), all.get("daily"));
        let column = |of: Option<&'static str>, table: Option<&'_ Json>, i: usize| -> Option<Json> { table?.get(of?)?.list().get(i).cloned() };
        let count = |table: Option<&Json>, most: usize| table.and_then(|t| t.get("time")).map_or(0, |t| t.list().len()).min(most);
        let hours = (0..count(hourly, 48)).filter_map(|i| {
            let of = |name| column(Some(name), hourly, i);
            Some(Hour { time: time(of("time").as_ref())?, heat: heat(of("temperature_2m").as_ref())?, rain: part(of("precipitation_probability").as_ref()), code: part(of("weather_code").as_ref())?, day: is(of("is_day").as_ref()) })
        });
        let days = (0..count(daily, 7)).filter_map(|i| {
            let of = |name| column(Some(name), daily, i);
            Some(Day {
                time: time(of("time").as_ref())?,
                least: heat(of("temperature_2m_min").as_ref())?,
                most: heat(of("temperature_2m_max").as_ref())?,
                rain: part(of("precipitation_probability_max").as_ref()),
                code: part(of("weather_code").as_ref())?,
                sunrise: time(of("sunrise").as_ref()).unwrap_or(0),
                sunset: time(of("sunset").as_ref()).unwrap_or(0),
            })
        });
        let zone = all.get("utc_offset_seconds").and_then(Json::number).filter(|z| z.abs() <= 86_400.0).unwrap_or(0.0) as i32;
        Some(Self { zone, now, hours: hours.collect(), days: days.collect() })
    }

    /// What holds at a time: as it was measured, or, some time later, as it was foretold. `None`: it is too old for that.
    pub fn at(&self, now: u64) -> Option<Now> {
        if now < self.now.time + 90 * 60 {
            return Some(self.now);
        }
        let hour = self.hours.iter().rfind(|h| h.time <= now).filter(|h| now < h.time + 2 * HOUR)?;
        // Of the rest nothing is known any more.
        Some(Now { time: hour.time, heat: hour.heat, feels: hour.heat, humidity: 0, day: hour.day, code: hour.code, wind: 0.0, from: 0 })
    }
}

/// What it looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Fair,
    Cloudy,
    Overcast,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
}

/// The codes of the WMO.
pub fn sky(code: u8) -> (Sky, &'static str) {
    match code {
        0 => (Sky::Clear, "Clear"),
        1 => (Sky::Fair, "Mostly clear"),
        2 => (Sky::Cloudy, "Partly cloudy"),
        3 => (Sky::Overcast, "Overcast"),
        45 => (Sky::Fog, "Fog"),
        48 => (Sky::Fog, "Freezing fog"),
        51..=55 => (Sky::Drizzle, "Drizzle"),
        56 | 57 => (Sky::Drizzle, "Freezing drizzle"),
        61 => (Sky::Rain, "Light rain"),
        63 => (Sky::Rain, "Rain"),
        65 => (Sky::Rain, "Heavy rain"),
        66 | 67 => (Sky::Rain, "Freezing rain"),
        71 => (Sky::Snow, "Light snow"),
        73 => (Sky::Snow, "Snow"),
        75 => (Sky::Snow, "Heavy snow"),
        77 => (Sky::Snow, "Snow grains"),
        80 | 81 => (Sky::Rain, "Showers"),
        82 => (Sky::Rain, "Heavy showers"),
        85 | 86 => (Sky::Snow, "Snow showers"),
        95 => (Sky::Thunder, "Thunderstorm"),
        96 | 99 => (Sky::Thunder, "Thunder and hail"),
        _ => (Sky::Overcast, "Cloudy"),
    }
}

pub fn compass(degrees: u16) -> String {
    ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][(degrees as usize + 22) / 45 % 8].to_string()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Made up, in the form of a real one.
    pub fn answer(from: u64) -> String {
        let row = |f: &dyn Fn(u64) -> String, n: u64| (0..n).map(f).collect::<Vec<_>>().join(",");
        let codes = [3, 61, 63, 71, 95, 0, 2];
        format!(
            r#"{{"latitude":52.5,"longitude":13.4,"utc_offset_seconds":3600,"current":{{"time":{from},"interval":900,"temperature_2m":-3.4,"apparent_temperature":-8.1,"relative_humidity_2m":81,"is_day":1,"weather_code":2,"wind_speed_10m":18.5,"wind_direction_10m":257}},"hourly":{{"time":[{}],"temperature_2m":[{}],"precipitation_probability":[{}],"weather_code":[{}],"is_day":[{}]}},"daily":{{"time":[{}],"weather_code":[{}],"temperature_2m_max":[{}],"temperature_2m_min":[{}],"precipitation_probability_max":[{}],"sunrise":[{}],"sunset":[{}]}}}}"#,
            row(&|i| (from / HOUR * HOUR + i * HOUR).to_string(), 48),
            row(&|i| format!("{:.1}", -3.0 + i as f64 / 3.0), 48),
            row(&|i| if i == 5 { "null".into() } else { (i * 7 % 101).to_string() }, 48),
            row(&|i| codes[i as usize / 3 % 7].to_string(), 48),
            row(&|i| (i % 24 < 9).to_string().replace("true", "1").replace("false", "0"), 48),
            row(&|i| (from / DAY * DAY - HOUR + i * DAY).to_string(), 7),
            row(&|i| codes[i as usize].to_string(), 7),
            row(&|i| format!("{:.1}", 2.0 + i as f64 * 1.7), 7),
            row(&|i| format!("{:.1}", -6.0 + i as f64), 7),
            row(&|i| (i * 13).to_string(), 7),
            row(&|i| (from / DAY * DAY + i * DAY + 7 * HOUR + 1000).to_string(), 7),
            row(&|i| (from / DAY * DAY + i * DAY + 15 * HOUR).to_string(), 7),
        )
    }

    const FROM: u64 = 1_798_545_600;

    #[test]
    fn a_forecast() {
        let f = Forecast::read(answer(FROM).as_bytes()).unwrap();
        assert_eq!((f.hours.len(), f.days.len(), f.zone, f.now.heat, f.now.humidity, f.now.from), (48, 7, 3600, -3.4, 81, 257));
        assert_eq!((f.hours[5].rain, f.hours[6].rain, f.days[1].rain), (None, Some(42), Some(13)));
        assert_eq!(f.at(FROM + 60), Some(f.now));
        let later = f.at(FROM + 5 * HOUR + 60).unwrap();
        assert_eq!((later.time, later.code, later.heat), (FROM + 5 * HOUR, 61, f.hours[5].heat));
        assert_eq!(f.at(FROM + 60 * HOUR), None);
    }

    #[test]
    fn a_damaged_one() {
        let good = answer(FROM).into_bytes();
        for i in (0..good.len()).step_by(3) {
            assert_eq!(Forecast::read(&good[..i]), None);
            for b in [b'9', b'-', b'"', b',', 0, b'e'] {
                let mut bad = good.clone();
                bad[i] = b;
                if let Some(f) = Forecast::read(&bad) {
                    assert!(f.hours.iter().all(|h| h.heat.abs() <= 100.0) && f.now.heat.abs() <= 100.0);
                    let _ = f.at(FROM + 7 * HOUR);
                }
            }
        }
        assert_eq!(Forecast::read(b"{\"error\":true,\"reason\":\"no\"}"), None);
    }

    #[test]
    fn places_and_lines() {
        let list = places(r#"{"results":[{"name":"Berlin","latitude":52.52437,"longitude":13.41053,"country":"Germany","admin1":"State|of Berlin"},{"name":"x","latitude":152,"longitude":1},{"latitude":1,"longitude":1}]}"#.as_bytes()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].region, "State of Berlin, Germany");
        assert_eq!(Place::from_line(&list[0].line()).unwrap().name, "Berlin");
        assert_eq!((places(b"{}"), places(b"{")), (Some(Vec::new()), None));
        for bad in ["", "a|b|c|d", "a|b|1", "|b|1|1", "a|b|NaN|1", "a|b|1|200"] {
            assert_eq!(Place::from_line(bad), None, "{bad}");
        }
        assert!(list[0].question().unwrap().path.contains("latitude=52.52&longitude=13.41&"));
        assert_eq!(search(" Bad Tölz").unwrap().path, "/v1/search?name=Bad%20T%C3%B6lz&count=7&language=en&format=json");
        assert_eq!([0, 22, 23, 180, 257, 350].map(compass), ["N", "N", "NE", "S", "W", "N"]);
    }
}
