//! Greets computers in the real network and says what the engine thinks of them: `cargo run -p luneo-beam-tls --example look -- NAME[:PORT]...`
//! With a port that isn't of the web it only reads what the server says first; 1965 is Gemini.

use luneo_beam_secure::{Answer, Ask, FRESH, PIECE, PRINT, Stage, What};
use luneo_beam_tls::Engine;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime};

fn look(engine: &mut Engine, call: u32, place: &str) -> Result<String, String> {
    let (host, port) = place.split_once(':').unwrap_or((place, "443"));
    let mut line = TcpStream::connect((host, port.parse().map_err(|_| "no port")?)).map_err(|e| e.to_string())?;
    line.set_read_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let request = format!("HEAD / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    let web = matches!(port, "443" | "8443");
    // Gemini: the fingerprint, then the first line of its page.
    let trust = port == "1965";
    let request = if trust { format!("gemini://{host}/\r\n") } else { request };
    let (mut heard, mut said, mut plain, mut spent) = (Vec::new(), false, Vec::new(), Duration::ZERO);
    let mut opened = false;
    loop {
        let mut fresh = [0; FRESH];
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut fresh)).map_err(|e| e.to_string())?;
        let now = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs();
        let what = if !opened { if trust { What::Trust(host) } else if web { What::Open(host) } else { What::Call(host) } } else { What::Go { heard: &heard, say: if said || !web && !trust { b"" } else { request.as_bytes() }, finish: false } };
        let first = std::mem::replace(&mut opened, true);
        let (mut question, mut answer) = (Vec::new(), Vec::new());
        Ask { fresh, now, call, what }.put(&mut question);
        let start = Instant::now();
        engine.answer(&question, &mut answer).ok_or("no answer")?;
        spent += start.elapsed();
        let answer = Answer::read(&answer).map_err(|e| format!("{e:?}"))?;
        plain.extend_from_slice(answer.plain);
        line.write_all(answer.send).map_err(|e| e.to_string())?;
        match answer.stage {
            Stage::Failed(why) => return Err(format!("{why:?}: {}", why.text())),
            // What is offered while it still opens is not taken: offer it again.
            Stage::Open if first => {}
            Stage::Open => said = true,
            Stage::Ended => break,
            Stage::Opening => {}
        }
        if plain.windows(4).any(|w| w == b"\r\n\r\n") || !web && plain.get(if trust { PRINT } else { 0 }..).unwrap_or_default().contains(&b'\n') {
            break;
        }
        heard.resize(PIECE, 0);
        let n = line.read(&mut heard).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("cut off".into());
        }
        heard.truncate(n);
    }
    let print: String = plain.drain(..if trust { PRINT } else { 0 }).map(|b| format!("{b:02x}")).collect();
    let text = String::from_utf8_lossy(&plain);
    Ok(format!("{print} {} ({:.1} ms of work)", text.lines().next().unwrap_or("nothing"), spent.as_secs_f64() * 1e3))
}

fn main() {
    let mut engine = Engine::default();
    // Always the same number: a new call takes the place of the one before.
    for place in std::env::args().skip(1) {
        match look(&mut engine, 1, &place) {
            Ok(text) => println!("open  {place}: {text}"),
            Err(text) => println!("NO    {place}: {text}"),
        }
    }
}
