//! Files from one side to the other over good and bad lines, and with other programs.
use luneo_beam_tty::transfer::{Call, Ear, File, News, PROGRAM, Protocol, SEQUENTIAL, Transfer, Why};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc::{RecvTimeoutError, channel}};
use std::time::{Duration, Instant};

struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }
}

fn some(size: usize, seed: u64) -> Vec<u8> {
    let mut dice = Dice(seed);
    // Many of those that have to be escaped, too.
    (0..size).map(|_| if dice.roll(4) == 0 { [0x18, 0x11, 0x13, 0x0D, 0xFF, b'*', b'A', 0x91][dice.roll(8)] } else { dice.roll(256) as u8 }).collect()
}

/// One side with its files.
struct Side {
    transfer: Transfer,
    sends: Vec<(String, Vec<u8>)>,
    got: Vec<(File, Vec<u8>, bool)>,
    skips: Option<usize>,
    /// Has the beginning of the first file already.
    has: usize,
    news: Vec<News>,
}

impl Side {
    fn receives(how: Protocol) -> Self {
        Self { transfer: Transfer::receive(how, 0), sends: vec![], got: vec![], skips: None, has: 0, news: vec![] }
    }

    fn sends(how: Protocol, files: &[(&str, Vec<u8>)]) -> Self {
        let told = files.iter().map(|(n, d)| File { name: n.as_bytes().into(), size: Some(d.len() as u64), kind: None }).collect();
        Self { transfer: Transfer::send(how, told, 0), sends: files.iter().map(|(n, d)| (n.to_string(), d.clone())).collect(), got: vec![], skips: None, has: 0, news: vec![] }
    }

    fn work(&mut self, now: u64) {
        while let Some(news) = self.transfer.news() {
            match news {
                News::File(f) => {
                    let n = self.got.len();
                    self.got.push((f, vec![], false));
                    if self.skips == Some(n) { self.transfer.skip(now) } else { assert_eq!(self.transfer.take(self.has as u64, now), self.has as u64) }
                }
                News::Data(d) => self.got.last_mut().unwrap().1.extend(d),
                News::End => self.got.last_mut().unwrap().2 = true,
                News::Want { file, at, size } => {
                    let bytes = &self.sends[file].1[at as usize..][..size];
                    self.transfer.give(at, bytes, now);
                }
                news => self.news.push(news),
            }
        }
    }
}

/// `bad`: one of so many bytes gets lost or is another one. Returns the time it took.
fn run(a: &mut Side, b: &mut Side, bad: Option<usize>, seed: u64) -> u64 {
    let mut dice = Dice(seed);
    let mut lines = [VecDeque::new(), VecDeque::new()];
    let mut now = 0;
    while !(a.transfer.is_over() && b.transfer.is_over()) {
        assert!(now < 3_600_000, "it takes too long: {:?} {:?}", a.news, b.news);
        let mut quiet = lines.iter().all(VecDeque::is_empty);
        for (i, side) in [&mut *a, &mut *b].into_iter().enumerate() {
            side.work(now);
            for byte in side.transfer.out() {
                quiet = false;
                match bad.map(|n| dice.roll(n * 2)) {
                    Some(0) => (),
                    Some(1) => lines[i].push_back(byte ^ 1 << dice.roll(8)),
                    _ => lines[i].push_back(byte),
                }
            }
            let n = lines[1 - i].len().min(1 + dice.roll(3000));
            let bytes: Vec<u8> = lines[1 - i].drain(..n).collect();
            if bytes.is_empty() {
                side.transfer.turn(now);
            } else {
                quiet = false;
                side.transfer.feed(&bytes, now);
            }
            side.work(now);
        }
        now += if lines.iter().all(VecDeque::is_empty) && quiet { 100 } else { 1 };
    }
    now
}

const ALL: [Protocol; 5] = [Protocol::Zmodem, Protocol::Ymodem, Protocol::Xmodem, Protocol::Xmodem1k, Protocol::Punter];

fn has_names(how: Protocol) -> bool {
    matches!(how, Protocol::Zmodem | Protocol::Ymodem)
}

