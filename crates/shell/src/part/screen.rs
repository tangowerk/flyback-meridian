//! `part screen`: all disks below each other, with the images that somebody has opened, and what can be done with the one that is chosen.

use super::{about, alter::{Act, alter}, copy::{How, Tell, copy}, place::{Place, Seen, survey}, short, said, show, sort};
use crate::{
    board::{BRIGHT, Board, CYAN, DIM, GREEN, Hand, NORMAL, Row, View, YELLOW, is_escape},
    fit,
    text,
    work::{Ctx, Res},
};
use alloc::{format, string::String, vec::Vec};
use flyback_platter::{Sort, change::Form, check, table::CUT};
use flyback_tty::Key;

#[derive(Clone, Copy)]
enum What {
    Show,
    Check,
    Save,
    Write,
    Add,
    Name,
    Size,
    Format,
    Remove,
    Finish,
}

/// What a row is: a disk, or a place on it.
#[derive(Clone, Copy, PartialEq)]
struct At(usize, Option<usize>);

struct App {
    ctx: Ctx,
    board: Board,
    all: Vec<Seen>,
    /// Files that were opened.
    images: Vec<String>,
    picks: Vec<At>,
    view: View,
}

const AMIGA: &str = "An Amiga with Kickstart 1.3 starts from OFS. FFS is faster, and newer ones have it.";
const PC: &str = "Every DOS reads FAT16, Windows 95 and later FAT32.";

fn table_is_empty(d: &Seen) -> bool {
    d.table.as_ref().is_ok_and(|t| t.sort == Sort::Empty)
}

/// How much of it is taken, in letters.
fn bar(used: u64, all: u64, width: usize) -> String {
    let n = (used.min(all) as u128 * width as u128).div_ceil(all.max(1) as u128) as usize;
    (0..width).map(|i| if i < n { '█' } else { '░' }).collect()
}

impl App {
    fn rows(&mut self) {
        self.picks.clear();
        let wide = self.board.columns >= 64;
        let (mut rows, mut gap) = (Vec::new(), false);
        let row = |rows: &mut Vec<Row>, picks: &mut Vec<At>, at: At, spans: Vec<(u8, String)>| {
            picks.push(at);
            rows.push(Row { spans, pick: Some(picks.len() - 1) });
        };
        for (i, d) in self.all.iter().enumerate() {
            let kind = match &d.table {
                Ok(t) => t.doubt.map_or(sort(t.sort).into(), |why| format!("{}, {why}", sort(t.sort))),
                Err(why) => why.clone(),
            };
            // A line of air between two.
            if gap {
                rows.push(Row::default());
            }
            let mut spans = Vec::from([(YELLOW, format!(" {:<7}", d.title())), (BRIGHT, format!("{:>5}  {}", text::size(d.blocks * 512), d.name)), (DIM, format!("  {kind}"))]);
            if !d.locked.is_empty() && wide {
                spans.push((DIM, ", locked".into()));
            }
            row(&mut rows, &mut self.picks, At(i, None), spans);
            for (n, s) in d.spots.iter().enumerate() {
                let (ink, word) = match &s.part {
                    Some(p) if d.is_image && p.number > 0 => (CYAN, &s.word[s.word.rfind(':').unwrap_or(0)..]),
                    Some(_) => (CYAN, if d.is_image { d.title() } else { &s.word }),
                    None => (DIM, "-"),
                };
                let mut spans = Vec::from([(ink, format!("  {word:<6}")), (NORMAL, format!("{:>5}  ", text::size(s.len * 512)))]);
                if wide {
                    let fill = s.volume.as_ref().and_then(|v| Some((v.bytes.checked_sub(v.free?)?, v.bytes)));
                    spans.push((GREEN, fill.map_or(" ".repeat(10), |(used, all)| bar(used, all, 10)) + "  "));
                }
                spans.push((if s.part.is_some() { NORMAL } else { DIM }, if wide { about(s) } else { short(about(s)) }));
                row(&mut rows, &mut self.picks, At(i, Some(n)), spans);
            }
            gap = true;
        }
        if rows.is_empty() {
            rows.push(Row::new(DIM, " There is no disk here. O opens an image."));
        }
        self.view.renew(rows);
    }

