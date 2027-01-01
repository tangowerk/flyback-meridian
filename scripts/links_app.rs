//! An app that takes words and links and hands files to Flyback: qemu-test.py and app_test.py build it over the folder that `flyback-app new` makes, with
//! `opens: http https` and `uses: give colours` in its app.txt. It shows how that goes together, too.
#![cfg_attr(target_os = "none", no_std, no_main)]

extern crate alloc;

use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use flyback_app::{App, Flyback, Canvas, Crew, Input, Size, Start, Told, Wish};

const SIZE: Size = Size::PAL;
const ESCAPE: u8 = 0x29;
const G: u8 = 0x0A;
const FILE: &str = "./load/Example.d64";

struct Reader {
    /// What it was started with, until it has begun: a state that comes behind `start` knows nothing of it, and must not take it away.
    begins: String,
    /// All words that it has heard.
    heard: Vec<String>,
    says: String,
    wants: Vec<Wish>,
    /// Back and text.
    colours: (u32, u32),
    key: bool,
}

impl App for Reader {
    fn start(start: &Start, _: &mut Flyback) -> Result<Self, String> {
        Ok(Self { begins: start.words.into(), heard: Vec::new(), says: String::new(), wants: Vec::new(), colours: (0, 0xFF_FFFF), key: false })
    }

    fn size(&self) -> Size {
        SIZE
    }

    fn run(&mut self, input: &Input, beam: &mut Flyback) {
        if !self.begins.is_empty() {
            self.heard.push(core::mem::take(&mut self.begins));
        }
        if input.keys.has(ESCAPE) {
            beam.leave();
        }
        // G: it makes a disk and gives it away.
        let key = input.keys.has(G);
        if key && !core::mem::replace(&mut self.key, key) {
            self.wants = vec![Wish::Save { file: FILE.into(), data: vec![0; 174_848] }, Wish::Give { file: FILE.into(), from: "example.org".into() }];
        }
        self.key = key;
        self.wants.drain(..).for_each(|w| beam.ask(w));
    }

    fn draw(&mut self, picture: &mut [u32], _: &dyn Crew) {
        let mut canvas = Canvas::new(picture, SIZE.width);
        canvas.fill(0, 0, canvas.width(), canvas.height(), self.colours.0);
        for (i, line) in self.heard.iter().rev().take(20).chain([&self.says]).enumerate() {
            canvas.text(24, 24 + 12 * i as i32, 1, self.colours.1, line);
        }
    }

    fn told(&mut self, wish: Wish, told: Told, _: &mut Flyback) {
        self.says = match told {
            Told::Words(words) => return self.heard.push(words),
            Told::Given { path, started } => format!("given {path} {started}"),
            Told::Knows(all) => format!("knows {}", all.join(" ")),
            Told::Colours { back, text, .. } => {
                self.colours = (back, text);
                format!("{told:?}")
            }
            Told::Names(names) => names.iter().map(|(n, size)| format!("{n}={size}")).collect::<Vec<_>>().join(" "),
            Told::Failed(why) => why,
            _ => format!("{wish:?}").split([' ', '(']).next().unwrap_or_default().to_string(),
        };
    }

    fn keep(&mut self) -> Vec<u8> {
        self.heard.join("\n").into_bytes()
    }

    fn restore(&mut self, kept: &[u8], _: &mut Flyback) -> Result<(), ()> {
        self.heard = core::str::from_utf8(kept).map_err(|_| ())?.lines().map(String::from).collect();
        Ok(())
    }

    fn values(&mut self) -> Vec<(&'static str, String)> {
        [("heard", self.heard.join("|")), ("says", self.says.clone()), ("do", String::new())].into()
    }

    /// `save FILE BYTES`, `give FILE FROM`, `list FOLDER`, `remove FILE`, `knows`, `colours`.
    fn set_value(&mut self, name: &str, text: &str) -> bool {
        let (what, rest) = text.split_once(' ').unwrap_or((text, ""));
        let (file, more) = rest.rsplit_once(' ').unwrap_or((rest, ""));
        let (file, more) = (file.to_string(), more.to_string());
        self.says.clear();
        self.wants.push(match what {
            "save" => Wish::Save { file, data: vec![7; more.parse().unwrap_or(0)] },
            "give" => Wish::Give { file, from: more.replace("_", " ") },
            "list" => Wish::List(rest.into()),
            "remove" => Wish::Remove(rest.into()),
            "knows" => Wish::Knows,
            "colours" => Wish::Colours,
            _ => return false,
        });
        name == "do"
    }
}

flyback_app::app!(Reader);
