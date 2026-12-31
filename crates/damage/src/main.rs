//! `damage list`, `damage TARGET SECONDS [FOLDER] [SEED]`: looks for input that does harm, and keeps in FOLDER what went another way than all before
//! (`good/`) and what did harm (`bad/`). Several at once share a folder. `damage case TARGET FILE...`: only these.
//! `damage small TARGET FILE`: makes one that does harm as short as it can.

use luneo_beam_damage::{Target, check, listen, memory, random::Random, seen, targets};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A case that takes longer has no end, also on a machine that is busy with something else.
const LONGEST: Duration = Duration::from_secs(60);
/// How often it looks at what others in the same folder have found.
const SHARED: Duration = Duration::from_secs(20);
/// As much as the kernel gives core 0.
const STACK: usize = 4 << 20;

static CASES: AtomicU64 = AtomicU64::new(0);

fn sum(data: &[u8]) -> u64 {
    data.iter().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01B3))
}

/// What is the same about two that fail in the same way.
fn sign(why: &str) -> String {
    let place = why.splitn(3, ':').take(2).collect::<Vec<_>>().join("_");
    let place = place.rsplit("crates/").next().unwrap_or("").rsplit("registry/src/").next().unwrap_or("");
    let text: String = place.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' }).collect();
    if why.starts_with("memory") { "memory".into() } else { text }
}

fn look(target: &'static Target, time: Duration, folder: &Path, seed: u64) {
    let (good, bad) = (folder.join("good"), folder.join("bad"));
    std::fs::create_dir_all(&good).unwrap();
    std::fs::create_dir_all(&bad).unwrap();
    // It is written for every case: not to a disk.
    let now = std::env::temp_dir().join(format!("luneo-beam-damage-{}-{seed}", target.name));
    // What ended the program last time: a stack that was too small, no memory, no end.
    if let Some(data) = std::fs::read(&now).ok().and_then(|d| Some(d.get(8..)?.to_vec())) {
        std::fs::write(bad.join(format!("end-{:016x}", sum(&data))), data).unwrap();
    }
    let file = std::fs::File::create(&now).unwrap();
    let started = Instant::now();
    std::thread::spawn(move || {
        let (mut last, mut since) = (0, Instant::now());
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let n = CASES.load(Relaxed);
            if n != last {
                (last, since) = (n, Instant::now());
            } else if since.elapsed() > LONGEST && n > 0 {
                eprintln!("{}: no end", target.name);
                std::process::abort();
            }
        }
    });
    let mut random = Random(seed.wrapping_mul(0x1234_5678_9ABC_DEF1) ^ started.elapsed().as_nanos() as u64);
    let (mut known, mut cases, mut names) = (Vec::new(), Vec::<Vec<u8>>::new(), std::collections::BTreeSet::new());
    let mut faults = BTreeMap::<String, usize>::new();
    let (mut slowest, mut most_news) = ((Duration::ZERO, 0), Vec::<usize>::new());
    let mut waiting: Vec<(Vec<u8>, bool)> = (target.seeds)().into_iter().map(|d| (d, true)).collect();
    let (mut n, mut looked, mut said) = (0u64, Instant::now() - SHARED, Instant::now());
    while started.elapsed() < time {
        // What the others have found.
        if looked.elapsed() > SHARED {
            looked = Instant::now();
            for f in std::fs::read_dir(&good).unwrap().flatten() {
                if names.insert(f.file_name())
                    && let Ok(data) = std::fs::read(f.path())
                {
                    waiting.push((data, false));
                }
            }
        }
        let (data, is_new) = waiting.pop().unwrap_or_else(|| {
            // One of the last ones, or any.
            let len = cases.len();
            let i = if random.below(3) == 0 { len - 1 - random.below(len.min(50)) } else { random.below(len) };
            let mut data = cases[i].clone();
            let pairs = if random.below(2) == 0 { seen::pairs() } else { Vec::new() };
            let other = random.below(len);
            random.damage(&mut data, &cases[other], &pairs, target.longest);
            (data, true)
        });
        use std::os::unix::fs::FileExt;
        file.write_all_at(&(data.len() as u64).to_le_bytes(), 0).and_then(|()| file.write_all_at(&data, 8)).and_then(|()| file.set_len(8 + data.len() as u64)).unwrap();
        seen::clear();
        let begin = Instant::now();
        let done = check(target, &data);
        let took = begin.elapsed();
        CASES.fetch_add(1, Relaxed);
        n += 1;
        if took > slowest.0 {
            slowest = (took, data.len());
            if took > Duration::from_millis(500) {
                std::fs::write(folder.join(format!("slow-{seed}")), &data).unwrap();
            }
        }
        if let Err(why) = done {
            let sign = sign(&why);
            let count = faults.entry(sign.clone()).or_default();
            *count += 1;
            if *count == 1 {
                println!("{}: {why}", target.name);
            }
            let path = bad.join(&sign);
            if std::fs::metadata(&path).map_or(true, |m| m.len() > data.len() as u64) {
                std::fs::write(path, &data).unwrap();
            }
            continue;
        }
        let news = seen::news(&mut known);
        if news > 0 || cases.is_empty() {
            if is_new && seen::places() > 0 {
                let name = format!("{:016x}", sum(&data));
                std::fs::write(good.join(&name), &data).unwrap();
                names.insert(name.into());
            }
            cases.push(data);
            most_news.push(news);
        }
        if said.elapsed() > Duration::from_secs(600) {
            said = Instant::now();
            println!("{}: {n} cases, {} kept", target.name, cases.len());
        }
    }
    drop(file);
    _ = std::fs::remove_file(now);
    let places = known.iter().filter(|k| **k != 0).count();
    println!("{}: {n} cases in {} s, {} kept, {places} of {} places, the slowest {:?} for {} bytes, {} kinds of harm", target.name, started.elapsed().as_secs(), cases.len(), known.len(), slowest.0, slowest.1, faults.len());
}

