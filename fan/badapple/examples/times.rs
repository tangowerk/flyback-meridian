//! How long the pictures of each scene take on this computer with one processor, in microseconds: in the middle and at most; figures, then drawing,
//! and how many polygons and corners there are at most.
use badapple::play::{Play, scenes};
use luneo_beam_shadow::press::One;

fn main() {
    let mut play = Play::new(720, 576);
    let mut out = vec![0; 720 * 576];
    for (n, (from, to)) in scenes().into_iter().enumerate() {
        let (mut took, mut counts) = ([(0, 0); 2], [0; 3]);
        let pictures = ((to - from) * 50.0) as usize;
        for i in 0..pictures {
            let begun = std::time::Instant::now();
            play.go(from + (i as f32 + 0.1) / 50.0);
            let moved = begun.elapsed();
            play.draw(&mut out, &One);
            for (took, now) in took.iter_mut().zip([moved, begun.elapsed() - moved]) {
                *took = (took.0 + now.as_micros(), took.1.max(now.as_micros()));
            }
            counts = std::array::from_fn(|k| counts[k].max(play.counts()[k]));
        }
        println!("{n:2} {:7.1} s  {:?}  {counts:?}", from, took.map(|t| (t.0 / pictures as u128, t.1)));
    }
}
