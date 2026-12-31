//! Writes what a call sounds like: `cargo run --release -p luneo-beam-modem --example wav OUT.wav [NUMBER [SPEED [up|busy|nobody|wrong [pulse]]]]`.

use luneo_beam_modem::{Course, Met, Playing};
use luneo_beam_synth::Voice;

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let word = |i: usize, usual: &str| args.get(i).cloned().unwrap_or(usual.into());
    let mut course = Course::new(&word(1, "555-0199"), word(4, "") == "pulse", word(2, "33600").parse().expect("a speed"));
    let met = match word(3, "up").as_str() {
        "busy" => Met::Busy,
        "nobody" => Met::Nobody,
        "wrong" => Met::Wrong,
        _ => Met::Up,
    };
    course.tell(met, 0);
    let mut playing = Playing::new(course, 1.0);
    let samples: Vec<u8> = std::iter::from_fn(|| playing.next()).flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()).collect();
    let mut file = Vec::from(*b"RIFF");
    file.extend((36 + samples.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xBB\0\0\0\x77\x01\0\x02\0\x10\0data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    std::fs::write(word(0, "modem.wav"), file)
}
