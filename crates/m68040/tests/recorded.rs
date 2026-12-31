//! Made-up programs whose results are known: scripts/m68040-qemu.py ran them in QEMU, too, and `--record` wrote down what was the same in
//! both. Here they run again without QEMU. If one fails: `examples/cases.rs` shows it, and the script with `--first` tells what QEMU has.
//! After a change of the generator the numbers mean other programs: then they have to be recorded again.

mod cases;

use cases::*;

/// The images PART, PART + 4, ... of a recording.
fn replay(kind: Kind, recorded: &[u8], part: usize) {
    let maker = Maker::new();
    let images = unpack(recorded);
    assert!(images.len() > part);
    for image in images.iter().skip(part).step_by(4) {
        let case = |(i, (seed, _)): (usize, &(u32, u32))| maker.case(kind, *seed, i).unwrap_or_else(|| panic!("no case {seed} any more"));
        let cases: Vec<_> = image.iter().enumerate().map(case).collect();
        let ours = run(maker.image(&cases));
        let wrong: Vec<_> = cases.iter().zip(image).filter(|(c, (_, s))| sum(c, &ours) != *s).collect();
        if let Some((c, (seed, _))) = wrong.first() {
            panic!("{} of {} are different, the first one is {seed}: {}", wrong.len(), cases.len(), show(c));
        }
    }
}

macro_rules! recorded {
    ($($name:ident $kind:ident $file:literal $part:literal)*) => {
        $(#[test]
        fn $name() {
            replay(Kind::$kind, include_bytes!(concat!("recorded/", $file, ".bin")), $part);
        })*
    };
}

recorded! {
    any_0 Any "any" 0
    any_1 Any "any" 1
    any_2 Any "any" 2
    any_3 Any "any" 3
    supervisor Supervisor "supervisor" 0
    supervisor_1 Supervisor "supervisor" 1
    many_0 Many "many" 0
    many_1 Many "many" 1
    many_2 Many "many" 2
    float_0 Float "float" 0
    float_1 Float "float" 1
    float_2 Float "float" 2
    rest_of_the_fpu FloatRest "floatrest" 0
    rest_of_the_fpu_1 FloatRest "floatrest" 1
    mmu_0 Mmu "mmu" 0
    mmu_1 Mmu "mmu" 1
}
