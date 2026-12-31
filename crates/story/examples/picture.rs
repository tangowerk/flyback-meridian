//! Plays a story and writes its screen as a picture, as it looks on the display: `picture FILE MODE COLUMNS THEME OUT.ppm LINE...`
//! A line `+` is a key on a page that waits.

use luneo_beam_home::{Block, Ink, Part, Place, Span, Transcript};
use luneo_beam_proto::Mode;
use luneo_beam_story::{Key, Player, THEMES};
use luneo_beam_term::Screen;
use std::{io::Write, sync::Arc};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, mode, columns, theme, out, lines @ ..] = &args[..] else { return eprintln!("picture FILE MODE COLUMNS THEME OUT.ppm LINE...") };
    let mode = Mode::from_name(mode).expect("a mode");
    // As the shell does it: 0 is what the screen has.
    let columns = columns.parse().ok().filter(|n| *n > 0).unwrap_or(Screen::new(mode, false, Arc::default()).bare().columns.min(80));
    let theme = THEMES.iter().position(|t| t.name == theme).expect("white, amber, green or blue");
    let mut player = Player::new(std::fs::read(file).expect("a file"), columns, 25, 1, theme).expect("a story");
    let mut now = 0;
    let mut run = |player: &mut Player| {
        for _ in 0..1000 {
            now += 1000;
            player.turn(now, 5000);
        }
    };
    run(&mut player);
    for line in lines {
        if line != "+" {
            line.chars().for_each(|c| _ = player.key(Key::Char(c)));
        }
        player.key(Key::Enter);
        run(&mut player);
    }
    player.redraw();
    let mut cells = player.look().expect("a screen");
    let words = if cells.columns < 60 { "Esc leaves  F9 colours  PgUp back" } else { "Esc leaves, and next time it goes on here  F9 colours  PgUp looks back" };
    cells.status = vec![vec![Span { text: words.into(), ink: Ink::Dim }]];
    println!("{} columns", cells.columns);
    let part = Part::Cells(cells.into());
    let shown = Transcript { blocks: vec![Block { parts: vec![part], ..Block::default() }], focus: Some(Place { block: 0, part: 0, choice: 0 }), ..Transcript::default() };
    let mut screen = Screen::new(mode, false, Arc::default());
    screen.show(&shown, 0);
    let (w, h) = (mode.width(), mode.height());
    let mut pixels = vec![0; w * h];
    pixels.chunks_mut(w).enumerate().for_each(|(y, line)| screen.draw(y, line));
    let (wide, tall) = if mode.is_scart() { (1280, 960) } else { (w, h) };
    let bytes = (0..wide * tall).flat_map(|i| pixels[i / wide * h / tall * w + i % wide * w / wide].to_be_bytes()[1..].to_vec());
    let mut file = std::fs::File::create(out).expect("a file");
    writeln!(file, "P6\n{wide} {tall}\n255").and_then(|()| file.write_all(&bytes.collect::<Vec<_>>())).expect("written");
}
