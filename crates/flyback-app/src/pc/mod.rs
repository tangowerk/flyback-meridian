//! An app on a PC: `cargo run` in its folder opens a window. Everything goes the same way as on the Pi, as bytes to a `Desk` and back, so what works
//! here works there, but for its speed and its memory.

mod world;
#[cfg(feature = "window")]
mod window;

use std::fmt::Display;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use std::{format, fs, println, string::{String, ToString}, thread, vec, vec::Vec};

use crate::answer::{Bytes, LARGEST_PICTURE, Report};
use crate::ask::{Ask, Start};
use crate::{App, Crew, Desk, Host, Input, Job, Pad, Sample, Told, Video};
use world::World;

const HELP: &str = "\
cargo run -- [FILE] [...]     opens a window. F5 keeps the app as it is, F9 goes back to that
cargo run -- [WORDS] [...]    the same with words behind its name, if app.txt says that it takes them: whatever is no file that it opens
  --tell N=WORDS              the app gets these at picture N, as if somebody had typed them or opened a link while it runs
  --set OPTION=VALUE          one of the options in app.txt
  --card FOLDER               plays Flyback's card: /music/a.xm is FOLDER/music/a.xm, the app's own files are in FOLDER/home/apps/NAME. Else target/card
  --yes                       says yes to everything the app asks for
  --near                      lets it call devices at home, too, which Flyback never does
  --pad                       arrows, Y or Z, X, C, V, Enter and Tab are a gamepad, not keys
  --mute                      without sound. That needs pw-cat, pacat or aplay
  --wav FILE                  writes the sound to a file
  --shots FOLDER N,N,...      no window: writes these pictures, the first one is 1, as FOLDER/N.ppm and ends
  --press N=KEYS,N=KEYS,...   from picture N on these are held for five pictures: keys by their USB numbers, like 28 or e1+04 (hexadecimal), and
                              the first controller's fire, east, west, north, up, down, left, right, l, r, start, select";
const RATE: u32 = 48_000;
/// Programs that play what they are given: PipeWire's, PulseAudio's, ALSA's.
const PLAYERS: [&str; 3] = [
    "pw-cat --playback --raw --rate 48000 --channels 2 --format s16 --latency 60ms -", "pacat --playback --raw --rate=48000 --channels=2 --format=s16le --latency-msec=60",
    "aplay -q -t raw -f S16_LE -c 2 -r 48000 --buffer-time=60000",
];

/// Lines of app.txt that matter here. Whether all of it is right says `flyback app check`.
struct About {
    name: String,
    title: String,
    /// Name, values, and the one that holds at first.
    options: Vec<(String, Vec<String>, usize)>,
    uses: Vec<String>,
    endings: Vec<String>,
    /// It takes words behind its name.
    words: bool,
}

impl About {
    fn read(text: &str) -> Self {
        let lines = |key: &'static str| text.lines().filter_map(move |l| l.trim().strip_prefix(key)?.trim_start().strip_prefix(':')).map(str::trim);
        let words = |key| lines(key).flat_map(str::split_whitespace).map(String::from).collect();
        let options = lines("option").filter_map(|l| l.split_once('=')).map(|(name, values)| {
            let first = values.split_whitespace().position(|v| v.starts_with('*')).unwrap_or(0);
            (name.trim().to_string(), values.split_whitespace().map(|v| v.trim_start_matches('*').to_string()).collect(), first)
        });
        Self {
            name: lines("name").next().unwrap_or("app").to_string(), title: lines("title").next().unwrap_or("App").to_string(), options: options.collect(), uses: words("uses"), endings: words("endings"),
            words: lines("opens").next().is_some() || lines("words").any(|w| w == "yes"),
        }
    }
}

/// One of those that `--press` holds.
enum Held {
    Key(u8),
    Button(Pad),
}

impl Held {
    fn read(word: &str) -> Option<Self> {
        Some(Self::Button(match word {
            "fire" => Pad::FIRE,
            "east" => Pad::EAST,
            "west" => Pad::WEST,
            "north" => Pad::NORTH,
            "up" => Pad::UP,
            "down" => Pad::DOWN,
            "left" => Pad::LEFT,
            "right" => Pad::RIGHT,
            "l" => Pad::L,
            "r" => Pad::R,
            "start" => Pad::START,
            "select" => Pad::SELECT,
            _ => return u8::from_str_radix(word, 16).ok().map(Self::Key),
        }))
    }
}

