//! Records what a luneo-beam in the network shows and plays as a video (docs/record.md).

mod plan;
mod receive;
mod render;
mod scale;
mod script;
mod stream;
mod weave;

use luneo_beam_mcp::link::Beam;
use luneo_beam_record::{Ask, PORT};
use std::path::PathBuf;
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

type Result<T> = std::result::Result<T, String>;

const USAGE: &str = "usage: beam-record [-F FILE] [-i KEY] [-o OPTION]... ADDRESS VIDEO [options]
       beam-record --from RECORDING VIDEO [options]

Records pictures and sound of the luneo-beam at ADDRESS until Ctrl+C, and makes VIDEO of it (.mkv or .mp4). The PC has to be
paired: `ssh pair` at the device, then `ssh ADDRESS` here. -F, -i and -o are those of ssh. Needs ffmpeg.

  --seconds N       ends after N seconds
  --restart         restarts the device first and begins with its first picture
  --next            the same, but somebody else starts it (within 10 minutes)
  --script FILE     does what is in FILE meanwhile and ends with it (docs/record.md)
  --size WxH        of the video, 1440x1080 if left out (1920x1080 if all of it is 16:9)
  --fps N           pictures a second; 50 or 60 if left out, whichever is shown longer
  --lossless        no loss: H.264 without one and FLAC, for .mkv
  --raw             each mode as it was sent: VIDEO-1.mkv, VIDEO-2.mkv ... (FFV1), and VIDEO.wav
  --keep            keeps the recording itself, VIDEO.beam, for --from
  --port N          where the stream comes from, if not at 24199";

pub struct Look {
    pub video: PathBuf,
    pub size: Option<(usize, usize)>,
    pub fps: Option<u32>,
    pub lossless: bool,
    pub raw: bool,
}

static STOP: AtomicBool = AtomicBool::new(false);

/// Whether somebody wants an end.
pub fn is_stopped() -> bool {
    STOP.load(Relaxed)
}

fn listen_for_ctrl_c() {
    extern "C" fn stop(_: i32) {
        // The second time it means it.
        if STOP.swap(true, Relaxed) {
            exit(130);
        }
    }
    unsafe extern "C" {
        fn signal(signal: i32, handler: extern "C" fn(i32)) -> usize;
    }
    const SIGINT: i32 = 2;
    // SAFETY: of the C library that std uses, too; the handler only touches an atomic.
    unsafe { signal(SIGINT, stop) };
}

fn main() {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>().into_iter();
    let (mut options, mut words) = (Vec::new(), Vec::new());
    let mut look = Look { video: PathBuf::new(), size: None, fps: None, lossless: false, raw: false };
    let (mut ask, mut seconds, mut script, mut port, mut keep, mut from) = (Ask::Now, None, None, PORT, false, None);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage(&format!("{arg} needs a value")));
        match &arg[..] {
            "-F" | "-i" | "-o" => {
                let value = value();
                options.extend([arg, value]);
            }
            "--seconds" => seconds = Some(number(&arg, &value())),
            "--restart" => ask = Ask::Restart,
            "--next" => ask = Ask::Next,
            "--script" => script = Some(value()),
            "--size" => {
                let value = value();
                let size = value.split_once('x').map(|(w, h)| (number(&arg, w) as usize, number(&arg, h) as usize));
                // yuv420p wants even ones.
                look.size = Some(size.filter(|(w, h)| (64..=7680).contains(w) && (64..=4320).contains(h) && w % 2 + h % 2 == 0).unwrap_or_else(|| usage("--size wants two even numbers, as 1440x1080")));
            }
            "--fps" => look.fps = Some(number(&arg, &value()).clamp(1, 240)),
            "--lossless" => look.lossless = true,
            "--raw" => look.raw = true,
            "--keep" => keep = true,
            "--port" => port = number(&arg, &value()) as u16,
            "--from" => from = Some(PathBuf::from(value())),
            _ if arg.starts_with('-') => usage(&format!("there is no option {arg}")),
            _ => words.push(arg),
        }
    }
    let address = match (&from, &words[..]) {
        (Some(_), [video]) => {
            look.video = video.into();
            None
        }
        (None, [address, video]) => {
            look.video = video.into();
            Some(address.clone())
        }
        _ => usage("an address and a file for the video, please"),
    };
    let result = render::check(&look).and_then(|()| match (address, from) {
        (Some(address), _) => record(Beam::new(address, options), &look, ask, seconds, script, port, keep),
        (None, Some(from)) => render::render(&from, &look),
        (None, None) => unreachable!("one of both"),
    });
    if let Err(why) = result {
        eprintln!("beam-record: {why}");
        exit(1);
    }
}

fn number(name: &str, text: &str) -> u32 {
    text.parse().unwrap_or_else(|_| usage(&format!("{name} wants a number")))
}

fn usage(why: &str) -> ! {
    eprintln!("beam-record: {why}\n\n{USAGE}");
    exit(2);
}

fn record(beam: Beam, look: &Look, ask: Ask, seconds: Option<u32>, script: Option<String>, port: u16, keep: bool) -> Result<()> {
    // Before anything happens at the device.
    let script = script.map(|path| std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}")).and_then(|text| script::read(&text).map_err(|e| format!("{path}: {e}")))).transpose()?;
    let recording = look.video.with_extension("beam");
    listen_for_ctrl_c();
    receive::receive(beam, &recording, ask, seconds.map(|s| Duration::from_secs(s.into())), script, port)?;
    let result = render::render(&recording, look);
    if keep || result.is_err() {
        println!("The recording itself: {}", recording.display());
    } else {
        std::fs::remove_file(&recording).map_err(|e| format!("{}: {e}", recording.display()))?;
    }
    result
}
