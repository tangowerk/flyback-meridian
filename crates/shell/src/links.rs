//! Words behind the name of an app, `flash example.org`, and links: `open https://example.org` starts the app that opens such ones.
//!
//! Which app that is, is for a person to say, once for each kind of link: what stands in an app's own app.txt is only an offer. Where Flyback has a program of its
//! own nobody else gets the link unless somebody has said so.

use crate::{
    board::Board,
    errand::{Favour, favour},
    commands::{Args, launch, none, say},
    parse, path,
    streams::Input,
    work::{Ctx, Res},
};
use alloc::{boxed::Box, format, string::{String, ToString}, vec, vec::Vec};
use flyback_app::{MOST_WORDS, are_words};
use flyback_home::Kind;
use flyback_systems::System;

/// Flyback's own programs: the kind of link, and the command that takes it whole.
const OWN: [&str; 2] = ["gopher", "gemini"];
/// Of an address without a kind, as people type it.
const WEB: [&str; 2] = ["https", "http"];

/// Who gets a link.
enum Who {
    Own(&'static str),
    App(System),
}

/// The app of this name or path, if it takes words and is there. Whoever had a file once is still known after it is gone.
async fn app_of(ctx: &Ctx, typed: &str) -> Option<System> {
    let name = match typed.contains('/') {
        true => path::inside(&ctx.whole(typed), "/apps")?.to_string(),
        false => typed.to_string(),
    };
    let name = name.strip_suffix(".app").unwrap_or(&name);
    let app = System::every().find(|s| s.takes_words() && s.folder().eq_ignore_ascii_case(name))?;
    is_there(ctx, app).await.then_some(app)
}

fn place(app: System) -> String {
    format!("/apps/{}", app.folder())
}

async fn is_there(ctx: &Ctx, app: System) -> bool {
    ctx.look(&place(app)).await.ok().flatten().is_some_and(|f| f.entry.kind == Kind::Game)
}

pub async fn takes_words(ctx: &Ctx, app: &str) -> bool {
    app_of(ctx, app).await.is_some()
}

/// For `run`: an app with words behind it. `None`: it is meant in another way.
pub async fn run(ctx: &Ctx, args: &Args) -> Res<Option<Input>> {
    let words = args.texts();
    let [first, rest @ ..] = &words[..] else { return Ok(None) };
    if rest.is_empty() || ctx.look(&ctx.whole(&words.join(" "))).await?.is_some() {
        return Ok(None);
    }
    let Some(app) = app_of(ctx, first).await else { return Ok(None) };
    let rest = rest.join(" ");
    // A file that it opens is a file, as with all others.
    if app.can_load(&rest)
        && let Some(file) = ctx.look(&ctx.whole(&rest)).await.ok().flatten().filter(|f| !f.is_folder())
    {
        return match System::of_path(&file.path) {
            Some(other) if other != app => Err(format!("{} opens with {}: run {}", path::shown(&file.path), other.about().title, parse::quote(&rest, false))),
            _ => launch(ctx, file, None).await.map(Some),
        };
    }
    begin(ctx, app, rest).await.map(Some)
}

async fn begin(ctx: &Ctx, app: System, words: String) -> Res<Input> {
    if !are_words(&words) {
        return Err(format!("{}: {MOST_WORDS} letters at most, and none that can't be seen", app.about().title));
    }
    let file = ctx.find(&place(app)).await?;
    launch(ctx, file, Some(words)).await
}

/// Runs when this one is over: a program with the whole screen has no room on the stack of another command.
fn after(ctx: &Ctx, command: &str, word: &str) -> Input {
    ctx.port.borrow_mut().follow.push(format!("command {command} {}", parse::quote(word, false)));
    none()
}

/// `https` of `https://example.org`, in small letters.
fn kind_of(address: &str) -> Option<String> {
    let (kind, rest) = address.split_once(':')?;
    let is_kind = kind.starts_with(|c: char| c.is_ascii_alphabetic()) && kind.bytes().all(|b| b.is_ascii_alphanumeric());
    let kind = kind.to_ascii_lowercase();
    // `localhost:8080` has none.
    (is_kind && (rest.starts_with("//") || System::every().any(|s| s.opens().contains(&&*kind)))).then_some(kind)
}

/// `open ADDRESS`.
pub async fn open(ctx: &Ctx, typed: &str) -> Res<Input> {
    let kind = match kind_of(typed) {
        Some(kind) => kind,
        None => {
            if let Some(file) = ctx.look(&ctx.whole(typed)).await.ok().flatten() {
                return match file.is_folder() {
                    true => Err(format!("open: {} is a folder. Use: cd {}", path::shown(&file.path), parse::quote(typed, false))),
                    false => Ok(after(ctx, "run", &file.path)),
                };
            }
            if !typed.contains(['.', ':']) {
                return Err(format!("open: {typed} is no address, and there is no such file. go {} brings what is open", parse::quote(typed, false)));
            }
            let of = |kind: &&str| System::every().any(|s| s.opens().contains(kind));
            WEB.into_iter().find(of).unwrap_or(WEB[0]).to_string()
        }
    };
    if !are_words(typed) || typed.contains(char::is_whitespace) {
        return Err("open: an address has no spaces in it, and nothing that can't be seen".into());
    }
    match Box::pin(who(ctx, &kind)).await? {
        Some(Who::Own(command)) => Ok(after(ctx, command, typed)),
        Some(Who::App(app)) => begin(ctx, app, typed.into()).await,
        None => Ok(none()),
    }
}

/// What to do with a kind of link.
enum Means {
    Known(Who),
    /// Nobody has said yet which of these it is.
    Asks(Vec<System>),
}

async fn means(ctx: &Ctx, kind: &str) -> Res<Means> {
    let own = OWN.into_iter().find(|o| *o == kind);
    let mut apps = Vec::new();
    for app in System::every().filter(|s| s.opens().contains(&kind)) {
        if is_there(ctx, app).await {
            apps.push(app);
        }
    }
    let k = kind.to_string();
    let chosen = ctx.now(move |w| w.door().passes.opener(&k).map(String::from)).await;
    if let Some(app) = chosen.and_then(|name| apps.iter().find(|a| a.folder().eq_ignore_ascii_case(&name))) {
        return Ok(Means::Known(Who::App(*app)));
    }
    if let Some(own) = own {
        return Ok(Means::Known(Who::Own(own)));
    }
    if apps.is_empty() { Err(format!("No app here opens {kind} links")) } else { Ok(Means::Asks(apps)) }
}

/// The question, and its answers: the last one is no.
fn question(kind: &str, apps: &[System]) -> (String, Vec<String>) {
    let title = |a: &System| if a.about().title.eq_ignore_ascii_case(a.folder()) { a.about().title.to_string() } else { format!("{} ({})", a.about().title, a.folder()) };
    let by = |a: &System| a.other().map(|o| format!(", by \"{}\",", o.author)).unwrap_or_default();
    match apps {
        [app] => (format!("Shall {}{} open {kind} links from now on? open -a changes it.", title(app), by(app)), vec!["Yes".into(), "No".into()]),
        _ => (format!("Which app shall open {kind} links from now on? open -a changes it."), apps.iter().map(title).chain(["None".into()]).collect()),
    }
}

/// `None`: the person doesn't want any.
async fn who(ctx: &Ctx, kind: &str) -> Res<Option<Who>> {
    let apps = match means(ctx, kind).await? {
        Means::Known(who) => return Ok(Some(who)),
        Means::Asks(apps) => apps,
    };
    let all = apps.iter().map(|a| a.folder()).collect::<Vec<_>>();
    if ctx.sure {
        return Err(format!("open: nobody has said yet which app opens {kind} links: open -a {}", all.join(" or open -a ")));
    }
    let (words, answers) = question(kind, &apps);
    let at = ctx.ask(words, &answers.iter().map(String::as_str).collect::<Vec<_>>()).await;
    let Some(app) = apps.get(at).copied() else { return Ok(None) };
    keep_new(ctx, app).await;
    Ok(Some(Who::App(app)))
}

/// Whoever opens https here opens http as well, but nothing that somebody has already said something about, or that Flyback does itself.
async fn keep_new(ctx: &Ctx, app: System) {
    keep(ctx, app, app.opens().iter().filter(|o| !OWN.contains(o)).copied().collect(), false).await;
}

/// A link that a program of the shell has found somewhere. Whoever wrote it there may be anybody, so the shell shows it before it goes on.
pub struct Found {
    address: String,
    apps: Vec<System>,
    /// Nobody has said yet who opens such ones.
    is_new: bool,
}

impl Found {
    pub async fn new(ctx: &Ctx, address: &str) -> Res<Self> {
        let kind = address.split_once("://").map(|a| a.0.to_ascii_lowercase()).filter(|k| WEB.contains(&&**k)).ok_or("only links with http or https")?;
        if !is_link(address) {
            return Err("that is no address".into());
        }
        let (apps, is_new) = match Box::pin(means(ctx, &kind)).await? {
            Means::Known(Who::App(app)) => ([app].into(), false),
            Means::Known(Who::Own(_)) => return Err("only links with http or https".into()),
            Means::Asks(apps) => (apps, true),
        };
        Ok(Self { address: address.into(), apps, is_new })
    }