fn is_same(how: Protocol, got: &[u8], sent: &[u8]) -> bool {
    match how {
        Protocol::Xmodem | Protocol::Xmodem1k => got.len() >= sent.len() && &got[..sent.len()] == sent && got[sent.len()..].iter().all(|b| *b == 0x1A),
        _ => got == sent,
    }
}

#[test]
fn over_a_good_line() {
    for how in ALL {
        for size in [0, 1, 127, 128, 129, 247, 248, 249, 496, 1024, 1025, 8192, 40_000, 70_001] {
            let files = [("one.prg", some(size, 5)), ("two", some(300, 6)), ("three.d64", vec![])];
            let (mut a, mut b) = (Side::sends(how, &files), Side::receives(how));
            let took = run(&mut a, &mut b, None, size as u64);
            let n = if has_names(how) { 3 } else { 1 };
            let sent: Vec<_> = (0..n).map(News::Sent).chain([News::Done]).collect();
            assert_eq!((&a.news, &b.news), (&sent, &vec![News::Done]), "{how:?} {size}");
            assert_eq!(b.got.len(), n);
            for ((file, got, ended), (name, sent)) in b.got.iter().zip(&files) {
                assert!(*ended && is_same(how, got, sent), "{how:?} {size}: {} of {}", got.len(), sent.len());
                if has_names(how) {
                    assert_eq!((&file.name[..], file.size), (name.as_bytes(), Some(sent.len() as u64)));
                }
            }
            if how == Protocol::Punter {
                assert_eq!(b.got[0].0.kind, Some(PROGRAM));
            }
            assert!(took < 20_000, "{how:?} {size}: {took}");
        }
    }
}

/// Either the file is right in the end or it says that it isn't. Sums of 8 and 16 bits may miss something, those of ZMODEM not.
#[test]
fn over_a_bad_line() {
    for how in ALL {
        let mut whole = 0;
        for seed in 0..30 {
            let files = [("one.prg", some(9000, seed))];
            let (mut a, mut b) = (Side::sends(how, &files), Side::receives(how));
            run(&mut a, &mut b, Some(3000), seed);
            if b.got.first().is_some_and(|(_, _, ended)| *ended) {
                assert!(is_same(how, &b.got[0].1, &files[0].1), "{how:?} {seed}");
                whole += 1;
            } else {
                println!("{how:?} {seed}: {:?} {:?}, {} bytes", a.news, b.news, b.got.first().map_or(0, |g| g.1.len()));
            }
        }
        assert!(whole >= 27, "{how:?}: only {whole} of 30");
    }
}

#[test]
fn begin_in_the_middle_and_skip() {
    let files = [("one", some(20_000, 1)), ("two", some(500, 2)), ("three", some(700, 3))];
    let (mut a, mut b) = (Side::sends(Protocol::Zmodem, &files), Side::receives(Protocol::Zmodem));
    b.skips = Some(1);
    run(&mut a, &mut b, None, 1);
    assert_eq!(a.news, [News::Sent(0), News::Skipped(1), News::Sent(2), News::Done]);
    assert_eq!((b.got[1].2, &b.got[2].1), (false, &files[2].1));
    let (mut a, mut b) = (Side::sends(Protocol::Zmodem, &files[..1]), Side::receives(Protocol::Zmodem));
    b.has = 12_345;
    run(&mut a, &mut b, None, 1);
    assert_eq!(b.got[0].1, files[0].1[12_345..]);
}

#[test]
fn giving_up() {
    for how in ALL {
        // Nobody is there.
        let mut t = Transfer::receive(how, 0);
        if matches!(t.news(), Some(News::File(_))) {
            t.take(0, 0);
        }
        (0..600_000).step_by(500).for_each(|now| t.turn(now));
        assert_eq!((t.is_over(), t.news()), (true, Some(News::Failed(Why::Silent))), "{how:?}");
        // One side gives up, the other one hears it; with Punter it only falls silent.
        let (mut a, mut b) = (Side::sends(how, &[("a", some(5000, 1))]), Side::receives(how));
        a.transfer.cancel();
        run(&mut a, &mut b, None, 1);
        assert_eq!(a.news, [News::Failed(Why::Cancelled)]);
        assert_eq!(b.news, [News::Failed(if how == Protocol::Punter { Why::Silent } else { Why::Cancelled })], "{how:?}");
    }
}