#[derive(Default)]
struct Args {
    /// A file or words.
    rest: Vec<String>,
    tell: Vec<(u32, String)>,
    set: Vec<String>,
    card: Option<PathBuf>,
    yes: bool,
    near: bool,
    pad: bool,
    mute: bool,
    wav: Option<PathBuf>,
    shots: Option<(PathBuf, Vec<u32>)>,
    press: Vec<(u32, Vec<Held>)>,
}

impl Args {
    fn read(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut out = Self::default();
        while let Some(arg) = args.next() {
            let mut next = || args.next().ok_or(format!("{arg}: something is missing behind it"));
            let bad = |what: &str| format!("{arg}: {what} can't be like this");
            match &*arg {
                "--tell" => {
                    let one = next()?;
                    let tell = one.split_once('=').and_then(|(n, words)| Some((n.parse().ok()?, words.to_string()))).filter(|(_, words)| crate::are_words(words));
                    out.tell.push(tell.ok_or(bad(&one))?);
                }
                "--set" => out.set.push(next()?),
                "--card" => out.card = Some(next()?.into()),
                "--yes" => out.yes = true,
                "--near" => out.near = true,
                "--pad" => out.pad = true,
                "--mute" => out.mute = true,
                "--wav" => out.wav = Some(next()?.into()),
                "--shots" => {
                    let (folder, all) = (next()?, next()?);
                    let numbers = all.split(',').map(|n| n.parse().ok().filter(|n| *n > 0)).collect::<Option<_>>().ok_or(bad(&all))?;
                    out.shots = Some((folder.into(), numbers));
                }
                "--press" => {
                    for one in next()?.split(',') {
                        let press = one.split_once('=').and_then(|(n, keys)| Some((n.parse().ok()?, keys.split('+').map(Held::read).collect::<Option<_>>()?)));
                        out.press.push(press.ok_or(bad(one))?);
                    }
                }
                "--help" | "-h" => return Err(HELP.into()),
                _ if arg.starts_with("--") => return Err(format!("{arg}?\n{HELP}")),
                _ => out.rest.push(arg),
            }
        }
        Ok(out)
    }

    /// The file it is started with, or the words, by the rules of Flyback's shell.
    fn given(&self, about: &About) -> Result<(Option<PathBuf>, String), String> {
        let all = self.rest.join(" ");
        let file = PathBuf::from(&all);
        let opens = file.extension().is_some_and(|e| about.endings.iter().any(|o| e.eq_ignore_ascii_case(o)));
        Ok(match self.rest.len() {
            0 => (None, all),
            _ if about.words && !(opens && file.is_file()) => {
                if !crate::are_words(&all) {
                    return Err(format!("words are {} bytes at most, without control characters", crate::MOST_WORDS));
                }
                (None, all)
            }
            1 => (Some(file), String::new()),
            _ => return Err(format!("only one file, or app.txt has to say \"words: yes\"\n{HELP}")),
        })
    }
}

/// Since somebody asked first.
pub(crate) fn micros() -> u64 {
    static BEGIN: OnceLock<Instant> = OnceLock::new();
    BEGIN.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// Nobody counts what is in use here; there is about as much as a large room has.
pub(crate) fn memory() -> (usize, usize) {
    (0, 120 << 20)
}

/// As many as on the Pi.
struct Three;
const HANDS: usize = 3;

impl Crew for Three {
    fn hands(&self) -> usize {
        HANDS
    }

    fn work(&self, jobs: &mut [Job]) {
        let jobs = Mutex::new(jobs.iter_mut());
        let next = || jobs.lock().unwrap().next();
        let work = || while let Some(job) = next() { job() };
        thread::scope(|scope| {
            (1..HANDS).for_each(|_| drop(scope.spawn(work)));
            work();
        });
    }
}

struct Pc {
    pictures: [*mut u32; 2],
}

impl Pc {
    fn new() -> Self {
        let picture = || Vec::leak(vec![0u32; LARGEST_PICTURE.0 * LARGEST_PICTURE.1]).as_mut_ptr();
        Self { pictures: [picture(), picture()] }
    }
}

impl Host for Pc {
    #[allow(unsafe_code)]
    fn canvas(&self, side: usize, pixels: usize) -> &'static mut [u32] {
        assert!(pixels <= LARGEST_PICTURE.0 * LARGEST_PICTURE.1);
        // SAFETY: leaked, so it stays; the desk is through with it before anybody asks for this side again.
        unsafe { core::slice::from_raw_parts_mut(self.pictures[side & 1], pixels) }
    }

    fn micros(&self) -> u64 {
        micros()
    }

    fn used(&self) -> usize {
        memory().0
    }

    fn all(&self) -> usize {
        memory().1
    }

    fn crew(&self) -> &dyn Crew {
        &Three
    }
}

