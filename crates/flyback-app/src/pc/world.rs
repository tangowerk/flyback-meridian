//! What an app asks Flyback for, done by a PC: files in a folder that plays Flyback's card, calls through Linux. The rules are Flyback's.

use std::io::{BufRead, ErrorKind, IsTerminal, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::os::{fd::OwnedFd, unix::net::UnixStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{collections::VecDeque, format, fs, print, println, string::{String, ToString}, thread, vec, vec::Vec};

use super::About;
use crate::reach::{self, Reach};
use crate::{Calling, DATA, Layout, MOST, MOST_FROM, PIECE, NOISE, Told, Wish};

/// Where Flyback puts a file with one of these endings, more or less: the PC has no list of all systems. `Flyback::Knows` says the same in both.
const PLACES: [(&str, &str); 16] = [
    ("games/c64", "d64 t64 prg crt"), ("games/amiga", "adf hdf"), ("games/nes", "nes"), ("games/snes", "sfc smc"), ("games/gb", "gb gbc"), ("games/gba", "gba"), ("games/vectrex", "vec"), ("games/neogeo", "neo"), ("games/md", "md gen"), ("games/sms", "sms"),
    ("games/a2600", "a26"), ("games/a7800", "a78"), ("games/story", "z3 z4 z5 z8"), ("music", "mp3 ogg flac wav xm mod s3m it sid"), ("pictures", "png jpg jpeg gif bmp"), ("games", "zip"),
];
/// After a no.
const CALM: Duration = Duration::from_secs(10);

/// At a time, as in Flyback.
const MOST_CALLS: usize = 6;

enum Line {
    Opening(Receiver<Result<Open, String>>),
    Open(Open),
    Ended,
    Failed(String),
}

struct Open {
    line: OwnedFd,
    /// What encrypts it.
    helper: Option<Child>,
}

impl Open {
    /// Of a socket: reading and writing is the same for both kinds.
    fn file(&self) -> std::io::Result<fs::File> {
        self.line.try_clone().map(fs::File::from)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Some(helper) = &mut self.helper {
            let _ = helper.kill();
            let _ = helper.wait();
        }
    }
}

pub struct World {
    name: String,
    title: String,
    endings: Vec<String>,
    card: PathBuf,
    /// The file it was started with.
    given: Option<PathBuf>,
    near: bool,
    files: Leave,
    internet: Leave,
    calls: Vec<(u32, Line)>,
    last: u32,
    told: VecDeque<Told>,
    gives: bool,
    colours: bool,
    /// Every question is answered with yes.
    yes: bool,
    /// Until then nothing can be handed over.
    calm: Option<Instant>,
}

/// Whether it may.
enum Leave {
    /// It doesn't say in app.txt that it wants to.
    Never(&'static str),
    Ask(&'static str),
    Said(bool),
}

fn no<T>(why: impl ToString) -> Result<T, String> {
    Err(why.to_string())
}

impl World {
    pub fn new(about: &About, card: &Path, file: Option<&Path>, yes: bool, near: bool) -> Self {
        let leave = |word: &'static str, what| if !about.uses.iter().any(|u| u == word) { Leave::Never(word) } else if yes { Leave::Said(true) } else { Leave::Ask(what) };
        Self {
            name: about.name.clone(), title: about.title.clone(), endings: about.endings.clone(), card: card.to_path_buf(), given: file.map(Path::to_path_buf), near, files: leave("files", "read and change your files"),
            internet: leave("internet", "reach the internet"), calls: Vec::new(), last: 0, told: VecDeque::new(), gives: about.uses.iter().any(|u| u == "give"), colours: about.uses.iter().any(|u| u == "colours"), yes, calm: None,
        }
    }

    pub fn told(&mut self) -> Option<Told> {
        self.told.pop_front()
    }

    /// The app is another one now, which has asked for nothing.
    pub fn forget(&mut self) {
        self.told.clear();
        self.calls.clear();
    }

    pub fn waits(&self) -> bool {
        self.calls.iter().any(|c| matches!(c.1, Line::Opening(_) | Line::Open(_)))
    }

    pub fn wish(&mut self, wish: Wish) {
        let told = self.grant(wish).unwrap_or_else(Told::Failed);
        self.told.push_back(told);
    }

    fn may(&mut self, which: fn(&mut Self) -> &mut Leave) -> Result<(), String> {
        let (title, leave) = (self.title.clone(), which(self));
        if let Leave::Ask(what) = leave {
            *leave = Leave::Said(ask(&format!("May \"{title}\" {what}?")));
        }
        match leave {
            Leave::Never(word) => no(format!("app.txt doesn't say \"uses: {word}\"")),
            Leave::Said(false) => no("not allowed"),
            _ => Ok(()),
        }
    }

    /// Flyback asks more: for which system it is, whether another one makes way, and whether to start it.
    fn give(&mut self, file: &str, from: &str) -> Result<Told, String> {
        if !self.gives {
            return no("app.txt doesn't say \"uses: give\"");
        }
        if let Some(rest) = self.calm.and_then(|until| until.checked_duration_since(Instant::now())) {
            return no(format!("the last one wasn't wanted: wait {} s", rest.as_secs() + 1));
        }
        let path = match Reach::of(file) {
            Some(Reach::Own(path)) if !path.is_empty() => self.own().join(path),
            _ => return no("only files of its own folder can be handed over"),
        };
        match fs::metadata(&path).map_err(why)? {
            m if !m.is_file() => return no("no such file"),
            m if m.len() == 0 => return no("it is empty"),
            _ => {}
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let from: String = from.chars().filter(|c| !c.is_control() && *c != '"').take(MOST_FROM).collect();
        let from = if from.is_empty() { from } else { format!(", it says from \"{from}\"") };
        let question = format!("{} has loaded {name}{from}. Shall Flyback put it where files like it are?", self.title);
        if !(self.yes || ask(&question)) {
            self.calm = Some(Instant::now() + CALM);
            return no("the person said no");
        }
        let ending = name.rsplit_once('.').map(|n| n.1.to_lowercase()).unwrap_or_default();
        let Some((folder, _)) = PLACES.iter().find(|p| p.1.split(' ').any(|e| e == ending)) else {
            self.calm = Some(Instant::now() + CALM);
            return no(format!("Flyback doesn't know what to do with {name}"));
        };
        let to = self.card.join(folder).join(&name);
        make_folder(&to)?;
        fs::rename(path, &to).map_err(why)?;
        println!("{name} is in {} now. Flyback would ask whether to start it", to.display());
        Ok(Told::Given { path: format!("/{folder}/{name}"), started: false })
    }

    fn own(&self) -> PathBuf {
        self.card.join("home/apps").join(&self.name)
    }

    /// Where a file is on this PC.
    fn place(&mut self, file: &str, changes: bool) -> Result<PathBuf, String> {
        let bad = "no such file";
        Ok(match Reach::of(file) {
            None | Some(Reach::Data) => return no(bad),
            Some(Reach::Own(path)) => self.own().join(path),
            Some(Reach::Anywhere(path)) => {
                self.may(|w| &mut w.files)?;
                if !reach::is_open(path, changes) {
                    return no(if changes { "can't be changed" } else { "nobody gets to see this" });
                }
                self.card.join(path.trim_start_matches('/'))
            }
            Some(Reach::Beside(name)) => {
                let given = self.given.as_deref().ok_or("it has no folder")?;
                let opens = Path::new(name).extension().is_some_and(|e| self.endings.iter().any(|o| e.eq_ignore_ascii_case(o)));
                // Only the one that it was given, or all that it can open once it may see everything.
                if !(given.file_name().is_some_and(|g| g.eq_ignore_ascii_case(name)) || opens && matches!(self.files, Leave::Said(true))) {
                    return no(bad);
                }
                given.with_file_name(name)
            }
        })
    }

    /// Those in a folder, by name.
    fn names(folder: &Path, folders: bool) -> Result<Vec<(String, u64)>, String> {
        let mut names = Vec::new();
        for entry in fs::read_dir(folder).map_err(why)? {
            let (entry, name) = entry.map(|e| (e.metadata(), e.file_name().to_string_lossy().into_owned())).map_err(why)?;
            match entry {
                Ok(e) if e.is_dir() && folders || e.is_file() => names.extend(reach::shown(name, e.is_dir(), e.len())),
                _ => {}
            }
        }
        names.sort();
        Ok(names)
    }

    fn grant(&mut self, wish: Wish) -> Result<Told, String> {
        Ok(match wish {
            Wish::Names => {
                let folder = self.given.as_deref().ok_or("it has no folder")?.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
                let mut names = Self::names(&folder, false)?;
                names.retain(|(name, _)| self.place(name, false).is_ok());
                Told::Names(names)
            }
            Wish::Read { len, .. } if len > MOST => return no("too much at once"),
            Wish::Read { file, .. } if file == DATA => return no("there is no data of its own on a PC yet"),
            Wish::Read { file, from, len } => {
                let mut file = fs::File::open(self.place(&file, false)?).map_err(why)?;
                file.seek(SeekFrom::Start(from)).map_err(why)?;
                let mut data = Vec::new();
                file.take(len as u64).read_to_end(&mut data).map_err(why)?;
                Told::Read(data)
            }
            Wish::Write { file, from, data } => {
                let path = self.place(&file, true)?;
                let mut file = fs::OpenOptions::new().write(true).open(path).map_err(why)?;
                if from + data.len() as u64 > file.metadata().map_err(why)?.len() {
                    return no("beyond its end");
                }
                file.seek(SeekFrom::Start(from)).and_then(|_| file.write_all(&data)).map_err(why)?;
                Told::Written
            }
            Wish::List(path) => {
                let folder = self.place(&path, false)?;
                // Its own is there from the beginning.
                let own = folder == self.own() && !folder.exists();
                {
                    let mut names = if own { Vec::new() } else { Self::names(&folder, true)? };
                    names.retain(|(name, _)| !path.starts_with('/') || reach::is_open(&format!("{path}/{name}"), false));
                    Told::Names(names)
                }
            }
            Wish::Save { data, .. } | Wish::Append { data, .. } if data.len() > MOST => return no("too much at once"),
            Wish::Save { file, data } => {
                let path = self.place(&file, true)?;
                make_folder(&path)?;
                fs::write(path, data).map_err(why)?;
                Told::Written
            }
            Wish::Append { file, data } => {
                let path = self.place(&file, true)?;
                make_folder(&path)?;
                fs::OpenOptions::new().append(true).create(true).open(path).and_then(|mut f| f.write_all(&data)).map_err(why)?;
                Told::Written
            }
            Wish::Remove(path) => {
                let path = self.place(&path, true)?;
                if path.is_dir() { fs::remove_dir(path) } else { fs::remove_file(path) }.map_err(why)?;
                Told::Written
            }
            Wish::Noise => {
                let mut noise = [0; NOISE];
                fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut noise)).map_err(why)?;
                Told::Noise(noise)
            }
            // A window hands keys over by their names, and those are an American keyboard's.
            Wish::Layout => Told::Layout(Layout::Us),
            Wish::Words => return no("words come by themselves"),
            Wish::Give { file, from } => self.give(&file, &from)?,
            Wish::Colours if !self.colours => return no("app.txt doesn't say \"uses: colours\""),
            // As a Flyback that is just installed has them.
            Wish::Colours => Told::Colours { back: 0x0A_0602, text: 0xFF_A820, dim: 0xA8_6410, link: 0xFF_E0A0, accent: 0xFF_A820 },
            Wish::Knows if !self.gives => return no("app.txt doesn't say \"uses: give\""),
            Wish::Knows => Told::Knows(PLACES.iter().flat_map(|p| p.1.split(' ')).map(String::from).collect()),
            Wish::Journal => return no("no journal"),
            Wish::Dial(_) => return no("it has no modem"),
            Wish::Time => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                Told::Time { now, zone: zone().unwrap_or(0) }
            }
            Wish::Notes => Told::Notes(fs::read_to_string(self.notes()).unwrap_or_default()),
            Wish::Note(text) => {
                let notes = self.notes();
                make_folder(&notes)?;
                fs::write(notes, text).map_err(why)?;
                Told::Written
            }
            Wish::Call { ref host, port } | Wish::Secure { ref host, port } => {
                if !matches!(port, 80..=90 | 443 | 1024..) {
                    return no(format!("apps can't call port {port}"));
                }
                self.may(|w| &mut w.internet)?;
                if self.calls.len() >= MOST_CALLS {
                    return no("too many calls");
                }
                self.last += 1;
                let (tell, hear) = channel();
                let (host, near, secure) = (host.clone(), self.near, matches!(wish, Wish::Secure { .. }));
                thread::spawn(move || tell.send(open(&host, port, near).and_then(|line| if secure { encrypt(line, &host) } else { Ok(Open { line: line.into(), helper: None }) })));
                self.calls.push((self.last, Line::Opening(hear)));
                Told::Call(self.last)
            }
            Wish::Say { call, data } => Told::Said(match self.line(call) {
                Some(Line::Open(line)) => line.file().and_then(|mut f| f.write(&data[..data.len().min(PIECE)])).unwrap_or(0),
                _ => 0,
            }),
            Wish::Take { call, len } => self.take(call, len.min(PIECE)),
            Wish::HangUp(call) => {
                self.calls.retain(|c| c.0 != call);
                Told::HungUp
            }
        })
    }

    fn notes(&self) -> PathBuf {
        self.card.join("saves").join(&self.name).join("notes.txt")
    }

    /// As it stands now.
    fn line(&mut self, call: u32) -> Option<&mut Line> {
        let line = &mut self.calls.iter_mut().find(|c| c.0 == call)?.1;
        if let Line::Opening(hear) = line
            && let Ok(done) = hear.try_recv()
        {
            *line = done.map_or_else(Line::Failed, Line::Open);
        }
        Some(line)
    }

    fn take(&mut self, call: u32, len: usize) -> Told {
        let Some(line) = self.line(call) else { return Told::Taken(Vec::new(), Calling::Failed("the call is over".into())) };
        let how = match line {
            Line::Opening(_) => Calling::Opening,
            Line::Ended => Calling::Ended,
            Line::Failed(why) => Calling::Failed(why.clone()),
            Line::Open(open) => {
                let mut data = vec![0; len];
                match open.file().and_then(|mut f| f.read(&mut data)) {
                    Ok(0) if len > 0 => *line = Line::Ended,
                    Ok(n) => {
                        data.truncate(n);
                        return Told::Taken(data, Calling::Open);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => return Told::Taken(Vec::new(), Calling::Open),
                    Err(e) => *line = Line::Failed(why(e)),
                }
                return self.take(call, len);
            }
        };
        Told::Taken(Vec::new(), how)
    }
}

/// Nobody there is a no.
fn ask(question: &str) -> bool {
    print!("{question} [y/n] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().is_terminal() {
        let _ = std::io::stdin().lock().read_line(&mut line);
    } else {
        println!("nobody is here to say yes (--yes does)");
    }
    line.trim().eq_ignore_ascii_case("y")
}

fn why(e: std::io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => "not found".into(),
        ErrorKind::DirectoryNotEmpty => "not empty".into(),
        _ => e.to_string(),
    }
}

fn make_folder(file: &Path) -> Result<(), String> {
    file.parent().map_or(Ok(()), fs::create_dir_all).map_err(why)
}

/// Seconds to add for a clock here.
fn zone() -> Option<i32> {
    let out = Command::new("date").arg("+%z").output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let (sign, digits) = text.trim().split_at_checked(1)?;
    let n: i32 = digits.parse().ok()?;
    Some((n / 100 * 3600 + n % 100 * 60) * if sign == "-" { -1 } else { 1 })
}

fn open(host: &str, port: u16, near: bool) -> Result<TcpStream, String> {
    let all = (host, port).to_socket_addrs().map_err(|_| "there is no such computer")?;
    let mut last = "there is no such computer".to_string();
    for to in all.filter(|to| to.is_ipv4()) {
        let IpAddr::V4(ip) = to.ip() else { continue };
        if !near && (ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified()) {
            last = "apps can't call devices at home (--near lets them here)".into();
            continue;
        }
        match TcpStream::connect_timeout(&to, Duration::from_secs(10)) {
            Ok(line) => return line.set_nonblocking(true).map(|()| line).map_err(why),
            Err(e) => last = why(e),
        }
    }
    Err(last)
}

/// Flyback does this itself; here it is the program `openssl`, with a socket for its input and output.
fn encrypt(line: TcpStream, host: &str) -> Result<Open, String> {
    let to = line.peer_addr().map_err(why)?.to_string();
    // It makes a line of its own.
    drop(line);
    let (ours, its) = UnixStream::pair().map_err(why)?;
    ours.set_nonblocking(true).map_err(why)?;
    let its: OwnedFd = its.into();
    let mut openssl = Command::new("openssl");
    openssl.args(["s_client", "-quiet", "-brief", "-verify_return_error", "-verify_hostname", host, "-servername", host, "-connect", &to]);
    let helper = openssl.stdin(its.try_clone().map_err(why)?).stdout(its).stderr(Stdio::piped()).spawn().map_err(|_| "https needs the program openssl on a PC")?;
    // It has its copies of the socket now, and only its end may end the call.
    drop(openssl);
    let mut open = Open { line: ours.into(), helper: Some(helper) };
    let mut said = String::new();
    let mut lines = open.helper.as_mut().and_then(|h| h.stderr.take()).into_iter().flat_map(|e| std::io::BufReader::new(e).lines()).map_while(Result::ok);
    while let Some(text) = lines.next() {
        if text.contains("CONNECTION ESTABLISHED") {
            // It has more to say, and would die if nobody listened.
            thread::spawn(move || lines.for_each(drop));
            return Ok(open);
        }
        if text.contains("verify error") || said.is_empty() {
            said = text;
        }
    }
    Err(format!("no safe line to {host}: {said}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn world(name: &str, uses: &[&str], file: &str) -> (World, PathBuf) {
        let card = std::env::temp_dir().join(format!("flyback-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&card);
        fs::create_dir_all(card.join("texts/deep")).unwrap();
        for file in ["texts/a.txt", "texts/b.TXT", "texts/c.key", "other.txt"] {
            fs::write(card.join(file), file).unwrap();
        }
        let about = About::read(&format!("name: tester\ntitle: Tester\nendings: txt\nuses: {}\n", uses.join(" ")));
        (World::new(&about, &card, Some(&card.join(file)), true, true), card)
    }

    fn ask(world: &mut World, wish: Wish) -> Told {
        world.wish(wish);
        world.told().unwrap()
    }

    fn read(world: &mut World, file: &str) -> Option<Vec<u8>> {
        match ask(world, Wish::Read { file: file.into(), from: 0, len: 100 }) {
            Told::Read(data) => Some(data),
            Told::Failed(_) => None,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn sees_what_it_was_given_and_its_own() {
        let (mut w, card) = world("own", &[], "texts/a.txt");
        assert_eq!(ask(&mut w, Wish::Names), Told::Names(vec![("a.txt".into(), 11)]));
        assert_eq!(read(&mut w, "A.txt").or(read(&mut w, "a.txt")).unwrap(), b"texts/a.txt");
        for bad in ["b.TXT", "c.key", "/other.txt", "../other.txt", "deep/../../other.txt", "./../../../other.txt", "./a\\b", ".", "", "/"] {
            assert_eq!(read(&mut w, bad), None, "{bad}");
        }
        assert_eq!(ask(&mut w, Wish::List(".".into())), Told::Names(vec![]));
        for (file, data) in [("./x/one", "1"), ("./two", "22")] {
            assert_eq!(ask(&mut w, Wish::Save { file: file.into(), data: data.into() }), Told::Written);
        }
        assert_eq!(ask(&mut w, Wish::Append { file: "./two".into(), data: b"3".into() }), Told::Written);
        assert_eq!(ask(&mut w, Wish::List(".".into())), Told::Names(vec![("two".into(), 3), ("x/".into(), 0)]));
        assert_eq!(fs::read(card.join("home/apps/tester/two")).unwrap(), b"223");
        assert!(matches!(ask(&mut w, Wish::Remove("./x".into())), Told::Failed(_)));
        assert_eq!(ask(&mut w, Wish::Remove("./x/one".into())), Told::Written);
        assert_eq!(ask(&mut w, Wish::Remove("./x".into())), Told::Written);
        assert!(matches!(ask(&mut w, Wish::Call { host: "localhost".into(), port: 8080 }), Told::Failed(_)));
        let (Told::Noise(a), Told::Noise(b)) = (ask(&mut w, Wish::Noise), ask(&mut w, Wish::Noise)) else { panic!() };
        assert_ne!(a, b);
        fs::remove_dir_all(card).unwrap();
    }

    #[test]
    fn sees_all_files_if_it_may() {
        let (mut w, card) = world("all", &["files"], "texts/a.txt");
        assert_eq!(read(&mut w, "/other.txt").unwrap(), b"other.txt");
        assert_eq!(read(&mut w, "b.TXT").unwrap(), b"texts/b.TXT");
        fs::create_dir_all(card.join("home/apps/x")).unwrap();
        for closed in [Wish::Save { file: "/new.txt".into(), data: vec![] }, Wish::Remove("/other.txt".into()), Wish::List("/home/apps".into())] {
            assert!(matches!(ask(&mut w, closed), Told::Failed(_)));
        }
        assert_eq!(ask(&mut w, Wish::List("/home".into())), Told::Names(vec![]));
        assert_eq!(read(&mut w, "/../other.txt"), None);
        assert_eq!(ask(&mut w, Wish::List("/texts".into())), Told::Names(vec![("a.txt".into(), 11), ("b.TXT".into(), 11), ("c.key".into(), 11), ("deep/".into(), 0)]));
        fs::remove_dir_all(card).unwrap();
    }

    fn talk(w: &mut World, call: u32) -> (Vec<u8>, Calling) {
        let mut all = Vec::new();
        for _ in 0..2000 {
            let Told::Taken(data, how) = ask(w, Wish::Take { call, len: PIECE }) else { panic!() };
            all.extend(data);
            if matches!(how, Calling::Ended | Calling::Failed(_)) || !all.is_empty() {
                return (all, how);
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing came");
    }

    #[test]
    fn calls() {
        let (mut w, card) = world("calls", &["internet"], "texts/a.txt");
        let echo = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = echo.local_addr().unwrap().port();
        thread::spawn(move || {
            for line in echo.incoming().map_while(Result::ok) {
                let mut data = [0; 5];
                let (mut from, mut to) = (&line, &line);
                if from.read_exact(&mut data).is_ok() {
                    let _ = to.write_all(&data);
                }
            }
        });
        let host = || "localhost".to_string();
        let Told::Call(call) = ask(&mut w, Wish::Call { host: host(), port }) else { panic!() };
        while ask(&mut w, Wish::Say { call, data: b"hello".into() }) != Told::Said(5) {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(talk(&mut w, call).0, b"hello");
        assert_eq!(talk(&mut w, call), (vec![], Calling::Ended));
        assert_eq!(ask(&mut w, Wish::HangUp(call)), Told::HungUp);
        // Whoever only repeats what it hears has no certificate.
        let Told::Call(call) = ask(&mut w, Wish::Secure { host: host(), port }) else { panic!() };
        assert!(matches!(talk(&mut w, call), (_, Calling::Failed(_))));
        w.near = false;
        let Told::Call(call) = ask(&mut w, Wish::Call { host: host(), port }) else { panic!() };
        assert!(matches!(talk(&mut w, call), (_, Calling::Failed(_))));
        fs::remove_dir_all(card).unwrap();
    }

    /// With a computer out there: `cargo test -p flyback-app -- --ignored`.
    #[test]
    #[ignore]
    fn calls_with_tls() {
        let (mut w, card) = world("tls", &["internet"], "texts/a.txt");
        w.near = false;
        let mut get = |host: &str| {
            let Told::Call(call) = ask(&mut w, Wish::Secure { host: host.into(), port: 443 }) else { panic!() };
            let data = format!("HEAD / HTTP/1.0\r\nHost: {host}\r\n\r\n").into_bytes();
            for _ in 0..1000 {
                if ask(&mut w, Wish::Say { call, data: data.clone() }) == Told::Said(data.len()) {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            talk(&mut w, call)
        };
        assert!(get("example.org").0.starts_with(b"HTTP/1."));
        assert!(matches!(get("wrong.host.badssl.com"), (_, Calling::Failed(_))));
        fs::remove_dir_all(card).unwrap();
    }
}