    fn draw(&mut self) {
        self.board.clear();
        let height = self.board.rows - 3;
        self.view.draw(&mut self.board, 2, height);
        let n = self.all.len();
        self.board.title("Disks", &text::count(n, "disk"));
        self.board.keys(&[("Enter", "what to do"), ("C", "check"), ("O", "open an image"), ("R", "look again"), ("Q", "leave")]);
        self.board.show();
    }

    async fn renew(&mut self) {
        self.all = survey(&self.ctx).await;
        for name in core::mem::take(&mut self.images) {
            // One that is gone isn't shown any more.
            if let Ok(seen) = Seen::image(&self.ctx, &name).await {
                self.all.push(seen);
                self.images.push(name);
            }
        }
        self.rows();
    }

    /// What a command would call the chosen one. `None`: nothing is there.
    fn word(&self) -> Option<String> {
        let At(disk, spot) = *self.picks.get(self.view.at?)?;
        let d = &self.all[disk];
        match spot {
            None => Some(d.word.clone()),
            Some(n) => d.spots[n].part.is_some().then(|| d.spots[n].word.clone()),
        }
    }

    /// One column is free at each side.
    fn narrow(&self) -> Ctx {
        Ctx { columns: self.board.columns - 2, ..self.ctx.clone() }
    }

    /// What can be done with the chosen one, as a list.
    async fn act(&mut self) -> Res<()> {
        let Some(At(disk, spot)) = self.view.at.and_then(|i| self.picks.get(i).copied()) else { return Ok(()) };
        let d = &self.all[disk];
        let (disk_word, may) = (d.word.clone(), d.locked.is_empty());
        let (is_image, sort) = (d.is_image, d.table.as_ref().map_or(Sort::Empty, |t| t.sort));
        // As in `alter`: then all of it is made new.
        let is_blank = is_image && may && spot.is_none_or(|n| d.spots[n].part.as_ref().is_some_and(|p| p.number == 0)) && (sort == Sort::None || table_is_empty(d));
        let table = d.table.as_ref().ok();
        let is_cut = table.is_some_and(|t| t.parts.iter().any(|p| p.kind == CUT));
        let (may_divide, whole) = (may && table.is_some_and(|t| t.may_change().is_ok()), spot.is_none());
        let place = spot.map(|n| &d.spots[n]);
        let word = place.filter(|s| s.part.is_some()).map_or(disk_word.clone(), |s| s.word.clone());
        let number = place.and_then(|s| s.part.as_ref()).map(|p| p.number);
        let gap = place.filter(|s| s.part.is_none()).map(|s| (s.from, s.len));
        let is_known = place.is_some_and(|s| s.volume.as_ref().is_some_and(|v| v.shape.is_some()));
        let has_name = is_known || is_image && place.is_some_and(|s| s.volume.as_ref().is_some_and(|v| v.kind.starts_with("Amiga ")));
        let can_size = place.is_some_and(|s| s.volume.as_ref().is_some_and(|v| matches!(v.kind, "FAT32" | "exFAT")));
        let now = place.map_or(0, |s| s.len);
        let of_table = may_divide && number.is_some_and(|n| n > 0 && (n <= 4 || sort == Sort::Rigid));
        let all = [
            (gap.is_none(), What::Show, "Show all of it"),
            (is_known, What::Check, "Check it"),
            (gap.is_none() && !is_cut, What::Save, "Copy it into a file"),
            (gap.is_none() && may && !is_cut && !is_image && (whole || of_table), What::Write, "Write a copy to it"),
            (gap.is_some() && may_divide, What::Add, "Make a partition here"),
            (is_blank && sort == Sort::Empty, What::Add, "Make a partition on it"),
            (is_blank, What::Format, "Make all of it new"),
            (has_name && may, What::Name, "Another name"),
            (of_table && can_size, What::Size, "Another size"),
            (of_table, What::Format, "Format it"),
            (of_table, What::Remove, "Remove it"),
            (is_cut && may, What::Finish, "Finish what was cut off"),
        ];
        let all: Vec<(What, &str)> = all.into_iter().filter(|a| a.0).map(|a| (a.1, a.2)).collect();
        let why = if may { String::new() } else { format!("{}: it is only looked at.", d.locked) };
        if all.is_empty() {
            return if why.is_empty() { Ok(()) } else { Err(why) };
        }
        let names: Vec<&str> = all.iter().map(|a| a.1).collect();
        let title = if gap.is_some() { format!("Free, {}", text::size(now * 512)) } else { word.clone() };
        let Some(i) = self.board.choose(&title, &why, &names).await else { return Ok(()) };
        let now = if is_blank { d.blocks } else { now };
        let size = || text::size(now * 512);
        let act = match all[i].0 {
            What::Show => {
                let lines = show(&self.narrow(), &word).await?;
                self.read(&word, lines).await;
                return Ok(());
            }
            What::Check => return self.check(&word).await,
            What::Save => {
                let Some(to) = self.board.ask("Into which file:", "/net/", false).await else { return Ok(()) };
                return self.copy(&word, &to).await;
            }
            What::Write => {
                let Some(from) = self.board.ask("Which file or disk:", "", false).await else { return Ok(()) };
                return self.copy(&from, &word).await;
            }
            What::Add => {
                let Some((form, name)) = self.fresh("New partition", is_image, sort).await else { return Ok(()) };
                let Some(size) = self.board.ask("How large:", &size(), false).await else { return Ok(()) };
                let whole = size == text::size(now * 512);
                Act::Add { form: Some(form), name, size: (!whole).then_some(size), from: gap.map(|g| g.0) }
            }
            What::Format => {
                let Some((form, name)) = self.fresh("Format", is_image, sort).await else { return Ok(()) };
                Act::Format { form: Some(form), name }
            }
            What::Name => {
                let Some(name) = self.board.ask("Its new name:", "", false).await else { return Ok(()) };
                Act::Name(name)
            }
            What::Size => {
                let Some(typed) = self.board.ask(&format!("Now {}, then (or max):", size()), "", false).await else { return Ok(()) };
                Act::Resize((!typed.trim().eq_ignore_ascii_case("max")).then_some(typed))
            }
            What::Remove => Act::Remove,
            What::Finish => Act::Finish,
        };
        let on = if matches!(act, Act::Add { .. } | Act::Finish) { disk_word } else { word };
        let ctx = self.ctx.clone();
        let done = alter(&mut Tell::new(&ctx, Some(&mut self.board)), &on, act).await;
        self.told(done).await
    }