#[test]
fn what_comes_after_the_end_is_for_the_terminal() {
    let mut t = Transfer::receive(Protocol::Zmodem, 0);
    t.feed(b"**\x18B0800000000022d\r\x8A", 0);
    assert_eq!((t.feed(b"OOhello", 0), t.news()), (2, Some(News::Done)));
}

#[test]
fn hears_zmodem() {
    let sign = b"rz\r***\x18B00000000000000\r\x8A\x11";
    for cut in 0..12 {
        let mut ear = Ear::default();
        let first = ear.hear(&sign[..cut]);
        let heard = first.or_else(|| ear.hear(&sign[cut..]).map(|(n, c)| (n + cut, c)));
        assert_eq!(heard, Some((10, Call::Sends)), "{cut}");
    }
    assert_eq!(Ear::default().hear(b"**\x18B0100000023be50"), Some((6, Call::Waits)));
    assert_eq!(Ear::default().hear(b"** B00 *\x18B00"), None);
}

/// Whatever comes: no panic, and never endless answers.
#[test]
fn anything() {
    let mut dice = Dice(3);
    const PARTS: &[&[u8]] = &[
        b"**\x18B", b"*\x18A", b"*\x18C", b"\x18h", b"\x18i", b"\x18k", b"\x01\x01\xFE", b"\x02\x00\xFF", b"\x04", b"\x06", b"\x15", b"C", b"GOO", b"ACK", b"S/B", b"SYN", b"BAD", b"**\x18B0100000023be50\r\n", b"**\x18B00000000000000\r\n",
        b"**\x18B0900000000a87c\r\n",
    ];
    for how in ALL {
        for round in 0..300 {
            let mut side = if round % 2 == 0 { Side::receives(how) } else { Side::sends(how, &[("a", some(3000, 1))]) };
            for now in 0..200 {
                side.work(now * 700);
                assert!(side.transfer.out().len() < 50_000);
                match dice.roll(4) {
                    0 => side.transfer.turn(now * 700),
                    1 => drop(side.transfer.feed(&some(dice.roll(300), now), now * 700)),
                    _ => drop(side.transfer.feed(PARTS[dice.roll(PARTS.len())], now * 700)),
                }
            }
        }
    }
}

