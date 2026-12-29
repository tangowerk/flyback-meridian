//! The pilot plays many games, and nonsense is pressed.

use luneo_beam_ringlet::world::{ARRIVE, CLEAR, Event, FIELD, HOLLOW, MOTE, OVER, PLAY, Point, THORN, Thing, crowd};
use luneo_beam_ringlet::{BACK, BEST, Canvas, DEMO, DOWN, FIRE, Game, Held, LEFT, NAME, PLAYED, RIGHT, TITLE, UP};

fn run(game: &mut Game, buttons: i32) {
    game.run(Held { buttons, letter: 0 }, 0, &mut Vec::new());
}

fn started(seed: u32) -> Game {
    let mut game = Game::new();
    game.seed = seed;
    game.start(1);
    game
}

/// Pictures until it is over, and the level then.
fn piloted(seed: u32) -> (i32, i32, i32) {
    let mut game = started(seed);
    game.pilot = 1;
    for i in 0..200_000 {
        run(&mut game, 0);
        let n = &game.world.now;
        assert!(game.world.tail.len() < 300 && game.world.sparks.len() <= 150);
        let [left, top, right, bottom] = FIELD;
        assert!(game.world.things.iter().all(|t| (left * 256..right * 256).contains(&t.x) && (top * 256..bottom * 256).contains(&t.y)));
        if n.phase == OVER {
            return (i, n.level, n.score);
        }
    }
    panic!("it never ends");
}

/// Not too hard in the beginning, and nobody plays forever.
#[test]
fn it_gets_harder() {
    let mut all: Vec<_> = (0..150).map(|i| piloted(i * 7919 + 1)).collect();
    all.sort_unstable();
    let (half, level, _) = all[75];
    println!("{} to {} s, half of them {} s and night {level}", all[0].0 / 60, all[149].0 / 60, half / 60);
    assert!((60..420).contains(&(half / 60)), "{half} pictures");
    let past = |level: i32| all.iter().filter(|g| g.1 > level).count();
    assert!(past(1) >= 147 && past(3) > 120 && past(10) < 40, "{} {} {}", past(1), past(3), past(10));
    for l in 1..30 {
        assert!(crowd(l).iter().zip(crowd(l + 1)).all(|(a, b)| *a <= b));
    }
}

/// Alone in the field with these, the spark in the middle.
fn field(things: &[(i32, i32, i32)]) -> Game {
    let mut game = started(1);
    // No thorn comes by itself.
    game.world.now.back = 10_000;
    game.world.things = things.iter().map(|&(kind, x, y)| Thing { kind, x: x * 256, y: y * 256, age: ARRIVE, rest: 1000, ..Thing::default() }).collect();
    game
}

/// To the right, and once around a place at 192, 156, where the motes drift.
fn circle(game: &mut Game) -> Vec<Event> {
    let mut heard = Vec::new();
    for way in [RIGHT, DOWN, LEFT, UP, RIGHT] {
        for _ in 0..26 {
            run(game, way);
            heard.extend(&game.world.events);
        }
    }
    heard
}

#[test]
fn a_ring_catches_what_is_in_it() {
    // It starts at 160, 129.
    let far = (MOTE, 60, 60);
    let mut game = field(&[(MOTE, 198, 108), (MOTE, 204, 114), far]);
    assert!(circle(&mut game).contains(&Event::Catch(2)));
    assert_eq!((game.world.now.score, game.world.things.len()), (40, 1));

    let mut game = field(&[(MOTE, 198, 108), (HOLLOW, 194, 156), far]);
    assert!(circle(&mut game).contains(&Event::Broken));
    assert_eq!((game.world.now.score, game.world.things.len()), (0, 3));

    let mut game = field(&[far]);
    assert!(circle(&mut game).contains(&Event::Empty));

    // The last one ends the level: the rest of the time counts, and the next one comes.
    let mut game = field(&[(MOTE, 198, 108)]);
    assert!(circle(&mut game).contains(&Event::Clear));
    assert!(game.world.now.phase == CLEAR && game.world.now.score > 300);
    (0..200).for_each(|_| run(&mut game, 0));
    assert_eq!((game.world.now.level, game.world.now.phase), (2, PLAY));
}