    async fn copy(&mut self, from: &str, to: &str) -> Res<()> {
        let ctx = self.ctx.clone();
        let over = !Place::is_disk(&ctx, to).await && ctx.look(&ctx.whole(to)).await?.is_some_and(|f| !f.is_folder());
        if over && self.board.choose("Copy", "There is a file with this name already. Replace it?", &["Keep", "Replace"]).await != Some(1) {
            return Ok(());
        }
        let done = copy(&mut Tell::new(&ctx, Some(&mut self.board)), from, to, How { all: false, each: None, sure: true }).await;
        self.told(done).await
    }

    /// How that went, and what there is now.
    async fn told(&mut self, done: Res<String>) -> Res<()> {
        self.renew().await;
        let said = done?;
        self.draw();
        self.board.choose("Done", &said, &["OK"]).await;
        Ok(())
    }

    /// What is to be in a new one, and its name.
    async fn fresh(&mut self, title: &str, is_image: bool, sort: Sort) -> Option<(Form, String)> {
        let forms: &[Form] = match sort {
            _ if !is_image => &[Form::Fat32, Form::Exfat],
            Sort::Rigid => &[Form::Ofs, Form::Ffs],
            Sort::Mbr => &[Form::Fat16, Form::Fat32],
            _ => &[Form::Ofs, Form::Ffs, Form::Fat16, Form::Fat32],
        };
        let words = match sort {
            _ if !is_image => "FAT32 is read by everything, with files of up to 4 GB. exFAT takes larger ones.",
            Sort::Rigid => AMIGA,
            Sort::Mbr => PC,
            _ => &format!("{AMIGA} {PC}"),
        };
        let names: Vec<&str> = forms.iter().map(|f| f.name()).collect();
        let i = self.board.choose(title, words, &names).await?;
        let name = self.board.ask("Its name:", "", false).await?;
        Some((forms[i], name))
    }

