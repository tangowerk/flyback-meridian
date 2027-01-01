//! Which programs write colours while the beam is in the picture, and where: each runs twice, with and without the dots that come of it. `dots PICTURES FILE…` says for each in how many pictures there
//! are some, how many in all, how many of them alone in their line, and at which columns most are.

use flyback_megadrive::pad::{Device, buttons};
use flyback_megadrive::{LEFT, MegaDrive, WIDTH};

fn main() {
    let mut args = std::env::args().skip(1);
    let pictures: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(3000);
    for path in args {
        let name = std::path::Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let Some(mut with) = std::fs::read(&path).ok().and_then(|data| MegaDrive::new(&data, None).ok()) else { continue };
        let mut without = with.clone();
        without.set_dots(false);
        let (mut some, mut all, mut alone, mut row, mut longest) = (0, 0, 0, 0, 0);
        let mut columns = std::collections::BTreeMap::new();
        for n in 1..=pictures {
            let held = match n % 120 {
                0..6 if n > 200 => buttons::START,
                40..46 if n > 400 => buttons::A,
                80..86 if n > 400 => buttons::C,
                _ => 0,
            };
            for machine in [&mut with, &mut without] {
                machine.hold([Device::Six(held), Device::Six(0)]);
                machine.run_picture(&mut Vec::new());
            }
            let (above, lines) = with.picture();
            let before = all;
            for y in above..above + lines {
                let ((a, wide), (b, _)) = (with.line(y), without.line(y));
                let inside = LEFT..(LEFT + if wide { 320 } else { 256 }).min(WIDTH);
                let found: Vec<usize> = inside.filter(|x| a[*x] != b[*x]).collect();
                all += found.len();
                alone += (found.len() == 1) as usize;
                found.iter().for_each(|x| *columns.entry(x - LEFT).or_insert(0usize) += 1);
            }
            (some, row) = if all > before { (some + 1, row + 1) } else { (some, 0) };
            longest = longest.max(row);
        }
        let mut most: Vec<_> = columns.into_iter().collect();
        most.sort_by_key(|(_, n)| usize::MAX - n);
        most.truncate(5);
        println!("{some} {name} in a row {longest} dots {all} alone {alone} at {most:?}");
    }
}