struct Player<A: App> {
    desk: Desk<A>,
    pc: Pc,
    world: World,
    told: Option<Told>,
    /// Words for later, see `--tell`.
    tell: Vec<(u32, String)>,
    count: u32,
}

impl<A: App> Player<A> {
    fn ask(&mut self, ask: &Ask) -> Vec<u8> {
        let (mut said, mut out) = (Vec::new(), Vec::new());
        ask.put(&mut said);
        self.desk.answer(&said, &self.pc, &mut out);
        out
    }

    fn report(&mut self, ask: &Ask) -> Result<Report, String> {
        let report: Report = Bytes::new(&self.ask(ask)).whole().ok_or("Flyback wouldn't understand this app's answer")?;
        if let Err(why) = &report.done {
            return Err(match why {
                crate::Error::Game(why) => why.clone(),
                why => format!("{why:?}"),
            });
        }
        Ok(report)
    }

    /// The next picture, with all that it asks for and that can be had at once.
    fn picture(&mut self, input: Input, rate: u32) -> Result<(Report, &'static [u32]), String> {
        self.count += 1;
        let side = self.count as usize & 1;
        while let Some(at) = self.tell.iter().position(|(n, _)| *n == self.count) {
            let words = Told::Words(self.tell.remove(at).1);
            let wish = self.report(&Ask::Serve(Some(words)))?.wish;
            wish.into_iter().for_each(|w| self.world.wish(w));
        }
        let told = self.told.take().or_else(|| self.world.told());
        let report = self.report(&Ask::Picture { input, rate, drive_sound: 0, side, told })?;
        let mut wish = report.wish.clone();
        while let Some(one) = wish.take() {
            self.world.wish(one);
            let Some(told) = self.world.told() else { break };
            wish = self.report(&Ask::Serve(Some(told)))?.wish;
        }
        let Video { width, height, .. } = report.video.ok_or("no picture")?;
        Ok((report, self.pc.canvas(side, width * height)))
    }

    fn keep(&mut self) -> Option<Vec<u8>> {
        Bytes::new(&self.ask(&Ask::State)).whole().flatten()
    }

    fn restore(&mut self, state: &[u8]) -> Result<(), String> {
        self.report(&Ask::Restore(state))?;
        self.world.forget();
        Ok(())
    }
}

/// Sound goes to one of the `PLAYERS`, if there is one, and to a file.
#[derive(Default)]
struct Sound {
    player: Option<(Child, ChildStdin)>,
    all: Option<Vec<u8>>,
}

impl Sound {
    fn new(args: &Args) -> Self {
        let play = !args.mute && args.shots.is_none();
        let start = |line: &&str| {
            let mut words = line.split(' ');
            let mut child = Command::new(words.next()?).args(words).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
            child.stdin.take().map(|to| (child, to))
        };
        let player = play.then(|| PLAYERS.iter().find_map(start)).flatten();
        Self { player, all: args.wav.is_some().then(Vec::new) }
    }

    fn hear(&mut self, samples: &[Sample]) {
        let bytes: Vec<u8> = samples.iter().flatten().flat_map(|s| s.to_le_bytes()).collect();
        if self.player.as_mut().is_some_and(|(_, to)| to.write_all(&bytes).is_err()) {
            self.player = None;
        }
        self.all.iter_mut().for_each(|all| all.extend(&bytes));
    }