    /// What the shell asks: the link, as it is, and who opens it. The last answer is no.
    pub fn question(&self) -> (String, Vec<String>) {
        // Its beginning says where it leads.
        let shown: String = self.address.chars().take(LONG).collect();
        let more = if shown.len() < self.address.len() { format!(" ... and {} letters more", self.address.len() - shown.len()) } else { String::new() };
        if !self.is_new {
            return (format!("Open {shown}{more} with {}?", self.apps[0].about().title), vec!["Open".into(), "No".into()]);
        }
        let kind = self.address.split_once("://").map_or("", |a| a.0).to_ascii_lowercase();
        let (words, answers) = question(&kind, &self.apps);
        (format!("{shown}{more}: {words}"), answers)
    }

    pub async fn open(self, ctx: &Ctx, answer: usize) -> Res<()> {
        let Some(app) = self.apps.get(answer).copied() else { return Ok(()) };
        if self.is_new {
            keep_new(ctx, app).await;
        }
        begin(ctx, app, self.address).await.map(drop)
    }
}

/// Rows for them in a question.
pub const MOST_LINKS: usize = 9;
/// Of an address in a question.
const LONG: usize = 160;

pub fn is_web(address: &str) -> bool {
    WEB.iter().any(|w| address.strip_prefix(w).is_some_and(|rest| rest.starts_with("://")))
}

/// Whether it is one word of letters that everybody sees: an address has no others.
fn is_link(address: &str) -> bool {
    are_words(address) && address.bytes().all(|b| b.is_ascii_graphic())
}

/// The links in a text, each once, the last `most` of them.
pub fn all_in<'a>(lines: impl Iterator<Item = &'a str>, most: usize) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for word in lines.flat_map(|l| l.split(|c: char| c.is_whitespace() || "<>\"".contains(c))) {
        let Some(at) = WEB.iter().filter_map(|w| word.find(&format!("{w}://"))).min() else { continue };
        let mut link = &word[at..];
        // What stands behind it in a sentence.
        while let Some(last) = link.chars().last().filter(|c| ".,;:!?'*]}".contains(*c) || *c == ')' && !link.contains('(')) {
            link = &link[..link.len() - last.len_utf8()];
        }
        if is_link(link) && link.len() > "https://".len() {
            all.retain(|l| l != link);
            all.push(link.into());
        }
    }
    all.split_off(all.len().saturating_sub(most))
}

