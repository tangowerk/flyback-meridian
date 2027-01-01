//! For a comparison with others: writes of each picture the mean colours of 32x28 blocks. `blocks PICTURES FILE OUT`

use flyback_megadrive::pad::Device;
use flyback_megadrive::{LEFT, MegaDrive};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, pictures, file, out] = &args[..] else { return eprintln!("blocks PICTURES FILE OUT") };
    let machine = std::fs::read(file).map_err(|e| e.to_string()).and_then(|data| MegaDrive::new(&data, None));
    let mut machine = match machine {
        Ok(machine) => machine,
        Err(e) => return eprintln!("{file}: {e}"),
    };
    let mut all = Vec::new();
    for _ in 0..pictures.parse().unwrap_or(1) {
        machine.hold([Device::Six(0), Device::Six(0)]);
        machine.run_picture(&mut Vec::new());
        let above = (machine.region().height() - 224) / 2;
        for row in 0..28 {
            let mut sums = [[0u32; 4]; 32];
            for y in 0..8 {
                let (line, is_wide) = machine.line(above + 8 * row + y);
                let each = if is_wide { 10 } else { 8 };
                for (sum, dots) in sums.iter_mut().zip(line[LEFT..].chunks(each)) {
                    for c in dots {
                        *sum = [sum[0] + (c >> 16 & 255), sum[1] + (c >> 8 & 255), sum[2] + (c & 255), sum[3] + 1];
                    }
                }
            }
            all.extend(sums.iter().flat_map(|s| [0, 1, 2].map(|i| (s[i] / s[3].max(1)) as u8)));
        }
    }
    if let Err(e) = std::fs::write(out, all) {
        eprintln!("{out}: {e}");
    }
}
