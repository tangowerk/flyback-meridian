//! `ps`, `top` and `kill`: what is at work, and how to end what doesn't end by itself.

use crate::{
    aside::Standing,
    commands::{Meant, is_seen, meant, none, say_all},
    fit::{self, Column},
    info,
    less::{self, How, Pager},
    path,
    streams::Input,
    table::how_to,
    text,
    work::{Ctx, Res, idle},
};
use alloc::{format, string::String, vec::Vec};
use core::{future::poll_fn, task::Poll};
use flyback_home::Task;

/// Its number, and how it stands; the name keeps so many letters.
const COLUMNS: [Column; 6] = [Column::Right, Column::Left, Column::Right, Column::Number(1), Column::Number(2), Column::Name];
const ENOUGH: usize = 12;

/// `4:07`, `1:00:12`
fn time(us: u64) -> String {
    let s = us / 1_000_000;
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

/// `room`: so many letters a line may have.
fn rows(tasks: &[Task], room: Option<usize>) -> Vec<String> {
    let mut rows = Vec::from([["ID", "STATE", "CPU%", "MEM", "TIME", "NAME"].map(String::from)]);
    rows.extend(tasks.iter().map(|t| {
        let id = t.id.map_or("-".into(), |id| format!("{id}"));
        let memory = t.memory.map_or("-".into(), text::size);
        [id, t.state.into(), format!("{}.{}", t.share / 10, t.share % 10), memory, t.spent.map_or("-".into(), time), t.name.clone()]
    }));
    // Columns that don't jump about while `top` counts.
    let mut longest = [3, 7, 5, 7, 8, 0];
    for cells in &rows {
        longest.iter_mut().zip(cells).for_each(|(w, c)| *w = c.chars().count().max(*w));
    }
    let widths = fit::widths(&COLUMNS, &longest, 1, room.unwrap_or(usize::MAX), ENOUGH);
    rows.iter().map(|cells| fit::row(&COLUMNS, &widths, 1, cells)).collect()
}

/// Games and apps, then the shell's programs that stand still, then the parts of Flyback.
async fn tasks(ctx: &Ctx) -> Vec<Task> {
    let mut tasks = ctx.now(|w| w.tasks()).await;
    let programs: Vec<Task> = ctx.port.borrow().rack.borrow().all.iter().map(|o| Task { id: Some(o.number), name: o.title.clone(), state: o.state(), memory: None, spent: None, share: 0 }).collect();
    let at = tasks.iter().position(|t| t.id.is_none()).unwrap_or(tasks.len());
    tasks.splice(at..at, programs);
    tasks
}

pub async fn ps(ctx: &Ctx, words: &[&str]) -> Res<Input> {
    // `ps aux` and the like: here it is always all of it.
    let is_known = |w: &str| w.chars().all(|c| "aefluwx".contains(c));
    if let Some(word) = words.iter().find(|w| !is_known(w)) {
        return ctx.misused(format!("ps: {word}? It shows everything: ps | grep {word}"));
    }
    let tasks = tasks(ctx).await;
    Ok(say_all(rows(&tasks, ctx.width())))
}

/// What is busy stands above, then what may be ended, each with as much of it as there is room for.
async fn sight(ctx: &Ctx, room: Option<usize>) -> Res<String> {
    let mut tasks = tasks(ctx).await;
    tasks.sort_by_key(|t| (core::cmp::Reverse(t.share), t.id.is_none()));
    let memory = ctx.now(|w| w.memory()).await;
    let memory: Vec<_> = memory.iter().map(|(name, used, all)| format!("{name} {} of {}", text::size(*used), text::size(*all))).collect();
    let up = info::up(ctx).await?;
    // Below each other where they don't fit beside each other.
    let beside = memory.join(", ");
    let memory = if room.is_some_and(|room| beside.len() > room) { memory.join("\n") } else { beside };
    Ok(format!("{up}\n{memory}\n\n{}\n", rows(&tasks, room).join("\n")))
}

/// `every` so many seconds, so many `times`, or `once` as plain lines.
pub async fn top(ctx: &Ctx, every: Option<&str>, times: Option<&str>, once: bool) -> Res<Input> {
    let number = |c: char, typed: Option<&str>, usual: f64, least: f64| match typed {
        None => Ok(usual),
        Some(n) => n.parse::<f64>().ok().filter(|n| (least..=86_400.0).contains(n)).ok_or_else(|| format!("top: -{c} {n}: which number? {}", how_to("top"))),
    };
    let (every, times) = (number('d', every, 2.0, 0.0)?.max(0.5), number('n', times, f64::MAX, 1.0)?);
    if !is_seen(ctx) || once {
        return Ok(say_all(sight(ctx, ctx.width()).await?.lines().map(String::from)));
    }
    let is_over = || less::with(ctx, |p| p.is_over());
    less::open(ctx, Pager::new("top".into(), How { chop: true, glance: true, ..How::default() }));
    let mut shown = 0.0;
    while shown < times && !is_over() {
        let start = ctx.port.borrow().now;
        // A terminal may be smaller than the screen; before it was seen for the first time nobody knows.
        let columns = Some(less::with(ctx, |p| p.size()).0).filter(|c| *c > 0).unwrap_or(ctx.columns);
        let text = sight(ctx, Some(columns)).await?;
        less::with(ctx, |p| p.show("top".into(), &text));
        shown += 1.0;
        poll_fn(|_| if is_over() || ctx.port.borrow().now >= start + (every * 1e6) as u64 { Poll::Ready(()) } else { Poll::Pending }).await;
    }
    less::close(ctx);
    Ok(none())
}

/// Ends a program of the shell that stands still. What is said about it, `None`: it stays.
pub async fn end(ctx: &Ctx, command: &str, one: Standing, anyway: bool) -> Res<Option<String>> {
    let (title, number) = (&one.title, one.number);
    if let Some(file) = one.unsaved.as_ref().filter(|_| !anyway) {
        if ctx.sure || !is_seen(ctx) {
            return Err(format!("{command}: {file} isn't saved: go {number} leads there, kill -9 {number} gives it up"));
        }
        if ctx.ask(format!("{file} isn't saved. What was typed since is lost."), &["Keep it open", "End it"]).await != 1 {
            return Ok(None);
        }
    }
    ctx.port.borrow().rack.borrow_mut().ends.push(number);
    // It is gone in the same turn.
    idle().await;
    Ok(Some(match &one.unsaved {
        Some(file) => format!("{title} is ended, and {file} is as it was saved last."),
        None => format!("{title} is ended."),
    }))
}

pub async fn kill(ctx: &Ctx, words: Vec<String>, anyway: bool) -> Res<Input> {
    // `kill -15 3`: there is only one way here, but -9 doesn't ask.
    let names: Vec<String> = words.into_iter().filter(|w| !w.strip_prefix('-').is_some_and(|n| n.parse::<u8>().is_ok())).collect();
    if names.is_empty() {
        return Err(format!("kill: which one? ps shows them. {}", how_to("kill")));
    }
    let mut said = Vec::new();
    for name in names {
        let open = match meant(ctx, "kill", &name).await {
            Ok(Meant::Game(open)) => open,
            Ok(Meant::Program(one)) => {
                match end(ctx, "kill", one, anyway).await {
                    Ok(words) => said.extend(words),
                    Err(why) => ctx.fault(why),
                }
                continue;
            }
            Err(why) => {
                let n = name.clone();
                let is_part = ctx.now(move |w| w.tasks().iter().any(|t| t.id.is_none() && path::same(&t.name, &n))).await;
                ctx.fault(if is_part { format!("kill: {name} is a part of Flyback and can't be ended") } else { why });
                continue;
            }
        };
        let id = open.id;
        match ctx.world(move |w| w.kill(id)).await {
            Ok(()) => said.push(format!("{} is ended. What it did since its last state is lost.", open.title)),
            Err(why) => ctx.fault(format!("kill: {}: {why}", open.title)),
        }
    }
    Ok(if said.is_empty() { none() } else { say_all(said) })
}
