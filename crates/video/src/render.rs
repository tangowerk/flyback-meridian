//! From a recording to a video: `ffmpeg` packs, everything about time and place is decided here.

use crate::plan::{Places, Plan, samples};
use crate::scale::{Scaler, is_wide};
use crate::weave::Weaver;
use crate::{Look, Result, stream};
use luneo_beam_record::{Event, Field, Player, RATE, Shape, Shown};
use std::fs::File;
use std::io::{BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// After so many fields without a change a picture is whole.
const SETTLES: u32 = 4;

/// What can be known before anything is recorded.
pub fn check(look: &Look) -> Result<()> {
    if let Err(e) = Command::new("ffmpeg").arg("-version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
        return Err(match e.kind() {
            ErrorKind::NotFound => "ffmpeg isn't there: it makes the video, please install it".to_string(),
            _ => format!("ffmpeg: {e}"),
        });
    }
    let kind = look.video.extension().and_then(|e| e.to_str()).unwrap_or("");
    match kind {
        "mkv" => {}
        "mp4" if !look.raw && !look.lossless => {}
        "mp4" => return Err("without loss only as .mkv".to_string()),
        _ => return Err("the video has to be called something.mkv or something.mp4".to_string()),
    }
    let mut files = vec![look.video.clone()];
    if look.raw {
        files = vec![part(&look.video, 1), look.video.with_extension("wav")];
    }
    match files.iter().find(|f| f.exists()) {
        Some(file) => Err(format!("{} is there already", file.display())),
        None => Ok(()),
    }
}

fn part(video: &Path, n: usize) -> PathBuf {
    let stem = video.file_stem().unwrap_or_default().to_string_lossy();
    video.with_file_name(format!("{stem}-{n}.mkv"))
}

pub fn render(recording: &Path, look: &Look) -> Result<()> {
    let mut plan = Plan::default();
    stream::read(recording, |event| {
        plan.add(event);
        Ok(())
    })?;
    if plan.pictures == 0 {
        return Err("there is no picture in it".to_string());
    }
    let result = if look.raw {
        write_sound(recording, &plan, &look.video.with_extension("wav"), true)?;
        raw(recording, &plan, &look.video)
    } else {
        let sound = look.video.with_extension("pcm.part");
        let result = write_sound(recording, &plan, &sound, false).and_then(|()| video(recording, &plan, look, &sound));
        let _ = std::fs::remove_file(&sound);
        result
    };
    result?;
    tell(&plan);
    Ok(())
}

fn tell(plan: &Plan) {
    let end = plan.end.unwrap_or_default();
    println!("{:.1} seconds, {} pictures, {} modes.", plan.seconds(), plan.pictures, plan.stretches.len());
    match plan.end {
        Some(_) => println!("Dropped: {} of the {} that were on the screen.", end.dropped, end.shown),
        None => println!("The end is missing: the connection broke, and nobody knows what else was dropped ({} came in part).", plan.partial),
    }
    let ms = plan.missing as f64 * 1000.0 / RATE as f64;
    println!("Sound: {} samples, {} gaps ({ms:.1} ms){}", plan.samples, plan.holes, match plan.end {
        Some(end) if (end.samples, end.sum) == (plan.samples, plan.sum.0) => ", exactly those of the device.",
        Some(_) => ", NOT those the device played.",
        None => ".",
    });
    if let Some((us, seconds)) = plan.drift() {
        println!("Drift: none in the video, its time is that of the sound; the device's clock went {us} us further in {seconds:.0} seconds.");
    }
}

fn write_sound(recording: &Path, plan: &Plan, path: &Path, is_wav: bool) -> Result<()> {
    let fault = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut out = BufWriter::with_capacity(1 << 20, File::create(path).map_err(fault)?);
    if is_wav {
        // Longer ones say the most that fits; programs read on until the end.
        let bytes = u32::try_from((plan.stop() - plan.start()) * 4).unwrap_or(u32::MAX - 36).min(u32::MAX - 36);
        let mut head = Vec::new();
        head.extend(b"RIFF");
        head.extend((bytes + 36).to_le_bytes());
        head.extend(b"WAVEfmt ");
        for (n, len) in [(16, 4), (1, 2), (2, 2), (RATE, 4), (RATE * 4, 4), (4, 2), (16, 2)] {
            head.extend(&u32::to_le_bytes(n)[..len]);
        }
        head.extend(b"data");
        head.extend(bytes.to_le_bytes());
        out.write_all(&head).map_err(fault)?;
    }
    let mut next = plan.start();
    let silence = |out: &mut BufWriter<File>, count: u64| (0..count).try_for_each(|_| out.write_all(&[0; 4]));
    stream::read(recording, |event| {
        let (at, count) = match event {
            Event::Sound { at, data } => (*at, data.len() as u64 / 4),
            Event::Silence { at, count } => (*at, *count as u64),
            _ => return Ok(()),
        };
        silence(&mut out, at.saturating_sub(next)).map_err(fault)?;
        // What is there already isn't heard a second time.
        let known = next.saturating_sub(at).min(count);
        match event {
            Event::Sound { data, .. } => {
                for s in samples(data).skip(known as usize) {
                    out.write_all(&[s[0].to_le_bytes(), s[1].to_le_bytes()].concat()).map_err(fault)?;
                }
            }
            _ => silence(&mut out, count - known).map_err(fault)?,
        }
        next = next.max(at + count);
        Ok(())
    })?;
    silence(&mut out, plan.stop().saturating_sub(next)).map_err(fault)?;
    out.flush().map_err(fault)
}

/// `ffmpeg` with pictures on its standard input.
struct Packer {
    child: Child,
    name: String,
}

impl Packer {
    fn new(input: &[&str], output: &[&str], path: &Path) -> Result<Self> {
        let mut command = Command::new("ffmpeg");
        command.args(["-hide_banner", "-loglevel", "error", "-n", "-f", "rawvideo"]).args(input).args(output);
        // A name that begins with a dash is a name, too.
        let whole = std::path::absolute(path).map_err(|e| e.to_string())?;
        let child = command.arg(whole).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().map_err(|e| format!("ffmpeg: {e}"))?;
        Ok(Self { child, name: path.display().to_string() })
    }

    fn picture(&mut self, bytes: &[u8]) -> Result<()> {
        self.child.stdin.as_mut().expect("until the end").write_all(bytes).map_err(|_| format!("ffmpeg has given up on {}", self.name))
    }

    fn end(mut self) -> Result<()> {
        drop(self.child.stdin.take());
        match self.child.wait() {
            Ok(status) if status.success() => Ok(()),
            _ => Err(format!("ffmpeg couldn't make {}", self.name)),
        }
    }
}

/// Calls for every picture that was on the screen, interlaced for every field; those that brought nothing new only until `settles` of them.
struct Vsyncs {
    player: Player,
    last: Option<Shown>,
    settles: u32,
}

impl Vsyncs {
    fn new(settles: u32) -> Self {
        Self { player: Player::default(), last: None, settles }
    }

    /// Those up to a picture with this number, or up to a time.
    fn repeat(&mut self, seq: Option<u32>, until: u64, each: &mut dyn FnMut(&Shown, &[u32]) -> Result<()>) -> Result<()> {
        let Some(last) = self.last else { return Ok(()) };
        let period_ns = self.player.shape().period_ns as u64;
        for n in 1..=self.settles {
            let mut shown = Shown { at: last.at + n as u64 * period_ns * RATE as u64 / 1_000_000_000, seq: last.seq.wrapping_add(n), ..last };
            if seq.is_some_and(|seq| shown.seq == seq) || shown.at >= until {
                break;
            }
            shown.field = match last.field {
                Field::All => Field::All,
                field if n % 2 == 0 => field,
                Field::Upper => Field::Lower,
                Field::Lower => Field::Upper,
            };
            each(&shown, self.player.pixels())?;
        }
        Ok(())
    }

    fn play(&mut self, event: &Event, each: &mut dyn FnMut(&Shown, &[u32]) -> Result<()>) -> Result<()> {
        match event {
            // Before its lines change what stands there.
            Event::Picture { at, seq, .. } => self.repeat(Some(*seq), *at, each)?,
            Event::Mode { at, .. } => {
                self.repeat(None, *at, each)?;
                self.last = None;
            }
            _ => {}
        }
        if let Some(shown) = self.player.play(event).map_err(|_| "the recording is damaged")? {
            each(&shown, self.player.pixels())?;
            self.last = Some(shown);
        } else if matches!(event, Event::Picture { .. }) {
            // It was repeated up to here.
            self.last = None;
        }
        Ok(())
    }
}

/// The video so far.
struct Canvas {
    packer: Packer,
    bytes: Vec<u8>,
    /// Pictures that ffmpeg has.
    done: u64,
    all: u64,
    told: u64,
}

impl Canvas {
    /// What is there stays until this place.
    fn until(&mut self, place: u64) -> Result<()> {
        while self.done < place.min(self.all) {
            self.packer.picture(&self.bytes)?;
            self.done += 1;
            let percent = self.done * 100 / self.all;
            if percent >= self.told + 10 {
                self.told = percent;
                println!("{percent} %");
            }
        }
        Ok(())
    }
}

fn video(recording: &Path, plan: &Plan, look: &Look, sound: &Path) -> Result<()> {
    let fps = look.fps.unwrap_or_else(|| plan.fps());
    let shape = |s: &Shape| s.wide as f64 / s.high.max(1) as f64 * 4.0 / 3.0;
    let size = look.size.unwrap_or(if plan.stretches.iter().all(|s| is_wide(shape(&s.shape))) { (1920, 1080) } else { (1440, 1080) });
    println!("Making {}: {}x{}, {fps} pictures a second.", look.video.display(), size.0, size.1);
    let (pixels, rate, sound) = (format!("{}x{}", size.0, size.1), fps.to_string(), sound.to_string_lossy());
    let input = ["-pix_fmt", "rgb24", "-s", &pixels, "-r", &rate, "-i", "-", "-f", "s16le", "-ar", "48000", "-ac", "2", "-i", &sound, "-map", "0:v", "-map", "1:a"];
    let output: &[&str] = if look.lossless {
        &["-c:v", "libx264rgb", "-preset", "veryfast", "-qp", "0", "-c:a", "flac"]
    } else {
        &["-vf", "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv420p", "-c:v", "libx264", "-preset", "fast", "-crf", "16",
            "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv", "-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"]
    };
    let packer = Packer::new(&input, output, &look.video)?;
    let mut places = Places::new(plan.start(), fps);
    let mut canvas = Canvas { packer, bytes: vec![0; size.0 * size.1 * 3], done: 0, all: places.nearest(plan.stop()).max(1), told: 0 };
    let mut vsyncs = Vsyncs::new(SETTLES);
    let mut tools: Option<(Scaler, Option<Weaver>)> = None;
    let show = |shown: &Shown, pixels: &[u32], tools: &mut Option<(Scaler, Option<Weaver>)>, places: &mut Places, canvas: &mut Canvas| {
        let Some((scaler, weaver)) = tools else { return Ok(()) };
        // Progressive ones only change when they are new.
        canvas.until(places.of(shown))?;
        match weaver {
            Some(weaver) => scaler.scale(weaver.field(pixels, shown.field == Field::Lower), &mut canvas.bytes),
            None => scaler.scale(pixels, &mut canvas.bytes),
        }
        Ok::<_, String>(())
    };
    stream::read(recording, |event| {
        let is_interlaced = vsyncs.player.shape().interlaced;
        vsyncs.settles = if is_interlaced { SETTLES } else { 0 };
        vsyncs.play(event, &mut |shown, pixels| show(shown, pixels, &mut tools, &mut places, &mut canvas))?;
        if let Event::Mode { at, shape } = event {
            canvas.until(places.nearest(*at))?;
            canvas.bytes.fill(0);
            places.mode(shape.period_ns);
            let source = (shape.width as usize, shape.height as usize);
            if source.0 == 0 || source.1 == 0 {
                return Err("the recording is damaged".to_string());
            }
            tools = Some((Scaler::new(source, size, shape.wide, shape.high), shape.interlaced.then(|| Weaver::new(source.0, source.1))));
        }
        Ok(())
    })?;
    vsyncs.repeat(None, plan.stop(), &mut |shown, pixels| show(shown, pixels, &mut tools, &mut places, &mut canvas))?;
    canvas.until(u64::MAX)?;
    canvas.packer.end()
}

/// Every mode in a file of its own, one picture for every vsync (interlaced for two), none of its pixels changed.
fn raw(recording: &Path, plan: &Plan, video: &Path) -> Result<()> {
    struct Out {
        packer: Packer,
        bytes: Vec<u8>,
        /// The next vsync that has no picture yet.
        next: Option<u32>,
        is_interlaced: bool,
        from: u64,
        period: f64,
    }
    impl Out {
        /// What stands there for every vsync before this one.
        fn until(&mut self, seq: u32) -> Result<()> {
            while let Some(next) = self.next.filter(|n| (seq.wrapping_sub(*n) as i32) > 0) {
                if !self.is_interlaced || next % 2 == 1 {
                    self.packer.picture(&self.bytes)?;
                }
                self.next = Some(next.wrapping_add(1));
            }
            Ok(())
        }
        fn end(mut self, to: u64) -> Result<()> {
            if let Some(next) = self.next {
                // By its time: nothing new came any more.
                let count = ((to.saturating_sub(self.from)) as f64 / self.period).round() as u32;
                self.until(next.wrapping_add(count.max(1)))?;
            }
            self.packer.end()
        }
    }
    let mut out: Option<Out> = None;
    let (mut n, mut flip) = (0, 0);
    let mut player = Player::default();
    stream::read(recording, |event| {
        if let Event::Mode { at, shape } = event {
            if let Some(out) = out.take() {
                out.end(*at)?;
            }
            n += 1;
            let path = part(video, n);
            let from = (*at - plan.start()) as f64 / RATE as f64;
            println!("{}: {}x{}{}, from {from:.3} seconds of the sound on.", path.display(), shape.width, shape.height, if shape.interlaced { " interlaced" } else { "" });
            let size = format!("{}x{}", shape.width, shape.height);
            let rate = format!("1000000000/{}", shape.period_ns as u64 * (1 + shape.interlaced as u64));
            let aspect = format!("{}:{}", shape.wide as u32 * 4, shape.high as u32 * 3);
            let input = ["-pix_fmt", "bgr0", "-s", &size, "-r", &rate, "-i", "-"];
            let mut output = vec!["-c:v", "ffv1", "-level", "3", "-pix_fmt", "bgr0", "-aspect", &aspect];
            if shape.interlaced {
                output.extend(["-vf", "setfield=tff", "-field_order", "tt"]);
            }
            let packer = Packer::new(&input, &output, &path)?;
            let period = shape.period_ns as f64 * RATE as f64 / 1e9;
            out = Some(Out { packer, bytes: vec![0; shape.width as usize * shape.height as usize * 4], next: None, is_interlaced: shape.interlaced, from: *at, period });
        }
        if let Some(shown) = player.play(event).map_err(|_| "the recording is damaged")? {
            let out = out.as_mut().ok_or("the recording is damaged")?;
            if out.next.is_none() {
                // So that an upper field has an even number.
                flip = if out.is_interlaced { (shown.seq % 2) ^ (shown.field == Field::Lower) as u32 } else { 0 };
            }
            let seq = shown.seq.wrapping_add(flip);
            if out.next.is_some() {
                out.until(seq)?;
            } else {
                out.next = Some(seq);
            }
            out.from = shown.at;
            for (to, p) in out.bytes.as_chunks_mut::<4>().0.iter_mut().zip(player.pixels()) {
                *to = p.to_le_bytes();
            }
        }
        Ok(())
    })?;
    out.map_or(Ok(()), |out| out.end(plan.stop()))
}