/// With another program at its input and output.
fn with(command: &mut Command, side: &mut Side) -> String {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (mut input, mut output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(n @ 1..) = output.read(&mut buffer) {
            if tx.send(buffer[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut errors = child.stderr.take().unwrap();
    let said = std::thread::spawn(move || {
        let mut s = vec![];
        let _ = errors.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let start = Instant::now();
    let now = || start.elapsed().as_millis() as u64;
    while !side.transfer.is_over() && now() < 60_000 {
        side.work(now());
        let out = side.transfer.out();
        let _ = input.write_all(&out).and_then(|_| input.flush());
        side.work(now());
        match rx.recv_timeout(Duration::from_millis(if out.is_empty() { 50 } else { 0 })) {
            Ok(bytes) => drop(side.transfer.feed(&bytes, now())),
            Err(RecvTimeoutError::Timeout) => side.transfer.turn(now()),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    side.work(now());
    let _ = input.write_all(&side.transfer.out());
    drop(input);
    let status = child.wait().unwrap();
    println!("{command:?}: {status}, {} ms", now());
    said.join().unwrap()
}

/// `cargo test -p luneo-beam-tty --test transfer -- --ignored lrzsz`
#[test]
#[ignore = "needs lrzsz"]
fn lrzsz() {
    let dir = std::env::temp_dir().join(format!("beam-lrzsz-{}", std::process::id()));
    let (from, to) = (dir.join("from"), dir.join("to"));
    std::fs::create_dir_all(&from).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    let files = [("one.prg", some(174_848, 1)), ("two words", some(1000, 2)), ("empty", vec![])];
    files.iter().for_each(|(n, d)| std::fs::write(from.join(n), d).unwrap());
    let names: Vec<_> = files.iter().map(|f| f.0).collect();
    for (how, sz, rz) in [
        (Protocol::Zmodem, &["--zmodem"][..], &["--zmodem"][..]),
        (Protocol::Zmodem, &["--zmodem", "-o"], &["--zmodem", "-e"]),
        (Protocol::Zmodem, &["--zmodem", "-e"], &["--zmodem", "-B", "4096"]),
        (Protocol::Ymodem, &["--ymodem"], &["--ymodem"]),
        (Protocol::Xmodem, &["--xmodem"], &["--xmodem", "-c"]),
        (Protocol::Xmodem1k, &["--xmodem", "-k"], &["--xmodem"]),
    ] {
        let batch = has_names(how);
        let count = if batch { 3 } else { 1 };
        let mut side = Side::receives(how);
        let said = with(Command::new("lrzsz-sz").args(sz).args(&names[..count]).current_dir(&from), &mut side);
        assert_eq!(side.news, [News::Done], "{sz:?} {said}");
        assert_eq!(side.got.len(), count, "{said}");
        side.got.iter().zip(&files).for_each(|((f, got, ended), (n, d))| {
            assert!(*ended && is_same(how, got, d) && (!batch || f.name == n.as_bytes()), "{sz:?} {n} {}: {said}", got.len());
        });

        let mut side = Side::sends(how, &files[..count]);
        let mut command = Command::new("lrzsz-rz");
        command.args(rz).arg("-y").current_dir(&to);
        if !batch {
            command.arg("one.prg");
        }
        let said = with(&mut command, &mut side);
        assert_eq!(side.news.last(), Some(&News::Done), "{rz:?} {:?} {said}", side.news);
        files[..count].iter().for_each(|(n, d)| assert!(is_same(how, &std::fs::read(to.join(n)).unwrap(), d), "{rz:?} {n}: {said}"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What is between `side` and the other program, with a clock of its own: it goes on only when both have nothing to do but wait, however long the
/// computer takes for the rest.
#[derive(Default)]
struct Between {
    to_other: VecDeque<u8>,
    from_other: Vec<u8>,
    now: u64,
    /// The other one waits for a byte, at most until then.
    waits: Option<u64>,
    is_over: bool,
}

#[derive(Default)]
struct Line {
    between: Mutex<Between>,
    changed: Condvar,
}

/// How the program of 1985 behaves: a word counts when it is quiet after it, and what isn't expected is thrown away.
struct Original(Arc<Line>);

impl Drop for Original {
    fn drop(&mut self) {
        self.0.between.lock().unwrap_or_else(PoisonError::into_inner).is_over = true;
        self.0.changed.notify_all();
    }
}

fn sums(bytes: &[u8]) -> [u8; 4] {
    let (mut add, mut turn) = (0u16, 0u16);
    for b in bytes {
        add = add.wrapping_add(*b as u16);
        turn = (turn ^ *b as u16).rotate_left(1);
    }
    [add as u8, (add >> 8) as u8, turn as u8, (turn >> 8) as u8]
}

impl Original {
    fn get(&mut self, ms: u64) -> Option<u8> {
        let mut between = self.0.between.lock().unwrap();
        let until = between.now + ms;
        while between.to_other.is_empty() && between.now < until {
            between.waits = Some(until);
            self.0.changed.notify_all();
            between = self.0.changed.wait(between).unwrap();
        }
        between.waits = None;
        between.to_other.pop_front()
    }

    fn say(&self, bytes: &[u8]) {
        self.0.between.lock().unwrap().from_other.extend(bytes);
    }

    fn accept(&mut self, words: &[&str]) -> Option<String> {
        let mut last = [0; 3];
        let mut found = None;
        loop {
            let Some(b) = self.get(if found.is_some() { 60 } else { 1000 }) else { return found };
            last = [last[1], last[2], b];
            found = words.iter().find(|w| w.as_bytes() == last).map(|w| w.to_string());
        }
    }

    /// Says it until one of these words comes.
    fn ask(&mut self, say: &str, words: &[&str]) -> String {
        for _ in 0..40 {
            self.say(say.as_bytes());
            if let Some(word) = self.accept(words) {
                return word;
            }
        }
        panic!("no answer to {say:?}");
    }

    fn send_blocks(&mut self, blocks: &[Vec<u8>], first: &str) {
        let mut say = first;
        for (i, data) in blocks.iter().enumerate() {
            let next = blocks.get(i + 1).map_or(0, |b| b.len() + 7) as u8;
            let number = if i + 1 == blocks.len() { 0xFF00 | i as u16 } else { i as u16 }.to_le_bytes();
            let mut block = [&[next, number[0], number[1]], &data[..]].concat();
            block.splice(..0, sums(&block));
            // The word GOO judges the block before.
            assert_eq!(self.ask(say, &["GOO", "BAD", "S/B"]), "GOO", "the line is good");
            say = "";
            self.ask("ACK", &["S/B"]);
            self.say(&block);
        }
        self.ask("", &["GOO"]);
        self.ask("ACK", &["S/B"]);
        self.ask("SYN", &["SYN"]);
        for _ in 0..3 {
            self.say(b"S/B");
            self.accept(&[]);
        }
    }

    fn send(mut self, data: &[u8]) {
        self.send_blocks(&[vec![2]], "GOO");
        let blocks: Vec<_> = [vec![]].into_iter().chain(data.chunks(248).map(Vec::from)).collect();
        self.send_blocks(&blocks, "");
    }

    fn receive_blocks(&mut self, mut size: usize) -> Vec<u8> {
        let mut all = vec![];
        loop {
            self.ask("GOO", &["ACK"]);
            self.say(b"S/B");
            let block: Vec<u8> = (0..size).map(|i| self.get(1000).unwrap_or_else(|| panic!("byte {i} of {size} is missing"))).collect();
            assert_eq!(sums(&block[4..]), block[..4]);
            all.extend(&block[7..]);
            size = block[4] as usize;
            if block[6] == 0xFF {
                break;
            }
        }
        self.ask("GOO", &["ACK"]);
        self.ask("S/B", &["SYN"]);
        // It wants the word only once.
        self.ask("SYN", &["S/B"]);
        all
    }

    fn receive(mut self) -> (Vec<u8>, Vec<u8>) {
        (self.receive_blocks(8), self.receive_blocks(7))
    }
}

/// `side` against the other program in a thread of its own.
fn against<T: Send + 'static>(side: &mut Side, other: impl FnOnce(Original) -> T + Send + 'static) -> T {
    let line = Arc::new(Line::default());
    let thread = std::thread::spawn({
        let original = Original(line.clone());
        move || other(original)
    });
    let mut between = line.between.lock().unwrap();
    while !side.transfer.is_over() && between.now < 600_000 {
        // It has read all there was, and has said what it has to say to that.
        between = line.changed.wait_while(between, |b| !b.is_over && (b.waits.is_none() || !b.to_other.is_empty() || b.waits <= Some(b.now))).unwrap();
        let (heard, now) = (core::mem::take(&mut between.from_other), between.now);
        if heard.is_empty() {
            side.transfer.turn(now);
        } else {
            side.transfer.feed(&heard, now);
        }
        side.work(now);
        let out = side.transfer.out();
        side.work(now);
        if heard.is_empty() && out.is_empty() {
            between.now += 1;
        }
        between.to_other.extend(out);
        line.changed.notify_all();
    }
    // Nobody answers any more.
    while !between.is_over {
        between = line.changed.wait_while(between, |b| !b.is_over && (b.waits.is_none() || !b.to_other.is_empty() || b.waits <= Some(b.now))).unwrap();
        between.now += 1;
        line.changed.notify_all();
    }
    drop(between);
    thread.join().unwrap()
}

#[test]
fn punter_with_the_original() {
    std::thread::scope(|s| {
        for size in [1, 248, 249, 3000] {
            s.spawn(move || {
                let data = some(size, 4);
                let mut side = Side::receives(Protocol::Punter);
                let sent = data.clone();
                against(&mut side, move |o| o.send(&sent));
                assert_eq!((&side.news[..], side.got.len()), (&[News::Done][..], 1), "{size}");
                assert_eq!((side.got[0].0.kind, &side.got[0].1), (Some(SEQUENTIAL), &data), "{size}");
            });
            s.spawn(move || {
                let data = some(size, 4);
                let mut side = Side::sends(Protocol::Punter, &[("a", data.clone())]);
                let (kind, got) = against(&mut side, |o| o.receive());
                assert_eq!((kind, got), (vec![PROGRAM], data), "{size}");
                assert_eq!(side.news, [News::Sent(0), News::Done], "{size}");
            });
        }
    });
}