    async fn open(&mut self) -> Res<()> {
        let Some(name) = self.board.ask("Which image:", "", false).await else { return Ok(()) };
        self.show(&name).await
    }

    /// The cursor goes there.
    async fn show(&mut self, name: &str) -> Res<()> {
        let word = Seen::image(&self.ctx, name).await?.word;
        if !self.images.contains(&word) {
            self.images.push(word.clone());
        }
        self.renew().await;
        self.view.at = self.picks.iter().position(|p| p.1.is_none() && self.all[p.0].word == word).or(self.view.at);
        Ok(())
    }

    /// A text to read, until somebody has enough of it.
    async fn read(&mut self, title: &str, lines: Vec<String>) {
        let ctx = self.narrow();
        let mut view = View::new(lines.into_iter().flat_map(|l| fit::hanging(&ctx, l, 0)).map(|l| Row::new(NORMAL, format!(" {l}"))).collect());
        loop {
            self.board.clear();
            let height = self.board.rows - 3;
            view.draw(&mut self.board, 2, height);
            self.board.title(title, &view.part());
            self.board.keys(&[("Esc", "back")]);
            self.board.show();
            match self.board.wait().await {
                Hand::Key(Key::Enter | Key::Left | Key::Char('q' | 'Q'), _) | Hand::At { click: true, .. } => return,
                hand if is_escape(hand) => return,
                Hand::Key(key, _) => _ = view.key(key),
                Hand::Wheel { up } => view.wheel(up),
                _ => (),
            }
        }
    }

    async fn check(&mut self, word: &str) -> Res<()> {
        let ctx = self.ctx.clone();
        let place = super::Place::find(&ctx, word).await?;
        let (from, volume) = place.volume(false).await?;
        let Some(shape) = volume.shape else { return Err(format!("{word}: {}", super::unknown(&volume))) };
        self.board.note("Looking at every file. Esc stops");
        self.board.show();
        let Some(report) = self.board.until(check::check(&place.source, from, &shape, |_| ())).await else { return Ok(()) };
        let (_, lines) = said(word, &report?);
        self.read(&format!("Check of {word}"), lines).await;
        Ok(())
    }

    /// False: that was all.
    async fn does(&mut self, hand: Hand) -> Res<bool> {
        match hand {
            Hand::Size => self.rows(),
            Hand::Key(Key::Char('q' | 'Q') | Key::F(10), _) => return Ok(false),
            hand if is_escape(hand) => return Ok(false),
            Hand::Key(Key::Char('r' | 'R'), _) => self.renew().await,
            Hand::Key(Key::Char('o' | 'O'), _) => self.open().await?,
            Hand::Key(Key::Enter, _) => {
                self.act().await?;
            }
            Hand::Key(Key::Char('c' | 'C'), _) => {
                if let Some(word) = self.word() {
                    self.check(&word).await?;
                }
            }
            Hand::Key(key, _) => _ = self.view.key(key),
            Hand::Wheel { up } => self.view.wheel(up),
            Hand::At { row, click, .. } => {
                if self.view.hit(row).is_some() && click {
                    self.draw();
                    self.act().await?;
                }
            }
            Hand::Back => return Ok(false),
        }
        Ok(true)
    }

    async fn run(&mut self, image: Option<&str>) {
        self.renew().await;
        if let Some(name) = image && let Err(why) = self.show(name).await {
            self.draw();
            self.board.tell(&why).await;
        }
        loop {
            self.draw();
            let hand = self.board.wait().await;
            match self.does(hand).await {
                Ok(true) => (),
                Ok(false) => return,
                Err(why) => {
                    self.draw();
                    self.board.tell(&why).await;
                }
            }
        }
    }
}

pub async fn screen(ctx: &Ctx, image: Option<&str>) -> Res<()> {
    let board = Board::open_between(ctx, "part")?;
    let mut app = App { ctx: ctx.clone(), board, all: Vec::new(), images: Vec::new(), picks: Vec::new(), view: View::default() };
    app.run(image).await;
    app.board.leave();
    Ok(())
}
