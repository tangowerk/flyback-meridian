//! Small songs with one channel, each for one thing that a player has to do, to compare with other players: cases DIR
use luneo_beam_tune::make::{Sheet, Voice, cell};
use luneo_beam_tune::{Cell, Loop};

const OFF: u8 = 97;

fn main() {
    let dir = std::env::args().nth(1).expect("cases DIR");
    let saw: Vec<i16> = (0..64).map(|i| (i * 1000 - 32_000) as i16).collect();
    let sine = |n: usize, hz: f64| -> Vec<i16> { (0..n).map(|i| ((i as f64 * hz / 8363.0 * std::f64::consts::TAU).sin() * 30_000.0) as i16).collect() };
    // Something that sounds different everywhere, for offsets.
    let long: Vec<i16> = (0..20_000).map(|i| ((i as f64 * (0.05 + i as f64 / 100_000.0)).sin() * 28_000.0) as i16).collect();
    let voices = |xm: bool| {
        let mut all = vec![Voice::new("saw", saw.clone(), Loop::Forward), Voice::new("long", long.clone(), Loop::None), Voice::new("half", sine(4000, 418.15), Loop::Forward)];
        all[2].volume = 32;
        all.push(Voice { fine: 48, ..Voice::new("fine", saw.clone(), Loop::Forward) });
        all.push(Voice { fine: -64, ..Voice::new("flat", saw.clone(), Loop::Forward) });
        if xm {
            all.push(Voice { envelope: vec![(0, 0), (10, 64), (30, 32), (60, 0)], sustain: Some(2), fade: 600, ..Voice::new("envelope", saw.clone(), Loop::Forward) });
            all.push(Voice { vibrato: [0, 20, 10, 12], ..Voice::new("own vibrato", saw.clone(), Loop::Forward) });
            all.push(Voice { wide: true, relative: 12, pan: 60, ..Voice::new("wide", sine(8000, 418.15), Loop::PingPong) });
            all.push(Voice { envelope: vec![(0, 64), (100, 64)], sustain: Some(1), fade: 2000, ..Voice::new("fade", saw.clone(), Loop::Forward) });
        }
        all
    };
    let n = cell(49, 1, 0, 0, 0);
    let e = |effect, value| cell(0, 0, 0, effect, value);
    let both: Vec<(&str, Vec<Cell>)> = vec![
        ("plain", vec![n, e(0, 0), cell(53, 1, 0, 0, 0), e(0, 0), cell(37, 1, 0, 0, 0), e(0, 0), cell(65, 3, 0, 0, 0)]),
        ("finetune", vec![cell(49, 4, 0, 0, 0), e(0, 0), cell(49, 5, 0, 0, 0), e(0, 0), cell(56, 4, 0, 0, 0)]),
        ("finetune-effect", vec![cell(49, 1, 0, 14, 0x53), e(0, 0), cell(49, 1, 0, 14, 0x5C), e(0, 0)]),
        ("arpeggio", vec![cell(49, 1, 0, 0, 0x47), e(0, 0x47), e(0, 0x47), e(0, 0x30), e(0, 0x0C)]),
        ("slides", vec![n, e(1, 4), e(1, 4), e(2, 8), e(2, 0), e(1, 0), e(0, 0)]),
        ("fine-slides", vec![n, e(14, 0x14), e(14, 0x10), e(14, 0x28), e(14, 0x20), e(14, 0x18)]),
        ("glide", vec![n, cell(61, 1, 0, 3, 8), e(3, 0), e(3, 0), cell(44, 1, 0, 3, 0x10), e(3, 0), e(5, 4), e(0, 0)]),
        ("vibrato", vec![n, e(4, 0x48), e(4, 0), e(4, 0x8F), e(6, 0x02), e(0, 0), e(14, 0x41), e(4, 0x46), e(14, 0x42), e(4, 0)]),
        ("tremolo", vec![cell(49, 3, 0, 0, 0), e(7, 0x48), e(7, 0), e(7, 0x8F), e(0, 0)]),
        ("volumes", vec![n, e(12, 32), e(10, 4), e(10, 0x20), e(10, 0), e(14, 0xB8), e(14, 0xA4), e(14, 0xA0), e(14, 0xC2), cell(49, 1, 0, 12, 0x10)]),
        ("offset", vec![cell(49, 2, 0, 9, 8), e(0, 0), cell(49, 2, 0, 9, 0x20), cell(49, 0, 0, 9, 0), e(0, 0), cell(49, 2, 0, 9, 0x60), e(0, 0)]),
        ("retrigger", vec![cell(49, 2, 0, 14, 0x92), e(14, 0x93), e(0, 0)]),
        ("delay", vec![n, cell(56, 3, 0, 14, 0xD3), e(0, 0), cell(49, 1, 0, 14, 0xD2), e(14, 0xE2), cell(61, 1, 0, 0, 0)]),
        ("loop", vec![n, e(14, 0x60), cell(53, 1, 0, 0, 0), cell(56, 1, 0, 14, 0x62), cell(61, 1, 0, 0, 0)]),
        ("tempo", vec![n, e(15, 3), cell(53, 1, 0, 0, 0), e(15, 0x50), cell(56, 1, 0, 0, 0), e(0, 0), e(15, 0xA0), n]),
        ("volume-only", vec![cell(49, 3, 0, 0, 0), e(12, 5), cell(0, 3, 0, 0, 0), cell(51, 0, 0, 0, 0), e(12, 5), cell(51, 0, 0, 0, 0)]),
        ("break", vec![n, e(0, 0), cell(53, 1, 0, 13, 4)]),
        ("limits", vec![cell(83, 1, 0, 1, 0x40), e(1, 0x40), e(1, 0x40), cell(26, 1, 0, 2, 0x40), e(2, 0x40), e(2, 0x40)]),
    ];
    let xm: Vec<(&str, Vec<Cell>)> = vec![
        ("envelope", vec![cell(49, 6, 0, 0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), cell(OFF, 0, 0, 0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), cell(49, 6, 0, 0, 0), cell(OFF, 0, 0, 0, 0)]),
        ("fade", vec![cell(49, 9, 0, 0, 0), e(0, 0), cell(OFF, 0, 0, 0, 0), e(0, 0), e(0, 0), cell(49, 0, 0, 0, 0), cell(49, 9, 0, 20, 3), e(0, 0)]),
        ("own-vibrato", vec![cell(49, 7, 0, 0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0)]),
        ("wide", vec![cell(49, 8, 0, 0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0), e(0, 0)]),
        ("off", vec![n, e(0, 0), cell(OFF, 0, 0, 0, 0), e(0, 0), n, cell(0, 1, 0, 0, 0)]),
        ("column", vec![cell(49, 1, 0x30, 0, 0), cell(0, 0, 0x64, 0, 0), cell(0, 0, 0x72, 0, 0), cell(0, 0, 0x88, 0, 0), cell(0, 0, 0x94, 0, 0), cell(0, 0, 0xA6, 0, 0), cell(0, 0, 0xB6, 0, 0), cell(0, 0, 0xC2, 0, 0), cell(0, 0, 0xE4, 0, 0), cell(0, 0, 0xD8, 0, 0), cell(56, 0, 0xF2, 0, 0), cell(0, 0, 0xF0, 0, 0)]),
        ("panning", vec![cell(49, 1, 0, 8, 0x20), e(8, 0xE0), e(25, 0x08), e(25, 0x20), e(0, 0)]),
        ("loudness", vec![n, e(16, 0x20), e(17, 0x02), e(17, 0x40), e(16, 0x40)]),
        ("tremor", vec![n, e(29, 0x12), e(29, 0), e(29, 0x31), e(0, 0)]),
        ("multi-retrigger", vec![cell(49, 2, 0, 27, 0x12), e(27, 0), e(27, 0xA3), e(0, 0)]),
        ("finest", vec![n, e(33, 0x14), e(33, 0x10), e(33, 0x2F), e(0, 0)]),
        ("place", vec![cell(49, 6, 0, 0, 0), e(21, 40), e(0, 0), e(21, 8), e(0, 0)]),
    ];
    // The effects take their time, the pattern goes on with silence.
    let sheet = |cells: &[Cell], is_xm: bool, linear: bool| {
        let mut pattern = cells.to_vec();
        pattern.resize(64, Cell::default());
        let mut second = vec![Cell::default(); 64];
        second[4] = cell(60, 1, 0, 0, 0);
        Sheet { title: "case", channels: 1, linear, speed: 6, tempo: 125, orders: vec![0, 1], patterns: vec![pattern, second], voices: voices(is_xm) }
    };
    for (name, cells) in &both {
        // Four channels, as an Amiga has them; only the first one plays. An effect that
        // NoiseTracker doesn't have, or others take it for that.
        let one = sheet(cells, false, false);
        let patterns = one.patterns.iter().map(|p| p.iter().flat_map(|c| [*c, Cell::default(), e(14, 0x01), Cell::default()]).collect()).collect();
        std::fs::write(format!("{dir}/{name}.mod"), Sheet { channels: 4, patterns, ..one }.module()).unwrap();
    }
    // For the first Soundtrackers; one with the effects of the very first.
    let early: [(&str, &[Cell]); 3] = [
        ("early", &[n, e(0, 0x37), e(12, 20), cell(56, 2, 0, 0, 0), cell(49, 6, 0, 0, 0), e(0, 0), n, e(15, 3)]),
        ("ultimate", &[n, e(1, 0x37), e(0, 0), e(2, 0x40), e(2, 0x40), e(2, 0x04), e(2, 0x04), cell(53, 1, 0, 0, 0)]),
        ("early-loop", &[cell(49, 6, 0, 0, 0), e(0, 0), e(0, 0), e(12, 10), cell(56, 6, 0, 12, 40), e(3, 0)]),
    ];
    for (name, cells) in early {
        let mut one = sheet(cells, false, false);
        // The very first one knew no longer ones.
        one.voices.iter_mut().for_each(|v| (v.fine, _) = (0, v.wave.truncate(4000)));
        one.voices.push(Voice { from: 2000, ..Voice::new("half a loop", long[..4000].to_vec(), Loop::Forward) });
        let patterns = one.patterns.iter().map(|p| p.iter().flat_map(|c| [*c, Cell::default(), Cell::default(), Cell::default()]).collect()).collect();
        std::fs::write(format!("{dir}/{name}.mod"), Sheet { channels: 4, patterns, ..one }.early()).unwrap();
    }
    for (name, cells) in both.iter().chain(&xm) {
        std::fs::write(format!("{dir}/{name}.xm"), sheet(cells, true, true).xm()).unwrap();
        std::fs::write(format!("{dir}/{name}-amiga.xm"), sheet(cells, true, false).xm()).unwrap();
    }
}