/// Which one of them, if there are several, and then the shell asks whether that is what somebody wants.
pub async fn pick(ctx: &Ctx, board: &mut Board, all: Vec<String>) -> Res<()> {
    let at = match all.len() {
        0 => return Err("there is no link with http or https here".into()),
        1 => 0,
        _ => {
            let names: Vec<&str> = all.iter().map(String::as_str).chain(["None"]).collect();
            match board.choose("Open a link", "", &names).await {
                Some(at) if at < all.len() => at,
                _ => return Ok(()),
            }
        }
    };
    hand_over(ctx, board, &all[at]).await
}

/// To the app that opens it, and back when that isn't in front any more.
pub async fn hand_over(ctx: &Ctx, board: &mut Board, link: &str) -> Res<()> {
    board.leave();
    let done = favour(ctx, Favour::Open(link.into())).await;
    board.take();
    done
}

async fn keep(ctx: &Ctx, app: System, kinds: Vec<&'static str>, anew: bool) {
    ctx.now(move |w| {
        let passes = &mut w.door().passes;
        for kind in &kinds {
            if anew || passes.opener(kind).is_none() {
                passes.open_with(kind, Some(app.folder()));
            }
        }
    }).await;
}

/// `open -a NAME`: this one from now on, for all that it opens. With an address only for its kind.
pub async fn set(ctx: &Ctx, name: &str, address: Option<&str>) -> Res<Input> {
    if name.eq_ignore_ascii_case("ask") && address.is_none() {
        ctx.now(|w| w.door().passes.forget_openers()).await;
        return Ok(say("The next link of each kind asks again."));
    }
    let kind = address.and_then(kind_of);
    let own = OWN.into_iter().find(|o| o.eq_ignore_ascii_case(name));
    if let Some(own) = own {
        if kind.as_deref().is_some_and(|k| k != own) {
            return Err(format!("open: {own} opens only {own} links"));
        }
        ctx.now(move |w| w.door().passes.open_with(own, None)).await;
    } else {
        let app = app_of(ctx, name).await.filter(|a| !a.opens().is_empty()).ok_or_else(|| format!("open: there is no app {name} that opens links"))?;
        let kinds = match (&kind, address) {
            (Some(kind), _) => app.opens().iter().filter(|o| *o == kind).copied().collect(),
            (None, Some(_)) => app.opens().iter().filter(|o| WEB.contains(o)).copied().collect(),
            _ => app.opens().to_vec(),
        };
        if kinds.is_empty() {
            return Err(format!("open: {} opens only {} links", app.about().title, app.opens().join(" and ")));
        }
        let all = kinds.join(" and ");
        keep(ctx, app, kinds, true).await;
        if address.is_none() {
            return Ok(say(format!("{} opens {all} links from now on.", app.about().title)));
        }
    }
    match address {
        Some(address) => Box::pin(open(ctx, address)).await,
        None => Ok(say(format!("Flyback opens {name} links itself again."))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_in_texts() {
        let of = |text: &str| all_in(text.lines(), 3);
        assert_eq!(of("see https://a.example/b?c=1#d, or (http://b.example)."), ["https://a.example/b?c=1#d", "http://b.example"]);
        assert_eq!(of("<https://a.example/x_(y)> \"http://c.example/\"!"), ["https://a.example/x_(y)", "http://c.example/"]);
        // The last one counts, and no more than there is room for.
        assert_eq!(of("http://1.x http://2.x\nhttp://3.x http://1.x http://4.x"), ["http://3.x", "http://1.x", "http://4.x"]);
        assert!(of("http:// https://. ftp://a.x gopher://b.x http://a\u{202e}b http://\u{e4}.x").is_empty());
    }
}