#[test]
fn thorns_burn_the_tail_and_kill() {
    let mut game = field(&[(THORN, 260, 129), (MOTE, 60, 60)]);
    game.world.now.safe = 0;
    (0..90).for_each(|_| run(&mut game, RIGHT));
    assert!(game.world.now.lives == 2 && game.world.tail.is_empty());

    let mut game = field(&[(THORN, 100, 60), (MOTE, 60, 60)]);
    game.world.now.safe = 5;
    game.world.tail = (60..160).map(|x| Point { x: x * 256, y: 60 * 256 }).collect();
    run(&mut game, 0);
    assert!(game.world.events.contains(&Event::Burn) && game.world.tail[0].x > 100 * 256);
}

/// The direction counts in the very next picture.
#[test]
fn input_is_seen_at_once() {
    let (mut one, mut other) = (started(1), started(1));
    let mut canvas = [Canvas::new(), Canvas::new()];
    run(&mut one, UP);
    run(&mut other, DOWN);
    one.draw(&mut canvas[0]);
    other.draw(&mut canvas[1]);
    assert!(one.world.now.y < other.world.now.y && canvas[0].pixels != canvas[1].pixels);
}

#[test]
fn from_the_title_to_the_table() {
    let mut game = Game::new();
    run(&mut game, FIRE);
    assert_eq!(game.mode, PLAYED);
    (game.world.now.lives, game.world.now.score, game.world.now.phase, game.world.now.ticks) = (0, 5500, OVER, 100);
    run(&mut game, 0);
    run(&mut game, FIRE);
    assert_eq!((game.mode, game.place), (NAME, 1));
    // By arrows, by a key, and on.
    for buttons in [0, DOWN, 0, FIRE, 0, UP, 0, RIGHT, 0] {
        run(&mut game, buttons);
    }
    game.run(Held { buttons: 0, letter: b'K' }, 0, &mut Vec::new());
    run(&mut game, FIRE);
    let e = game.table.entry(1);
    assert_eq!((game.mode, e.text(), e.score, game.table.entry(2).score, game.altered), (BEST, "B K", 5500, 5000, true));
    run(&mut game, 0);
    run(&mut game, BACK);
    assert!(game.mode == TITLE && !game.over);
    run(&mut game, 0);
    run(&mut game, BACK);
    assert!(game.over);
}

/// Alone it shows a game, then the table, and begins again.
#[test]
fn it_shows_itself() {
    let mut game = Game::new();
    let mut seen = Vec::new();
    for _ in 0..12_000 {
        run(&mut game, 0);
        if seen.last() != Some(&game.mode) {
            seen.push(game.mode);
        }
    }
    assert!(seen.starts_with(&[TITLE, DEMO, BEST, TITLE, DEMO]), "{seen:?}");
    assert!(!game.altered);
}

/// Anything at any time, with sound and pictures, and a state taken now and then goes on the same way.
#[test]
fn nonsense_does_no_harm() {
    let mut canvas = Canvas::new();
    for seed in 1..25u32 {
        let mut game = started(seed);
        game.jump(seed as i32 * 4);
        let mut n = seed;
        let mut held = Held::default();
        for i in 0..4000 {
            if i % 7 == 0 {
                n = n.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
                held = Held { buttons: (n >> 20 & 31) as i32 | if n >> 8 & 255 == 0 { BACK } else { 0 }, letter: if n >> 28 == 0 { b'X' } else { 0 } };
            }
            let mut sound = Vec::new();
            game.run(held, 48_000, &mut sound);
            assert!((790..810).contains(&sound.len()));
            if i % 20 == 0 {
                game.draw(&mut canvas);
            }
            if i % 500 == 250 {
                let mut state = Vec::new();
                game.save(&mut state);
                assert!(state.len() < 15 << 10, "{} bytes", state.len());
                let mut again = Game::load(&state, game.table).unwrap();
                assert!((0..state.len()).step_by(97).all(|n| Game::load(&state[..n], game.table).is_none()));
                let (mut other, mut a, mut b) = (game.clone(), Vec::new(), Vec::new());
                (0..60).for_each(|_| (again.run(held, 48_000, &mut a), other.run(held, 48_000, &mut b), ()).2);
                assert!(a == b && again.world.now.x == other.world.now.x && again.seed == other.seed);
            }
        }
    }
}
