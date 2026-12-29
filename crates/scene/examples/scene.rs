//! Draws the trial scenes without a graphics chip: `cargo run --release -p luneo-beam-scene --example scene DIR [KIND [TRIANGLES [TIME [WIDTH HEIGHT [SMOOTH]]]]]`,
//! KIND land, sea, port, space or a number of sheets. Writes KIND-TIME.ppm, with smooth edges unless SMOOTH is 0, and prints how much there is in it.

use luneo_beam_scene::{Screen, soft, trial::{Kind, Trial}};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, rest @ ..] = &args[..] else { panic!("a folder for the pictures") };
    let number = |i: usize, other: f32| rest.get(i).map_or(other, |a| a.parse().expect("a number"));
    let kinds: Vec<&str> = rest.first().map_or(vec!["land", "sea", "port", "space"], |k| vec![k]);
    let screen = Screen { width: number(3, 720.0) as usize, height: number(4, 576.0) as usize, smooth: number(5, 1.0) != 0.0 };
    for name in kinds {
        let kind = Kind::from_name(name).expect("land, sea, port, space or a number");
        let mut trial = Trial::new(kind, number(1, 20_000.0) as usize);
        let meshes = std::mem::take(&mut trial.meshes);
        // Its frames sort by the meshes.
        trial.meshes = meshes.clone();
        for time in rest.get(2).map_or(vec![0.0, 6.0, 12.0], |_| vec![number(2, 0.0)]) {
            let frame = trial.frame(time);
            let seen: usize = frame.draws.iter().filter(|d| frame.camera.sees(d.place.point(meshes[d.mesh].middle), meshes[d.mesh].radius)).map(|d| meshes[d.mesh].corners.len()).sum();
            let pixels = soft::draw(&meshes, &frame, screen);
            let path = format!("{dir}/{name}-{time}.ppm");
            let mut out = format!("P6 {} {} 255\n", screen.width, screen.height).into_bytes();
            out.extend(pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
            std::fs::write(&path, out).expect("the picture");
            println!("{path}: {seen} triangles of {}, {} quads", meshes.iter().map(|m| m.corners.len()).sum::<usize>(), frame.lights.corners.len() / 4);
        }
    }
}
