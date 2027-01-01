//! From the device into a file, as it is: what comes too slowly here would be missing there.

use crate::{Result, is_stopped, script::{self, Line}, stream::HEAD};
use flyback_mcp::link::Flyback;
use flyback_record::{Answer, Ask, CHALLENGE, Event, HELLO, NAME, Opener, SECRET, hello, take};
use std::fs::File;
use std::io::{BufWriter, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::mpsc::{TryRecvError, channel};
use std::time::{Duration, Instant};

/// A start takes some seconds, and the network some more.
const START: Duration = Duration::from_secs(100);
/// If somebody has to start it by hand first.
const NEXT: Duration = Duration::from_secs(600);
/// Sound never stops: nothing for so long means that the device is gone.
const SILENCE: Duration = Duration::from_secs(10);
/// For what still waits in the device at the end.
const REST: Duration = Duration::from_secs(120);

fn connect(host: &str, port: u16, secret: &[u8; SECRET], within: Duration) -> Result<TcpStream> {
    let end = Instant::now() + within;
    let mut why = String::from("it doesn't answer");
    while Instant::now() < end && !is_stopped() {
        match try_connect(host, port, secret) {
            Ok(stream) => return Ok(stream),
            Err(e) => why = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("no stream from {host}, port {port}: {why}"))
}

fn try_connect(host: &str, port: u16, secret: &[u8; SECRET]) -> std::io::Result<TcpStream> {
    let address = (host, port).to_socket_addrs()?.next().ok_or(ErrorKind::AddrNotAvailable)?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(1))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_nodelay(true)?;
    let mut challenge = [0; CHALLENGE];
    stream.read_exact(&mut challenge)?;
    let answer: [u8; HELLO] = hello(secret, &challenge);
    stream.write_all(&answer)?;
    // The first piece comes at once: without one it was somebody else.
    let mut first = [0];
    match stream.peek(&mut first)? {
        0 => Err(ErrorKind::ConnectionReset.into()),
        _ => Ok(stream),
    }
}

/// Until the time is over, the script is, or somebody presses Ctrl+C.
pub fn receive(flyback: Flyback, path: &Path, ask: Ask, most: Option<Duration>, script: Option<Vec<Line>>, port: u16) -> Result<()> {
    let host = flyback.host()?;
    let answer = flyback.subsystem(NAME, &ask.write(), Duration::from_secs(20))?;
    let (at, secret) = match Answer::read(&answer) {
        Some(Answer::Ready(at, secret)) => (at, secret),
        Some(Answer::No(why)) => return Err(why),
        None => return Err("the device answers something else: is its version another one?".to_string()),
    };
    // Tests have it behind another one.
    let port = if port == flyback_record::PORT { at } else { port };
    println!("{}", match ask {
        Ask::Now => "Connecting.",
        Ask::Next => "Start the device now: with its next start the recording begins.",
        Ask::Restart => "The device starts again.",
    });
    let mut stream = connect(&host, port, &secret, if ask == Ask::Next { NEXT } else { START })?;
    println!("Recording. Ctrl+C ends it.");
    let file = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut out = BufWriter::with_capacity(1 << 20, File::create(path).map_err(file)?);
    out.write_all(HEAD).map_err(file)?;

    let (tell, told) = channel();
    if let Some(script) = script {
        std::thread::spawn(move || tell.send(script::play(flyback, &script)));
    } else {
        // Never says anything.
        std::mem::forget(tell);
    }
    let begun = Instant::now();
    let (mut opener, mut sealed, mut part) = (Opener::new(&secret), Vec::new(), vec![0; 256 << 10]);
    // What was opened and not looked at yet.
    let (mut open, mut heard, mut ends) = (Vec::new(), Instant::now(), None::<Instant>);
    let (mut result, mut bytes, mut is_whole) = (Ok(()), 0u64, false);
    stream.set_read_timeout(Some(Duration::from_millis(100))).map_err(|e| e.to_string())?;
    while !is_whole {
        if ends.is_none() {
            let is_played = match told.try_recv() {
                Ok(done) => {
                    result = done;
                    true
                }
                Err(TryRecvError::Disconnected) => true,
                Err(TryRecvError::Empty) => false,
            };
            if is_played || is_stopped() || most.is_some_and(|most| begun.elapsed() >= most) {
                println!("Fetching the rest.");
                // It says so when all is there.
                let _ = stream.shutdown(Shutdown::Write);
                ends = Some(Instant::now());
            }
        }
        if heard.elapsed() > SILENCE || ends.is_some_and(|since| since.elapsed() > REST) {
            println!("The device is gone; what came until then is there.");
            break;
        }
        match stream.read(&mut part) {
            Ok(0) => {
                println!("The device has ended the connection; what came until then is there. Its log says why.");
                break;
            }
            Ok(n) => {
                (heard, bytes) = (Instant::now(), bytes + n as u64);
                sealed.extend(&part[..n]);
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => continue,
            Err(e) => {
                println!("The connection broke ({e}); what came until then is there.");
                break;
            }
        }
        let mut from = 0;
        while let n @ 1.. = opener.open(&sealed[from..], &mut open).map_err(|_| "something in the stream isn't from the device")? {
            from += n;
        }
        sealed.drain(..from);
        let mut from = 0;
        while let Some((event, n)) = take(&open[from..]).map_err(|_| "the device says something this program doesn't know: update one of both")? {
            is_whole |= matches!(event, Event::End(_));
            from += n;
        }
        out.write_all(&open[..from]).map_err(file)?;
        open.drain(..from);
    }
    out.flush().map_err(file)?;
    let seconds = begun.elapsed().as_secs_f64().max(0.1);
    println!("{:.1} MB in {seconds:.0} seconds, {:.1} Mbit/s.", bytes as f64 / 1e6, bytes as f64 * 8.0 / 1e6 / seconds);
    if let Err(why) = result {
        // The video shows how far it came.
        println!("The script ended early: {why}");
    }
    Ok(())
}
