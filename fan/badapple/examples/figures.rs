//! All figures side by side, turned: figures FOLDER.
use badapple::figure::{Figure, Who};
use luneo_beam_shadow::{Camera, Press, Sheet, body::Pose, cloth::Air, math::*, press::One, solid::Frame, look::Look};

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let mut press = Press::new(720, 576);
    let mut out = vec![0u32; 720 * 576];
    for who in Who::ALL {
        let mut sheet = Sheet::default();
        sheet.clear(1.0);
        for i in 0..3 {
            let yaw = [0.25, 0.9, 2.5][i];
            let mut pose = Pose::STAND;
            if i != 9 {
                pose.hands = [v3(0.30, -0.12, 0.22), v3(-0.20, -0.08, 0.30)];
                pose.feet[0].z = 0.12;
                pose.feet[1].z = -0.12;
                pose.twist = 0.2;
            }
            let mut f = Figure::new(who);
            f.hold = v3(-0.2, 1.0, 0.1);
            let place = Place::at(v3(-0.95 + 0.95 * i as f32, 0.0, 0.0)).yaw(yaw);
            let air = Air { wind: v3(0.6, 0.0, 0.0), ..Air::default() };
            f.go(0.0, 0.02, &air, &|_| (place, pose));
            for k in 0..60 {
                f.go(k as f32 * 0.02, k as f32 * 0.02 + 0.02, &air, &|_| (place, pose));
            }
            let camera = Camera::new(Frame::new(720, 576), v3(0.0, 0.7, 9.0), v3(0.0, 0.9, 0.0), 13.5, 0.0);
            f.draw(&mut sheet, &camera, 0.0, 1.0);
        }
        println!("{who:?} {:?}", sheet.counts());
        press.print(&sheet, &One);
        press.show(&Look::PLAIN, &mut out, &One);
        let mut ppm = b"P6 720 576 255\n".to_vec();
        ppm.extend(out.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]));
        std::fs::write(format!("{folder}/{who:?}.ppm"), ppm).unwrap();
    }
}
