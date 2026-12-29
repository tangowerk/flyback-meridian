//! How good the pilot is and how hard the game: `curve [GAMES]`.
use luneo_beam_ringlet::{Game, Held, world::OVER};

fn main() {
    let games = std::env::args().nth(1).map_or(200, |a| a.parse().unwrap());
    let (mut nights, mut seconds, mut points, mut most) = (vec![0u32; 100], Vec::new(), Vec::new(), [0; 20]);
    let mut lost = vec![0u32; 100];
    let mut length = vec![0u32; 100];
    for seed in 0..games {
        let mut game = Game::new();
        game.seed = seed * 7919 + 1;
        game.start(1);
        game.pilot = 1;
        let mut lives = 3;
        for i in 0..200_000 {
            game.run(Held::default(), 0, &mut Vec::new());
            let n = &game.world.now;
            length[n.level as usize] += 1;
            if n.lives < lives {
                lost[n.level as usize] += 1;
            }
            lives = n.lives;
            if n.phase == OVER {
                (0..=n.level).for_each(|l| nights[l as usize] += 1);
                seconds.push(i / 60);
                points.push(n.score);
                most[n.best.min(19) as usize] += 1;
                break;
            }
        }
    }
    seconds.sort();
    points.sort();
    let at = |v: &[i32], n: usize| v[(v.len() - 1) * n / 10];
    println!("{} games over; seconds {} {} {}, points {} {} {} (tenth, half, nine tenths)", points.len(), at(&seconds, 1), at(&seconds, 5), at(&seconds, 9), at(&points, 1), at(&points, 5), at(&points, 9));
    for l in 1..16 {
        println!("night {l}: reached by {:3} %, {:.2} lives lost, {} s", nights[l] * 100 / games, lost[l] as f32 / nights[l].max(1) as f32, length[l] / 60 / nights[l].max(1));
    }
    println!("most in one ring: {most:?}");
}
