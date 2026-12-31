//! Cases for a comparison with another emulator; scripts/m68040-qemu.py does the rest. `make KIND FIRST FILE` writes an image of memory,
//! `show KIND FIRST -` writes them down, `check KIND FIRST FILE` compares what became of it there with what becomes of it here, and with
//! a fifth word adds the results to that file, for the tests that don't need the other one.
//! `steps KIND NUMBER SLOT` runs a single one and tells what each instruction does.

#[path = "../tests/cases/mod.rs"]
mod cases;

use cases::*;
use std::collections::BTreeMap;
use std::io::Write;

fn kind(name: &str) -> Kind {
    match name {
        "any" => Kind::Any,
        "supervisor" => Kind::Supervisor,
        "many" => Kind::Many,
        "float" => Kind::Float,
        "floatrest" => Kind::FloatRest,
        "mmu" => Kind::Mmu,
        _ => panic!("which kind is {name}?"),
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [what, name, seed, slot] = &args[..]
        && what == "steps"
    {
        // SLOT is the hexadecimal place that `show` tells, or 0 for the first one: a case has other addresses in each.
        let slot = usize::from_str_radix(slot, 16).unwrap().saturating_sub(SLOTS as usize) >> 12;
        let maker = Maker::new();
        let case = maker.case(kind(name), seed.parse().unwrap(), slot).expect("a case");
        println!("{}", show(&case));
        let mut image = maker.image([]);
        image[case.slot as usize..][..SLOT as usize].copy_from_slice(&case.page);
        image[case.extra_at as usize..][..case.extra.len()].copy_from_slice(&case.extra);
        set_long(&mut image, CURRENT, case.slot);
        set_long(&mut image, END, case.slot + SLOT);
        return steps(image);
    }
    let record = args.get(4);
    let [what, name, first, file] = &args[..args.len().min(4)] else { panic!("make|show|check KIND FIRST FILE or steps KIND NUMBER SLOT") };
    let maker = Maker::new();
    let (cases, next) = make(&maker, kind(name), first.parse().unwrap());
    println!("{} cases, next {next}", cases.len());
    let image = maker.image(cases.iter().map(|(_, c)| c));
    if what == "make" {
        return std::fs::write(file, image).unwrap();
    }
    if what == "show" {
        return cases.iter().for_each(|(seed, c)| println!("{:x} case {seed}: {}", c.slot, show(c)));
    }
    let ours = run(image);
    let theirs = std::fs::read(file).unwrap();
    let mut kinds: BTreeMap<String, (u32, String)> = BTreeMap::new();
    let mut wrong = 0;
    for (seed, c) in &cases {
        let differences = compare(c, &ours, &theirs);
        if !differences.is_empty() {
            wrong += 1;
            let code = c.page[(c.at[0] - c.slot) as usize..][..2].try_into().map(u16::from_be_bytes).unwrap();
            let e = kinds.entry(format!("{:04x} {}", code & 0xFFC0, differences[0].split(' ').next().unwrap())).or_default();
            e.0 += 1;
            if e.1.is_empty() {
                e.1 = format!("  case {seed}: {}\n    {}", show(c), differences.join("\n    "));
            }
        }
    }
    println!("{wrong} of {} are different", cases.len());
    for (k, (n, text)) in kinds.iter().take(if std::env::var("ALL").is_ok() { 1000 } else { 25 }) {
        println!("{k}: {n}\n{text}");
    }
    if let Some(file) = record {
        // For the tests without QEMU, and only what is the same in both.
        assert!(wrong == 0, "not recorded");
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(file).unwrap();
        let bytes = pack(&cases.iter().map(|(seed, c)| (*seed, sum(c, &ours))).collect::<Vec<_>>());
        file.write_all(&bytes).unwrap();
    }
}
