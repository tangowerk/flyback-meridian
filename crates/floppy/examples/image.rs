//! `image FROM TO`: a file of a disk as another one, without the shell: .adf, .d64, .img, .g64, .scp. For comparing with what other programs make of it.

use flyback_floppy::{Code, FORMATS, Format, Reading, Sectors, Turn, format::{C1541, recognise}, g64, scp::{self, File, Head}};

fn code(path: &str) -> Code {
    if path.ends_with("adf") { Code::Amiga } else if path.ends_with("d64") || path.ends_with("g64") { Code::Commodore } else { Code::Ibm }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = &args[..] else { panic!("image FROM TO [FORMAT]") };
    let data = std::fs::read(from).unwrap();
    let one = |turn| Reading { hz: scp::HZ, turns: vec![turn], index: true };
    let heard = |cylinder: u8, head: u8| -> Option<Reading> {
        if from.ends_with("scp") {
            let file = Head::read(&data).expect("a .scp");
            let (at, _) = file.track(cylinder, head)?;
            file.reading(data.get(at as usize..)?)
        } else if from.ends_with("g64") {
            let (bits, _) = g64::File::read(&data).expect("a .g64").track(cylinder).filter(|_| head == 0)?;
            Some(one(Turn::of(&bits, scp::HZ / 5, 0)))
        } else {
            let f: Format = Format::of_size(code(from), data.len() as u64).expect("a size that is known");
            (cylinder < f.cylinders && head < f.heads).then(|| one(f.turn(&f.lay(cylinder, head, &data[f.place(cylinder, head)], *b"FB"), cylinder, scp::HZ / 5, scp::HZ)))
        }
    };
    if to.ends_with("scp") {
        let mut file = File::default();
        for (cylinder, head) in (0..84).flat_map(|c| [(c, 0), (c, 1)]) {
            if let Some(heard) = heard(cylinder, head) {
                file.add(cylinder, head, &heard);
            }
        }
        return std::fs::write(to, file.pieces(false).collect::<Vec<_>>().concat()).unwrap();
    }
    if to.ends_with("g64") {
        let all: Vec<_> = (0..42).filter_map(|c| heard(c, 0).and_then(|h| g64::turn(&h, c)).map(|(bits, speed)| (c, bits, speed))).collect();
        return std::fs::write(to, g64::write(&all)).unwrap();
    }
    let format = match code(to) {
        Code::Commodore => C1541,
        code => {
            let (_, cells, first) = recognise(&heard(0, 0).unwrap()).expect("sectors");
            let most = first.0.iter().filter(|s| s.good).count();
            let sides = 1 + u8::from(heard(0, 1).and_then(|h| recognise(&h)).is_some_and(|k| k.2.0.iter().any(|s| s.head == 1)));
            let wide = heard(60, 0).and_then(|h| recognise(&h)).is_none();
            *FORMATS.iter().find(|f| f.code == code && f.cells == cells && usize::from(f.sectors) == most && f.heads == sides && f.wide == wide).expect("a kind of disk that is known")
        }
    };
    let mut out = Vec::new();
    for (cylinder, head) in (0..format.cylinders).flat_map(|c| (0..format.heads).map(move |h| (c, h))) {
        let mut all = Sectors::default();
        if let Some(heard) = heard(cylinder, head) {
            format.find(&heard, (cylinder, head), &mut all);
        }
        for n in all.missing(&format, cylinder) {
            eprintln!("{cylinder}.{head}: sector {n} can't be read");
        }
        out.extend(all.bytes(&format, cylinder));
    }
    std::fs::write(to, out).unwrap();
}