    fn end(self, args: &Args) -> Result<(), String> {
        if let Some((mut child, to)) = self.player {
            drop(to);
            let _ = child.kill();
            let _ = child.wait();
        }
        let (Some(all), Some(file)) = (self.all, &args.wav) else { return Ok(()) };
        let mut wav = Vec::from(*b"RIFF");
        wav.extend((all.len() as u32 + 36).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        wav.extend(RATE.to_le_bytes());
        wav.extend((RATE * 4).to_le_bytes());
        wav.extend(b"\x04\0\x10\0data");
        wav.extend((all.len() as u32).to_le_bytes());
        wav.extend(&all);
        fs::write(file, wav).map_err(said(file))
    }
}

fn said<E: Display>(file: &Path) -> impl Fn(E) -> String {
    move |why| format!("{}: {why}", file.display())
}

/// `P6`, which most viewers know.
fn write_ppm(file: &Path, picture: &[u32], width: usize) -> Result<(), String> {
    let mut out = format!("P6\n{width} {}\n255\n", picture.len() / width).into_bytes();
    out.extend(picture.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    fs::write(file, out).map_err(said(file))
}

/// What `app!` runs. `folder`: that of the app's source.
pub fn main<A: App>(about: &str, folder: &str) {
    let done = Args::read(std::env::args().skip(1)).and_then(|args| run::<A>(&About::read(about), Path::new(folder), args));
    if let Err(why) = done {
        std::eprintln!("{why}");
        std::process::exit(1);
    }
}

fn run<A: App>(about: &About, folder: &Path, args: Args) -> Result<(), String> {
    let mut options: Vec<usize> = about.options.iter().map(|o| o.2).collect();
    for set in &args.set {
        let (name, value) = set.split_once('=').ok_or(format!("--set {set}: OPTION=VALUE"))?;
        let i = about.options.iter().position(|o| o.0 == name).ok_or(format!("app.txt has no option {name}"))?;
        options[i] = about.options[i].1.iter().position(|v| v == value).ok_or(format!("{name} can be {}", about.options[i].1.join(", ")))?;
    }
    let (file, words) = args.given(about)?;
    let file = file.as_deref();
    if !about.words && !args.tell.is_empty() {
        return Err("app.txt doesn't say \"words: yes\"".into());
    }
    let data = file.map(|f| fs::read(f).map_err(said(f))).transpose()?;
    let name = file.and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let card = args.card.clone().unwrap_or_else(|| folder.join("target/card"));
    let world = World::new(about, &card, file, args.yes, args.near);
    let mut player = Player::<A> { desk: Desk::new(), pc: Pc::new(), world, told: None, tell: args.tell.clone(), count: 0 };
    let start = Start { system: &about.name, name: &name, disks: data.iter().map(Vec::as_slice).collect(), first: 0, options, roms: Vec::new(), state: None, changes: None, words: &words };
    player.report(&Ask::Load(start))?;
    let mut sound = Sound::new(&args);
    let done = match &args.shots {
        Some((to, numbers)) => shots(&mut player, &args, to, numbers, &mut sound),
        #[cfg(feature = "window")]
        None => window::show(&mut player, about, &args, &mut sound),
        #[cfg(not(feature = "window"))]
        None => Err(format!("{}: built without a window, there is only --shots", about.title)),
    };
    sound.end(&args)?;
    done
}

/// Presses what `--press` says for this picture.
fn press(press: &[(u32, Vec<Held>)], n: u32, input: &mut Input) {
    const LONG: u32 = 5;
    press.iter().filter(|(from, _)| (*from..from + LONG).contains(&n)).flat_map(|(_, keys)| keys).for_each(|held| match held {
        Held::Key(k) => input.keys.set(*k, true),
        Held::Button(b) => input.pads[0] = input.pads[0] | *b,
    });
}

fn shots<A: App>(player: &mut Player<A>, args: &Args, to: &Path, numbers: &[u32], sound: &mut Sound) -> Result<(), String> {
    fs::create_dir_all(to).map_err(said(to))?;
    for n in 1..=numbers.iter().copied().max().unwrap_or(0) {
        let mut input = Input::default();
        press(&args.press, n, &mut input);
        let (report, picture) = player.picture(input, RATE)?;
        sound.hear(&report.sound);
        let video = report.video.unwrap_or(Video::PAL);
        if numbers.contains(&n) {
            write_ppm(&to.join(format!("{n}.ppm")), picture, video.width)?;
        }
        if let Some(why) = &report.facts.failed {
            return Err(why.clone());
        }
        if report.facts.over {
            println!("the app ended itself after picture {n}");
            break;
        }
        // Somebody out there needs time.
        if player.world.waits() {
            thread::sleep(Duration::from_secs_f64(video.ticks as f64 / video.clock as f64));
        }
    }
    Ok(())
}
