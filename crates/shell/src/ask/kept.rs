//! What was said, on the card: whoever switches off goes on with the same talk.

use super::words::is_german;
use crate::{notes, work::{Ctx, Res}};
use alloc::{collections::VecDeque, string::String};
use flyback_home::places::TALK;
use flyback_web::{Json, quoted};

/// Questions with their answers, letters of one, and bytes of all.
const MOST: usize = 12;
const LONGEST: usize = 4000;
const LARGEST: usize = 24 << 10;

#[derive(Default)]
pub struct Kept(VecDeque<(String, String)>);

fn cut(text: &str) -> String {
    text.chars().take(LONGEST).collect()
}

impl Kept {
    /// A file that is damaged has fewer.
    pub async fn load(ctx: &Ctx) -> Self {
        notes::load(ctx, TALK).await.ok().flatten().map_or_else(Self::default, |text| Self::read(&text))
    }

    fn read(text: &str) -> Self {
        let mut kept = Self::default();
        let all = text.lines().filter_map(|l| {
            let line = Json::parse(l.as_bytes())?;
            Some((super::clean(line.get("ask")?.text()?), super::clean(line.get("stan")?.text()?)))
        });
        all.for_each(|(q, a)| kept.add(&q, &a));
        kept
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The last that somebody has said was.
    pub fn is_german(&self) -> bool {
        self.0.iter().rev().find(|k| !k.0.starts_with("ask why") && k.0 != super::NEXT).or(self.0.back()).is_some_and(|k| is_german(&k.0) || is_german(&k.1))
    }

    pub fn said(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(q, a)| (q.as_str(), a.as_str()))
    }

    pub fn add(&mut self, question: &str, answer: &str) {
        self.0.push_back((cut(question), cut(answer)));
        let size = |all: &VecDeque<(String, String)>| all.iter().map(|k| k.0.len() + k.1.len()).sum::<usize>();
        while self.0.len() > MOST || self.0.len() > 1 && size(&self.0) > LARGEST {
            // What the task is about outlives its steps.
            let wish = self.0.iter().rposition(|k| !k.0.starts_with("ask "));
            self.0.remove(usize::from(wish == Some(0) && self.0.len() > 2));
        }
    }

    fn text(&self) -> String {
        self.0.iter().flat_map(|(q, a)| ["{\"ask\":".into(), quoted(q), ",\"stan\":".into(), quoted(a), "}\n".into()]).collect()
    }

    /// Without a card he forgets it: that is no reason not to talk.
    pub async fn save(&self, ctx: &Ctx) {
        let _ = notes::save(ctx, TALK, self.text()).await;
    }
}

pub async fn forget(ctx: &Ctx) -> Res<()> {
    if ctx.look(TALK).await?.is_some() { ctx.remove(TALK).await } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn comes_back_as_written() {
        let mut kept = Kept::default();
        kept.add("how \"big\"\nis it?", "We had less.\n$ df");
        kept.add("wie groß ist die Karte?", "Früher war das weniger.");
        let again = Kept::read(&kept.text());
        assert_eq!(again.0, kept.0);
        assert!(again.is_german() && !again.is_empty());
        assert_eq!(Kept::read("nonsense\n{\"ask\":1}\n\n{\"ask\":\"a\\u001b[2J\",\"stan\":\"b\"}\n").0, [("a".into(), "b".into())]);
    }

    #[test]
    fn the_wish_outlives_its_steps() {
        let mut kept = Kept::default();
        kept.add("play it", "$ run x");
        (0..50).for_each(|n: i32| kept.add("ask next", &format!("{n}")));
        assert_eq!((kept.0.len(), kept.0[0].0.as_str(), kept.0[1].1.as_str()), (MOST, "play it", "39"));
        (0..50).for_each(|n: i32| kept.add("and this?", &format!("{n}")));
        assert_eq!((kept.0.len(), kept.0[0].1.as_str()), (MOST, "38"));
    }

    #[test]
    fn has_an_end() {
        let mut kept = Kept::default();
        (0..50).for_each(|i| kept.add(&format!("{i}"), "x"));
        assert_eq!((kept.0.len(), &*kept.0[0].0), (MOST, "38"));
        (0..50).for_each(|_| kept.add(&"ä".repeat(99_999), &"y".repeat(99_999)));
        assert!(kept.0.iter().map(|k| k.0.len() + k.1.len()).sum::<usize>() <= LARGEST && kept.text().len() < 64 << 10);
    }
}