fn small(target: &'static Target, path: &Path) {
    let mut data = std::fs::read(path).unwrap();
    (target.seeds)();
    let want = sign(&check(target, &data).expect_err("it does no harm"));
    let fails = |d: &[u8]| check(target, d).is_err_and(|why| sign(&why) == want);
    let mut size = data.len() / 2;
    while size > 0 {
        let mut at = 0;
        while at < data.len() {
            let mut less = data.clone();
            less.drain(at..(at + size).min(data.len()));
            if fails(&less) { data = less } else { at += size }
        }
        size /= 2;
    }
    for i in 0..data.len() {
        let old = std::mem::replace(&mut data[i], 0);
        if !fails(&data) {
            data[i] = old;
        }
    }
    std::fs::write(path.with_extension("small"), &data).unwrap();
    println!("{:?}\n{}", check(target, &data), data.escape_ascii());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let find = |name: &str| targets::all().find(|t| t.name == name).unwrap_or_else(|| panic!("no target {name}"));
    let job: Box<dyn FnOnce() + Send> = match args[..] {
        ["list"] => return targets::all().for_each(|t| println!("{}", t.name)),
        ["case", name, ..] => {
            let (target, files): (_, Vec<PathBuf>) = (find(name), args[2..].iter().map(PathBuf::from).collect());
            Box::new(move || {
                (target.seeds)();
                for f in files {
                    memory::TELL.store(target.memory as isize, Relaxed);
                    let begin = Instant::now();
                    println!("{}: {:?} in {:?}", f.display(), check(target, &std::fs::read(&f).unwrap()), begin.elapsed());
                }
            })
        }
        ["small", name, file] => {
            let (target, file) = (find(name), PathBuf::from(file));
            Box::new(move || small(target, &file))
        }
        [name, seconds, ..] => {
            let (target, time) = (find(name), Duration::from_secs(seconds.parse().unwrap()));
            let folder = PathBuf::from(args.get(2).map_or_else(|| format!("target/damage/{name}"), |f| f.to_string()));
            let seed = args.get(3).map_or(1, |s| s.parse().unwrap());
            Box::new(move || look(target, time, &folder, seed))
        }
        _ => panic!("damage list | TARGET SECONDS [FOLDER] [SEED] | case TARGET FILE... | small TARGET FILE"),
    };
    listen();
    std::thread::Builder::new().stack_size(STACK).spawn(job).unwrap().join().unwrap();
}
