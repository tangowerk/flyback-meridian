//! Plays sets (.zip) and keeps some of the pictures, to look through many at once:
//! `cargo run --release -p luneo-beam-neogeo --example shots BIOS.zip FOLDER SECONDS[,SECONDS...] GAME.zip...`
//! writes FOLDER/GAME-SECONDS.ppm. A coin comes after 8 s, then start and the first button now and then. With `SOUND=1` also FOLDER/GAME.raw, 55,555 samples a second.

use std::io::Write;
use std::sync::Arc;

use luneo_beam_neogeo::board::{Bios, Held};
use luneo_beam_neogeo::cart::Cart;
use luneo_beam_neogeo::{HEIGHT, NeoGeo, WIDTH};
use luneo_beam_zip::{Entry, Look, Unpack};

fn list(zip: &[u8]) -> Vec<Entry> {
    let mut look = Look::new(zip.len() as u64);
    loop {
        let (at, room) = look.rest();
        let n = room.len();
        room.copy_from_slice(&zip[at as usize..][..n]);
        look.add(n);
        if let Some(all) = look.poll().expect("a .zip") {
            return all;
        }
    }
}

fn unpack(zip: &[u8], entry: &Entry) -> Vec<u8> {
    let mut unpack = Unpack::new(entry, usize::MAX).expect("a file");
    while !unpack.step(zip).expect("whole") {}
    unpack.finish()
}

pub fn words(bytes: &[u8]) -> Vec<u16> {
    bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
}

fn bios(path: &str) -> Bios {
    let zip = std::fs::read(path).expect("the BIOS");
    let all = list(&zip);
    let get = |names: &[&str]| names.iter().find_map(|n| all.iter().find(|e| e.name.eq_ignore_ascii_case(n))).map(|e| unpack(&zip, e)).unwrap_or_default();
    let own = std::env::var("BIOS").unwrap_or("sp-s2.sp1".into());
    Bios { program: words(&get(&[&own])), rows: get(&["000-lo.lo"]), letters: get(&["sfix.sfix", "sfix.sfx"]), sound: get(&["sm1.sm1"]) }
}

fn cart(zip: &[u8], skip: &[String]) -> Result<Cart, String> {
    let all: Vec<_> = list(zip).into_iter().filter(|e| !skip.contains(&e.name.to_lowercase())).collect();
    let mut cart = Cart::default();
    let targets = cart.plan(&all.iter().map(|e| (e.name.as_str(), e.size as usize)).collect::<Vec<_>>())?;
    for (entry, target) in all.iter().zip(targets) {
        if let Some(target) = target {
            cart.put(target, 0, &unpack(zip, entry));
        }
    }
    let game = cart.settle();
    if game && cart.is_elsewhere() {
        return Err("for another machine".into());
    }
    if cart.is_locked() {
        return Err("its sprites are encrypted".into());
    }
    cart.arrange(0, usize::MAX >> 8);
    if game { Ok(cart) } else { Err("no program of a game".into()) }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [board, folder, times, games @ ..] = &args[..] else { panic!("BIOS.zip FOLDER SECONDS GAME.zip...") };
    let skip: Vec<String> = list(&std::fs::read(board).unwrap()).into_iter().map(|e| e.name.to_lowercase()).collect();
    let board = Arc::new(bios(board));
    let times: Vec<usize> = times.split(',').map(|t| t.parse().unwrap()).collect();
    for path in games {
        let name = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().into_owned();
        let cart = match cart(&std::fs::read(path).unwrap(), &skip) {
            Ok(cart) => cart,
            Err(why) => {
                println!("{name}: {why}");
                continue;
            }
        };
        let mut machine = NeoGeo::new(Arc::new(cart), board.clone());
        let (begun, mut slowest, mut loudest, mut shared) = (std::time::Instant::now(), 0.0f64, 0, 0.0);
        let mut sound = std::env::var("SOUND").is_ok().then(|| std::fs::File::create(format!("{folder}/{name}.raw")).unwrap());
        let last = times[times.len() - 1] * 59;
        for n in 0..=last {
            let one = std::time::Instant::now();
            let mut held = Held::default();
            if n > 8 * 59 {
                match n % 120 {
                    0..8 if n < 14 * 59 => held.coins = 1,
                    40..48 => held.buttons = 1,
                    n if n % 20 < 6 && n > 60 => held.pads[0] = 0x10,
                    _ => {}
                }
            }
            machine.run_picture_with(held, &mut |jobs| {
                let one = std::time::Instant::now();
                jobs.iter_mut().for_each(|job| job());
                shared += one.elapsed().as_secs_f64();
            });
            let took = one.elapsed().as_secs_f64();
            slowest = slowest.max(took);
            if std::env::var("TIMES").is_ok() {
                println!("{n} {:.2}", took * 1000.0);
            }
            loudest = loudest.max(machine.board.sound.out.iter().map(|s| s[0].unsigned_abs()).max().unwrap_or(0));
            if let Some(file) = &mut sound {
                file.write_all(&machine.board.sound.out.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
            }
            machine.board.sound.out.clear();
            if n % 59 == 0 && times.contains(&(n / 59)) {
                let mut out = format!("P6 {WIDTH} {HEIGHT} 255\n").into_bytes();
                out.extend(machine.board.video.frame.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]));
                std::fs::write(format!("{folder}/{name}-{:03}.ppm", n / 59), out).unwrap();
            }
        }
        println!("{name}: {:.2} ms a picture, {:.2} of them what several processors can do, {:.2} the longest, loudest {loudest}", begun.elapsed().as_secs_f64() * 1000.0 / last as f64, shared * 1000.0 / last as f64, slowest * 1000.0);
    }
}
